//! Live shape parameters and story-only attribute ranks.
//! Store layout, control IDs and native hashes were verified against the
//! shipped build; see research/BODYSHAPE.md for provenance and limits.
use crate::player::{CHAR_HASH_JASON, CHAR_HASH_LUCIA, safe_read, safe_read_bytes};
use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs::File,
    os::windows::{ffi::OsStringExt, fs::FileExt},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
use windows::Win32::{Foundation::HMODULE, System::LibraryLoader::GetModuleFileNameW};

const TEXT_RVA_START: usize = 4096;
const TEXT_FILE_DELTA: usize = 0xc00;
const RESOLVE: usize = 0x0526e340;
const ENTITY: usize = 0x04d9fa40;
const SET: usize = 0x04f95310;
const CHARACTER: u64 = 0xe14d40f7f7b2b95d;
const RECORD: u64 = 0x9a7c26aeb0891c98;
const OWNER: u64 = 0x9351e011ce38f58e;
const RANK_GET: u64 = 0xd6fb_f21f_5b37_1dc1;
const RANK_SET: u64 = 0xa2b8_2b1a_a25e_d1fd;
static BASE: AtomicUsize = AtomicUsize::new(0);
static RANKS_AVAILABLE: AtomicBool = AtomicBool::new(false);
static STORY_PED: AtomicUsize = AtomicUsize::new(0);

pub const CONTROL_COUNT: usize = 36;
pub const REGION_COUNT: usize = 6;
pub const RANK_COUNT: usize = 4;
pub const RANK_MAX: i32 = 10;

pub const KIND_SHAPE: u8 = 0;
pub const KIND_FAT: u8 = 1;
pub const KIND_MUSCLE: u8 = 2;

pub const REGION_NAMES: [&str; REGION_COUNT] = [
    "Chest",
    "Belly & Waist",
    "Hips & Butt",
    "Legs",
    "Arms & Shoulders",
    "Back & Neck",
];

/// One body parameter. `more` is the positive channel; a non-zero `less`
/// adds the negative channel. `kind` is 0 shape, 1 fat, 2 muscle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Control {
    pub key: &'static str,
    pub label: &'static str,
    pub group: usize,
    pub more: u32,
    pub less: u32,
    pub kind: u8,
}

// Table facts only; ordering matches the four region pages and kind groupings.
pub const CONTROLS: [Control; CONTROL_COUNT] = [
    Control { key: "chest_fat", label: "Chest Fat", group: 0, more: 0xfbc18785, less: 0x47164eb7, kind: 1 },
    Control { key: "chest_muscle", label: "Chest Muscle", group: 0, more: 0xf8ca1901, less: 0, kind: 2 },
    Control { key: "breast_size", label: "Breast Size", group: 0, more: 0x377b0101, less: 0x48f90678, kind: 0 },
    Control { key: "breast_height", label: "Breast Height", group: 0, more: 0xf9bc636e, less: 0x12b6dd5f, kind: 0 },
    Control { key: "breast_spacing", label: "Breast Spacing", group: 0, more: 0xb3e7142f, less: 0x36c800c8, kind: 0 },
    Control { key: "breast_round", label: "Breast Roundness", group: 0, more: 0x8a7d0c78, less: 0xb2efcb7f, kind: 0 },
    Control { key: "cleavage", label: "Cleavage", group: 0, more: 0xf9dc7b4c, less: 0xc7717edf, kind: 0 },
    Control { key: "chest_height", label: "Chest Height", group: 0, more: 0xa064c82b, less: 0x9b89a2b0, kind: 0 },
    Control { key: "belly_fat", label: "Belly Fat", group: 1, more: 0xefc858c0, less: 0x74a5940e, kind: 1 },
    Control { key: "belly_muscle", label: "Belly Muscle", group: 1, more: 0x860a629a, less: 0, kind: 2 },
    Control { key: "belly_round", label: "Belly Roundness", group: 1, more: 0xa1aede2a, less: 0, kind: 0 },
    Control { key: "love_handles", label: "Love Handles", group: 1, more: 0xb0c81e7f, less: 0x9ffec641, kind: 1 },
    Control { key: "love_handles_muscle", label: "Love Handles Muscle", group: 1, more: 0x3f088cd7, less: 0, kind: 2 },
    Control { key: "hip_fat", label: "Hip Fat", group: 2, more: 0x0978bf99, less: 0x596b89f1, kind: 1 },
    Control { key: "hip_muscle", label: "Hip Muscle", group: 2, more: 0xfc1aaed3, less: 0, kind: 2 },
    Control { key: "hip_width", label: "Hip Width", group: 2, more: 0x6c83d62b, less: 0, kind: 0 },
    Control { key: "hip_height", label: "Hip Height", group: 2, more: 0xa64a2b22, less: 0xee16a69c, kind: 0 },
    Control { key: "butt_fat", label: "Butt Fat", group: 2, more: 0xb65f7951, less: 0x1d70bfc2, kind: 1 },
    Control { key: "butt_muscle", label: "Butt Muscle", group: 2, more: 0x2267feeb, less: 0, kind: 2 },
    Control { key: "butt_size", label: "Butt Size", group: 2, more: 0x5a502ae2, less: 0, kind: 0 },
    Control { key: "thigh_fat", label: "Thigh Fat", group: 3, more: 0x525a6395, less: 0x7636ca63, kind: 1 },
    Control { key: "thigh_muscle", label: "Thigh Muscle", group: 3, more: 0x9e37dc2e, less: 0, kind: 2 },
    Control { key: "calf_fat", label: "Calf Fat", group: 3, more: 0x4c92b04a, less: 0xb3925c52, kind: 1 },
    Control { key: "calf_muscle", label: "Calf Muscle", group: 3, more: 0x798aa11f, less: 0, kind: 2 },
    Control { key: "shoulder_fat", label: "Shoulder Fat", group: 4, more: 0x6d8264ca, less: 0xfb039566, kind: 1 },
    Control { key: "shoulder_muscle", label: "Shoulder Muscle", group: 4, more: 0xab82da7b, less: 0, kind: 2 },
    Control { key: "upper_arm_fat", label: "Upper Arm Fat", group: 4, more: 0xc8a41369, less: 0x5a7029e5, kind: 1 },
    Control { key: "upper_arm_muscle", label: "Upper Arm Muscle", group: 4, more: 0x37657a6b, less: 0, kind: 2 },
    Control { key: "biceps", label: "Biceps", group: 4, more: 0xc0fd5915, less: 0, kind: 2 },
    Control { key: "triceps", label: "Triceps", group: 4, more: 0xa981e727, less: 0, kind: 2 },
    Control { key: "forearm_fat", label: "Forearm Fat", group: 4, more: 0x7e5f130b, less: 0x49c5ac98, kind: 1 },
    Control { key: "forearm_muscle", label: "Forearm Muscle", group: 4, more: 0x33c4e1ea, less: 0, kind: 2 },
    Control { key: "back_fat", label: "Back Fat", group: 5, more: 0x722b3991, less: 0xe79422cf, kind: 1 },
    Control { key: "back_muscle", label: "Back Muscle", group: 5, more: 0x083e8443, less: 0, kind: 2 },
    Control { key: "neck_fat", label: "Neck Fat", group: 5, more: 0x334633c1, less: 0xefc4dbff, kind: 1 },
    Control { key: "neck_muscle", label: "Neck Muscle", group: 5, more: 0x97d111cf, less: 0, kind: 2 },
];

// Attribute ids (ePedAttribute): Strength, Stamina, Melee Stamina, Grit.
pub const RANK_ATTRS: [u32; RANK_COUNT] = [19, 1, 2, 20];
pub const RANK_LABELS: [&str; RANK_COUNT] = ["Strength", "Stamina", "Melee Stamina", "Grit"];

pub type Levels = [i16; CONTROL_COUNT];
type Result<T> = std::result::Result<T, &'static str>;
type Values = BTreeMap<u32, f32>;

fn file_offset_for_text_rva(rva: usize, image_size: usize, len: usize) -> Option<u64> {
    if rva < TEXT_RVA_START || rva.checked_add(len).is_none_or(|end| end > image_size) {
        return None;
    }
    Some((rva - TEXT_FILE_DELTA) as u64)
}

