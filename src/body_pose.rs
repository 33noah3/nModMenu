//! Independent skeleton-pose experiment for Body Shape Part 2:
//! face shape, clothes fit, bounce and standing height.
//! Game RVAs and table facts were checked against the shipped build image;
//! all memory access and code patching is guarded and validated here.
use crate::player::{safe_read, safe_read_bytes};
use std::{
    ffi::{OsString, c_void},
    fs::File,
    os::windows::{ffi::OsStringExt, fs::FileExt},
    sync::{
        LazyLock, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

const TEXT_RVA_START: usize = 0x1000;
const TEXT_DELTA: usize = 0xc00;

const RVA_POSE: usize = 0x04da5740;
const RVA_SKEL_UPDATE: usize = 0x04da4db0;
const RVA_BONE_INDEX: usize = 0x000746e0;
const RVA_WORLD_POS: usize = 0x04fb4f10;
const RVA_WORLD_ROT: usize = 0x05129280;

const POSE_PREFIX: [u8; 19] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xec, 0x28,
    0x01, 0x00, 0x00,
];
const SKEL_UPDATE_PREFIX: [u8; 16] = [
    0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x8b, 0x81, 0xd4, 0x01, 0x00, 0x00, 0x85, 0xc0, 0x7e, 0x4a,
];
const BONE_INDEX_PREFIX: [u8; 16] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x38,
];
const WORLD_POS_PREFIX: [u8; 16] = [
    0x56, 0x57, 0x48, 0x83, 0xec, 0x68, 0xc5, 0xf8, 0x29, 0x74, 0x24, 0x50, 0x41, 0x83, 0xf8, 0xff,
];
const WORLD_ROT_PREFIX: [u8; 16] = [
    0x56, 0x57, 0x48, 0x81, 0xec, 0x98, 0x00, 0x00, 0x00, 0xc5, 0x78, 0x29, 0x8c, 0x24, 0x80, 0x00,
];

