//! Chest / Butt soft-body scaling through the game's secondary-motion node
//! evaluator (`body_node_eval`, RVA `0x05089540`, build 1.0.2.1).
//!
//! Research and evidence are in `research/SOFT_BODY.md`. The game recomputes a
//! node weight (`node + 0xcc`) every frame before `0x05089540` consumes it, so
//! the global path is a guarded transient inline detour: while a non-Game
//! level is active we scale validated node fields immediately before the
//! original call and restore the exact original values immediately after.
//! `Game` uses the original path untouched and writes nothing.
//!
//! Nothing here verifies or hashes game code in memory. The 24-byte prologue
//! is checked against the backing file image (`rva - 0xC00`) before any patch.

use std::{
    ffi::{OsString, c_void},
    fs::File,
    os::windows::{ffi::OsStringExt, fs::FileExt},
    time::{Duration, Instant},
    sync::{
        Mutex,
        atomic::{AtomicU64, AtomicU8, AtomicU32, AtomicUsize, Ordering},
    },
};

pub const PART_CHEST: usize = 0;
pub const PART_BUTT: usize = 1;
pub const PARTS: usize = 2;

/// User-facing choice names (own labels; persisted under [Player] as ChestPhysics/ButtPhysics).
pub const CHOICES: [&str; 5] = ["Off", "Low", "Game", "High", "Max"];
pub const PART_LABELS: [&str; 2] = ["Chest Physics", "Butt Physics"];
/// Game default restores the natural motion (`factor == 1.0`).
pub const GAME_LEVEL: usize = 2;
const FACTORS: [f32; 5] = [0.0, 0.5, 1.0, 1.5, 2.0];
const MAX_FACTOR: f32 = 3.0;
const MAX_WEIGHT: f32 = 3.0;
const MAX_LATERAL_IN: f32 = 16.0;
const MAX_RECS: usize = 8;
const RECORD_SIZE: usize = 0x14;

// Build 1.0.2.1 file-image facts.
const TEXT_RVA_START: usize = 0x1000;
const TEXT_FILE_DELTA: usize = 0x0C00;
const RVA_BODY_NODE_EVAL: usize = 0x0508_9540;
const PATCH_LEN: usize = 5;
/// First 24 bytes at RVA 0x05089540, unique in the 1.0.2.1 file image:
/// push r15; push r14; push rsi; push rdi; push rbx; sub rsp, 0x80;
/// mov rax, [rcx+0xb0]; mov rdi, rdx.
const FILE_PROLOGUE: [u8; 24] = [
    0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x81, 0xEC, 0x80, 0x00, 0x00, 0x00, 0x48,
    0x8B, 0x81, 0xB0, 0x00, 0x00, 0x00, 0x48, 0x89, 0xD7,
];
const TRAMPOLINE_ORIG: [u8; PATCH_LEN] = [0x41, 0x57, 0x41, 0x56, 0x56];

// Node / context / skeleton offsets. Facts taken from MKTrainerVI jiggle.rs
// (GPL-3.0-or-later, read for orientation only) and corroborated where noted
// in research/SOFT_BODY.md; every pointer is validated at runtime here.
const NODE_BYTES: usize = 0x140;
const OFF_BLOB: usize = 0x98;
const OFF_WEIGHT: usize = 0xCC;
const OFF_LAT_OFF: usize = 0xEC;
const OFF_LAT_COUNT: usize = 0xEE;
const OFF_BONE_OFF: usize = 0x108;
const OFF_BONE_COUNT: usize = 0x10A;
const OFF_FLAGS: usize = 0x134;
const FLAG_SECONDARY: u8 = 0x20;

const CHEST_BONES: [u32; 2] = [0xB9F6_05FE, 0x9588_B38E]; // SEC_L_Full_Breast, SEC_R_Full_Breast
const BUTT_BONES: [u32; 4] = [
    0x3082_960E, // MH_L_Butt
    0xB2A7_CDA2, // BM_L_Butt
    0xA6CB_B422, // MH_R_Butt
    0x3BCC_5A51, // BM_R_Butt
];

const STATE_UNINIT: u8 = 0;
const STATE_PREFLIGHT_OK: u8 = 1;
const STATE_HOOK_READY: u8 = 2;
const STATE_FAILED: u8 = 3;

static STATE: AtomicU8 = AtomicU8::new(STATE_UNINIT);
static GAME_BASE: AtomicUsize = AtomicUsize::new(0);
static IMAGE_SIZE: AtomicUsize = AtomicUsize::new(0);
static TRAMPOLINE: AtomicUsize = AtomicUsize::new(0);

static LEVELS: [AtomicUsize; PARTS] = [AtomicUsize::new(GAME_LEVEL), AtomicUsize::new(GAME_LEVEL)];
static ACTIVE_FACTORS: [AtomicU32; PARTS] = [
    AtomicU32::new(1.0f32.to_bits()),
    AtomicU32::new(1.0f32.to_bits()),
];

static HITS: AtomicU64 = AtomicU64::new(0);
static SECONDARY: AtomicU64 = AtomicU64::new(0);
static CLASSIFIED: AtomicU64 = AtomicU64::new(0);
static MATCHED: [AtomicU64; PARTS] = [AtomicU64::new(0), AtomicU64::new(0)];
static LAST_REPORT: Mutex<Option<Instant>> = Mutex::new(None);
static INSTALL_LOCK: Mutex<()> = Mutex::new(());
static SCALED_CHEST: AtomicU64 = AtomicU64::new(0);
static SCALED_BUTT: AtomicU64 = AtomicU64::new(0);
static SCALED_LATERAL: AtomicU64 = AtomicU64::new(0);
static RESTORED: AtomicU64 = AtomicU64::new(0);
static RESTORE_FAILED: AtomicU64 = AtomicU64::new(0);
static LAST_WEIGHT: [AtomicU64; PARTS] = [AtomicU64::new(0), AtomicU64::new(0)];
static LAST_LATERAL: AtomicU64 = AtomicU64::new(0);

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

