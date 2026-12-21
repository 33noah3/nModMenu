//! Safety fallback following the Task 62 freeze. Only the two globals
//! previously exercised through +50 m are touched. This changes buoyancy
//! and VFX, without lifting the visible mesh. See WORLD.md.
use crate::log;
use std::time::{Duration, Instant};
use std::{
    ffi::c_void,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};
use windows::Win32::System::Threading::GetCurrentProcess;

pub(crate) const CHOICES: [(&str, f32); 6] = [
    ("Normal", 0.0),
    ("+2 m", 2.0),
    ("+5 m", 5.0),
    ("+10 m", 10.0),
    ("+25 m", 25.0),
    ("+50 m", 50.0),
];
pub(crate) const DEFAULT_CHOICE: usize = 0;

const RVA_WATER_HEIGHT_OFFSET: usize = 0x0a91d744;
const RVA_WATER_LEVEL_VFX: usize = 0x0856f194;
// These globals are floating water-height baselines in metres. Reject a
// corrupted/unrelated layout instead of overwriting arbitrary memory.
const PLAUSIBLE_LIMIT: f32 = 1000.0;

static BASE: AtomicUsize = AtomicUsize::new(0);
static SIZE: AtomicUsize = AtomicUsize::new(0);
static STATE: Mutex<FloodState> = Mutex::new(FloodState::new());

#[link(name = "kernel32")]
unsafe extern "system" {
    fn ReadProcessMemory(
        process: *mut c_void,
        source: *const c_void,
        dest: *mut c_void,
        len: usize,
        read: *mut usize,
    ) -> i32;
    fn WriteProcessMemory(
        process: isize,
        address: usize,
        data: *const u8,
        size: usize,
        written: *mut usize,
    ) -> i32;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) struct SavedGlobals {
    pub offset_bits: u32,
    pub vfx_bits: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) struct Bookkeeping {
    pub original: Option<SavedGlobals>,
}

impl Bookkeeping {
    /// Captures the exact pre-write values once; later writes never replace the
    /// session's restore baseline.
    pub(crate) fn capture(&mut self, before: SavedGlobals) -> SavedGlobals {
        *self.original.get_or_insert(before)
    }

    pub(crate) fn restore(&mut self) -> Option<SavedGlobals> {
        self.original.take()
    }
}

struct FloodState {
    book: Bookkeeping,
    checks: Vec<Check>,
}

impl FloodState {
    const fn new() -> Self {
        Self {
            book: Bookkeeping { original: None },
            checks: Vec::new(),
        }
    }
}

pub(crate) fn plausible(value: f32) -> bool {
    value.is_finite() && value.abs() <= PLAUSIBLE_LIMIT
}

pub(crate) fn target_bits(original: SavedGlobals, delta_meters: f32) -> Option<SavedGlobals> {
    if !delta_meters.is_finite() {
        return None;
    }
    let offset = f32::from_bits(original.offset_bits) + delta_meters;
    let vfx = f32::from_bits(original.vfx_bits) + delta_meters;
    if !plausible(offset) || !plausible(vfx) {
        return None;
    }
    Some(SavedGlobals {
        offset_bits: offset.to_bits(),
        vfx_bits: vfx.to_bits(),
    })
}

pub(crate) fn target_label(choice: usize) -> &'static str {
    CHOICES
        .get(choice)
        .map(|(label, _)| *label)
        .unwrap_or("Normal")
}

pub(crate) fn log_line(
    target: &str,
    before: SavedGlobals,
    after: SavedGlobals,
    path: &str,
) -> String {
    format!(
        "world sea level: target={target} before={:.3} after={:.3} path={path} vfx_before={:.3} vfx_after={:.3}",
        f32::from_bits(before.offset_bits),
        f32::from_bits(after.offset_bits),
        f32::from_bits(before.vfx_bits),
        f32::from_bits(after.vfx_bits),
    )
}

pub(crate) fn init(base: usize, size: usize) {
    BASE.store(base, Ordering::Release);
    SIZE.store(size, Ordering::Release);
}

fn read_bits(rva: usize) -> Option<u32> {
    let base = BASE.load(Ordering::Acquire);
    let size = SIZE.load(Ordering::Acquire);
    if base < 0x10000 || rva.checked_add(4).is_none_or(|end| end > size) {
        return None;
    }
    let addr = base.checked_add(rva)?;
    let mut out = [0u8; 4];
    let mut bytes = 0usize;
    (unsafe {
        ReadProcessMemory(
            GetCurrentProcess().0,
            addr as *const c_void,
            out.as_mut_ptr().cast(),
            out.len(),
            &mut bytes,
        )
    } != 0
        && bytes == out.len())
    .then(|| u32::from_le_bytes(out))
}

fn write_bits(rva: usize, bits: u32) -> bool {
    let base = BASE.load(Ordering::Acquire);
    let size = SIZE.load(Ordering::Acquire);
    let Some(end) = rva.checked_add(4) else {
        return false;
    };
    if base < 0x10000 || end > size {
        return false;
    }
    let Some(addr) = base.checked_add(rva) else {
        return false;
    };
    let raw = bits.to_le_bytes();
    let mut bytes = 0usize;
    unsafe {
        WriteProcessMemory(
            GetCurrentProcess().0 as isize,
            addr,
            raw.as_ptr(),
            raw.len(),
            &mut bytes,
        ) != 0
            && bytes == raw.len()
    }
}