const PATCH_LEN: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FaceCtl {
    pub key: &'static str,
    pub label: &'static str,
    pub section: usize,
    pub bones: [Option<&'static str>; 2],
    pub kind: u8,
    pub lo: f32,
    pub hi: f32,
    pub random: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FitBone {
    pub name: &'static str,
    pub group: u8,
}
include!("body_pose_tables.rs");

pub const FACE_HI: f32 = 100.0;
pub const FACE_KIND_SIDE: u8 = 0;
pub const FACE_KIND_UP: u8 = 1;
pub const FACE_KIND_FWD: u8 = 2;
pub const FACE_KIND_ALL: u8 = 3;
pub const FACE_KIND_MSIDE: u8 = 4;
pub const FACE_KIND_MUP: u8 = 5;
pub const FACE_KIND_MFWD: u8 = 6;
pub const FACE_KIND_MBACK: u8 = 7;
pub const FIT_AXIAL_START: usize = 6;

/// Independent pure helpers (unit-tested).
pub fn clamp_face_pct(v: f32) -> f32 {
    v.clamp(-100.0, 100.0)
}
pub fn face_value(index: usize, pct: f32) -> f32 {
    let Some(c) = FACE_CONTROLS.get(index) else { return 0.0 };
    let pct = clamp_face_pct(pct);
    let v = if pct >= 0.0 { pct / 100.0 * c.hi } else { -pct / 100.0 * c.lo };
    v.clamp(c.lo, c.hi)
}
pub fn clamp_fit(index: usize, cm: f32) -> f32 {
    let lo = FIT_LO.get(index).copied().unwrap_or(-6.0);
    cm.clamp(lo, FIT_HI)
}
pub fn clamp_bounce(index: usize, v: f32) -> f32 {
    let hi = BOUNCE_MAX.get(index).copied().unwrap_or(0.0);
    v.clamp(0.0, hi)
}
pub fn bounce_spring(soft: f32, settle: f32) -> (f32, f32) {
    let hz = 6.0 - 3.5 * (soft / 100.0).clamp(0.0, 1.0);
    let zeta = 0.45 - 0.37 * (settle / 100.0).clamp(0.0, 1.0);
    let w = std::f32::consts::TAU * hz;
    (w * w, 2.0 * zeta * w)
}
pub fn random_face_values(seed: u64) -> [f32; FACE_COUNT] {
    let mut state = seed ^ 0x9e37_79b9_7f4a_7c15;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    std::array::from_fn(|i| {
        if !FACE_CONTROLS[i].random {
            return 0.0;
        }
        let raw = (next() % 10001) as f32 / 10000.0;
        let v = -60.0 + 120.0 * raw;
        (v / 5.0).round() * 5.0
    })
}
pub fn follow_of(name: &str) -> (i8, f32) {
    if name.contains("gm_bra_l_") {
        return (0, 1.0);
    }
    if name.contains("gm_bra_r_") {
        return (1, 1.0);
    }
    if name.contains("thighbutt") {
        return (if name.contains("_l_thighbutt") { 2 } else { 3 }, 1.0);
    }
    let w = 0.6;
    if name.contains("spine4_lf") || name.contains("spine5_lf") {
        return (0, w);
    }
    if name.contains("spine4_rf") || name.contains("spine5_rf") {
        return (1, w);
    }
    if name.contains("pelvis_lb")
        || name.contains("gm_u01_l_thigh01_cb")
        || name.contains("gm_l01_l_thigh01_cb")
    {
        return (2, w);
    }
    if name.contains("pelvis_rb")
        || name.contains("gm_u01_r_thigh01_cb")
        || name.contains("gm_l01_r_thigh01_cb")
    {
        return (3, w);
    }
    (-1, 0.0)
}

pub fn joaat32(s: &str) -> u32 {
    let mut h = 0u32;
    for b in s.bytes() {
        h = h.wrapping_add(b as u32);
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub face: [f32; FACE_COUNT],
    pub fit: [f32; FIT_COUNT],
    pub bounce: [f32; BOUNCE_COUNT],
    pub stand: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            face: [0.0; FACE_COUNT],
            fit: [0.0; FIT_COUNT],
            bounce: BOUNCE_DEFAULTS,
            stand: true,
        }
    }
}
fn clamp_settings(mut s: Settings) -> Settings {
    for (i, v) in s.face.iter_mut().enumerate() {
        *v = clamp_face_pct(*v);
        let _ = i;
    }
    for (i, v) in s.fit.iter_mut().enumerate() {
        *v = clamp_fit(i, *v);
    }
    for (i, v) in s.bounce.iter_mut().enumerate() {
        *v = clamp_bounce(i, *v);
    }
    s
}
static SETTINGS: LazyLock<Mutex<Settings>> = LazyLock::new(|| Mutex::new(Settings::default()));
static SETTINGS_VERSION: AtomicU64 = AtomicU64::new(0);

pub fn settings() -> Settings {
    *SETTINGS.lock().unwrap_or_else(|e| e.into_inner())
}
pub fn set_settings(s: Settings) {
    let s = clamp_settings(s);
    let mut cur = SETTINGS.lock().unwrap_or_else(|e| e.into_inner());
    if *cur != s {
        *cur = s;
        SETTINGS_VERSION.fetch_add(1, Ordering::AcqRel);
    }
}
fn face_any(s: &Settings) -> bool {
    s.face.iter().any(|v| *v != 0.0)
}
fn fit_any(s: &Settings) -> bool {
    s.fit.iter().any(|v| *v != 0.0)
}
fn bounce_any(s: &Settings) -> bool {
    s.bounce[0] > 0.0 || s.bounce[1] > 0.0
}

// ---------------------------------------------------------------------------
// Win32 helpers (no live executable code is read or hashed)
// ---------------------------------------------------------------------------
#[link(name = "kernel32")]
unsafe extern "system" {
    #[link_name = "GetModuleFileNameW"]
    fn bp_get_module_file_name(h: *mut c_void, buf: *mut u16, size: u32) -> u32;
    #[link_name = "GetCurrentProcess"]
    fn bp_get_current_process() -> *mut c_void;
    #[link_name = "WriteProcessMemory"]
    fn bp_write_process_memory(
        process: *mut c_void,
        address: *mut c_void,
        buffer: *const c_void,
        size: usize,
        written: *mut usize,
    ) -> i32;
    #[link_name = "VirtualQuery"]
    fn bp_virtual_query(address: *const c_void, buffer: *mut Mbi, length: usize) -> usize;
    #[link_name = "VirtualAlloc"]
    fn bp_virtual_alloc(address: *mut c_void, size: usize, alloc: u32, protect: u32) -> *mut c_void;
    #[link_name = "VirtualProtect"]
    fn bp_virtual_protect(address: *mut c_void, size: usize, protect: u32, old: *mut u32) -> i32;
    #[link_name = "FlushInstructionCache"]
    fn bp_flush_instruction_cache(process: *mut c_void, address: *const c_void, size: usize) -> i32;
    #[link_name = "QueryPerformanceCounter"]
    fn bp_query_performance_counter(out: *mut i64) -> i32;
    #[link_name = "QueryPerformanceFrequency"]
    fn bp_query_performance_frequency(out: *mut i64) -> i32;
}
#[repr(C)]
struct Mbi {
    base: *mut c_void,
    alloc_base: *mut c_void,
    alloc_protect: u32,
    partition: u16,
    _pad: u16,
    region_size: usize,
    state: u32,
    protect: u32,
    region_type: u32,
}
const MEM_COMMIT: u32 = 0x1000;
const MEM_FREE: u32 = 0x10000;
const PAGE_NOACCESS: u32 = 0x01;
const PAGE_READWRITE: u32 = 0x04;
const PAGE_EXECUTE_READ: u32 = 0x20;
const PAGE_EXECUTE_READWRITE: u32 = 0x40;
const PAGE_GUARD: u32 = 0x100;

fn file_offset(rva: usize, size: usize, len: usize) -> Option<u64> {
    if rva < TEXT_RVA_START || rva.checked_add(len).is_none_or(|e| e > size) {
        return None;
    }
    rva.checked_sub(TEXT_DELTA).map(|v| v as u64)
}
unsafe fn file_prefix_matches(base: usize, size: usize, rva: usize, expected: &[u8]) -> bool {
    let Some(off) = file_offset(rva, size, expected.len()) else { return false };
    let mut path = [0u16; 4096];
    let len = unsafe { bp_get_module_file_name(base as *mut c_void, path.as_mut_ptr(), 4096) } as usize;
    if len == 0 || len >= path.len() {
        return false;
    }
    let Ok(file) = File::open(OsString::from_wide(&path[..len])) else { return false };
    let mut got = vec![0u8; expected.len()];
    file.seek_read(&mut got, off).ok() == Some(expected.len()) && got == expected
}
unsafe fn is_readable(addr: usize, len: usize) -> bool {
    let Some(end) = addr.checked_add(len) else { return false };
    if addr < 0x10000 || len == 0 {
        return false;
    }
    let mut cur = addr;
    while cur < end {
        let mut mbi: Mbi = unsafe { core::mem::zeroed() };
        let got = unsafe {
            bp_virtual_query(cur as *const c_void, &mut mbi, core::mem::size_of::<Mbi>())
        };
        if got == 0 || mbi.state != MEM_COMMIT || mbi.region_size == 0 {
            return false;
        }
        if (mbi.protect & (PAGE_GUARD | PAGE_NOACCESS)) != 0 {
            return false;
        }
        let base = mbi.base as usize;
        let Some(region_end) = base.checked_add(mbi.region_size) else { return false };
        if cur < base || cur >= region_end {
            return false;
        }
        if region_end >= end {
            return true;
        }
        cur = region_end;
    }
    true
}
unsafe fn write_bytes(addr: usize, bytes: &[u8]) -> bool {
    if addr < 0x10000 || bytes.is_empty() || addr.checked_add(bytes.len()).is_none() {
        return false;
    }
    let mut written = 0usize;
    let ok = unsafe {
        bp_write_process_memory(
            bp_get_current_process(),
            addr as *mut c_void,
            bytes.as_ptr().cast(),
            bytes.len(),
            &mut written,
        )
    };
    ok != 0 && written == bytes.len()
}
unsafe fn write_f32s3(addr: usize, values: [f32; 3]) -> bool {
    let mut raw = [0u8; 12];
    for i in 0..3 {
        raw[i * 4..i * 4 + 4].copy_from_slice(&values[i].to_le_bytes());
    }
    unsafe { write_bytes(addr, &raw) }
}
unsafe fn write_f32(addr: usize, value: f32) -> bool {
    unsafe { write_bytes(addr, &value.to_le_bytes()) }
}
unsafe fn write_quat(addr: usize, q: [f32; 4]) -> bool {
    let mut raw = [0u8; 16];
    for i in 0..4 {
        raw[i * 4..i * 4 + 4].copy_from_slice(&q[i].to_le_bytes());
    }
    unsafe { write_bytes(addr, &raw) }
}

// ---------------------------------------------------------------------------
// Image / hook lifetime
// ---------------------------------------------------------------------------
static AVAILABLE: AtomicBool = AtomicBool::new(false);
static BASE: AtomicUsize = AtomicUsize::new(0);
static IMAGE_SIZE: AtomicUsize = AtomicUsize::new(0);
static HOOK_READY: AtomicBool = AtomicBool::new(false);
static HOOK_FAILED: AtomicBool = AtomicBool::new(false);
static TRAMPOLINE: AtomicUsize = AtomicUsize::new(0);
static RELAY: AtomicUsize = AtomicUsize::new(0);
static FAULT: AtomicBool = AtomicBool::new(false);
static FAULT_LOGGED: AtomicBool = AtomicBool::new(false);
static HOOK_LOG: Mutex<Option<Instant>> = Mutex::new(None);

pub fn available() -> bool {
    AVAILABLE.load(Ordering::Acquire)
        && !FAULT.load(Ordering::Acquire)
        && !HOOK_FAILED.load(Ordering::Acquire)
}
pub fn init(base: usize, image_size: usize) {
    BASE.store(base, Ordering::Release);
    IMAGE_SIZE.store(image_size, Ordering::Release);
    if base == 0 || image_size == 0 {
        AVAILABLE.store(false, Ordering::Release);
        crate::log("player: Body Shape pose unavailable reason=no_image".to_string());
        return;
    }
    let checks: [(usize, &[u8]); 5] = [
        (RVA_POSE, &POSE_PREFIX),
        (RVA_SKEL_UPDATE, &SKEL_UPDATE_PREFIX),
        (RVA_BONE_INDEX, &BONE_INDEX_PREFIX),
        (RVA_WORLD_POS, &WORLD_POS_PREFIX),
        (RVA_WORLD_ROT, &WORLD_ROT_PREFIX),
    ];
    let mut reason = "";
    for (rva, prefix) in checks {
        if !unsafe { file_prefix_matches(base, image_size, rva, prefix) } {
            reason = match rva {
                RVA_POSE => "pose_signature_mismatch",
                RVA_SKEL_UPDATE => "skel_update_signature_mismatch",
                RVA_BONE_INDEX => "bone_index_signature_mismatch",
                RVA_WORLD_POS => "world_pos_signature_mismatch",
                _ => "world_rot_signature_mismatch",
            };
            break;
        }
    }
    if !reason.is_empty() {
        AVAILABLE.store(false, Ordering::Release);
        crate::log(format!(
            "player: Body Shape pose unavailable reason={reason} path=skeleton file_image=checked result=unavailable"
        ));
        return;
    }
    AVAILABLE.store(true, Ordering::Release);
    crate::log(
        "player: Body Shape pose available path=skeleton rva=0x04DA5740 file_image=checked result=ready"
            .to_string(),
    );
}

fn alloc_near(base: usize, image_size: usize) -> Option<*mut u8> {
    const G: usize = 0x10000;
    const MAX: usize = 0x7000_0000;
    let scan = |start: usize, end: usize| -> Option<*mut u8> {
        let mut cur = (start + G - 1) & !(G - 1);
        while cur < end {
            let mut mbi: Mbi = unsafe { core::mem::zeroed() };
            let got = unsafe {
                bp_virtual_query(cur as *const c_void, &mut mbi, core::mem::size_of::<Mbi>())
            };
            if got == 0 || mbi.region_size == 0 {
                break;
            }
            let region_end = (mbi.base as usize).saturating_add(mbi.region_size);
            if mbi.state == MEM_FREE {
                let cand = (cur + G - 1) & !(G - 1);
                if cand + 0x1000 <= region_end && cand < end {
                    let p = unsafe {
                        bp_virtual_alloc(
                            cand as *mut c_void,
                            0x1000,
                            MEM_COMMIT | 0x2000,
                            PAGE_READWRITE,
                        )
                    };
                    if !p.is_null() {
                        return Some(p as *mut u8);
                    }
                }
            }
            cur = (region_end + G - 1) & !(G - 1);
        }
        None
    };
    scan(base.saturating_add(image_size), base.saturating_add(MAX)).or_else(|| {
        scan(base.saturating_sub(MAX).max(0x1000_0000), base.saturating_sub(G))
    })
}
fn emit_abs_jmp(target: usize) -> [u8; 14] {
    let mut out = [0u8; 14];
    out[0..6].copy_from_slice(&[0xff, 0x25, 0, 0, 0, 0]);
    out[6..14].copy_from_slice(&(target as u64).to_le_bytes());
    out
}
fn hook_log(line: &str) {
    let mut last = HOOK_LOG.lock().unwrap_or_else(|e| e.into_inner());
    if last.is_some_and(|t| t.elapsed() < Duration::from_secs(5)) {
        return;
    }
    *last = Some(Instant::now());
    crate::log(line.to_string());
}
unsafe fn install_hook() -> bool {
    if HOOK_READY.load(Ordering::Acquire) {
        return true;
    }
    if HOOK_FAILED.load(Ordering::Acquire) || !AVAILABLE.load(Ordering::Acquire) {
        return false;
    }
    let base = BASE.load(Ordering::Acquire);
    let size = IMAGE_SIZE.load(Ordering::Acquire);
    let site = base + RVA_POSE;
    if site & 7 != 0 || !unsafe { is_readable(site, PATCH_LEN) } {
        HOOK_FAILED.store(true, Ordering::Release);
        hook_log("player: Body Shape pose hook failed reason=site_alignment result=unavailable");
        return false;
    }
    let mut tramp = TRAMPOLINE.load(Ordering::Acquire);
    if tramp == 0 {
        let Some(page) = alloc_near(base, size) else {
            HOOK_FAILED.store(true, Ordering::Release);
            hook_log("player: Body Shape pose hook failed reason=relay_alloc result=unavailable");
            return false;
        };
        let relay = page as usize;
        let relay_bytes = emit_abs_jmp(hooked_pose as *const () as usize);
        tramp = relay + 0x20;
        let back = emit_abs_jmp(site + PATCH_LEN);
        let mut tramp_bytes = [0u8; 14 + PATCH_LEN];
        tramp_bytes[..PATCH_LEN].copy_from_slice(&POSE_PREFIX[..PATCH_LEN]);
        tramp_bytes[PATCH_LEN..].copy_from_slice(&back);
        unsafe {
            core::ptr::copy_nonoverlapping(relay_bytes.as_ptr(), page, relay_bytes.len());
            core::ptr::copy_nonoverlapping(tramp_bytes.as_ptr(), page.add(0x20), tramp_bytes.len());
        }
        let mut old = 0u32;
        if unsafe { bp_virtual_protect(page as *mut c_void, 0x1000, PAGE_EXECUTE_READ, &mut old) } == 0 {
            HOOK_FAILED.store(true, Ordering::Release);
            hook_log("player: Body Shape pose hook failed reason=relay_protect result=unavailable");
            return false;
        }
        unsafe {
            bp_flush_instruction_cache(bp_get_current_process(), page as *const c_void, 0x100);
        }
        RELAY.store(relay, Ordering::Release);
        TRAMPOLINE.store(tramp, Ordering::Release);
    }
    let relay = RELAY.load(Ordering::Acquire);
    let diff = relay as i64 - (site + 5) as i64;
    let Ok(rel) = i32::try_from(diff) else {
        HOOK_FAILED.store(true, Ordering::Release);
        hook_log("player: Body Shape pose hook failed reason=relay_range result=unavailable");
        return false;
    };
    let mut patch = [0u8; PATCH_LEN];
    patch[0] = 0xe9;
    patch[1..5].copy_from_slice(&rel.to_le_bytes());
    patch[5..8].fill(0x90);
    let mut old = 0u32;
    if unsafe { bp_virtual_protect(site as *mut c_void, PATCH_LEN, PAGE_EXECUTE_READWRITE, &mut old) } == 0 {
        HOOK_FAILED.store(true, Ordering::Release);
        hook_log("player: Body Shape pose hook failed reason=site_protect result=unavailable");
        return false;
    }
    unsafe {
        core::ptr::write_volatile(
            site as *mut u64,
            u64::from_le_bytes(patch),
        );
        let mut ignored = 0;
        bp_virtual_protect(site as *mut c_void, PATCH_LEN, old, &mut ignored);
        bp_flush_instruction_cache(bp_get_current_process(), site as *const c_void, PATCH_LEN);
    }
    HOOK_READY.store(true, Ordering::Release);
    crate::log(format!(
        "player: Body Shape pose hook installed rva=0x{RVA_POSE:X} relay=0x{relay:X} trampoline=0x{tramp:X} result=ok"
    ));
    true
}

// ---------------------------------------------------------------------------
// Runtime pose state
// ---------------------------------------------------------------------------
const MAX_FACE_ENTRIES: usize = 64;
const MAX_FIT_ENTRIES: usize = 180;

#[derive(Clone, Copy, Default)]
struct Skel {
    obj: usize,
    buf: usize,
    n: i32,
    n0: u32,
    count: u32,
    slots: i32,
}
impl Skel {
    fn slot_tab(&self) -> usize {
        self.buf + (2 * self.slots.max(0) as usize + 1) * 48
    }
}
#[derive(Clone, Copy, Default)]
struct FaceEnt {
    slot: i32,
    t: [f32; 3],
    s: [f32; 3],
    lt: [f32; 3],
    bt: [f32; 3],
    ls: [f32; 3],
    bs: [f32; 3],
    seen: bool,
}
#[derive(Clone, Copy)]
struct BounceEnt {
    slot: i32,
    pslot: i32,
    grp: u8,
    side: u8,
    bt: [f32; 3],
    lt: [f32; 3],
    x: [f32; 3],
    v: [f32; 3],
    seen: bool,
    init: bool,
}
impl Default for BounceEnt {
    fn default() -> Self {
        Self {
            slot: -1,
            pslot: -1,
            grp: 0,
            side: 0,
            bt: [0.0; 3],
            lt: [0.0; 3],
            x: [0.0; 3],
            v: [0.0; 3],
            seen: false,
            init: false,
        }
    }
}
#[derive(Clone, Copy, Default)]
struct FitEnt {
    slot: i32,
    grp: u8,
    pslot: i32,
    follow: i8,
    fw: f32,
    bt: [f32; 3],
    lt: [f32; 3],
    seen: bool,
}
#[derive(Clone)]
struct Bound {
    skel: Skel,
    face: [FaceEnt; MAX_FACE_ENTRIES],
    face_n: usize,
    bounce: [BounceEnt; 4],
    bounce_n: usize,
    bounce_amt: [f32; 2],
    bounce_k: f32,
    bounce_c: f32,
    bounce_last: i64,
    fit: [FitEnt; MAX_FIT_ENTRIES],
    fit_n: usize,
    fit_off: [f32; FIT_COUNT],
    bounce_seen: bool,
    hip_slot: i32,
    hip_leg: [[i32; 3]; 2],
    hip_off: f32,
    hip_now: f32,
    hip_last: [f32; 3],
    hip_seen: bool,
}
impl Default for Bound {
    fn default() -> Self {
        Self {
            skel: Skel::default(),
            face: [FaceEnt::default(); MAX_FACE_ENTRIES],
            face_n: 0,
            bounce: [BounceEnt::default(); 4],
            bounce_n: 0,
            bounce_amt: [0.0; 2],
            bounce_k: 0.0,
            bounce_c: 0.0,
            bounce_last: 0,
            fit: [FitEnt::default(); MAX_FIT_ENTRIES],
            fit_n: 0,
            fit_off: [0.0; FIT_COUNT],
            bounce_seen: false,
            hip_slot: -1,
            hip_leg: [[-1; 3]; 2],
            hip_off: 0.0,
            hip_now: 0.0,
            hip_last: [0.0; 3],
            hip_seen: false,
        }
    }
}
impl Bound {
    fn empty(&self) -> bool {
        self.skel.obj == 0 || (self.face_n == 0 && self.bounce_n == 0 && self.fit_n == 0 && self.hip_off <= 0.0)
    }
}
static BOUND: LazyLock<Mutex<Bound>> = LazyLock::new(|| Mutex::new(Bound::default()));
#[derive(Default)]
struct BindMeta {
    version: u64,
    hip: f32,
    skel_obj: usize,
    skel_slots: i32,
    last_bind: Option<Instant>,
    next_check: Option<Instant>,
    logged_bind_reason: bool,
}
static BIND_META: LazyLock<Mutex<BindMeta>> = LazyLock::new(Default::default);

#[derive(Clone, Copy, Default)]
struct Vec4 {
    x: f32,
    y: f32,
    z: f32,
    w: f32,
}
fn vlen(v: [f32; 3]) -> f32 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}
fn qrot(q: [f32; 4], v: [f32; 3]) -> [f32; 3] {
    let tx = 2.0 * (q[1] * v[2] - q[2] * v[1]);
    let ty = 2.0 * (q[2] * v[0] - q[0] * v[2]);
    let tz = 2.0 * (q[0] * v[1] - q[1] * v[0]);
    [
        v[0] + q[3] * tx + (q[1] * tz - q[2] * ty),
        v[1] + q[3] * ty + (q[2] * tx - q[0] * tz),
        v[2] + q[3] * tz + (q[0] * ty - q[1] * tx),
    ]
}
fn qmul(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [
        a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1],
        a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0],
        a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3],
        a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2],
    ]
}
fn arc(a: [f32; 3], b: [f32; 3]) -> [f32; 4] {
    let la = vlen(a);
    let lb = vlen(b);
    let mut q = [0.0, 0.0, 0.0, 1.0];
    if la < 1e-5 || lb < 1e-5 {
        return q;
    }
    let ua = [a[0] / la, a[1] / la, a[2] / la];
    let ub = [b[0] / lb, b[1] / lb, b[2] / lb];
    let d = ua[0] * ub[0] + ua[1] * ub[1] + ua[2] * ub[2];
    if d < -0.999 {
        return q;
    }
    let c = [
        ua[1] * ub[2] - ua[2] * ub[1],
        ua[2] * ub[0] - ua[0] * ub[2],
        ua[0] * ub[1] - ua[1] * ub[0],
        1.0 + d,
    ];
    let n = (c[0] * c[0] + c[1] * c[1] + c[2] * c[2] + c[3] * c[3]).sqrt();
    if n < 1e-6 {
        return q;
    }
    q = [c[0] / n, c[1] / n, c[2] / n, c[3] / n];
    q
}