fn fingerprint_matches(actual: &[u8], expected: &[u8]) -> bool {
    actual.len() == expected.len() && actual == expected
}

/// Verifies a `.text` RVA against the mapped module's backing file on disk.
/// Never hashes or reads live executable code in memory.
unsafe fn verify_file_sig(base: usize, image_size: usize, rva: usize, expected: &[u8]) -> bool {
    let Some(file_off) = file_offset_for_text_rva(rva, image_size, expected.len()) else {
        return false;
    };
    let mut path = [0u16; 4096];
    let len = GetModuleFileNameW(Some(HMODULE(base as _)), &mut path) as usize;
    if len == 0 || len >= path.len() {
        return false;
    }
    let Ok(file) = File::open(OsString::from_wide(&path[..len])) else {
        return false;
    };
    let mut bytes = vec![0u8; expected.len()];
    file.seek_read(&mut bytes, file_off).ok() == Some(expected.len())
        && fingerprint_matches(&bytes, expected)
}

pub unsafe fn init(base: usize, size: usize, ready: bool, mut exists: impl FnMut(u64) -> bool) {
    crate::body_pose::init(base, size);
    let rank_api = ready && exists(RANK_GET) && exists(RANK_SET);
    RANKS_AVAILABLE.store(rank_api, Ordering::Release);
    crate::log(format!(
        "player: Body Shape ranks available={rank_api} path=ATTRIBUTE/0x{RANK_GET:016X}+0x{RANK_SET:016X}"
    ));
    let reason = if !ready || ![CHARACTER, RECORD, OWNER].into_iter().all(&mut exists) {
        "perschar natives missing"
    } else if size != 0xb06d000
        || !verify_file_sig(
            base,
            size,
            RESOLVE,
            &[
                0x56, 0x48, 0x83, 0xec, 0x20, 0xe8, 0x86, 0x8f, 0x1c, 0xfb, 0x48, 0x85, 0xc0, 0x74,
                0x1e, 0x48,
            ],
        )
        || !verify_file_sig(
            base,
            size,
            ENTITY,
            &[
                0x48, 0x83, 0xec, 0x28, 0xe8, 0x17, 0, 0, 0, 0x48, 0x85, 0xc0, 0x74, 9, 0x48, 0x8b,
            ],
        )
        || !verify_file_sig(
            base,
            size,
            SET,
            &[
                0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83,
                0xec, 0x58,
            ],
        )
    {
        "file signature or image size mismatch"
    } else {
        BASE.store(base, Ordering::Release);
        return;
    };
    crate::log(format!("player: Body Shape unavailable reason={reason}"));
}

fn own_control_id(id: u32) -> bool {
    id != 0
        && CONTROLS
            .iter()
            .any(|c| c.more == id || (c.less != 0 && c.less == id))
}

fn plausible_ptr(p: usize) -> bool {
    p >= 0x10000 && p < 0x0000_8000_0000_0000 && (p & 0x7) == 0
}

fn read<T: Copy>(a: usize) -> Result<T> {
    unsafe { safe_read(a) }.ok_or("unreadable field")
}
fn ptr(a: usize) -> Result<usize> {
    let p = read(a)?;
    plausible_ptr(p).then_some(p).ok_or("invalid pointer")
}
fn component(object: usize, index: u8) -> Result<usize> {
    if index == 255 {
        return Err("component type missing");
    }
    let slots: [u8; 6] = read(object + 24 + index as usize * 6)?;
    let slot = slots
        .into_iter()
        .find(|&v| v != 30)
        .ok_or("component absent")?;
    ptr(object + 160 + 8 * slot as usize)
}
fn store(base: usize, ped: usize, id: u32) -> Result<usize> {
    if read::<u32>(ped + 0x9c)? != id {
        return Err("ped changed");
    }
    let lookup: unsafe extern "system" fn(u32) -> usize =
        unsafe { std::mem::transmute(base + ENTITY) };
    let entity = unsafe { lookup(id) };
    if !plausible_ptr(entity) {
        return Err("no entity");
    }
    let owner = ptr(component(entity, read(base + 0xabc3b18)?)? + 8)?;
    let pool = ptr(component(owner, read(base + 0x99a9fe8)?)? + 24)?;
    let kind: u8 = read(base + 0xa95df30)?;
    if kind == 255 {
        return Err("no parameter type");
    }
    let slot: u8 = read(pool + 192 + kind as usize)?;
    if slot == 255 {
        return Err("no parameter slot");
    }
    let s = ptr(pool + 16 + slot as usize * 8)?;
    if read::<u8>(s + 0xe8)? != 1 {
        return Err("store inactive");
    }
    if read::<u8>(s + 0xe9)? == 1 {
        ptr(ptr(s + 0x70)?)?;
    }
    Ok(s)
}
fn parse(bytes: &[u8]) -> Result<BTreeMap<u32, usize>> {
    let mut slots = BTreeMap::new();
    for row in bytes.chunks_exact(12) {
        if row[4..8] != 0x2deefaddu32.to_le_bytes() {
            continue;
        }
        let key = u32::from_le_bytes(row[..4].try_into().unwrap());
        if !own_control_id(key) {
            continue;
        }
        let index = u16::from_le_bytes([row[10], row[11]]);
        if index == u16::MAX || slots.insert(key, index as usize).is_some() {
            return Err("invalid control table");
        }
    }
    if slots.is_empty() {
        return Err("no body controls");
    }
    Ok(slots)
}
fn slots(s: usize) -> Result<BTreeMap<u32, usize>> {
    let n = read::<u32>(s + 80)? as usize;
    if !(1..=50000).contains(&n) {
        return Err("invalid table size");
    }
    let mut buf = vec![0; n * 12];
    if !unsafe { safe_read_bytes(ptr(s + 32)?, &mut buf) } {
        return Err("table read failed");
    }
    parse(&buf)
}
fn value(s: usize, index: usize) -> Result<f32> {
    let v: f32 = read(ptr(s + 104)? + index * 4)?;
    (-0.5..=1.5)
        .contains(&v)
        .then_some(v)
        .ok_or("invalid parameter")
}

/// Per-control offset bounds: muscle may drop to -40, other controls to -100;
/// all reach +100. This keeps the original six INI keys' ranges unchanged.
pub fn bounds(index: usize) -> (i16, i16) {
    if CONTROLS.get(index).is_some_and(|c| c.kind == KIND_MUSCLE) {
        (-40, 100)
    } else {
        (-100, 100)
    }
}
pub fn bounded_kind(kind: u8, level: i16) -> i16 {
    level.clamp(if kind == KIND_MUSCLE { -40 } else { -100 }, 100)
}
pub fn bounded(index: usize, level: i16) -> i16 {
    let (lo, hi) = bounds(index);
    level.clamp(lo, hi)
}
pub fn clamp_levels(levels: Levels) -> Levels {
    std::array::from_fn(|i| bounded(i, levels[i]))
}

/// Average offset for all fat/muscle controls in a region (None = all regions).
pub fn average_level(levels: &Levels, region: Option<usize>, kind: u8) -> Option<f64> {
    let mut sum = 0i32;
    let mut count = 0i32;
    for (i, control) in CONTROLS.iter().enumerate() {
        if control.kind == kind && region.is_none_or(|g| control.group == g) {
            sum += i32::from(levels[i]);
            count += 1;
        }
    }
    (count > 0).then(|| f64::from(sum) / f64::from(count))
}
pub fn macro_level(levels: &Levels, kind: u8) -> Option<f64> {
    average_level(levels, None, kind)
}
pub fn region_level(levels: &Levels, region: usize, kind: u8) -> Option<f64> {
    (region < REGION_COUNT)
        .then(|| average_level(levels, Some(region), kind))
        .flatten()
}
pub fn controls_in_region(region: usize, kind: Option<u8>) -> Vec<usize> {
    CONTROLS
        .iter()
        .enumerate()
        .filter(|(_, c)| c.group == region && kind.is_none_or(|k| c.kind == k))
        .map(|(i, _)| i)
        .collect()
}
pub fn set_kind(levels: &mut Levels, kind: u8, amount: i16) {
    for (i, c) in CONTROLS.iter().enumerate() {
        if c.kind == kind {
            levels[i] = bounded(i, amount);
        }
    }
}
pub fn set_region(levels: &mut Levels, region: usize, kind: u8, amount: i16) {
    for (i, c) in CONTROLS.iter().enumerate() {
        if c.group == region && c.kind == kind {
            levels[i] = bounded(i, amount);
        }
    }
}