fn read_both() -> Option<SavedGlobals> {
    Some(SavedGlobals {
        offset_bits: read_bits(RVA_WATER_HEIGHT_OFFSET)?,
        vfx_bits: read_bits(RVA_WATER_LEVEL_VFX)?,
    })
}

pub(crate) fn available() -> bool {
    let Some(current) = read_both() else {
        return false;
    };
    plausible(f32::from_bits(current.offset_bits)) && plausible(f32::from_bits(current.vfx_bits))
}

struct Check {
    start: Instant,
    delay: u64,
    label: &'static str,
    expected: SavedGlobals,
}

fn write_both(target: SavedGlobals, label: &str, path: &str) -> bool {
    let mut ok = true;
    for (name, rva, value) in [
        ("offset", RVA_WATER_HEIGHT_OFFSET, target.offset_bits),
        ("vfx", RVA_WATER_LEVEL_VFX, target.vfx_bits),
    ] {
        let written = write_bits(rva, value);
        let got = read_bits(rva);
        let matched = written && got == Some(value);
        log(format!(
            "world sea level component: target={label} path={path} component={name} requested={:.3} readback={:?} ok={matched}",
            f32::from_bits(value),
            got.map(f32::from_bits)
        ));
        ok &= matched;
    }
    ok && read_both() == Some(target)
}

fn change(choice: usize, path: &'static str, restore_only: bool) -> Result<bool, &'static str> {
    let mut state = STATE.lock().map_err(|_| "sea level state poisoned")?;
    if restore_only && state.book.original.is_none() {
        return Ok(false);
    }
    let delta = CHOICES.get(choice).ok_or("bad sea level choice")?.1;
    let before = read_both().ok_or("water globals unreadable")?;
    let baseline = state.book.original.unwrap_or(before);
    let target = if choice == 0 {
        baseline
    } else {
        if !plausible(f32::from_bits(before.offset_bits))
            || !plausible(f32::from_bits(before.vfx_bits))
        {
            return Err("implausible water height");
        }
        target_bits(baseline, delta).ok_or("invalid target")?
    };
    let label = target_label(choice);
    if before != target {
        let first = state.book.original.is_none();
        state.book.capture(before);
        if !write_both(target, label, path) {
            let restored = write_both(before, label, "rollback");
            if restored && first {
                state.book.restore();
            }
            return Err(if restored {
                "readback failed, rolled back"
            } else {
                "rollback failed, baseline retained"
            });
        }
        if path != "unload" {
            let start = Instant::now();
            for delay in [1, 5] {
                state.checks.push(Check {
                    start,
                    delay,
                    label,
                    expected: target,
                });
            }
        }
    }
    if choice == 0 {
        state.book.restore();
    }
    log(format!(
        "{} quads=off cells=off outer=off result=ok",
        log_line(label, before, target, path)
    ));
    Ok(true)
}

fn logged(choice: usize, path: &'static str, restore_only: bool) -> Result<bool, &'static str> {
    let result = change(choice, path, restore_only);
    if let Err(e) = result {
        log(format!(
            "world sea level: target={} path={path} result=err({e})",
            target_label(choice)
        ));
    }
    result
}

pub(crate) fn apply(choice: usize) -> Result<(), &'static str> {
    logged(choice, "global:offset+vfx", false).map(|_| ())
}

pub(crate) fn restore(path: &'static str) -> Result<bool, &'static str> {
    logged(0, path, true)
}

pub(crate) fn tick() {
    let Ok(mut state) = STATE.lock() else { return };
    state.checks.retain(|check|{
        let elapsed=check.start.elapsed();
        if elapsed<Duration::from_secs(check.delay){return true;}
        let actual=read_both();
        log(format!("world sea level check: target={} delay={}s elapsed_ms={} offset={:?} vfx={:?} matched={}",
            check.label,check.delay,elapsed.as_millis(),
            actual.map(|v|f32::from_bits(v.offset_bits)),actual.map(|v|f32::from_bits(v.vfx_bits)),actual==Some(check.expected)));
        false
    });
}

#[test]
fn fallback_round_trip_and_checks() {
    let mut image = vec![0u32; (RVA_WATER_HEIGHT_OFFSET - RVA_WATER_LEVEL_VFX) / 4 + 1];
    let last = image.len() - 1;
    image[last] = (-0.0f32).to_bits();
    image[0] = 1.25f32.to_bits();
    let original = image.clone();
    BASE.store(
        image.as_mut_ptr() as usize - RVA_WATER_LEVEL_VFX,
        Ordering::Release,
    );
    SIZE.store(RVA_WATER_HEIGHT_OFFSET + 4, Ordering::Release);
    apply(1).unwrap();
    apply(2).unwrap();
    assert_eq!(f32::from_bits(image[last]), 5.);
    assert_eq!(f32::from_bits(image[0]), 6.25);
    assert_eq!(restore("reset"), Ok(true));
    assert_eq!(image, original);
    assert_eq!(restore("reset"), Ok(false));
    let age = |seconds| {
        for c in &mut STATE.lock().unwrap().checks {
            c.start = Instant::now() - Duration::from_secs(seconds)
        }
    };
    age(2);
    tick();
    assert_eq!(STATE.lock().unwrap().checks.len(), 3);
    age(6);
    tick();
    assert!(STATE.lock().unwrap().checks.is_empty());
    BASE.store(0, Ordering::Release);
    SIZE.store(0, Ordering::Release);
}