unsafe fn read_f32(addr: usize) -> Option<f32> {
    unsafe { safe_read::<f32>(addr) }.filter(|v| v.is_finite())
}
unsafe fn read_slot(buf: usize, idx: i32) -> Option<[f32; 12]> {
    if idx < 0 || buf == 0 {
        return None;
    }
    let addr = buf.checked_add((idx as usize).checked_mul(48)?)?;
    let mut raw = [0u8; 48];
    if !unsafe { safe_read_bytes(addr, &mut raw) } {
        return None;
    }
    let mut out = [0f32; 12];
    for (i, f) in out.iter_mut().enumerate() {
        *f = f32::from_le_bytes(raw[i * 4..i * 4 + 4].try_into().ok()?);
    }
    Some(out)
}
unsafe fn slot_addr(buf: usize, idx: i32) -> Option<usize> {
    if idx < 0 || buf == 0 {
        return None;
    }
    buf.checked_add((idx as usize).checked_mul(48)?)
}
unsafe fn call_skel_update(skel: usize) {
    let base = BASE.load(Ordering::Acquire);
    if base != 0 {
        let f: unsafe extern "system" fn(usize) =
            unsafe { std::mem::transmute(base + RVA_SKEL_UPDATE) };
        unsafe { f(skel) };
    }
}
unsafe fn game_vec_to_array(v: Vec4) -> Option<[f32; 3]> {
    [v.x, v.y, v.z].iter().all(|x| x.is_finite()).then_some([v.x, v.y, v.z])
}
unsafe fn world_pos(skel: usize, bone: i32) -> Option<[f32; 3]> {
    if bone < 0 {
        return None;
    }
    let base = BASE.load(Ordering::Acquire);
    let f: unsafe extern "system" fn(usize, *mut Vec4, i32) =
        unsafe { std::mem::transmute(base + RVA_WORLD_POS) };
    let mut v = Vec4::default();
    unsafe { f(skel, &mut v, bone) };
    unsafe { game_vec_to_array(v) }
}
unsafe fn world_rot(skel: usize, bone: i32) -> Option<[f32; 4]> {
    if bone < 0 {
        return None;
    }
    let base = BASE.load(Ordering::Acquire);
    let f: unsafe extern "system" fn(usize, *mut Vec4, i32) =
        unsafe { std::mem::transmute(base + RVA_WORLD_ROT) };
    let mut v = Vec4::default();
    unsafe { f(skel, &mut v, bone) };
    [v.x, v.y, v.z, v.w]
        .iter()
        .all(|x| x.is_finite())
        .then_some([v.x, v.y, v.z, v.w])
}
unsafe fn bone_index(skel: usize, name: &str) -> i32 {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 {
        return -1;
    }
    let hash = joaat32(name);
    let f: unsafe extern "system" fn(usize, u32, *mut i32) -> u8 =
        unsafe { std::mem::transmute(base + RVA_BONE_INDEX) };
    let mut ix = -1i32;
    let ok = unsafe { f(skel, hash, &mut ix) };
    if ok != 0 && ix >= 0 { ix } else { -1 }
}
unsafe fn open_skel(ped: usize) -> Option<Skel> {
    let base = BASE.load(Ordering::Acquire);
    let size = IMAGE_SIZE.load(Ordering::Acquire);
    if ped < 0x10000 || base == 0 {
        return None;
    }
    let vt: usize = unsafe { safe_read(ped)? };
    if vt < base || vt >= base.saturating_add(size) {
        return None;
    }
    let fn_getter: usize = unsafe { safe_read(vt.checked_add(0xa8)?)? };
    if fn_getter < base || fn_getter >= base.saturating_add(size) {
        return None;
    }
    let get: unsafe extern "system" fn(usize) -> usize = unsafe { std::mem::transmute(fn_getter) };
    let obj = unsafe { get(ped) };
    if obj < 0x10000 {
        return None;
    }
    let buf: usize = unsafe { safe_read(obj)? };
    let p: u32 = unsafe { safe_read(obj.checked_add(0x14)?)? };
    let n0: u32 = unsafe { safe_read(obj.checked_add(0x1d0)?)? };
    let count: u32 = unsafe { safe_read(obj.checked_add(0x1d4)?)? };
    let n: i32 = unsafe { safe_read(obj.checked_add(0x1d8)?)? };
    if buf < 0x10000
        || n <= 0
        || n > 2048
        || count == 0
        || count > 4096
        || p == 0
        || p > 48
        || n0 > count
    {
        return None;
    }
    let slots = n;
    let need = (2usize.checked_mul(n as usize)?.checked_add(1)?)
        .checked_mul(48)?
        .checked_add(count as usize * 4)?;
    if !unsafe { is_readable(buf, need) } {
        return None;
    }
    Some(Skel { obj, buf, n: slots, n0, count, slots })
}
unsafe fn slot_of(s: &Skel, bone: i32) -> i32 {
    if bone < 0 || bone as u32 >= s.count {
        return -1;
    }
    let Some(addr) = s.slot_tab().checked_add(bone as usize * 2) else { return -1 };
    let raw: i16 = match unsafe { safe_read(addr) } {
        Some(v) => v,
        None => return -1,
    };
    if raw >= 0 && (raw as i32) < s.slots { raw as i32 } else { -1 }
}
unsafe fn parent_of(s: &Skel, bone: i32) -> i32 {
    if bone < 0 {
        return -1;
    }
    let raw: i16 = if (bone as u32) < s.n0 {
        let Some(sd): Option<usize> = s.obj.checked_add(0x18).and_then(|a| unsafe { safe_read(a) })
        else {
            return -1;
        };
        if sd < 0x10000 {
            return -1;
        }
        let Some(par0): Option<usize> = sd.checked_add(0x40).and_then(|a| unsafe { safe_read(a) })
        else {
            return -1;
        };
        if par0 < 0x10000 {
            return -1;
        }
        let Some(addr) = par0.checked_add(bone as usize * 2) else { return -1 };
        unsafe { safe_read(addr) }.unwrap_or(-1)
    } else {
        let Some(par1): Option<usize> = s.obj.checked_add(0x198).and_then(|a| unsafe { safe_read(a) })
        else {
            return -1;
        };
        if par1 < 0x10000 {
            return -1;
        }
        let Some(addr) = par1.checked_add((bone as u32 - s.n0) as usize * 2) else {
            return -1;
        };
        unsafe { safe_read(addr) }.unwrap_or(-1)
    };
    if raw >= 0 { raw as i32 } else { -1 }
}