/// Independent random body preset: safe ranges, 5% snapped, deterministic for a seed.
pub fn random_levels(seed: u64) -> Levels {
    let mut state = seed ^ 0x9e37_79b9_7f4a_7c15;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let unit = |raw: u64| (raw % 10001) as f32 / 10000.0;
    let rnd = |lo: f32, hi: f32, next: &mut dyn FnMut() -> u64| lo + (hi - lo) * unit(next());
    let snap = |v: f32| (v / 5.0).round() as i16 * 5;
    let fat_base = rnd(-45.0, 70.0, &mut next);
    let muscle_base = rnd(-10.0, 60.0, &mut next);
    let mut levels = [0i16; CONTROL_COUNT];
    for (i, c) in CONTROLS.iter().enumerate() {
        let value = match c.kind {
            KIND_FAT => snap(fat_base + rnd(-15.0, 15.0, &mut next)),
            KIND_MUSCLE => snap(muscle_base + rnd(-12.0, 12.0, &mut next)),
            _ if c.less != 0 => snap(rnd(-40.0, 45.0, &mut next)),
            _ => snap(rnd(-15.0, 50.0, &mut next)),
        };
        levels[i] = bounded(i, value);
    }
    levels
}

fn plan(levels: Levels, original: &Values) -> Values {
    let mut targets = Values::new();
    for (i, control) in CONTROLS.iter().enumerate() {
        let amount = levels[i];
        if amount == 0 {
            continue;
        }
        let Some(&v) = original.get(&control.more) else {
            continue;
        };
        let delta = amount as f32 / 100.;
        let add = if control.less != 0 && let Some(&other) = original.get(&control.less) {
            targets.insert(control.less, (other - delta.min(0.)).min(1.5));
            delta.max(0.)
        } else {
            delta
        };
        targets.insert(control.more, (v + add).clamp(-0.5, 1.5));
    }
    targets
}
// A frequently animated input must not suspend maintenance for the rest
// of the body. Permit another attempt in the next window, or immediately
// on an explicit Apply.
struct Repairs {
    start: Instant,
    count: usize,
}
impl Repairs {
    fn allow(&mut self, now: Instant) -> bool {
        if now.duration_since(self.start) >= Duration::from_secs(3) {
            self.start = now;
            self.count = 0;
        }
        if self.count >= 20 {
            return false;
        }
        self.count += 1;
        true
    }
}

#[derive(Default, Debug)]
struct Audit {
    writes: usize,
    checked: usize,
    sample: Option<(u32, f32, f32)>,
    deferred: usize,
}

fn sample_key(edited: Option<usize>, levels: Levels, desired: &Values) -> Option<u32> {
    let i = edited?;
    let control = CONTROLS.get(i)?;
    let key = if levels[i] < 0 && control.less != 0 && desired.contains_key(&control.less) {
        control.less
    } else {
        control.more
    };
    desired.contains_key(&key).then_some(key)
}

fn matches_target(got: f32, target: f32) -> bool {
    got == target
}

// Recheck the entire batch after the last setter. A later write can affect
// an earlier input, including a target that matched before the batch.
fn verify(
    desired: &Values,
    preferred: Option<u32>,
    audit: &mut Audit,
    mut get: impl FnMut(u32) -> Result<f32>,
) -> Result<()> {
    for (&key, &target) in desired {
        let actual = get(key)?;
        if !matches_target(actual, target) {
            audit.sample = Some((key, target, actual));
            return Err("target mismatch");
        }
        if preferred == Some(key) || audit.sample.is_none() {
            audit.sample = Some((key, target, actual));
        }
        audit.checked += 1;
    }
    Ok(())
}

#[derive(Default)]
struct Reports {
    last: Option<(String, Instant)>,
}
impl Reports {
    fn should_emit(&mut self, line: &str, now: Instant) -> bool {
        if self.last.as_ref().is_some_and(|(prev, t)| {
            prev == line && now.duration_since(*t) < Duration::from_secs(5)
        }) {
            return false;
        }
        self.last = Some((line.to_owned(), now));
        true
    }
}