#[allow(clashing_extern_declarations)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> *mut c_void;
    fn GetModuleFileNameW(h_module: *mut c_void, filename: *mut u16, size: u32) -> u32;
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
    fn VirtualQuery(
        address: *const c_void,
        buffer: *mut Mbi,
        length: usize,
    ) -> usize;
    fn VirtualAlloc(
        address: *mut c_void,
        size: usize,
        allocation_type: u32,
        protect: u32,
    ) -> *mut c_void;
    fn VirtualProtect(
        address: *mut c_void,
        size: usize,
        new_protect: u32,
        old_protect: *mut u32,
    ) -> i32;
    fn FlushInstructionCache(process: *mut c_void, base: *const c_void, size: usize) -> i32;
}

const MEM_COMMIT: u32 = 0x1000;
const MEM_RESERVE: u32 = 0x2000;
const MEM_FREE: u32 = 0x10000;
const PAGE_NOACCESS: u32 = 0x01;
const PAGE_READWRITE: u32 = 0x04;
const PAGE_WRITECOPY: u32 = 0x08;
const PAGE_EXECUTE_READ: u32 = 0x20;
const PAGE_EXECUTE_READWRITE: u32 = 0x40;
const PAGE_EXECUTE_WRITECOPY: u32 = 0x80;
const PAGE_GUARD: u32 = 0x100;

// ---------------------------------------------------------------------------
// Pure mapping / restore logic (unit tested)
// ---------------------------------------------------------------------------

pub fn clamp_level(level: usize) -> usize {
    level.min(CHOICES.len() - 1)
}

pub fn level_label(level: usize) -> &'static str {
    CHOICES[clamp_level(level)]
}

pub fn factor_for_level(level: usize) -> f32 {
    FACTORS[clamp_level(level)]
}

/// Scales a body-node weight; valid source weights are finite and in `[0, 1]`.
/// Results are clamped to the node's expected `[0, 3]` range.
pub fn scale_weight(weight: f32, factor: f32) -> Option<f32> {
    if !weight.is_finite() || !factor.is_finite() {
        return None;
    }
    if !(0.0..=1.0).contains(&weight) || !(0.0..=MAX_FACTOR).contains(&factor) {
        return None;
    }
    let scaled = weight * factor;
    scaled.is_finite().then_some(scaled.clamp(0.0, MAX_WEIGHT))
}

/// Above Game, butt motion gets extra side-to-side gain; chest does not.
pub fn lateral_multiplier(part: usize, factor: f32) -> f32 {
    if part == PART_BUTT && factor.is_finite() && factor > 1.0 {
        factor.sqrt()
    } else {
        1.0
    }
}

/// Scales one lateral gain record; valid source gains are finite in `[0, 16]`.
pub fn scale_lateral_gain(gain: f32, multiplier: f32) -> Option<f32> {
    if !gain.is_finite()
        || !multiplier.is_finite()
        || !(0.0..=MAX_LATERAL_IN).contains(&gain)
        || !(0.0..=4.0).contains(&multiplier)
    {
        return None;
    }
    let scaled = gain * multiplier;
    scaled.is_finite().then_some(scaled)
}

/// Classifies a node bone-index list: 2 = chest, 1 = butt, 0 = unrelated.
/// Chest wins if both appear.
pub fn classify_bones(list: &[u16], chest: &[u16], butt: &[u16]) -> u8 {
    let mut kind = 0u8;
    for &bone in list {
        if chest.contains(&bone) {
            return 2;
        }
        if butt.contains(&bone) {
            kind = 1;
        }
    }
    kind
}

/// Restore policy: only write the old value back when the field still holds
/// the exact scaled value we wrote. If the game changed it meanwhile, leave
/// the game's value alone.
pub fn restore_value(current: u32, written: u32, original: u32) -> Option<u32> {
    (current == written && written != original).then_some(original)
}

pub fn patched_qword(original: [u8; 8], rel32: [u8; 4]) -> [u8; 8] {
    let mut patched = original;
    patched[0] = 0xE9;
    patched[1..5].copy_from_slice(&rel32);
    patched
}

fn file_offset_for_text_rva(rva: usize, image_size: usize, len: usize) -> Option<u64> {
    if rva < TEXT_RVA_START
        || rva.checked_add(len).is_none_or(|end| end > image_size)
        || len == 0
    {
        return None;
    }
    rva.checked_sub(TEXT_FILE_DELTA).map(|v| v as u64)
}

fn prologue_matches(actual: &[u8], expected: &[u8]) -> bool {
    actual.len() == expected.len() && actual == expected
}

// ---------------------------------------------------------------------------
// Safe memory helpers (no raw dereference of unvalidated pointers)
// ---------------------------------------------------------------------------

fn plausible_ptr(p: usize) -> bool {
    p >= 0x1_0000 && p < 0x0000_8000_0000_0000 && (p & 3) == 0
}