fn allocate_face_entry(
    skel: &Skel,
    face: &mut [FaceEnt; MAX_FACE_ENTRIES],
    n: &mut usize,
    slot: i32,
) -> Option<usize> {
    for i in 0..*n {
        if face[i].slot == slot {
            return Some(i);
        }
    }
    if *n >= MAX_FACE_ENTRIES {
        return None;
    }
    let idx = *n;
    *n += 1;
    face[idx].slot = slot;
    face[idx].s = [1.0, 1.0, 1.0];
    let _ = skel;
    Some(idx)
}
unsafe fn build_bound(
    ped: usize,
    settings: &Settings,
    hip_share: f32,
    old: Option<&Bound>,
) -> Result<Bound, &'static str> {
    let skel = unsafe { open_skel(ped) }.ok_or("no_skeleton")?;
    let mut b = Bound {
        skel,
        ..Default::default()
    };
    b.hip_off = if hip_share >= 0.01 { hip_share.min(0.45) } else { 0.0 };
    if b.hip_off > 0.0 {
        let root = unsafe { bone_index(skel.obj, "skel_root") };
        let root_slot = unsafe { slot_of(&skel, root) };
        if root_slot >= 0 {
            b.hip_slot = root_slot;
            let names = [
                ["skel_l_thigh", "skel_l_calf", "skel_l_foot"],
                ["skel_r_thigh", "skel_r_calf", "skel_r_foot"],
            ];
            for side in 0..2 {
                for j in 0..3 {
                    let bone = unsafe { bone_index(skel.obj, names[side][j]) };
                    let slot = unsafe { slot_of(&skel, bone) };
                    if slot < 0 {
                        b.hip_slot = -1;
                        b.hip_off = 0.0;
                        return Ok(b);
                    }
                    b.hip_leg[side][j] = slot;
                }
            }
        } else {
            b.hip_off = 0.0;
        }
    }
    // Face entries
    if face_any(settings) {
        let idx = |name: &str| unsafe { bone_index(skel.obj, name) };
        let left = idx("fb_l_eyeball");
        let right = idx("fb_r_eyeball");
        let head = idx("skel_head");
        let neck = idx("skel_neck1");
        let mut dirs_ok = false;
        let mut dirs = [[0.0f32; 3]; 3];
        if let (Some(el), Some(er), Some(hd), Some(nk)) = (
            unsafe { world_pos(skel.obj, left) },
            unsafe { world_pos(skel.obj, right) },
            unsafe { world_pos(skel.obj, head) },
            unsafe { world_pos(skel.obj, neck) },
        ) {
            let mut side = [el[0] - er[0], el[1] - er[1], el[2] - er[2]];
            let mut up = [hd[0] - nk[0], hd[1] - nk[1], hd[2] - nk[2]];
            let ls = vlen(side);
            if ls > 1e-6 {
                side = [side[0] / ls, side[1] / ls, side[2] / ls];
                let du = up[0] * side[0] + up[1] * side[1] + up[2] * side[2];
                for i in 0..3 {
                    up[i] -= side[i] * du;
                }
                let lu = vlen(up);
                if lu > 1e-6 {
                    up = [up[0] / lu, up[1] / lu, up[2] / lu];
                    let mut fwd = [
                        side[1] * up[2] - side[2] * up[1],
                        side[2] * up[0] - side[0] * up[2],
                        side[0] * up[1] - side[1] * up[0],
                    ];
                    let em = [
                        (el[0] + er[0]) / 2.0 - hd[0],
                        (el[1] + er[1]) / 2.0 - hd[1],
                        (el[2] + er[2]) / 2.0 - hd[2],
                    ];
                    if fwd[0] * em[0] + fwd[1] * em[1] + fwd[2] * em[2] < 0.0 {
                        fwd = [-fwd[0], -fwd[1], -fwd[2]];
                    }
                    dirs = [side, up, fwd];
                    dirs_ok = true;
                }
            }
        }
        if dirs_ok {
            for c in 0..FACE_COUNT {
                let pct = settings.face[c];
                if pct == 0.0 {
                    continue;
                }
                let v = face_value(c, pct);
                let ctl = FACE_CONTROLS[c];
                for k in 0..2 {
                    let Some(bname) = ctl.bones[k] else { continue };
                    let bone = idx(bname);
                    let slot = unsafe { slot_of(&skel, bone) };
                    if slot < 0 {
                        continue;
                    }
                    let Some(ei) = allocate_face_entry(&skel, &mut b.face, &mut b.face_n, slot)
                    else {
                        continue;
                    };
                    if ctl.kind == FACE_KIND_ALL {
                        for a in 0..3 {
                            b.face[ei].s[a] *= 1.0 + v;
                        }
                    } else if ctl.kind <= FACE_KIND_FWD {
                        let Some(q) = (unsafe { world_rot(skel.obj, bone) }) else { continue };
                        let mut best = 0usize;
                        let mut bd = -1.0f32;
                        for a in 0..3 {
                            let ax = [
                                if a == 0 { 1.0 } else { 0.0 },
                                if a == 1 { 1.0 } else { 0.0 },
                                if a == 2 { 1.0 } else { 0.0 },
                            ];
                            let w = qrot(q, ax);
                            let d = (w[0] * dirs[ctl.kind as usize][0]
                                + w[1] * dirs[ctl.kind as usize][1]
                                + w[2] * dirs[ctl.kind as usize][2])
                                .abs();
                            if d > bd {
                                bd = d;
                                best = a;
                            }
                        }
                        b.face[ei].s[best] *= 1.0 + v;
                    } else {
                        let parent = unsafe { parent_of(&skel, bone) };
                        let Some(q) = (unsafe { world_rot(skel.obj, parent) }) else { continue };
                        let d_index = if ctl.kind == FACE_KIND_MBACK {
                            2
                        } else {
                            (ctl.kind - FACE_KIND_MSIDE) as usize
                        };
                        let want = dirs[d_index.min(2)];
                        let sg = if (ctl.kind == FACE_KIND_MSIDE && k == 1)
                            || ctl.kind == FACE_KIND_MBACK
                        {
                            -1.0
                        } else {
                            1.0
                        };
                        let wv = [want[0] * v * sg, want[1] * v * sg, want[2] * v * sg];
                        let qc = [-q[0], -q[1], -q[2], q[3]];
                        let lv = qrot(qc, wv);
                        if lv.iter().all(|x| x.is_finite()) {
                            for a in 0..3 {
                                b.face[ei].t[a] += lv[a];
                            }
                        }
                    }
                }
            }
        }
    }
    // Bounce spring setup and entries
    let bounce_on = settings.bounce[0] > 0.0 || settings.bounce[1] > 0.0;
    if bounce_on {
        b.bounce_amt = [
            (settings.bounce[0] / 100.0).clamp(0.0, 2.0),
            (settings.bounce[1] / 100.0).clamp(0.0, 2.0),
        ];
        let (k, c) = bounce_spring(settings.bounce[2], settings.bounce[3]);
        b.bounce_k = k;
        b.bounce_c = c;
        for g in 0..2 {
            if b.bounce_amt[g] <= 0.0 {
                continue;
            }
            for side in 0..2 {
                let bone = unsafe { bone_index(skel.obj, BOUNCE_BONES[g][side]) };
                let sl = unsafe { slot_of(&skel, bone) };
                let ps = if bone >= 0 {
                    let parent = unsafe { parent_of(&skel, bone) };
                    unsafe { slot_of(&skel, parent) }
                } else {
                    -1
                };
                if sl < 0 || ps < 0 || b.bounce_n >= b.bounce.len() {
                    continue;
                }
                let mut e = BounceEnt {
                    slot: sl,
                    pslot: ps,
                    grp: g as u8,
                    side: side as u8,
                    ..Default::default()
                };
                if let Some(old) = old
                    && old.skel.obj == b.skel.obj
                {
                    for oe in &old.bounce[..old.bounce_n] {
                        if oe.slot == sl {
                            e.x = oe.x;
                            e.v = oe.v;
                            e.bt = oe.bt;
                            e.lt = oe.lt;
                            e.seen = oe.seen;
                            e.init = oe.init;
                        }
                    }
                }
                b.bounce[b.bounce_n] = e;
                b.bounce_n += 1;
            }
        }
        if let Some(old) = old
            && old.skel.obj == b.skel.obj
        {
            b.bounce_last = old.bounce_last;
        }
    }
    // Clothes fit entries (also carry bounce swing for garment bones)
    let mut off = [0.0f32; FIT_COUNT];
    for (i, v) in off.iter_mut().enumerate() {
        *v = clamp_fit(i, settings.fit[i]) * 0.01;
    }
    b.fit_off = off;
    let bounce_for_follow = [
        settings.bounce[0] > 0.0,
        settings.bounce[1] > 0.0,
    ];
    if fit_any(settings) || bounce_on {
        for fb in FIT_BONES {
            let mut follow = follow_of(fb.name).0;
            let mut fw = follow_of(fb.name).1;
            if follow >= 0 {
                let grp = (follow / 2) as usize;
                if !bounce_for_follow.get(grp).copied().unwrap_or(false) {
                    follow = -1;
                    fw = 0.0;
                }
            }
            if off[fb.group as usize] == 0.0 && follow < 0 {
                continue;
            }
            let bone = unsafe { bone_index(skel.obj, fb.name) };
            let slot = unsafe { slot_of(&skel, bone) };
            if slot < 0 {
                continue;
            }
            let mut pslot = -1;
            if follow >= 0 {
                let parent = unsafe { parent_of(&skel, bone) };
                pslot = unsafe { slot_of(&skel, parent) };
                if pslot < 0 {
                    follow = -1;
                    fw = 0.0;
                }
            }
            if off[fb.group as usize] == 0.0 && follow < 0 {
                continue;
            }
            if b.fit_n >= b.fit.len() {
                break;
            }
            let mut e = FitEnt {
                slot,
                grp: fb.group,
                pslot,
                follow: follow as i8,
                fw,
                ..Default::default()
            };
            if let Some(old) = old
                && old.skel.obj == b.skel.obj
            {
                for oe in &old.fit[..old.fit_n] {
                    if oe.slot == slot {
                        e.bt = oe.bt;
                        e.lt = oe.lt;
                        e.seen = oe.seen;
                    }
                }
            }
            b.fit[b.fit_n] = e;
            b.fit_n += 1;
        }
    }
    // Carry over per-skeleton face baselines / hip state.
    if let Some(old) = old
        && old.skel.obj == b.skel.obj
    {
        for e in &mut b.face[..b.face_n] {
            for oe in &old.face[..old.face_n] {
                if oe.slot == e.slot && oe.seen {
                    e.lt = oe.lt;
                    e.bt = oe.bt;
                    e.ls = oe.ls;
                    e.bs = oe.bs;
                    e.seen = true;
                }
            }
        }
        if old.hip_slot >= 0 && b.hip_slot == old.hip_slot {
            b.hip_now = old.hip_now;
            b.hip_last = old.hip_last;
            b.hip_seen = old.hip_seen;
        }
    }
    Ok(b)
}