struct Profile {
    levels: Levels,
    original: Values,
    held: Values,
    edited: Option<usize>,
    repairs: BTreeMap<u32, Repairs>,
}
impl Default for Profile {
    fn default() -> Self {
        Self {
            levels: [0; CONTROL_COUNT],
            original: Values::new(),
            held: Values::new(),
            edited: None,
            repairs: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
struct RankUndo {
    original: Option<i32>,
    last: Option<i32>,
}
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
struct RankBook {
    undo: [RankUndo; RANK_COUNT],
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RankOutcome {
    before: Option<i32>,
    readback: Option<i32>,
    changed: bool,
}
impl RankBook {
    fn adjust(
        &mut self,
        index: usize,
        value: i32,
        me: [u64; 2],
        call: &mut impl FnMut(u64, &[u64]) -> Option<[u64; 2]>,
    ) -> RankOutcome {
        if index >= RANK_COUNT {
            return RankOutcome { before: None, readback: None, changed: false };
        }
        let Some(before) = rank_read(call, me, index) else {
            return RankOutcome { before: None, readback: None, changed: false };
        };
        let mut value = value.clamp(0, RANK_MAX);
        if before == value {
            return RankOutcome { before: Some(before), readback: Some(before), changed: false };
        }
        let _ = rank_write(call, me, index, value);
        let Some(got) = rank_read(call, me, index) else {
            return RankOutcome { before: Some(before), readback: None, changed: true };
        };
        value = got;
        if got == before {
            return RankOutcome {
                before: Some(before),
                readback: Some(value),
                changed: false,
            };
        }
        let point = &mut self.undo[index];
        if point.last != Some(before) {
            point.original = Some(before);
        }
        point.last = Some(got);
        if point.original == Some(got) {
            *point = RankUndo::default();
        }
        RankOutcome {
            before: Some(before),
            readback: Some(value),
            changed: true,
        }
    }
    fn restore(
        &mut self,
        me: [u64; 2],
        call: &mut impl FnMut(u64, &[u64]) -> Option<[u64; 2]>,
    ) -> bool {
        let mut skipped = false;
        for index in 0..RANK_COUNT {
            let point = self.undo[index];
            let Some(original) = point.original else {
                continue;
            };
            // Never erase unrelated progress (mission, training or another save).
            if rank_read(call, me, index) != point.last {
                skipped = true;
                self.undo[index] = RankUndo::default();
                continue;
            }
            let _ = rank_write(call, me, index, original);
            if rank_read(call, me, index) == Some(original) {
                self.undo[index] = RankUndo::default();
            } else {
                skipped = true;
            }
        }
        skipped
    }
}
fn rank_read(
    call: &mut impl FnMut(u64, &[u64]) -> Option<[u64; 2]>,
    me: [u64; 2],
    index: usize,
) -> Option<i32> {
    let attr = *RANK_ATTRS.get(index)?;
    let out = call(RANK_GET, &[me[0], me[1], u64::from(attr)])?;
    let v = out[0] as u32 as i32;
    (0..=RANK_MAX).contains(&v).then_some(v)
}
fn rank_write(
    call: &mut impl FnMut(u64, &[u64]) -> Option<[u64; 2]>,
    me: [u64; 2],
    index: usize,
    value: i32,
) -> bool {
    let Some(&attr) = RANK_ATTRS.get(index) else {
        return false;
    };
    call(RANK_SET, &[me[0], me[1], u64::from(attr), value as u64]).is_some()
}

#[derive(Default)]
struct RankSlot {
    owner: Option<(usize, u32)>,
    book: RankBook,
}

#[derive(Default)]
struct Custom {
    ped: Option<(&'static str, usize, u32)>,
    store: Option<usize>,
    profile: Profile,
    logged: bool,
    ready: bool,
}

impl Custom {
    fn select(&mut self, ped: Option<(&'static str, usize, u32)>) -> bool {
        if self.ped == ped {
            return false;
        }
        *self = Self { ped, ..Default::default() };
        true
    }

    fn bind(&mut self, store: usize) {
        if self.store != Some(store) {
            self.store = Some(store);
            self.profile = Profile::default();
        }
    }
}

#[derive(Default)]
struct Runtime {
    custom: Custom,
    profiles: [Profile; 2],
    ranks: [RankSlot; 2],
    last: Option<(usize, usize, usize)>,
    next: Option<Instant>,
    status: String,
    reports: Reports,
    throttled: bool,
}

#[derive(Clone, Copy)]
pub struct UiSnapshot {
    pub levels: Levels,
    pub enabled: [bool; CONTROL_COUNT],
    pub ranks: [Option<i32>; RANK_COUNT],
    pub rank_who: Option<u32>,
    pub ranks_available: bool,
    edited: Option<usize>,
    owner: Option<(usize, u32, u32)>,
    pub(crate) custom_store: Option<usize>,
}
impl Default for UiSnapshot {
    fn default() -> Self {
        Self {
            levels: [0; CONTROL_COUNT],
            enabled: [false; CONTROL_COUNT],
            ranks: [None; RANK_COUNT],
            rank_who: None,
            ranks_available: false,
            edited: None,
            owner: None,
            custom_store: None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct RankRequest {
    who: u32,
    index: usize,
    value: i32,
}

#[derive(Default)]
struct Shared {
    custom: bool,
    unavailable_until: Option<Instant>,
    ui: UiSnapshot,
    pending: Option<&'static str>,
    /// Persisted slider levels waiting for the story ped to be ready; applied
    /// once by tick(), cleared on success, and never dropped by clear_ped().
    restore: Option<Levels>,
    rank_adjust: Option<RankRequest>,
    rank_restore: Option<u32>,
}
static UI: Mutex<Shared> = Mutex::new(Shared {
    custom: false,
    unavailable_until: None,
    ui: UiSnapshot {
        levels: [0; CONTROL_COUNT],
        enabled: [false; CONTROL_COUNT],
        ranks: [None; RANK_COUNT],
        rank_who: None,
        ranks_available: false,
        edited: None,
        owner: None,
        custom_store: None,
    },
    pending: None,
    restore: None,
    rank_adjust: None,
    rank_restore: None,
});
static STATE: std::sync::LazyLock<Mutex<Runtime>> = std::sync::LazyLock::new(Default::default);

impl Shared {
    fn cancel_story_restore(&mut self) {
        if !self.custom {
            self.restore = None;
        }
    }

    fn switch(&mut self, custom: bool) {
        *self = Self { custom, restore: self.restore, ..Default::default() };
    }
}

pub fn session_only() -> bool {
    crate::tabs::player::model_changer::suppress_protagonist_hooks()
        || UI.lock().unwrap().custom
}

pub fn suspend() {
    STORY_PED.store(0, Ordering::Release);
    crate::body_pose::clear_ped();
    let mut state = STATE.lock().unwrap();
    state.next = None;
    let mut shared = UI.lock().unwrap();
    let custom = shared.custom;
    shared.switch(custom);
}

pub fn unavailable_notice() -> bool {
    UI.lock().unwrap().unavailable_until.is_some_and(|t| Instant::now() < t)
}

pub fn ui_snapshot() -> UiSnapshot {
    UI.lock().unwrap().ui
}

/// Queues persisted Body Shape levels from ModMenu.ini. They are applied by
/// tick() only after the story ped and its controls are available.
pub fn restore_persisted(levels: Levels) -> bool {
    let mut shared = UI.lock().unwrap();
    let clamped = clamp_levels(levels);
    shared.restore = Some(clamped);
    if shared.custom { return true; }
    shared.ui.levels = clamped;
    shared.ui.edited = None;
    true
}
/// Drops a queued persisted restore (Reset to Defaults drives its own restore).
pub fn clear_persisted_restore() {
    UI.lock().unwrap().cancel_story_restore();
}
pub fn request_levels(levels: Levels) -> bool {
    let mut shared = UI.lock().unwrap();
    if shared.ui.owner.is_none() {
        return false;
    }
    shared.cancel_story_restore();
    shared.ui.levels = clamp_levels(levels);
    shared.ui.edited = None;
    shared.pending = Some("apply");
    true
}
pub fn request_control(index: usize, level: i16) -> bool {
    let mut shared = UI.lock().unwrap();
    if shared.ui.owner.is_none() || !shared.ui.enabled.get(index).copied().unwrap_or(false) {
        return false;
    }
    shared.cancel_story_restore();
    shared.ui.levels[index] = bounded(index, level);
    shared.ui.edited = Some(index);
    shared.pending = Some("apply");
    true
}
pub fn request_kind(kind: u8, level: i16) -> bool {
    let mut shared = UI.lock().unwrap();
    if shared.ui.owner.is_none()
        || !CONTROLS
            .iter()
            .enumerate()
            .any(|(i, c)| c.kind == kind && shared.ui.enabled[i])
    {
        return false;
    }
    shared.cancel_story_restore();
    set_kind(&mut shared.ui.levels, kind, level);
    shared.ui.edited = CONTROLS
        .iter()
        .enumerate()
        .find_map(|(i, c)| (c.kind == kind && shared.ui.enabled[i]).then_some(i))
        .or_else(|| CONTROLS.iter().position(|c| c.kind == kind));
    shared.pending = Some("apply");
    true
}
pub fn request_region(region: usize, kind: u8, level: i16) -> bool {
    let mut shared = UI.lock().unwrap();
    if shared.ui.owner.is_none()
        || !CONTROLS
            .iter()
            .enumerate()
            .any(|(i, c)| c.group == region && c.kind == kind && shared.ui.enabled[i])
    {
        return false;
    }
    shared.cancel_story_restore();
    set_region(&mut shared.ui.levels, region, kind, level);
    shared.ui.edited = CONTROLS.iter().enumerate().find_map(|(i, c)| {
        (c.group == region && c.kind == kind && shared.ui.enabled[i]).then_some(i)
    });
    shared.pending = Some("apply");
    true
}
pub fn request_build(muscle: i16, fat: i16) -> bool {
    let mut shared = UI.lock().unwrap();
    if shared.ui.owner.is_none() {
        return false;
    }
    shared.cancel_story_restore();
    set_kind(&mut shared.ui.levels, KIND_MUSCLE, muscle);
    set_kind(&mut shared.ui.levels, KIND_FAT, fat);
    shared.ui.edited = None;
    shared.pending = Some("apply");
    true
}
pub fn request_apply() -> bool {
    let mut shared = UI.lock().unwrap();
    if shared.ui.owner.is_none() {
        return false;
    }
    shared.cancel_story_restore();
    shared.pending = Some("apply");
    true
}
pub fn request_restore() -> bool {
    let mut shared = UI.lock().unwrap();
    if shared.ui.owner.is_none() {
        return false;
    }
    shared.cancel_story_restore();
    shared.ui.levels = [0; CONTROL_COUNT];
    shared.ui.edited = None;
    shared.pending = Some("restore");
    true
}
pub fn request_rank(who: Option<u32>, index: usize, value: i32) -> bool {
    if !RANKS_AVAILABLE.load(Ordering::Acquire) || index >= RANK_COUNT {
        return false;
    }
    let Some(who) = who else { return false };
    let mut shared = UI.lock().unwrap();
    if shared.custom || shared.ui.ranks[index].is_none() {
        return false;
    }
    shared.rank_adjust = Some(RankRequest {
        who,
        index,
        value: value.clamp(0, RANK_MAX),
    });
    true
}
pub fn request_rank_restore(who: Option<u32>) -> bool {
    if !RANKS_AVAILABLE.load(Ordering::Acquire) {
        return false;
    }
    let Some(who) = who else { return false };
    let mut shared = UI.lock().unwrap();
    if shared.custom { return false; }
    shared.rank_restore = Some(who);
    true
}

pub fn story_ped() -> usize {
    STORY_PED.load(Ordering::Acquire)
}
pub fn clear_ped() {
    STATE.lock().unwrap().custom = Custom::default();
    STORY_PED.store(0, Ordering::Release);
    crate::body_pose::clear_ped();
    let mut shared = UI.lock().unwrap();
    let restore = shared.restore;
    let old = std::mem::replace(
        &mut *shared,
        Shared {
            restore,
            ..Default::default()
        },
    );
    drop(shared);
    if let Some(action) = old.pending {
        crate::log(report(
            action,
            old.ui.levels,
            Err("no player"),
            &Audit::default(),
        ))
    }
    if old.rank_adjust.is_some() || old.rank_restore.is_some() {
        crate::log(
            "player: Body Shape ranks action=skipped reason=no player result=failed".to_string(),
        );
    }
}
fn report(action: &str, levels: Levels, result: Result<()>, audit: &Audit) -> String {
    let status = match result {
        Ok(()) if audit.deferred > 0 => "deferred".to_owned(),
        Ok(()) if audit.checked == 0 => "unchanged".to_owned(),
        Ok(()) => "ok".to_owned(),
        Err(reason) => format!("failed reason={reason}"),
    };
    let sample = match audit.sample {
        Some((key, target, actual)) => {
            format!("control=0x{key:08X} target={target:.5} readback={actual:.5}")
        }
        None => "readback=none".to_owned(),
    };
    format!(
        "player: Body Shape action={action} levels={levels:?} path=ECS/0x4F95310 result={status} writes={} checked={} deferred={} {sample}",
        audit.writes, audit.checked, audit.deferred
    )
}
fn identify(me: [u64; 2], mut call: impl FnMut(u64, &[u64]) -> Option<[u64; 2]>) -> Result<u32> {
    let hash = call(CHARACTER, &me).ok_or("character query")?[0] as u32;
    if matches!(hash, CHAR_HASH_JASON | CHAR_HASH_LUCIA) {
        return Ok(hash);
    }
    if hash == 0 || hash == u32::MAX {
        for who in [CHAR_HASH_JASON, CHAR_HASH_LUCIA] {
            if let Some(record) = call(RECORD, &[who as u64])
                && record != [0; 2]
                && call(OWNER, &record) == Some(me)
            {
                return Ok(who);
            }
        }
    }
    Err("not a story ped")
}

fn enabled_controls(table: &BTreeMap<u32, usize>) -> [bool; CONTROL_COUNT] {
    std::array::from_fn(|i| table.contains_key(&CONTROLS[i].more))
}

fn sync(
    state: &mut Runtime,
    base: usize,
    ped: usize,
    id: u32,
    who: u32,
    command: Option<UiSnapshot>,
    restore: Option<Levels>,
    audit: &mut Audit,
) -> Result<UiSnapshot> {
    let custom = state.custom.ped.is_some();
    let owner = Some((ped, id, who));
    if let Some(c) = command
        && c.owner != owner
    {
        return Err("story ped changed");
    }
    let is_command = command.is_some() || restore.is_some();
    let found = store(base, ped, id);
    let mapping = found.and_then(slots);
    if let Some((model, _, _)) = state.custom.ped {
        if !state.custom.logged || (mapping.is_ok() && !state.custom.ready) {
            let rows = found.and_then(|s| read::<u32>(s + 80)).unwrap_or(0);
            let controls = mapping.as_ref().map_or(0, |t| enabled_controls(t).iter().filter(|&&b| b).count());
            let status = found.map_or_else(|e| e, |_| "ok");
            let result = mapping.as_ref().err().copied().unwrap_or("ok");
            crate::log(format!("player: Body Shape model={model} ped={id:#x} store={status} rows={rows} controls={controls} result={result}"));
            state.custom.logged = true;
            state.custom.ready = mapping.is_ok();
        }
        state.custom.bind(found?);
        if command.is_some_and(|c| c.custom_store != state.custom.store) {
            return Err("custom store changed");
        }
    }
    let s = found?;
    let table = mapping?;
    let index = usize::from(who == CHAR_HASH_LUCIA);
    // A story transition can reuse the same ped and parameter store. Release only
    // values that still match our last write before sampling the incoming lead.
    let set: unsafe extern "system" fn(usize, u32, f32) =
        unsafe { std::mem::transmute(base + SET) };
    if !custom && let Some((previous, object, old_store)) = state.last
        && previous != index
        && object == ped
        && old_store == s
    {
        let prior = &state.profiles[previous];
        for (&key, &target) in &prior.held {
            let Some(&slot) = table.get(&key) else {
                continue;
            };
            if (value(s, slot)? - target).abs() < 0.0001 && prior.original[&key] != target {
                if store(base, ped, id)? != s {
                    return Err("store changed on switch");
                }
                unsafe { set(s, key, prior.original[&key]) };
                if (value(s, slot)? - prior.original[&key]).abs() > 0.0001 {
                    return Err("switch readback mismatch");
                }
            }
        }
    }
    let profile = if custom {
        &mut state.custom.profile
    } else {
        state.last = Some((index, ped, s));
        &mut state.profiles[index]
    };
    let levels = restore
        .or_else(|| command.map(|c| c.levels))
        .unwrap_or(profile.levels);
    let enabled = enabled_controls(&table);
    if !enabled.contains(&true) {
        return Err("missing primary controls");
    }
    let ui = UiSnapshot {
        levels,
        edited: if restore.is_some() {
            None
        } else {
            command.map_or(profile.edited, |c| c.edited)
        },
        enabled,
        ranks: [None; RANK_COUNT],
        rank_who: None,
        ranks_available: RANKS_AVAILABLE.load(Ordering::Acquire),
        owner,
        custom_store: custom.then_some(s),
    };

    let mut before = Values::new();
    for (&key, &slot) in &table {
        let v = value(s, slot)?;
        before.insert(key, v);
        if custom {
            profile.original.entry(key).or_insert(v);
        } else if !profile.held.contains_key(&key) {
            profile.original.insert(key, v);
        }
    }
    if !is_command && profile.held.is_empty() {
        return Ok(ui);
    }
    let mut desired = plan(levels, &profile.original);
    let held = desired.clone();
    for key in profile.held.keys() {
        desired.entry(*key).or_insert(profile.original[key]);
    }
    if desired.keys().any(|k| !table.contains_key(k)) {
        return Err("control disappeared");
    }
    let preferred = sample_key(ui.edited, levels, &desired);
    if is_command {
        profile.repairs.clear();
    } else {
        let now = Instant::now();
        desired.retain(|key, target| {
            if matches_target(before[key], *target) {
                return true;
            }
            let allowed = profile
                .repairs
                .entry(*key)
                .or_insert(Repairs {
                    start: now,
                    count: 0,
                })
                .allow(now);
            if !allowed {
                audit.deferred += 1;
                audit.sample = Some((*key, *target, before[key]));
            }
            allowed
        });
    }
    let writes: Vec<_> = desired
        .iter()
        .filter(|(k, v)| !matches_target(before[*k], **v))
        .collect();
    if !is_command && writes.is_empty() {
        return Ok(ui);
    }
    let transaction = (|| {
        for &(&key, &target) in &writes {
            if store(base, ped, id)? != s {
                return Err("store changed");
            }
            unsafe { set(s, key, target) };
            audit.writes += 1;
            let got = value(s, table[&key])?;
            if !matches_target(got, target) {
                audit.sample = Some((key, target, got));
                return Err("setter readback mismatch");
            }
        }
        if store(base, ped, id)? != s || slots(s)? != table {
            return Err("control mapping changed");
        }
        verify(&desired, preferred, audit, |key| value(s, table[&key]))
    })();
    if let Err(reason) = transaction {
        // Roll back only entries that were attempted while the mapping is still valid.
        if audit.writes > 0 && store(base, ped, id) == Ok(s) && slots(s).as_ref() == Ok(&table) {
            for &(&key, _) in writes[..audit.writes].iter().rev() {
                unsafe { set(s, key, before[&key]) }
            }
        }
        return Err(reason);
    }
    profile.levels = levels;
    profile.edited = ui.edited;
    profile.held = held;
    Ok(ui)
}

pub fn tick(
    me: [u64; 2],
    ped: Option<(usize, u32)>,
    model: Option<&'static str>,
    mut call: impl FnMut(u64, &[u64]) -> Option<[u64; 2]>,
) {
    let base = BASE.load(Ordering::Acquire);
    let custom = model.is_some();
    let ranks_ok = !custom && RANKS_AVAILABLE.load(Ordering::Acquire);
    if custom {
        STORY_PED.store(0, Ordering::Release);
        crate::body_pose::clear_ped();
    }
    if base == 0 && !ranks_ok {
        if custom { suspend(); }
        return;
    }
    let mut state = STATE.lock().unwrap();
    {
        let mut shared = UI.lock().unwrap();
        let key = model.zip(ped).map(|(model, (p, id))| (model, p, id));
        if state.custom.select(key) || shared.custom != custom {
            shared.switch(custom);
            state.next = None;
        }
        let rank_pending = shared.rank_adjust.is_some() || shared.rank_restore.is_some();
        if shared.pending.is_none() && !rank_pending && state.next.is_some_and(|t| Instant::now() < t)
        {
            return;
        }
    }
    let mut shared = UI.lock().unwrap();
    let action = shared.pending.take();
    let restore = if custom { None } else { shared.restore };
    let rank_req = shared.rank_adjust.take();
    let rank_restore = shared.rank_restore.take();
    let old = shared.ui;
    drop(shared);
    let first_probe = custom && !state.custom.logged;
    let mut audit = Audit::default();
    let mut used_restore = false;
    let who_result = if custom { Ok(0) } else { identify(me, |h, args| call(h, args)) };
    let mut shape_result: Option<Result<UiSnapshot>> = None;
    // Stays false: the saved shape must keep reaching both leads until an edit.
    let restore_applied = false;
    if base != 0 {
        shape_result = Some((|| {
            let (p, id) = ped.ok_or("local ped missing")?;
            let resolve: unsafe extern "system" fn(*const [u64; 2]) -> usize =
                unsafe { std::mem::transmute(base + RESOLVE) };
            if unsafe { resolve(&me) } != p {
                return Err("player handle mismatch");
            }
            let restore_levels = if action.is_none() {
                if let Some(levels) = restore {
                    used_restore = true;
                    Some(levels)
                } else {
                    None
                }
            } else {
                None
            };
            let who = match &who_result {
                Ok(w) => *w,
                Err(e) => return Err(*e),
            };
            sync(
                &mut state,
                base,
                p,
                id,
                who,
                action.map(|_| old),
                restore_levels,
                &mut audit,
            )
        })());
    }
    let shape_failed = shape_result.as_ref().is_some_and(|r| r.is_err());
    let report_result = shape_result
        .as_ref()
        .map(|r| r.as_ref().map(|_| ()).map_err(|e| *e));
    let restore_applied = restore_applied && shape_result.as_ref().is_some_and(|r| r.is_ok());
    let mut ui = match shape_result {
        Some(Ok(snapshot)) => snapshot,
        Some(Err(_)) if restore.is_some() => {
            let mut keep = old;
            keep.levels = restore.unwrap_or([0; CONTROL_COUNT]);
            keep
        }
        Some(Err(_)) => UiSnapshot::default(),
        None => old,
    };
    if base != 0 {
        let story_ped = match (ped, &who_result) {
            (Some((p, _)), Ok(_)) if !custom && shape_result.as_ref().is_some_and(|r| r.is_ok()) => p,
            _ => 0,
        };
        STORY_PED.store(story_ped, Ordering::Release);
    }

    // Attribute ranks: session-only, per-character guarded undo.
    let mut ranks_snapshot = [None; RANK_COUNT];
    let mut rank_who = None;
    let rank_ok_ped = ranks_ok && me[0] != 0 && ped.is_some() && who_result.is_ok();
    if rank_ok_ped {
        let who = *who_result.as_ref().unwrap();
        let (p, id) = ped.unwrap();
        let idx = usize::from(who == CHAR_HASH_LUCIA);
        let slot = &mut state.ranks[idx];
        let owner = (p, id);
        if slot.owner != Some(owner) {
            slot.owner = Some(owner);
            slot.book = RankBook::default();
        }
        let mut lines: Vec<(String, bool)> = Vec::new();
        if let Some(req_who) = rank_restore {
            if req_who == who {
                let skipped = slot.book.restore(me, &mut call);
                lines.push((
                    format!(
                        "player: Body Shape ranks action=restore who=0x{who:08X} skipped={skipped} result=ok"
                    ),
                    true,
                ));
            } else {
                lines.push((
                    format!(
                        "player: Body Shape ranks action=restore who=0x{req_who:08X} current=0x{who:08X} result=skipped"
                    ),
                    true,
                ));
            }
        }
        if let Some(req) = rank_req {
            if req.who == who {
                let outcome = slot.book.adjust(req.index, req.value, me, &mut call);
                lines.push((
                    format!(
                        "player: Body Shape ranks action=adjust who=0x{who:08X} index={} request={} before={:?} readback={:?} changed={} result={}",
                        req.index,
                        req.value,
                        outcome.before,
                        outcome.readback,
                        outcome.changed,
                        if outcome.before.is_none() || outcome.readback.is_none() {
                            "failed"
                        } else {
                            "ok"
                        }
                    ),
                    true,
                ));
            } else {
                let requested = req.who;
                lines.push((
                    format!(
                        "player: Body Shape ranks action=adjust who=0x{requested:08X} current=0x{who:08X} result=skipped"
                    ),
                    true,
                ));
            }
        }
        let now = Instant::now();
        for (line, _) in lines {
            if state.reports.should_emit(&line, now) {
                crate::log(line);
            }
        }
        ranks_snapshot = std::array::from_fn(|i| rank_read(&mut call, me, i));
        rank_who = Some(who);
    } else {
        if rank_req.is_some() || rank_restore.is_some() {
            let line = "player: Body Shape ranks action=skipped reason=unavailable result=failed".to_string();
            if state.reports.should_emit(&line, Instant::now()) {
                crate::log(line);
            }
        }
    }
    ui.ranks = ranks_snapshot;
    ui.rank_who = rank_who;
    ui.ranks_available = ranks_ok;

    let mut shared = UI.lock().unwrap();
    if first_probe && state.custom.logged && shape_failed {
        shared.unavailable_until = Some(Instant::now() + Duration::from_secs(3));
    }
    if shared.pending.is_none() {
        if shape_result.is_some() {
            shared.ui = ui;
            if restore_applied && shared.restore == restore {
                shared.cancel_story_restore();
            }
        } else {
            shared.ui.ranks = ui.ranks;
            shared.ui.rank_who = ui.rank_who;
            shared.ui.ranks_available = ui.ranks_available;
        }
        if shared.rank_adjust.is_none() && shared.rank_restore.is_none() {
            // keep snapshot fields merged above
        }
    } else if shape_result.is_some() {
        // A newer shape command arrived while this tick ran; keep its levels
        // and edited control, but ranks readbacks are still current.
        shared.ui.ranks = ui.ranks;
        shared.ui.rank_who = ui.rank_who;
        shared.ui.ranks_available = ui.ranks_available;
    }
    drop(shared);
    if restore_applied {
        crate::log(format!(
            "player: Body Shape load levels={:?} path=ModMenu.ini [Player] result=ok",
            restore.unwrap_or([0; CONTROL_COUNT])
        ));
    }
    state.next = Some(
        Instant::now()
            + Duration::from_millis(
                if ui.levels.iter().all(|&v| v == 0) {
                    750
                } else {
                    100
                },
            ),
    );
    if base != 0 {
        if let Some(result) = &shape_result {
            let status = match result {
                Ok(ui) => format!(
                    "owner={:?} available={:?} (false = missing control)",
                    ui.owner, ui.enabled
                ),
                Err(e) => format!("unavailable reason={e}"),
            };
            if let Some(name) = action {
                let line = report(name, old.levels, report_result.unwrap_or(Err("unknown")), &audit);
                if custom || state.reports.should_emit(&line, Instant::now()) {
                    crate::log(line)
                }
                state.throttled = false;
            } else if !custom && state.status != status {
                let detail = if shape_failed {
                    report("maintenance", old.levels, report_result.unwrap_or(Err("unknown")), &audit)
                } else {
                    format!("player: Body Shape {status}")
                };
                crate::log(detail);
                state.reports.last = None;
            } else if audit.deferred > 0 && !state.throttled {
                crate::log(report("maintenance", ui.levels, Ok(()), &audit));
                state.throttled = true;
            }
            state.status = status;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn custom_profile_is_scoped_to_model_ped_and_store() {
        let mut state = Runtime::default();
        state.profiles[0].levels[0] = 45;
        state.profiles[1].levels[0] = 35;
        for (model, ped, store) in [("a", 1, 3), ("a", 1, 4), ("a", 2, 4), ("b", 2, 4)] {
            state.custom.select(Some((model, ped, 10)));
            state.custom.bind(store);
            assert!(state.custom.profile.original.is_empty());
            assert_eq!(state.custom.profile.levels[0], 0);
            state.custom.profile.original.insert(1, 0.3);
            state.custom.profile.levels[0] = 20;
            state.custom.bind(store);
            assert_eq!(state.custom.profile.levels[0], 20);
        }
        assert_eq!(state.profiles[0].levels[0], 45);
        assert_eq!(state.profiles[1].levels[0], 35);
        assert!(state.ranks.iter().all(|slot| slot.owner.is_none()));
    }

    #[test]
    fn custom_edits_preserve_story_restore_and_hide_ranks() {
        let mut shared = Shared::default();
        shared.restore = Some([15; CONTROL_COUNT]);
        shared.ui.rank_who = Some(CHAR_HASH_JASON);
        shared.ui.ranks = [Some(5); RANK_COUNT];
        shared.switch(true);
        shared.cancel_story_restore();
        assert_eq!(shared.ui.rank_who, None);
        assert_eq!(shared.ui.ranks, [None; RANK_COUNT]);
        assert!(!shared.ui.ranks_available);
        shared.switch(false);
        assert_eq!(shared.restore, Some([15; CONTROL_COUNT]));
    }

    #[test]
    fn partial_model_only_enables_matching_controls() {
        let table = BTreeMap::from([(CONTROLS[0].more, 1)]);
        assert_eq!(enabled_controls(&table), std::array::from_fn(|i| i == 0));
        assert_eq!(enabled_controls(&BTreeMap::new()), [false; CONTROL_COUNT]);
    }

    #[test]
    fn control_table_counts_ids_and_groups() {
        assert_eq!(CONTROLS.len(), CONTROL_COUNT);
        let region_counts: Vec<usize> = (0..REGION_COUNT)
            .map(|g| CONTROLS.iter().filter(|c| c.group == g).count())
            .collect();
        assert_eq!(region_counts, vec![8, 5, 7, 4, 8, 4]);
        assert_eq!(CONTROLS.iter().filter(|c| c.kind == KIND_FAT).count(), 12);
        assert_eq!(CONTROLS.iter().filter(|c| c.kind == KIND_MUSCLE).count(), 14);
        assert_eq!(CONTROLS.iter().filter(|c| c.kind == KIND_SHAPE).count(), 10);
        assert_eq!(REGION_NAMES.len(), REGION_COUNT);
        let mut ids = vec![];
        for c in CONTROLS {
            assert!(c.kind <= KIND_MUSCLE);
            assert!(!c.key.is_empty() && !c.label.is_empty());
            assert!(c.group < REGION_COUNT);
            assert_ne!(c.more, 0);
            assert!(ids.iter().all(|&id| id != c.more && id != c.less));
            ids.push(c.more);
            if c.less != 0 {
                ids.push(c.less);
            }
            if c.kind == KIND_MUSCLE {
                assert_eq!(c.less, 0);
            }
        }
        let mut unique = ids.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), ids.len());
        // Legacy control IDs used by the old six rows.
        assert_eq!(CONTROLS[10].more, 0xa1aede2a, "belly_round");
        assert_eq!(CONTROLS[15].more, 0x6c83d62b, "hip_width");
        assert_eq!(CONTROLS[16].more, 0xa64a2b22, "hip_height");
        assert_eq!(CONTROLS[16].less, 0xee16a69c);
        assert_eq!(CONTROLS[7].more, 0xa064c82b, "chest_height");
        assert_eq!(CONTROLS[7].less, 0x9b89a2b0);
    }

    #[test]
    fn bounds_and_averages() {
        for (i, c) in CONTROLS.iter().enumerate() {
            let (lo, hi) = if c.kind == KIND_MUSCLE { (-40, 100) } else { (-100, 100) };
            assert_eq!(bounded(i, -999), lo);
            assert_eq!(bounded(i, 999), hi);
            assert_eq!(bounds(i), (lo, hi));
        }
        assert_eq!(bounded_kind(KIND_MUSCLE, -999), -40);
        assert_eq!(bounded_kind(KIND_FAT, 999), 100);
        let mut levels = [0i16; CONTROL_COUNT];
        levels[0] = 20; // chest_fat
        levels[8] = 10; // belly_fat
        levels[11] = 10; // love_handles
        levels[9] = 10; // belly_muscle
        levels[12] = 30; // love_handles_muscle
        assert_eq!(region_level(&levels, 0, KIND_FAT), Some(20.0));
        assert_eq!(region_level(&levels, 1, KIND_MUSCLE), Some(20.0));
        assert_eq!(region_level(&levels, 1, KIND_FAT).map(|v| v.round()), Some(10.0));
        assert_eq!(macro_level(&levels, KIND_MUSCLE), Some((10.0 + 30.0) / 14.0));
        set_region(&mut levels, 1, KIND_MUSCLE, 50);
        assert_eq!(levels[9], 50);
        assert_eq!(levels[12], 50);
        assert_eq!(region_level(&levels, 1, KIND_MUSCLE), Some(50.0));
        assert_eq!(levels[0], 20, "other regions untouched");
        set_kind(&mut levels, KIND_FAT, -30);
        assert_eq!(macro_level(&levels, KIND_FAT), Some(-30.0));
        assert_eq!(levels[0], -30);
        assert_eq!(levels[9], 50, "muscle untouched");
        assert_eq!(
            controls_in_region(4, Some(KIND_FAT)).len(),
            3,
            "arms fat controls"
        );
        assert_eq!(controls_in_region(0, None).len(), 8);
    }

    #[test]
    fn repeat_apply_samples_edited_control_and_checks_all_targets() {
        // The old regression shape: back muscle index 33 and chest height index 7.
        let mut levels = [0i16; CONTROL_COUNT];
        levels[33] = -40;
        levels[7] = 85;
        let back = CONTROLS[33].more;
        let chest = CONTROLS[7].more;
        let baseline = Values::from([(back, 1.), (chest, 0.)]);
        let desired = plan(levels, &baseline);
        let sample = sample_key(Some(7), levels, &desired);
        let mut audit = Audit::default();
        verify(&desired, sample, &mut audit, |k| Ok(desired[&k])).unwrap();
        assert_eq!(audit.checked, 2);
        assert_eq!(audit.sample, Some((chest, 0.85, 0.85)));
        for drift in [back, chest] {
            let mut failed = Audit::default();
            let result = verify(&desired, sample, &mut failed, |k| {
                Ok(if k == drift { 0.1 } else { desired[&k] })
            });
            assert!(result.is_err());
            assert_eq!(failed.sample.unwrap().0, drift);
            assert!(report("apply", levels, result, &failed).contains("result=failed"));
        }
    }

    #[test]
    fn negative_pair_selects_actual_channel_and_includes_baseline() {
        let control = CONTROLS[7]; // chest height pair
        let mut levels = [0i16; CONTROL_COUNT];
        levels[7] = -25;
        let desired = plan(levels, &Values::from([(control.more, 0.), (control.less, 0.5)]));
        assert_eq!(sample_key(Some(7), levels, &desired), Some(control.less));
        assert_eq!(desired[&control.less], 0.75);
    }

    #[test]
    fn temporary_repair_limit_and_log_deduplication() {
        let now = Instant::now();
        let mut budget = Repairs {
            start: now,
            count: 0,
        };
        for _ in 0..20 {
            assert!(budget.allow(now))
        }
        assert!(!budget.allow(now));
        assert!(budget.allow(now + Duration::from_secs(3)));
        let mut logs = Reports::default();
        assert!(logs.should_emit("apply", now));
        assert!(!logs.should_emit("apply", now));
        assert!(logs.should_emit("apply", now + Duration::from_secs(6)));
        assert!(logs.should_emit("restore", now + Duration::from_secs(6)));
    }

    #[test]
    fn unpaired_signed_input_and_bounds() {
        // chest_height has a pair; hip_width is unpaired and uses signed input.
        let key = CONTROLS[15].more;
        let base = Values::from([(key, 0.2)]);
        let mut levels = [0i16; CONTROL_COUNT];
        levels[15] = -100;
        assert_eq!(plan(levels, &base)[&key], -0.5);
        levels[15] = 100;
        assert_eq!(plan(levels, &base)[&key], 1.2);
        // Paired fat uses only the signed channel.
        let pair = CONTROLS[0];
        let base = Values::from([(pair.more, 0.25), (pair.less, 0.125)]);
        let mut levels = [0i16; CONTROL_COUNT];
        levels[0] = 100;
        assert_eq!(plan(levels, &base)[&pair.more], 1.25);
        assert_eq!(plan(levels, &base)[&pair.less], 0.125);
        levels[0] = -50;
        assert_eq!(plan(levels, &base)[&pair.more], 0.25);
        assert_eq!(plan(levels, &base)[&pair.less], 0.625);
        // Direct muscle.
        let m = CONTROLS[1].more;
        let base = Values::from([(m, 0.75)]);
        let mut levels = [0i16; CONTROL_COUNT];
        levels[1] = 100;
        assert_eq!(plan(levels, &base)[&m], 1.5);
        assert!(plan([0; CONTROL_COUNT], &base).is_empty());
    }

    #[test]
    fn old_fat_and_muscle_groups_plan_identically() {
        // Every fat control pairs like the old FAT list and every muscle control
        // is direct like the old MUSCLE list.
        let mut base = Values::new();
        for c in CONTROLS {
            base.insert(c.more, 0.1);
            if c.less != 0 {
                base.insert(c.less, 0.2);
            }
        }
        let mut levels = [0i16; CONTROL_COUNT];
        for (i, c) in CONTROLS.iter().enumerate() {
            levels[i] = if c.kind == KIND_MUSCLE { 25 } else if c.kind == KIND_FAT { -25 } else { 25 };
        }
        let targets = plan(levels, &base);
        for (i, c) in CONTROLS.iter().enumerate() {
            let _ = i;
            if c.kind == KIND_FAT {
                assert!((targets[&c.more] - 0.1).abs() < 1e-6);
                assert!((targets[&c.less] - 0.45).abs() < 1e-6);
            } else if c.kind == KIND_MUSCLE {
                assert!((targets[&c.more] - 0.35).abs() < 1e-6);
            } else if c.less != 0 {
                assert!((targets[&c.more] - 0.35).abs() < 1e-6);
                assert!((targets[&c.less] - 0.2).abs() < 1e-6);
            } else {
                assert!((targets[&c.more] - 0.35).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn reject_ambiguous_or_unrelated_entries() {
        let mut row = [0; 12];
        row[..4].copy_from_slice(&CONTROLS[0].more.to_le_bytes());
        assert!(parse(&row).is_err());
        row[4..8].copy_from_slice(&0x2deefaddu32.to_le_bytes());
        row[10] = 8;
        assert_eq!(parse(&row).unwrap()[&CONTROLS[0].more], 8);
        assert!(parse(&row.repeat(2)).is_err());
        // Unrelated control IDs are ignored.
        let mut other = [0; 12];
        other[..4].copy_from_slice(&0x12345678u32.to_le_bytes());
        other[4..8].copy_from_slice(&0x2deefaddu32.to_le_bytes());
        other[10] = 3;
        assert!(parse(&other).is_err(), "no body controls");
        let mut both = row.to_vec();
        both.extend_from_slice(&other);
        assert_eq!(parse(&both).unwrap().len(), 1);
    }

    #[test]
    fn require_both_handle_words() {
        for b in [1, 2] {
            let who = identify([8, b], |h, args| match h {
                CHARACTER => Some([0, 0]),
                RECORD => Some([args[0], 0]),
                OWNER => Some([8, 1]),
                _ => None,
            });
            assert_eq!(who.is_ok(), b == 1);
        }
    }

    #[test]
    fn random_body_is_bounded_snapped_and_deterministic() {
        let a = random_levels(12345);
        let b = random_levels(12345);
        let c = random_levels(54321);
        assert_eq!(a, b);
        assert_ne!(a, c);
        for (i, &v) in a.iter().enumerate() {
            let (lo, hi) = bounds(i);
            assert!((lo..=hi).contains(&v));
            assert_eq!(v % 5, 0);
        }
    }

    #[test]
    fn ranks_adjust_undo_and_restore_guard_changes() {
        let mev = [42u64, 1u64];
        let attrs: RefCell<[i32; RANK_COUNT]> = RefCell::new([3, 4, 5, 6]);
        let mut calls = 0u32;
        let mut call = |hash: u64, args: &[u64]| -> Option<[u64; 2]> {
            calls += 1;
            if hash == RANK_GET {
                let attr = args[2] as u32;
                let index = RANK_ATTRS.iter().position(|&a| a == attr)?;
                let v = attrs.borrow()[index];
                Some([v as u64, 0])
            } else if hash == RANK_SET {
                let attr = args[2] as u32;
                let index = RANK_ATTRS.iter().position(|&a| a == attr)?;
                attrs.borrow_mut()[index] = args[3] as i32;
                Some([0, 0])
            } else {
                None
            }
        };
        let mut book = RankBook::default();
        let out = book.adjust(0, 7, mev, &mut call);
        assert_eq!(out.before, Some(3));
        assert_eq!(out.readback, Some(7));
        assert_eq!(attrs.borrow()[0], 7);
        assert_eq!(book.undo[0], RankUndo { original: Some(3), last: Some(7) });
        // Return exactly to original clears undo.
        let out = book.adjust(0, 3, mev, &mut call);
        assert!(out.changed);
        assert_eq!(book.undo[0], RankUndo::default());
        // Adjust again, then change externally: restore must not overwrite external change.
        let _ = book.adjust(1, 9, mev, &mut call);
        assert_eq!(book.undo[1].original, Some(4));
        attrs.borrow_mut()[1] = 6;
        let skipped = book.restore(mev, &mut call);
        assert!(skipped);
        assert_eq!(attrs.borrow()[1], 6, "external change kept");
        assert_eq!(book.undo[1], RankUndo::default());
        // Matching last write restores original.
        let _ = book.adjust(2, 10, mev, &mut call);
        assert_eq!(book.undo[2].original, Some(5));
        let skipped = book.restore(mev, &mut call);
        assert!(!skipped);
        assert_eq!(attrs.borrow()[2], 5);
        assert_eq!(book.undo[2], RankUndo::default());
        // Invalid readback / out-of-range never panics or writes.
        assert!(book.adjust(9, 5, mev, &mut call).before.is_none());
        assert!(calls > 0);
    }

    #[test]
    fn request_hooks_fail_closed_without_owner() {
        // No live owner in unit tests; requests must refuse cleanly.
        assert!(!request_apply());
        assert!(!request_restore());
        assert!(!request_levels([0; CONTROL_COUNT]));
        assert!(!request_rank(None, 0, 5));
        assert!(!request_rank_restore(None));
        let clamped = clamp_levels([999; CONTROL_COUNT]);
        for (i, &v) in clamped.iter().enumerate() {
            assert_eq!(v, bounds(i).1);
        }
    }
}