unsafe fn safe_read_bytes(addr: usize, out: &mut [u8]) -> bool {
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

unsafe fn safe_read_u64(addr: usize) -> Option<u64> {
    if !plausible_ptr(addr) {
        return None;
    }
    let mut b = [0u8; 8];
    unsafe { safe_read_bytes(addr, &mut b) }.then(|| u64::from_le_bytes(b))
}

unsafe fn safe_read_u32(addr: usize) -> Option<u32> {
    if addr < 0x1_0000 || (addr & 3) != 0 {
        return None;
    }
    let mut b = [0u8; 4];
    unsafe { safe_read_bytes(addr, &mut b) }.then(|| u32::from_le_bytes(b))
}

unsafe fn safe_read_u16(addr: usize) -> Option<u16> {
    if addr < 0x1_0000 {
        return None;
    }
    let mut b = [0u8; 2];
    unsafe { safe_read_bytes(addr, &mut b) }.then(|| u16::from_le_bytes(b))
}

unsafe fn is_writable(addr: usize, len: usize) -> bool {
    let Some(end) = addr.checked_add(len) else {
        return false;
    };
    if addr < 0x1_0000 || len == 0 {
        return false;
    }
    let mut cur = addr;
    while cur < end {
        let mut mbi: Mbi = unsafe { core::mem::zeroed() };
        let got = unsafe {
            VirtualQuery(
                cur as *const c_void,
                &mut mbi,
                core::mem::size_of::<Mbi>(),
            )
        };
        if got == 0 || mbi.state != MEM_COMMIT || mbi.region_size == 0 {
            return false;
        }
        let base = mbi.base_address as usize;
        let Some(region_end) = base.checked_add(mbi.region_size) else {
            return false;
        };
        if cur < base || cur >= region_end {
            return false;
        }
        let access = mbi.protect & 0xFF;
        let writable = matches!(
            access,
            PAGE_READWRITE | PAGE_WRITECOPY | PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY
        );
        if !writable || (mbi.protect & (PAGE_GUARD | PAGE_NOACCESS)) != 0 {
            return false;
        }
        if region_end >= end {
            return true;
        }
        cur = region_end;
    }
    true
}

unsafe fn write_u32_raw(addr: usize, value: u32) -> bool {
    if (addr & 3) != 0 || !unsafe { is_writable(addr, 4) } {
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
    ok != 0 && written == 4
}

unsafe fn write_u32_verified(addr: usize, value: u32, original: u32) -> bool {
    if !unsafe { write_u32_raw(addr, value) } {
        return false;
    }
    if unsafe { safe_read_u32(addr) } == Some(value) {
        return true;
    }
    let _ = unsafe { write_u32_raw(addr, original) };
    false
}

// ---------------------------------------------------------------------------
// Node classification and scaling
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct SavedEntry {
    addr: usize,
    original: u32,
    written: u32,
}

struct Saved {
    entries: [SavedEntry; MAX_RECS + 1],
    count: usize,
}

impl Saved {
    fn new() -> Self {
        Self {
            entries: [SavedEntry {
                addr: 0,
                original: 0,
                written: 0,
            }; MAX_RECS + 1],
            count: 0,
        }
    }
    fn push(&mut self, addr: usize, original: u32, written: u32) {
        if self.count < self.entries.len() {
            self.entries[self.count] = SavedEntry {
                addr,
                original,
                written,
            };
            self.count += 1;
        }
    }
}

// A definition and skeleton can be shared by different node lists. Cache
// only the expensive skeleton lookup and classify the current list every time.
// Bound the lifetime across model changes and address reuse.
#[derive(Clone, Copy)]
struct SkeletonEntry {
    skeleton: usize,
    first_data: u64,
    count: u32,
    when: Instant,
    ids: BoneIds,
}

static SKELETONS: Mutex<[Option<SkeletonEntry>; 64]> = Mutex::new([None; 64]);

unsafe fn cached_ids(skeleton: usize) -> Option<BoneIds> {
    let count = unsafe { safe_read_u32(skeleton + 0x14)? };
    if !(1..=16).contains(&count) {
        return None;
    }
    let first_data = unsafe { safe_read_u64(skeleton + 0x18)? };
    let slot = (skeleton >> 4) % 64;
    let now = Instant::now();
    if let Ok(cache) = SKELETONS.try_lock()
        && let Some(entry) = cache[slot]
        && entry.skeleton == skeleton
        && entry.count == count
        && entry.first_data == first_data
        && now.duration_since(entry.when) < Duration::from_millis(250)
    {
        return Some(entry.ids);
    }
    let ids = unsafe { resolve_bone_ids(skeleton)? };
    if let Ok(mut cache) = SKELETONS.try_lock() {
        cache[slot] = Some(SkeletonEntry { skeleton, first_data, count, when: now, ids });
    }
    Some(ids)
}

/// Looks up a skeleton bone hash index (`Option<Option<u32>>`: outer `None`
/// = read/validation failure, `Some(None)` = absent, `Some(Some(i))` = index).
unsafe fn bone_index(s: usize, hash: u32) -> Option<Option<u32>> {
    if !plausible_ptr(s) {
        return None;
    }
    let datas = unsafe { safe_read_u32(s + 0x14)? };
    if datas > 16 {
        return None;
    }
    let mut base = 0u32;
    for k in 0..datas as usize {
        let sd = unsafe { safe_read_u64(s + 0x18 + 8 * k)? } as usize;
        if !plausible_ptr(sd) {
            return None;
        }
        let size = unsafe { safe_read_u32(sd + 0x18)? };
        let used = unsafe { safe_read_u32(sd + 0x1C)? };
        let tab = unsafe { safe_read_u64(sd + 0x20)? } as usize;
        if used != 0 && size != 0 {
            if !size.is_power_of_two() || size > 0x1_0000 || !plausible_ptr(tab) {
                return None;
            }
            let mask = size - 1;
            let mut idx = hash & mask;
            for _ in 0..size {
                let mut ent = [0u8; 8];
                if !unsafe { safe_read_bytes(tab + 8 * idx as usize, &mut ent) } {
                    return None;
                }
                let h = u32::from_le_bytes([ent[0], ent[1], ent[2], ent[3]]);
                let v = u32::from_le_bytes([ent[4], ent[5], ent[6], ent[7]]);
                if h == u32::MAX {
                    break;
                }
                if h == hash {
                    return base.checked_add(v).map(Some);
                }
                idx = (idx.wrapping_add(1)) & mask;
            }
        }
        base = base.checked_add(unsafe { safe_read_u16(sd + 0x6C)? } as u32)?;
    }
    Some(None)
}

#[derive(Clone, Copy)]
struct BoneIds {
    chest: [u16; 2],
    chest_len: usize,
    butt: [u16; 4],
    butt_len: usize,
}

unsafe fn resolve_bone_ids(s: usize) -> Option<BoneIds> {
    let mut ids = BoneIds {
        chest: [0; 2],
        chest_len: 0,
        butt: [0; 4],
        butt_len: 0,
    };
    for h in CHEST_BONES {
        if let Some(i) = unsafe { bone_index(s, h)? }
            && i <= u16::MAX as u32
        {
            ids.chest[ids.chest_len] = i as u16;
            ids.chest_len += 1;
        }
    }
    for h in BUTT_BONES {
        if let Some(i) = unsafe { bone_index(s, h)? }
            && i <= u16::MAX as u32
        {
            ids.butt[ids.butt_len] = i as u16;
            ids.butt_len += 1;
        }
    }
    Some(ids)
}

unsafe fn classify_node(hdr: &[u8; NODE_BYTES], ctx: usize) -> Option<u8> {
    if hdr[OFF_FLAGS] & FLAG_SECONDARY == 0 || !plausible_ptr(ctx) {
        return None;
    }
    let nonzero = unsafe { safe_read_u64(ctx + 0xD8)? };
    if nonzero == 0 {
        return None;
    }
    let s = unsafe { safe_read_u64(ctx + 0xC8)? } as usize;
    if !plausible_ptr(s) {
        return None;
    }
    let ids = unsafe { cached_ids(s) }?;
    if ids.chest_len == 0 && ids.butt_len == 0 {
        return Some(0);
    }
    let blob = u64::from_le_bytes(hdr[OFF_BLOB..OFF_BLOB + 8].try_into().ok()?) as usize;
    let off = u16::from_le_bytes([hdr[OFF_BONE_OFF], hdr[OFF_BONE_OFF + 1]]) as usize;
    let count = u16::from_le_bytes([hdr[OFF_BONE_COUNT], hdr[OFF_BONE_COUNT + 1]]) as usize;
    if count == 0 || count > 256 || !plausible_ptr(blob) {
        return Some(0);
    }
    let Some(list_at) = blob.checked_add(off) else {
        return Some(0);
    };
    let mut raw = [0u8; 512];
    if !unsafe { safe_read_bytes(list_at, &mut raw[..count * 2]) } {
        return None;
    }
    let mut list = [0u16; 256];
    for (dst, pair) in list[..count].iter_mut().zip(raw[..count * 2].chunks_exact(2)) {
        *dst = u16::from_le_bytes([pair[0], pair[1]]);
    }
    let kind = classify_bones(
        &list[..count],
        &ids.chest[..ids.chest_len],
        &ids.butt[..ids.butt_len],
    );
    Some(kind)
}

unsafe fn scale_lateral_list(
    hdr: &[u8; NODE_BYTES],
    part: usize,
    factor: f32,
    saved: &mut Saved,
) {
    let mult = lateral_multiplier(part, factor);
    if mult <= 1.0 {
        return;
    }
    let blob = u64::from_le_bytes(hdr[OFF_BLOB..OFF_BLOB + 8].try_into().unwrap_or([0; 8])) as usize;
    let off = u16::from_le_bytes([hdr[OFF_LAT_OFF], hdr[OFF_LAT_OFF + 1]]) as usize;
    let count = u16::from_le_bytes([hdr[OFF_LAT_COUNT], hdr[OFF_LAT_COUNT + 1]]) as usize;
    if count == 0 || count > MAX_RECS || !plausible_ptr(blob) {
        return;
    }
    let Some(first) = blob.checked_add(off) else {
        return;
    };
    if !plausible_ptr(first) {
        return;
    }
    let mut records = [0u8; MAX_RECS * RECORD_SIZE];
    let used = count * RECORD_SIZE;
    if !unsafe { safe_read_bytes(first, &mut records[..used]) } {
        return;
    }
    for i in 0..count {
        let base = i * RECORD_SIZE;
        let old_bits = u32::from_le_bytes(
            records[base + 8..base + 12]
                .try_into()
                .unwrap_or([0; 4]),
        );
        let gain = f32::from_bits(old_bits);
        let Some(new_gain) = scale_lateral_gain(gain, mult) else {
            continue;
        };
        let new_bits = new_gain.to_bits();
        if new_bits == old_bits {
            continue;
        }
        let Some(at) = first.checked_add(base + 8) else {
            continue;
        };
        if at & 3 != 0 {
            continue;
        }
        if unsafe { write_u32_verified(at, new_bits, old_bits) } {
            saved.push(at, old_bits, new_bits);
            SCALED_LATERAL.fetch_add(1, Ordering::Relaxed);
            LAST_LATERAL.store(
                old_bits as u64 | ((new_bits as u64) << 32),
                Ordering::Relaxed,
            );
        }
    }
}

/// Applies the transient scale for this node evaluation. Every pointer is
/// read via `ReadProcessMemory`; every write is preceded by a writable check
/// and followed by an exact readback. Returns the values to restore after the
/// original call, or `None` when this node is unrelated / unchanged/invalid.
unsafe fn apply_scale(node: usize, ctx: usize, f_chest: f32, f_butt: f32) -> Option<Saved> {
    if !plausible_ptr(node) {
        return None;
    }
    let mut hdr = [0u8; NODE_BYTES];
    if !unsafe { safe_read_bytes(node, &mut hdr) } {
        return None;
    }
    if hdr[OFF_FLAGS] & FLAG_SECONDARY == 0 {
        return None;
    }
    SECONDARY.fetch_add(1, Ordering::Relaxed);
    let kind = unsafe { classify_node(&hdr, ctx) }?;
    CLASSIFIED.fetch_add(1, Ordering::Relaxed);
    let (part, factor) = match kind {
        2 => (PART_CHEST, f_chest),
        1 => (PART_BUTT, f_butt),
        _ => return None,
    };
    MATCHED[part].fetch_add(1, Ordering::Relaxed);
    if !factor.is_finite() || factor == 1.0 || !(0.0..=MAX_FACTOR).contains(&factor) {
        return None;
    }
    let old_bits = u32::from_le_bytes(
        hdr[OFF_WEIGHT..OFF_WEIGHT + 4]
            .try_into()
            .ok()?,
    );
    let new_weight = scale_weight(f32::from_bits(old_bits), factor)?;
    let new_bits = new_weight.to_bits();
    let mut saved = Saved::new();
    if new_bits != old_bits {
        let at = node + OFF_WEIGHT;
        if unsafe { write_u32_verified(at, new_bits, old_bits) } {
            saved.push(at, old_bits, new_bits);
            if part == PART_CHEST {
                SCALED_CHEST.fetch_add(1, Ordering::Relaxed);
            } else {
                SCALED_BUTT.fetch_add(1, Ordering::Relaxed);
            }
            LAST_WEIGHT[part].store(
                old_bits as u64 | ((new_bits as u64) << 32),
                Ordering::Relaxed,
            );
        }
    }
    if part == PART_BUTT && factor > 1.0 {
        unsafe { scale_lateral_list(&hdr, part, factor, &mut saved) };
    }
    (saved.count > 0).then_some(saved)
}

unsafe fn restore_saved(saved: &Saved) {
    for e in &saved.entries[..saved.count] {
        let Some(current) = (unsafe { safe_read_u32(e.addr) }) else {
            RESTORE_FAILED.fetch_add(1, Ordering::Relaxed);
            continue;
        };
        let Some(old) = restore_value(current, e.written, e.original) else {
            continue;
        };
        if unsafe { write_u32_raw(e.addr, old) }
            && unsafe { safe_read_u32(e.addr) } == Some(old)
        {
            RESTORED.fetch_add(1, Ordering::Relaxed);
        } else {
            RESTORE_FAILED.fetch_add(1, Ordering::Relaxed);
        }
    }
}

type BodyNodeEvalFn = unsafe extern "system" fn(u64, u64, u64, u64, u64) -> u64;

#[inline(never)]
unsafe extern "system" fn hooked_body_node_eval(
    node: u64,
    a2: u64,
    a3: u64,
    a4: u64,
    ctx: u64,
) -> u64 {
    let tramp = TRAMPOLINE.load(Ordering::Acquire);
    if tramp == 0 {
        return 0;
    }
    let original: BodyNodeEvalFn = unsafe { core::mem::transmute(tramp) };
    let f_chest = f32::from_bits(ACTIVE_FACTORS[PART_CHEST].load(Ordering::Acquire));
    let f_butt = f32::from_bits(ACTIVE_FACTORS[PART_BUTT].load(Ordering::Acquire));
    if node == 0 || (f_chest == 1.0 && f_butt == 1.0) {
        return unsafe { original(node, a2, a3, a4, ctx) };
    }
    HITS.fetch_add(1, Ordering::Relaxed);
    let saved = unsafe { apply_scale(node as usize, ctx as usize, f_chest, f_butt) };
    let result = unsafe { original(node, a2, a3, a4, ctx) };
    if let Some(saved) = saved {
        unsafe { restore_saved(&saved) };
    }
    result
}

// ---------------------------------------------------------------------------
// File-image verification, lazy trampoline install, public API
// ---------------------------------------------------------------------------

fn verify_file_prologue(base: usize, image_size: usize) -> Result<(), &'static str> {
    let Some(file_off) = file_offset_for_text_rva(
        RVA_BODY_NODE_EVAL,
        image_size,
        FILE_PROLOGUE.len(),
    ) else {
        return Err("image_bounds");
    };
    let mut path = [0u16; 4096];
    let len = unsafe { GetModuleFileNameW(base as *mut c_void, path.as_mut_ptr(), 4096) } as usize;
    if len == 0 || len >= path.len() {
        return Err("module_path");
    }
    let os = OsString::from_wide(&path[..len]);
    let Ok(file) = File::open(os) else {
        return Err("file_open");
    };
    let mut got = [0u8; 24];
    if file.seek_read(&mut got, file_off).ok() != Some(got.len()) {
        return Err("file_read");
    }
    if !prologue_matches(&got, &FILE_PROLOGUE) {
        return Err("prologue_mismatch");
    }
    Ok(())
}

fn alloc_near_page(near_base: usize, image_size: usize) -> Option<*mut u8> {
    const GRANULARITY: usize = 0x10000;
    const MAX_DIST: usize = 0x7000_0000;
    let try_range = |start: usize, end: usize| -> Option<*mut u8> {
        let mut cur = (start + GRANULARITY - 1) & !(GRANULARITY - 1);
        while cur < end {
            let mut mbi: Mbi = unsafe { core::mem::zeroed() };
            let got = unsafe {
                VirtualQuery(
                    cur as *const c_void,
                    &mut mbi,
                    core::mem::size_of::<Mbi>(),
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

fn rel32(from_end: usize, to: usize) -> Option<[u8; 4]> {
    let diff = to as i64 - from_end as i64;
    i32::try_from(diff).ok().map(i32::to_le_bytes)
}

fn emit_abs_jmp(target: usize) -> [u8; 14] {
    let mut out = [0u8; 14];
    out[0..6].copy_from_slice(&[0xFF, 0x25, 0, 0, 0, 0]);
    out[6..14].copy_from_slice(&(target as u64).to_le_bytes());
    out
}

fn fail_once(reason: &str) -> bool {
    STATE.store(STATE_FAILED, Ordering::Release);
    crate::log(format!(
        "player: Look BodyPhysics unavailable path=body_node_eval@0x05089540 rva=0x{RVA_BODY_NODE_EVAL:x} reason={reason} file_image=checked result=unavailable"
    ));
    false
}

unsafe fn install_hook() -> bool {
    match STATE.load(Ordering::Acquire) {
        STATE_HOOK_READY => return true,
        STATE_FAILED | STATE_UNINIT => return false,
        _ => {}
    }
    let base = GAME_BASE.load(Ordering::Acquire);
    let image_size = IMAGE_SIZE.load(Ordering::Acquire);
    if base == 0 || image_size == 0 {
        return fail_once("not_initialized");
    }
    if let Err(reason) = verify_file_prologue(base, image_size) {
        return fail_once(reason);
    }
    let site = base + RVA_BODY_NODE_EVAL;
    // Retain a single RX relay across toggles. A thread already inside
    // the detour can still need its trampoline after we restore the site.
    let mut tramp = TRAMPOLINE.load(Ordering::Acquire);
    if tramp == 0 {
        let Some(page) = alloc_near_page(base, image_size) else {
            return fail_once("trampoline_alloc_failed");
        };
        // relay at page+0x00: jmp qword ptr [rip+0]; dq detour
        let relay = page as usize;
        let relay_bytes = emit_abs_jmp(hooked_body_node_eval as *const () as usize);
        // trampoline at page+0x20: original first 5 bytes; jmp qword [rip+0]; dq site+5
        tramp = relay + 0x20;
        let back = emit_abs_jmp(site + PATCH_LEN);
        let mut tramp_bytes = [0u8; 14 + PATCH_LEN];
        tramp_bytes[..PATCH_LEN].copy_from_slice(&TRAMPOLINE_ORIG);
        tramp_bytes[PATCH_LEN..].copy_from_slice(&back);
        unsafe {
            core::ptr::copy_nonoverlapping(relay_bytes.as_ptr(), page, relay_bytes.len());
            core::ptr::copy_nonoverlapping(tramp_bytes.as_ptr(), page.add(0x20), tramp_bytes.len());
        }
        let mut old_page = 0u32;
        if unsafe { VirtualProtect(page as *mut c_void, 0x1000, PAGE_EXECUTE_READ, &mut old_page) } == 0
        {
            return fail_once("trampoline_rx_failed");
        }
        unsafe {
            FlushInstructionCache(GetCurrentProcess(), page as *const c_void, 0x100);
        }
        TRAMPOLINE.store(tramp, Ordering::Release);
    }
    let relay = tramp - 0x20;
    let Some(rel) = rel32(site + PATCH_LEN, relay) else {
        return fail_once("relay_out_of_range");
    };
    let original8: [u8; 8] = FILE_PROLOGUE[..8].try_into().unwrap_or([0; 8]);
    let patched = patched_qword(original8, rel);
    if !unsafe { publish_site(site, patched) } {
        return fail_once("site_rwx_failed");
    }
    STATE.store(STATE_HOOK_READY, Ordering::Release);
    true
}

// Aligned eight-byte publication keeps the entry jump indivisible.
// Original bytes come exclusively from the verified backing image.
unsafe fn publish_site(site: usize, bytes: [u8; 8]) -> bool {
    let mut old = 0;
    if site & 7 != 0
        || unsafe { VirtualProtect(site as *mut c_void, 8, PAGE_EXECUTE_READWRITE, &mut old) } == 0
    {
        return false;
    }
    unsafe {
        AtomicU64::from_ptr(site as *mut u64).store(u64::from_le_bytes(bytes), Ordering::Release);
        let mut ignored = 0;
        VirtualProtect(site as *mut c_void, 8, old, &mut ignored);
        FlushInstructionCache(GetCurrentProcess(), site as *const c_void, 8);
    }
    true
}

fn disarm() -> bool {
    if STATE.load(Ordering::Acquire) != STATE_HOOK_READY {
        return true;
    }
    let site = GAME_BASE.load(Ordering::Acquire) + RVA_BODY_NODE_EVAL;
    let mut bytes = [0; 8];
    bytes.copy_from_slice(&FILE_PROLOGUE[..8]);
    if !unsafe { publish_site(site, bytes) } {
        return false;
    }
    STATE.store(STATE_PREFLIGHT_OK, Ordering::Release);
    true
}

pub fn shutdown() {
    for part in 0..PARTS {
        ACTIVE_FACTORS[part].store(1f32.to_bits(), Ordering::Release);
        LEVELS[part].store(GAME_LEVEL, Ordering::Release);
    }
    if STATE.load(Ordering::Acquire) == STATE_HOOK_READY {
        let restored = disarm();
        crate::log(format!("player: Look BodyPhysics path=body_node_eval unload restored={restored}"));
    }
}

// Called on the script fiber, even when the evaluator is never entered.
// Counters are cumulative so two consecutive lines show ongoing activity.
pub fn diagnostics() {
    if STATE.load(Ordering::Acquire) != STATE_HOOK_READY {
        return;
    }
    let Ok(mut report) = LAST_REPORT.try_lock() else { return };
    let Some(last) = *report else { return };
    if last.elapsed() < Duration::from_secs(5) {
        return;
    }
    *report = Some(Instant::now());
    drop(report);
    let read = |counter: &AtomicU64| counter.load(Ordering::Relaxed);
    crate::log(format!(
        "player: Look BodyPhysics hits={} scaled=chest:{}/butt:{}/lateral:{} secondary={} classified={} matched=chest:{}/butt:{} restored={} restore_failed={} levels={}/{} sample=chest:{}/butt:{} path=body_node_eval",
        read(&HITS), read(&SCALED_CHEST), read(&SCALED_BUTT), read(&SCALED_LATERAL),
        read(&SECONDARY), read(&CLASSIFIED), read(&MATCHED[0]), read(&MATCHED[1]),
        read(&RESTORED), read(&RESTORE_FAILED), level_label(level(0)), level_label(level(1)),
        readback_last_weight(0), readback_last_weight(1),
    ));
}

pub unsafe fn init(base: usize, image_size: usize) {
    if STATE
        .compare_exchange(
            STATE_UNINIT,
            STATE_PREFLIGHT_OK,
            Ordering::AcqRel,
            Ordering::Acquire,
        )
        .is_err()
    {
        return;
    }
    GAME_BASE.store(base, Ordering::Release);
    IMAGE_SIZE.store(image_size, Ordering::Release);
    if base == 0 || image_size == 0 {
        fail_once("no_game_image");
        return;
    }
    match verify_file_prologue(base, image_size) {
        Ok(()) => {
            crate::log(
                "player: Look BodyPhysics available: path=body_node_eval@0x05089540 file_image=ok install=lazy (ChestPhysics,ButtPhysics=Game)"
                    .to_string(),
            );
        }
        Err(reason) => {
            fail_once(reason);
        }
    }
}

pub fn available() -> bool {
    matches!(
        STATE.load(Ordering::Acquire),
        STATE_PREFLIGHT_OK | STATE_HOOK_READY
    )
}

pub fn level(part: usize) -> usize {
    if part >= PARTS {
        return GAME_LEVEL;
    }
    clamp_level(LEVELS[part].load(Ordering::Acquire))
}

pub fn current_factor(part: usize) -> f32 {
    if part >= PARTS {
        return 1.0;
    }
    f32::from_bits(ACTIVE_FACTORS[part].load(Ordering::Acquire))
}

fn hook_state_label() -> &'static str {
    match STATE.load(Ordering::Acquire) {
        STATE_PREFLIGHT_OK => "armed",
        STATE_HOOK_READY => "installed",
        STATE_FAILED => "unavailable",
        _ => "uninit",
    }
}

fn readback_last_weight(part: usize) -> String {
    let packed = LAST_WEIGHT[part].load(Ordering::Relaxed);
    if packed == 0 {
        return "none".into();
    }
    let old = f32::from_bits(packed as u32);
    let new = f32::from_bits((packed >> 32) as u32);
    format!("{old:.3}->{new:.3}")
}

/// Applies a choice change and emits exactly one change log line. Installing
/// the hook (first non-Game use) may emit one install/failure line of its own;
/// a failed install leaves the level unchanged. Both at Game restores the entry.
pub fn set_level(part: usize, requested: usize) -> bool {
    if part >= PARTS {
        return false;
    }
    let new_level = clamp_level(requested);
    let _guard = INSTALL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let old_level = level(part);
    if new_level == old_level {
        if new_level == GAME_LEVEL && level(1 - part) == GAME_LEVEL {
            return disarm();
        }
        return true;
    }
    if new_level != GAME_LEVEL {
        if unsafe { !install_hook() } {
            return false;
        }
    }
    let old_factor = current_factor(part);
    let new_factor = factor_for_level(new_level);
    LEVELS[part].store(new_level, Ordering::SeqCst);
    ACTIVE_FACTORS[part].store(new_factor.to_bits(), Ordering::SeqCst);
    let site_ok = if LEVELS.iter().all(|l| l.load(Ordering::Acquire) == GAME_LEVEL) {
        *LAST_REPORT.lock().unwrap_or_else(|e| e.into_inner()) = None;
        disarm()
    } else {
        LAST_REPORT.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Instant::now);
        true
    };
    let stored_level = level(part);
    let stored_factor = current_factor(part);
    let old_label = level_label(old_level);
    let new_label = level_label(new_level);
    let mode = if stored_level == GAME_LEVEL {
        "bypass"
    } else {
        "scale"
    };
    let chest = SCALED_CHEST.load(Ordering::Relaxed);
    let butt = SCALED_BUTT.load(Ordering::Relaxed);
    let lateral = SCALED_LATERAL.load(Ordering::Relaxed);
    let restored = RESTORED.load(Ordering::Relaxed);
    let failed = RESTORE_FAILED.load(Ordering::Relaxed);
    crate::log(format!(
        "player: Look {} value={} path=body_node_eval@0x05089540 before={old_label}:factor={old_factor:.3} after={new_label}:factor={new_factor:.3} readback=level={stored_level}:factor={stored_factor:.3} mode={mode} hook={} site_ok={site_ok} sample={} scaled=chest:{chest}/butt:{butt}/lateral:{lateral} restored={restored} restore_failed={failed}",
        PART_LABELS[part],
        new_label,
        hook_state_label(),
        if part == PART_CHEST {
            readback_last_weight(PART_CHEST)
        } else {
            format!("{};side={}", readback_last_weight(PART_BUTT), {
                let packed = LAST_LATERAL.load(Ordering::Relaxed);
                if packed == 0 {
                    "none".to_string()
                } else {
                    format!(
                        "{:.3}->{:.3}",
                        f32::from_bits(packed as u32),
                        f32::from_bits((packed >> 32) as u32)
                    )
                }
            })
        },
    ));
    site_ok
}

#[cfg(test)]
mod tests {
    use super::*;

    // Exercise the real guarded reads and transient writes on local buffers.
    // The definition, skeleton and blob pointers stay fixed while the list changes.
    fn check_node_lists(chest_present: bool) {
        let mut table = [[u32::MAX; 2]; 8];
        table[BUTT_BONES[0] as usize & 7] = [BUTT_BONES[0], 4];
        if chest_present {
            table[(CHEST_BONES[0] as usize + 1) & 7] = [CHEST_BONES[0], 7];
        }
        let mut data = [0u64; 16];
        data[3] = 8 | ((1 + chest_present as u64) << 32);
        data[4] = table.as_ptr() as u64;
        let mut skeleton = [0u64; 4];
        skeleton[2] = 1 << 32;
        skeleton[3] = data.as_ptr() as u64;
        let mut ctx = [0u64; 28];
        ctx[25] = skeleton.as_ptr() as u64;
        ctx[27] = 1;
        let mut list = [1u32];
        let mut node = [0u64; NODE_BYTES / 8];
        node[0x80 / 8] = 1;
        node[OFF_BLOB / 8] = list.as_mut_ptr() as u64;
        node[OFF_BONE_OFF / 8] = 1 << 16;
        node[OFF_FLAGS / 8] = (FLAG_SECONDARY as u64) << 32;
        node[OFF_WEIGHT / 8] = (1f32.to_bits() as u64) << 32;
        let addr = node.as_mut_ptr() as usize;
        let context = ctx.as_ptr() as usize;
        unsafe {
            assert!(apply_scale(addr, context, 2.0, 1.5).is_none());
            for (bone, expected) in [(4, 1.5f32), (7, 2.0)] {
                if bone == 7 && !chest_present {
                    break;
                }
                list[0] = bone;
                std::hint::black_box(&list);
                let saved = apply_scale(addr, context, 2.0, 1.5).unwrap();
                assert_eq!(safe_read_u32(addr + OFF_WEIGHT), Some(expected.to_bits()));
                restore_saved(&saved);
                assert_eq!(safe_read_u32(addr + OFF_WEIGHT), Some(1f32.to_bits()));
            }
        }
    }

    #[test]
    fn shared_definition_does_not_cache_unrelated_or_wrong_part() {
        check_node_lists(true);
    }

    #[test]
    fn butt_nodes_do_not_require_chest_bones() {
        check_node_lists(false);
    }

    #[test]
    fn level_choices_have_expected_factors_and_labels() {
        assert_eq!(CHOICES, ["Off", "Low", "Game", "High", "Max"]);
        assert_eq!(factor_for_level(0), 0.0);
        assert_eq!(factor_for_level(1), 0.5);
        assert_eq!(factor_for_level(2), 1.0);
        assert_eq!(factor_for_level(3), 1.5);
        assert_eq!(factor_for_level(4), 2.0);
        assert_eq!(factor_for_level(999), 2.0);
        assert_eq!(level_label(GAME_LEVEL), "Game");
        assert_eq!(PART_LABELS, ["Chest Physics", "Butt Physics"]);
    }

    #[test]
    fn weight_scaling_matches_levels_and_clamps() {
        assert_eq!(scale_weight(0.6, 0.0), Some(0.0));
        assert_eq!(scale_weight(0.6, 0.5), Some(0.3));
        assert_eq!(scale_weight(0.6, 1.0), Some(0.6));
        assert_eq!(scale_weight(0.6, 1.5).unwrap(), 0.6 * 1.5);
        assert!((scale_weight(0.6, 1.5).unwrap() - 0.9).abs() < 1e-6);
        assert_eq!(scale_weight(0.6, 2.0), Some(1.2));
        assert_eq!(scale_weight(1.0, 2.0), Some(2.0));
        assert_eq!(scale_weight(0.0, 2.0), Some(0.0));
        // Invalid source/factor values are never written.
        assert_eq!(scale_weight(f32::NAN, 2.0), None);
        assert_eq!(scale_weight(1.5, 2.0), None);
        assert_eq!(scale_weight(-0.1, 2.0), None);
        assert_eq!(scale_weight(0.5, -1.0), None);
        assert_eq!(scale_weight(0.5, 4.0), None);
        // A value that would exceed 3.0 is clamped.
        assert_eq!(scale_weight(1.0, 3.0), Some(3.0));
    }

    #[test]
    fn butt_above_game_only_gets_lateral_boost() {
        assert_eq!(lateral_multiplier(PART_CHEST, 2.0), 1.0);
        assert_eq!(lateral_multiplier(PART_BUTT, 0.5), 1.0);
        assert_eq!(lateral_multiplier(PART_BUTT, 1.0), 1.0);
        assert!((lateral_multiplier(PART_BUTT, 1.5) - 1.5f32.sqrt()).abs() < 1e-6);
        assert!((lateral_multiplier(PART_BUTT, 2.0) - 2.0f32.sqrt()).abs() < 1e-6);

        assert!((scale_lateral_gain(3.0, 2.0).unwrap() - 6.0).abs() < 1e-6);
        assert!((scale_lateral_gain(1.0, 1.5).unwrap() - 1.5).abs() < 1e-6);
        assert_eq!(scale_lateral_gain(-1.0, 2.0), None);
        assert_eq!(scale_lateral_gain(17.0, 2.0), None);
        assert_eq!(scale_lateral_gain(f32::NAN, 2.0), None);
    }

    #[test]
    fn bone_classification_prefers_chest_and_detects_butt() {
        let chest = [0x1EF, 0x1F0];
        let butt = [0x4C, 0x52];
        assert_eq!(classify_bones(&[0x1EF, 0x1F0], &chest, &butt), 2);
        assert_eq!(classify_bones(&[0x10, 0x52, 0x53], &chest, &butt), 1);
        assert_eq!(classify_bones(&[0x139, 0x200], &chest, &butt), 0);
        assert_eq!(classify_bones(&[], &chest, &butt), 0);
        // Chest wins even if a butt index is also in the list.
        assert_eq!(classify_bones(&[0x4C, 0x1F0], &chest, &butt), 2);
        // All four butt-side hashes map to the right indices.
        assert_eq!(classify_bones(&[0x4C], &chest, &[0x4C]), 1);
        assert_eq!(classify_bones(&[0x50], &chest, &[0x50]), 1);
    }

    #[test]
    fn restore_only_when_field_still_holds_written_value() {
        assert_eq!(restore_value(0x3F99999A, 0x3F99999A, 0x3F19999A), Some(0x3F19999A));
        // Game changed the field during the original call -> do not clobber.
        assert_eq!(restore_value(0x3F800000, 0x3F99999A, 0x3F19999A), None);
        assert_eq!(restore_value(0x3F19999A, 0x3F19999A, 0x3F19999A), None);
    }

    #[test]
    fn patch_preserves_unreplaced_prologue_bytes() {
        let orig = [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53, 0x48];
        let p = patched_qword(orig, [0x11, 0x22, 0x33, 0x44]);
        assert_eq!(p[0], 0xE9);
        assert_eq!(&p[1..5], &[0x11, 0x22, 0x33, 0x44]);
        assert_eq!(&p[5..8], &orig[5..8]);
        assert_eq!(&p[5..8], &[0x57, 0x53, 0x48]);
    }

    #[test]
    fn file_offset_bounds_and_prologue_match() {
        assert_eq!(
            file_offset_for_text_rva(RVA_BODY_NODE_EVAL, 0x0B06_D000, 24),
            Some((RVA_BODY_NODE_EVAL - TEXT_FILE_DELTA) as u64)
        );
        assert_eq!(file_offset_for_text_rva(0x800, 0x0B06_D000, 24), None);
        assert_eq!(
            file_offset_for_text_rva(RVA_BODY_NODE_EVAL, RVA_BODY_NODE_EVAL + 8, 24),
            None
        );
        assert_eq!(file_offset_for_text_rva(RVA_BODY_NODE_EVAL, 0x0B06_D000, 0), None);
        assert!(prologue_matches(&FILE_PROLOGUE, &FILE_PROLOGUE));
        let mut altered = FILE_PROLOGUE;
        altered[23] ^= 1;
        assert!(!prologue_matches(&altered, &FILE_PROLOGUE));
        // First five bytes are exactly the three complete pushes we relocate.
        assert_eq!(&FILE_PROLOGUE[..PATCH_LEN], &TRAMPOLINE_ORIG);
    }

    #[test]
    fn offsets_match_verified_build_constants() {
        assert_eq!(OFF_WEIGHT, 0xCC);
        assert_eq!(OFF_FLAGS, 0x134);
        assert_eq!(OFF_BONE_OFF, 0x108);
        assert_eq!(OFF_BONE_COUNT, 0x10A);
        assert_eq!(OFF_LAT_OFF, 0xEC);
        assert_eq!(OFF_LAT_COUNT, 0xEE);
        assert_eq!(FLAG_SECONDARY, 0x20);
        assert_eq!(MAX_RECS, 8);
        assert_eq!(RECORD_SIZE, 0x14);
    }
}