// ---------------------------------------------------------------------------
// Pose passes
// ---------------------------------------------------------------------------
fn local_changed(v: [f32; 3], d: [f32; 12]) -> bool {
    v[0] != d[4] || v[1] != d[5] || v[2] != d[6]
}
unsafe fn face_pose(b: &mut Bound, skel: usize) -> Result<bool, ()> {
    if b.face_n == 0 {
        return Ok(false);
    }
    let buf = b.skel.buf;
    let n = b.skel.n;
    let mut wrote = false;
    for i in 0..b.face_n {
        let e = &mut b.face[i];
        if e.slot < 0 || e.slot >= n {
            continue;
        }
        let Some(addr) = (unsafe { slot_addr(buf, e.slot) }) else { continue };
        let Some(d) = (unsafe { read_slot(buf, e.slot) }) else {
            return Err(());
        };
        let lt = [d[4], d[5], d[6]];
        let ls = [d[8], d[9], d[10]];
        if !e.seen || lt != e.lt {
            e.bt = lt;
        }
        if !e.seen || ls != e.ls {
            e.bs = ls;
        }
        let nt = [
            e.bt[0] + e.t[0],
            e.bt[1] + e.t[1],
            e.bt[2] + e.t[2],
        ];
        let ns = [
            e.bs[0] * e.s[0],
            e.bs[1] * e.s[1],
            e.bs[2] * e.s[2],
        ];
        if !nt.iter().all(|x| x.is_finite()) || !ns.iter().all(|x| x.is_finite()) {
            continue;
        }
        if !unsafe { write_f32s3(addr + 16, nt) } || !unsafe { write_f32s3(addr + 32, ns) } {
            return Err(());
        }
        e.lt = nt;
        e.ls = ns;
        e.seen = true;
        wrote = true;
    }
    if wrote {
        unsafe { call_skel_update(skel) };
    }
    Ok(wrote)
}
unsafe fn bounce_pose(b: &mut Bound, skel: usize) -> Result<[[f32; 3]; 4], ()> {
    let mut swing = [[0.0f32; 3]; 4];
    if b.bounce_n == 0 {
        return Ok(swing);
    }
    let qpf = *QPF.get_or_init(|| {
        let mut f = 0i64;
        unsafe { bp_query_performance_frequency(&mut f) };
        if f > 0 { f as f64 } else { 1.0 }
    });
    let mut now = 0i64;
    unsafe { bp_query_performance_counter(&mut now) };
    let dt_raw = if b.bounce_last != 0 {
        (now - b.bounce_last) as f64 / qpf
    } else {
        0.0
    };
    let fresh = dt_raw <= 0.0 || dt_raw > 0.25;
    let again = !fresh && dt_raw < 0.002;
    if !again {
        b.bounce_last = now;
    }
    let dt = if again { 0.0 } else { dt_raw.min(1.0 / 30.0) };
    let buf = b.skel.buf;
    let n = b.skel.n;
    unsafe { call_skel_update(skel) };
    let mut wrote = false;
    for i in 0..b.bounce_n {
        let e = &mut b.bounce[i];
        if e.slot < 0 || e.slot >= n || e.pslot < 0 || e.pslot >= n {
            continue;
        }
        let Some(addr) = (unsafe { slot_addr(buf, e.slot) }) else { continue };
        let Some(d) = (unsafe { read_slot(buf, e.slot) }) else {
            return Err(());
        };
        let G_idx = n + 1 + e.pslot;
        let Some(p) = (unsafe { read_slot(buf, G_idx) }) else {
            return Err(());
        };
        let lt = [d[4], d[5], d[6]];
        if !e.seen || lt != e.lt {
            e.bt = lt;
        }
        let sv = [e.bt[0] * p[8], e.bt[1] * p[9], e.bt[2] * p[10]];
        let r = qrot([p[0], p[1], p[2], p[3]], sv);
        let pt = [p[4] + r[0], p[5] + r[1], p[6] + r[2]];
        if !pt.iter().all(|x| x.is_finite()) {
            continue;
        }
        let dx = e.x[0] - pt[0];
        let dy = e.x[1] - pt[1];
        let dz = e.x[2] - pt[2];
        if fresh || !e.init || dx * dx + dy * dy + dz * dz > 0.09 {
            e.x = pt;
            e.v = [0.0; 3];
            e.init = true;
        }
        let steps = if again {
            0
        } else {
            ((dt as f32 * 240.0).ceil() as i32).max(1)
        };
        let h = if steps > 0 { dt as f32 / steps as f32 } else { 0.0 };
        for _ in 0..steps {
            for a in 0..3 {
                e.v[a] += (-b.bounce_k * (e.x[a] - pt[a]) - b.bounce_c * e.v[a]) * h;
                e.x[a] += e.v[a] * h;
            }
        }
        let amt = b.bounce_amt[e.grp as usize];
        let mut off = [
            (e.x[0] - pt[0]) * amt,
            (e.x[1] - pt[1]) * amt,
            (e.x[2] - pt[2]) * amt,
        ];
        let len = vlen(off);
        if !len.is_finite() {
            e.init = false;
            continue;
        }
        if len > 0.05 {
            let k = 0.05 / len;
            off = [off[0] * k, off[1] * k, off[2] * k];
        }
        let si = ((e.grp as usize) * 2 + e.side as usize) & 3;
        swing[si] = off;
        let qc = [-p[0], -p[1], -p[2], p[3]];
        let mut lo = qrot(qc, off);
        for a in 0..3 {
            lo[a] = if p[8 + a].abs() > 1e-3 { lo[a] / p[8 + a] } else { 0.0 };
        }
        let nt = [e.bt[0] + lo[0], e.bt[1] + lo[1], e.bt[2] + lo[2]];
        if !nt.iter().all(|x| x.is_finite()) {
            continue;
        }
        if !unsafe { write_f32s3(addr + 16, nt) } {
            return Err(());
        }
        e.lt = nt;
        e.seen = true;
        wrote = true;
    }
    b.bounce_seen = true;
    if wrote {
        unsafe { call_skel_update(skel) };
    }
    Ok(swing)
}
unsafe fn fit_pose(b: &mut Bound, skel: usize, swing: &[[f32; 3]; 4], have_swing: bool) -> Result<bool, ()> {
    if b.fit_n == 0 {
        return Ok(false);
    }
    let buf = b.skel.buf;
    let n = b.skel.n;
    let mut wrote = false;
    for i in 0..b.fit_n {
        let e = &mut b.fit[i];
        if e.slot < 0 || e.slot >= n {
            continue;
        }
        let Some(addr) = (unsafe { slot_addr(buf, e.slot) }) else { continue };
        let Some(d) = (unsafe { read_slot(buf, e.slot) }) else {
            return Err(());
        };
        let lt = [d[4], d[5], d[6]];
        if !e.seen || lt != e.lt {
            e.bt = lt;
        }
        let mut jl = [0.0f32; 3];
        if have_swing && e.follow >= 0 && e.pslot >= 0 && e.pslot < n {
            let Some(p) = (unsafe { read_slot(buf, n + 1 + e.pslot) }) else {
                return Err(());
            };
            let qc = [-p[0], -p[1], -p[2], p[3]];
            let wo = [
                swing[e.follow as usize & 3][0] * e.fw,
                swing[e.follow as usize & 3][1] * e.fw,
                swing[e.follow as usize & 3][2] * e.fw,
            ];
            let mut loc = qrot(qc, wo);
            for a in 0..3 {
                loc[a] = if p[8 + a].abs() > 1e-3 { loc[a] / p[8 + a] } else { 0.0 };
            }
            if loc.iter().all(|x| x.is_finite()) {
                jl = loc;
            }
        }
        if (e.grp as usize) >= FIT_AXIAL_START {
            let al = vlen(e.bt);
            let mut ao = b.fit_off[e.grp as usize].max(0.0);
            if e.grp == 7 {
                ao *= 0.5;
            }
            if !al.is_finite() || al < 0.01 {
                continue;
            }
            let k = 1.0 + ao / al;
            let at = [e.bt[0] * k, e.bt[1] * k, e.bt[2] * k];
            if !unsafe { write_f32s3(addr + 16, at) } {
                return Err(());
            }
            e.lt = at;
            e.seen = true;
            wrote = true;
            continue;
        }
        let len = (e.bt[1] * e.bt[1] + e.bt[2] * e.bt[2]).sqrt();
        if !len.is_finite() {
            continue;
        }
        let mut out = if len < 0.01 { 0.0 } else { b.fit_off[e.grp as usize] };
        if out < -len * 0.8 {
            out = -len * 0.8;
        }
        let ul = if len < 0.01 { 1.0 } else { len };
        let nt = [
            e.bt[0] + jl[0],
            e.bt[1] + e.bt[1] / ul * out + jl[1],
            e.bt[2] + e.bt[2] / ul * out + jl[2],
        ];
        if !nt.iter().all(|x| x.is_finite()) {
            continue;
        }
        if !unsafe { write_f32s3(addr + 16, nt) } {
            return Err(());
        }
        e.lt = nt;
        e.seen = true;
        wrote = true;
    }
    if wrote {
        unsafe { call_skel_update(skel) };
    }
    Ok(wrote)
}
unsafe fn hip_pose(b: &mut Bound, skel: usize) -> Result<(), ()> {
    if b.hip_off <= 0.0 || b.hip_slot < 0 {
        return Ok(());
    }
    let buf = b.skel.buf;
    let n = b.skel.n;
    let slot = b.hip_slot;
    if slot >= n {
        return Ok(());
    }
    for side in 0..2 {
        for j in 0..3 {
            if b.hip_leg[side][j] < 0 || b.hip_leg[side][j] >= n {
                return Ok(());
            }
        }
    }
    let root_addr = match unsafe { slot_addr(buf, slot) } {
        Some(a) => a,
        None => return Ok(()),
    };
    let root_data = match unsafe { read_slot(buf, slot) } {
        Some(d) => d,
        None => return Err(()),
    };
    let base_t = [root_data[4], root_data[5], root_data[6]];
    if b.hip_seen && base_t == b.hip_last {
        return Ok(());
    }
    let G = |sl: i32| -> Result<[f32; 12], ()> {
        match unsafe { read_slot(buf, n + 1 + sl) } {
            Some(v) => Ok(v),
            None => Err(()),
        }
    };
    let mut F = [[0.0f32; 3]; 2];
    let mut Qf = [[0.0f32; 4]; 2];
    let mut T0 = [[0.0f32; 3]; 2];
    for k in 0..2 {
        let gf = G(b.hip_leg[k][2])?;
        let gt = G(b.hip_leg[k][0])?;
        F[k] = [gf[4], gf[5], gf[6]];
        Qf[k] = [gf[0], gf[1], gf[2], gf[3]];
        T0[k] = [gt[4], gt[5], gt[6]];
    }
    let hip = T0[0][2].min(T0[1][2]) - F[0][2].min(F[1][2]);
    let mut cap = 1e9f32;
    let mut legs = 0.0f32;
    for k in 0..2 {
        let gk = G(b.hip_leg[k][1])?;
        let K = [gk[4], gk[5], gk[6]];
        let a = [K[0] - T0[k][0], K[1] - T0[k][1], K[2] - T0[k][2]];
        let bv = [F[k][0] - K[0], F[k][1] - K[1], F[k][2] - K[2]];
        let reach = (vlen(a) + vlen(bv)) * 0.995;
        let dx = F[k][0] - T0[k][0];
        let dy = F[k][1] - T0[k][1];
        let dz = T0[k][2] - F[k][2];
        let room = reach * reach - dx * dx - dy * dy;
        cap = cap.min(if room > 0.0 { room.sqrt() - dz } else { 0.0 });
        legs = legs.max(reach);
    }
    if !(legs > 0.05) {
        return Ok(());
    }
    let up = ((hip * (1.0 + b.hip_off) / legs - 0.62) / 0.14).clamp(0.0, 1.0);
    let mut lift = (b.hip_off * hip * up * up * (3.0 - 2.0 * up)).min(cap);
    let prev = b.hip_now;
    if lift.is_finite() {
        lift = prev + (lift - prev).clamp(-0.003, 0.003);
    }
    if !lift.is_finite() || lift < 0.002 || lift > 0.5 {
        b.hip_seen = false;
        return Ok(());
    }
    let new_t = [base_t[0], base_t[1], base_t[2] + lift];
    if !unsafe { write_f32s3(root_addr + 16, new_t) } {
        return Err(());
    }
    b.hip_now = lift;
    b.hip_last = new_t;
    b.hip_seen = true;
    unsafe { call_skel_update(skel) };
    for k in 0..2 {
        let st = b.hip_leg[k][0];
        let sc = b.hip_leg[k][1];
        let sf = b.hip_leg[k][2];
        let gt = G(st)?;
        let gk = G(sc)?;
        let ge = G(sf)?;
        let T = [gt[4], gt[5], gt[6]];
        let K = [gk[4], gk[5], gk[6]];
        let E = [ge[4], ge[5], ge[6]];
        let Qt = [gt[0], gt[1], gt[2], gt[3]];
        let Qc = [gk[0], gk[1], gk[2], gk[3]];
        let a = [K[0] - T[0], K[1] - T[1], K[2] - T[2]];
        let bv = [E[0] - K[0], E[1] - K[1], E[2] - K[2]];
        let tf = [F[k][0] - T[0], F[k][1] - T[1], F[k][2] - T[2]];
        let l1 = vlen(a);
        let l2 = vlen(bv);
        let mut dist = vlen(tf);
        if l1 < 1e-3 || l2 < 1e-3 || dist < 1e-3 {
            continue;
        }
        let reach = (l1 + l2) * 0.998;
        let dir = [tf[0] / dist, tf[1] / dist, tf[2] / dist];
        if dist > reach {
            dist = reach;
        }
        let ad = a[0] * dir[0] + a[1] * dir[1] + a[2] * dir[2];
        let mut pole = [a[0] - dir[0] * ad, a[1] - dir[1] * ad, a[2] - dir[2] * ad];
        let mut pl = vlen(pole);
        if pl < 1e-4 {
            let bd = bv[0] * dir[0] + bv[1] * dir[1] + bv[2] * dir[2];
            pole = [
                -(bv[0] - dir[0] * bd),
                -(bv[1] - dir[1] * bd),
                -(bv[2] - dir[2] * bd),
            ];
            pl = vlen(pole);
            if pl < 1e-5 {
                continue;
            }
        }
        let x = (l1 * l1 - l2 * l2 + dist * dist) / (2.0 * dist);
        let y = (l1 * l1 - x * x).max(0.0).sqrt();
        let nk = [
            dir[0] * x + pole[0] / pl * y,
            dir[1] * x + pole[1] / pl * y,
            dir[2] * x + pole[2] / pl * y,
        ];
        let nf = [
            dir[0] * dist - nk[0],
            dir[1] * dist - nk[1],
            dir[2] * dist - nk[2],
        ];
        let r1 = arc(a, nk);
        let b1 = qrot(r1, bv);
        let r2 = arc(b1, nf);
        let nQt = qmul(r1, Qt);
        let tmp = qmul(r1, Qc);
        let nQc = qmul(r2, tmp);
        let lts = match unsafe { read_slot(buf, st) } {
            Some(v) => v,
            None => return Err(()),
        };
        let lt = [lts[0], lts[1], lts[2], lts[3]];
        let qp = qmul(Qt, [-lt[0], -lt[1], -lt[2], lt[3]]);
        let inv = [-qp[0], -qp[1], -qp[2], qp[3]];
        let o = qmul(inv, nQt);
        if !o.iter().all(|v| v.is_finite()) {
            continue;
        }
        let inv2 = [-nQt[0], -nQt[1], -nQt[2], nQt[3]];
        let oc = qmul(inv2, nQc);
        let inv3 = [-nQc[0], -nQc[1], -nQc[2], nQc[3]];
        let of = qmul(inv3, Qf[k]);
        if !oc.iter().all(|v| v.is_finite()) || !of.iter().all(|v| v.is_finite()) {
            continue;
        }
        let Some(lt_addr) = (unsafe { slot_addr(buf, st) }) else { continue };
        let Some(lc_addr) = (unsafe { slot_addr(buf, sc) }) else { continue };
        let Some(lf_addr) = (unsafe { slot_addr(buf, sf) }) else { continue };
        if !unsafe { write_quat(lt_addr, o) }
            || !unsafe { write_quat(lc_addr, oc) }
            || !unsafe { write_quat(lf_addr, of) }
        {
            return Err(());
        }
    }
    unsafe { call_skel_update(skel) };
    Ok(())
}
static QPF: OnceLock<f64> = OnceLock::new();

unsafe fn apply_pose(skel: usize) {
    let Ok(mut guard) = BOUND.try_lock() else { return };
    let bound = &mut *guard;
    if bound.skel.obj != skel || bound.skel.slots <= 0 || bound.empty() {
        return;
    }
    let res = (|| -> Result<(), ()> {
        unsafe { call_skel_update(skel) };
        unsafe { hip_pose(bound, skel)? };
        unsafe { face_pose(bound, skel)? };
        let swing = unsafe { bounce_pose(bound, skel)? };
        let have_swing = bound.bounce_seen;
        unsafe { fit_pose(bound, skel, &swing, have_swing)? };
        Ok(())
    })();
    if res.is_err() {
        FAULT.store(true, Ordering::Release);
        *bound = Bound::default();
    }
}

unsafe extern "system" fn hooked_pose(a1: u64, a2: u64, a3: u64, a4: u64) -> u64 {
    let tramp = TRAMPOLINE.load(Ordering::Acquire);
    if tramp == 0 {
        return 0;
    }
    let original: unsafe extern "system" fn(u64, u64, u64, u64) -> u64 =
        unsafe { std::mem::transmute(tramp) };
    let ret = unsafe { original(a1, a2, a3, a4) };
    if AVAILABLE.load(Ordering::Acquire)
        && !FAULT.load(Ordering::Acquire)
        && !HOOK_FAILED.load(Ordering::Acquire)
    {
        unsafe { apply_pose(a1 as usize) };
    }
    ret
}

pub fn fiber_tick(ped_ptr: Option<usize>, story_ped: usize) {
    if !AVAILABLE.load(Ordering::Acquire) {
        return;
    }
    if HOOK_FAILED.load(Ordering::Acquire) && !FAULT.load(Ordering::Acquire) {
        return;
    }
    if FAULT.load(Ordering::Acquire) {
        let mut log = false;
        if !FAULT_LOGGED.swap(true, Ordering::AcqRel) {
            log = true;
        }
        if log {
            crate::log(
                "player: Body Shape pose disabled reason=runtime_guard result=unavailable"
                    .to_string(),
            );
        }
        if let Ok(mut b) = BOUND.try_lock() {
            *b = Bound::default();
        }
        return;
    }
    let settings = settings();
    let version = SETTINGS_VERSION.load(Ordering::Acquire);
    let hip_share = if settings.stand {
        crate::player::stand_height_share()
    } else {
        0.0
    };
    let need = face_any(&settings) || fit_any(&settings) || bounce_any(&settings) || hip_share >= 0.01;
    if !need {
        if let Ok(mut meta) = BIND_META.try_lock() {
            if meta.version != u64::MAX {
                meta.version = u64::MAX;
                meta.next_check = None;
            }
        }
        if let Ok(mut b) = BOUND.try_lock() {
            if !b.empty() {
                *b = Bound::default();
            }
        }
        return;
    }
    let Some(ped) = ped_ptr.filter(|&p| story_ped != 0 && p == story_ped) else {
        clear_ped();
        return;
    };
    let now = Instant::now();
    {
        let Ok(meta) = BIND_META.try_lock() else { return };
        let fresh_check = meta.next_check.is_none_or(|t| now >= t);
        let same = meta.version == version
            && (meta.hip - hip_share).abs() <= 0.002
            && !fresh_check;
        if same {
            return;
        }
        if let Some(last) = meta.last_bind
            && now.duration_since(last) < Duration::from_millis(100)
        {
            return;
        }
    }
    if !unsafe { install_hook() } {
        clear_ped();
        return;
    }
    let old_clone = BOUND.try_lock().ok().map(|b| b.clone());
    let bound = match unsafe { build_bound(ped, &settings, hip_share, old_clone.as_ref()) } {
        Ok(b) => b,
        Err(reason) => {
            if let Ok(mut meta) = BIND_META.try_lock() {
                if !meta.logged_bind_reason {
                    meta.logged_bind_reason = true;
                    crate::log(format!(
                        "player: Body Shape pose waiting reason={reason} result=available"
                    ));
                }
                meta.next_check = Some(now + Duration::from_secs(1));
                meta.version = version;
                meta.hip = hip_share;
            }
            if let Ok(mut b) = BOUND.try_lock() {
                *b = Bound::default();
            }
            if let Ok(mut meta) = BIND_META.try_lock() {
                meta.version = u64::MAX;
                meta.last_bind = Some(now);
            }
            return;
        }
    };
    let skel_obj = bound.skel.obj;
    let skel_slots = bound.skel.slots;
    let face_n = bound.face_n;
    let fit_n = bound.fit_n;
    let bounce_n = bound.bounce_n;
    let hip = bound.hip_off;
    if let Ok(mut b) = BOUND.try_lock() {
        *b = bound;
    } else {
        return;
    }
    if let Ok(mut meta) = BIND_META.try_lock() {
        let changed = meta.version != version
            || meta.skel_obj != skel_obj
            || meta.skel_slots != skel_slots;
        if changed {
            crate::log(format!(
                "player: Body Shape pose bound ped=0x{ped:X} bones=face:{face_n},fit:{fit_n},bounce:{bounce_n} hip={hip:.3} version={version} result=ok"
            ));
        }
        meta.version = version;
        meta.hip = hip_share;
        meta.skel_obj = skel_obj;
        meta.skel_slots = skel_slots;
        meta.last_bind = Some(now);
        meta.next_check = Some(now + Duration::from_secs(1));
        meta.logged_bind_reason = false;
    }
}
pub fn clear_ped() {
    if let Ok(mut b) = BOUND.try_lock() {
        *b = Bound::default();
    }
    if let Ok(mut meta) = BIND_META.try_lock() {
        meta.version = u64::MAX;
        meta.next_check = None;
        meta.last_bind = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_have_expected_shapes() {
        assert_eq!(FACE_COUNT, 30);
        assert_eq!(FACE_CONTROLS.len(), 30);
        assert_eq!(FACE_SECTION_NAMES.len(), 6);
        assert_eq!(FIT_COUNT, 8);
        assert_eq!(FIT_LO, [-6.0, -6.0, -6.0, -6.0, -6.0, -6.0, 0.0, 0.0]);
        assert_eq!(BOUNCE_COUNT, 4);
        assert_eq!(BOUNCE_DEFAULTS, [0.0, 0.0, 50.0, 50.0]);
        assert_eq!(BOUNCE_MAX, [200.0, 200.0, 100.0, 100.0]);
        let mut sections = [0usize; 6];
        for c in FACE_CONTROLS {
            sections[c.section] += 1;
            assert!(c.lo < 0.0 && c.hi > 0.0);
            assert!(c.bones[0].is_some());
        }
        assert_eq!(sections, [4, 8, 3, 6, 6, 3]);
        assert!(FIT_BONES.iter().any(|b| b.name == "skel_l_upperarm" && b.group == 6));
        assert!(FIT_BONES.iter().any(|b| b.name.starts_with("gm_bra_") && b.group == 5));
    }

    #[test]
    fn face_bounds_and_values() {
        assert_eq!(clamp_face_pct(-999.0), -100.0);
        assert_eq!(clamp_face_pct(999.0), 100.0);
        // Head Width: -0.15..0.10
        assert_eq!(face_value(0, 0.0), 0.0);
        assert!((face_value(0, 100.0) - 0.10).abs() < 1e-6);
        assert!((face_value(0, -100.0) + 0.15).abs() < 1e-6);
        assert!((face_value(0, 50.0) - 0.05).abs() < 1e-6);
        assert!((face_value(0, -50.0) + 0.075).abs() < 1e-6);
        // Pupil size (index 20): -0.50..0.80, not randomised.
        assert!((face_value(20, 100.0) - 0.80).abs() < 1e-6);
        assert!((face_value(20, -100.0) + 0.50).abs() < 1e-6);
        assert!(!FACE_CONTROLS[20].random);
        assert!(!FACE_CONTROLS[19].random);
        assert!(FACE_CONTROLS[0].random);
    }

    #[test]
    fn fit_and_bounce_bounds_and_spring() {
        for i in 0..FIT_COUNT {
            assert_eq!(clamp_fit(i, -999.0), FIT_LO[i]);
            assert_eq!(clamp_fit(i, 999.0), 10.0);
        }
        for i in 0..BOUNCE_COUNT {
            assert_eq!(clamp_bounce(i, -5.0), 0.0);
            assert_eq!(clamp_bounce(i, 999.0), BOUNCE_MAX[i]);
        }
        let (k_soft, c_soft) = bounce_spring(100.0, 0.0);
        let (k_hard, c_hard) = bounce_spring(0.0, 0.0);
        assert!(k_soft < k_hard);
        assert!((c_soft - 2.0 * 0.45 * (std::f32::consts::TAU * 2.5)).abs() < 1e-3);
        assert!(c_hard > 0.0);
        // Follow mapping for garment bones.
        assert_eq!(follow_of("gm_bra_l_breast02_c"), (0, 1.0));
        assert_eq!(follow_of("gm_bra_r_breast02_c"), (1, 1.0));
        assert_eq!(follow_of("gm_l01_l_thighbutt_cb"), (2, 1.0));
        assert_eq!(follow_of("gm_u01_r_thighbutt_cb"), (3, 1.0));
        assert_eq!(follow_of("gm_u01_c_spine4_lf"), (0, 0.6));
        assert_eq!(follow_of("gm_u01_c_spine4_rf"), (1, 0.6));
        assert_eq!(follow_of("gm_u01_c_pelvis_lb"), (2, 0.6));
        assert_eq!(follow_of("gm_u01_c_pelvis_rb"), (3, 0.6));
        assert_eq!(follow_of("gm_u01_l_delt_o"), (-1, 0.0));
    }

    #[test]
    fn random_face_is_seeded_snapped_and_respects_flags() {
        let a = random_face_values(42);
        let b = random_face_values(42);
        let c = random_face_values(43);
        assert_eq!(a, b);
        assert_ne!(a, c);
        for (i, v) in a.iter().enumerate() {
            if FACE_CONTROLS[i].random {
                assert!((-60.0..=60.0).contains(v), "{i} = {v}");
                assert_eq!(*v % 5.0, 0.0, "{i} = {v}");
            } else {
                assert_eq!(*v, 0.0);
            }
        }
    }

    #[test]
    fn math_helpers_are_stable() {
        assert_eq!(joaat32("skel_head"), {
            let mut h = 0u32;
            for b in b"skel_head" {
                h = h.wrapping_add(*b as u32);
                h = h.wrapping_add(h << 10);
                h ^= h >> 6;
            }
            h = h.wrapping_add(h << 3);
            h ^= h >> 11;
            h.wrapping_add(h << 15)
        });
        let q = arc([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let v = qrot(q, [1.0, 0.0, 0.0]);
        assert!((v[0]).abs() < 1e-5 && (v[1] - 1.0).abs() < 1e-5);
        let qa = [0.0, 0.0, 0.70710678, 0.70710678];
        let qb = qmul(qa, qa);
        let v2 = qrot(qb, [1.0, 0.0, 0.0]);
        assert!((v2[0] + 1.0).abs() < 1e-4);
        assert_eq!(Settings::default().stand, true);
        assert_eq!(settings_safe_bounces(), BOUNCE_DEFAULTS);
    }
    fn settings_safe_bounces() -> [f32; 4] {
        Settings::default().bounce
    }
}
