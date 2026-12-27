//! Read-only probe of the game's story state (build 1.0.2.1). It only reads,
//! through guarded reads, verifies the code bytes that reference each address
//! first, and treats any mismatch as "unknown". It never writes and never
//! calls game code. It runs on its own short-lived thread, at most once per
//! opening of the Missions page, and logs one line.
use crate::vehicle_tools::garage::owner::joaat;
use std::{
    ffi::c_void,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering},
    },
};

/// Code that writes the mission flag (`cmp [flag],cl; je; mov [flag],cl; ret`).
const FLAG_CODE_RVA: usize = 0x3E9_5DE0;
const FLAG_CODE: [u8; 16] = [
    0x38, 0x0d, 0x52, 0xb0, 0xfa, 0x05, 0x74, 0x06, 0x88, 0x0d, 0x4a, 0xb0, 0xfa, 0x05, 0xc3, 0xcc,
];
/// The flag byte that code compares against.
const FLAG_RVA: usize = 0x9E4_0E38;
/// Code that loads the content tag table (`mov eax,[groups]; mov rsi,[base]`).
const TABLE_CODE_RVA: usize = 0x2E8_7994;
const TABLE_CODE: [u8; 13] = [0x8b, 0x05, 0xde, 0x93, 0xfb, 0x06, 0x48, 0x8b, 0x35, 0xdf, 0x93, 0xfb, 0x06];
const TABLE_GROUPS_RVA: usize = 0x9E4_0D78;
const TABLE_BASE_RVA: usize = 0x9E4_0D80;
const GROUP_BYTES: usize = 0x210;
const MAX_GROUPS: u32 = 4096;
/// Content tags that exist for the story chapters and events (names are the
/// game's own; the table holds their joaat hashes).
pub const TAGS: [&str; 25] = [
    "FlowChapter1",
    "FlowChapter2",
    "FlowAirportHeistFinaleComplete",
    "FlowAllDroneRacesComplete",
    "FlowAntiqueGiveComplete",
    "FlowBillionaireCargoShipComplete",
    "FlowBillionaireCoastGuardComplete",
    "FlowBillionaireVisitLawyerComplete",
    "FlowBlockWardrobeAndSink",
    "FlowCh5HouseArrest",
    "FlowCoastguardRaidComplete",
    "FlowCoastguardSnifferDogComplete",
    "FlowCubanWinchVehicleUnlocked",
    "FlowDisableGiorgioOfficeElevatorAccess",
    "FlowEndlessSpring",
    "FlowHollowEartherSinkholeActive",
    "FlowHollowEartherStandActive",
    "FlowIntroPrisonReleaseComplete",
    "FlowMotelDinerRobberyCompleted",
    "FlowMotelRobberyMontageComplete",
    "FlowPlayerSoldToCuban",
    "FlowPlayerSoldToDealer",
    "FlowRobberBankJobComplete",
    "FlowSkyMessageBeginAutomatedMessage",
    "FlowSkyMessageBeginAutomatedMessageLucia",
];

pub trait Mem {
    fn read(&self, addr: usize, buf: &mut [u8]) -> bool;
}

pub(super) struct Live;
#[link(name = "kernel32")]
unsafe extern "system" {
    fn ReadProcessMemory(p: *mut c_void, a: *const c_void, b: *mut c_void, n: usize, got: *mut usize) -> i32;
    fn GetCurrentProcess() -> *mut c_void;
}
impl Mem for Live {
    fn read(&self, addr: usize, buf: &mut [u8]) -> bool {
        if addr < 0x10000 || addr.checked_add(buf.len()).is_none() {
            return false;
        }
        let mut got = 0usize;
        // SAFETY: reads into our own buffer; the OS validates the source range.
        unsafe {
            ReadProcessMemory(GetCurrentProcess(), addr as *const c_void, buf.as_mut_ptr().cast(), buf.len(), &mut got) != 0
                && got == buf.len()
        }
    }
}

fn read_u32(m: &dyn Mem, a: usize) -> Option<u32> {
    let mut b = [0u8; 4];
    m.read(a, &mut b).then(|| u32::from_le_bytes(b))
}
fn read_u64(m: &dyn Mem, a: usize) -> Option<u64> {
    let mut b = [0u8; 8];
    m.read(a, &mut b).then(|| u64::from_le_bytes(b))
}
fn code_matches(m: &dyn Mem, a: usize, want: &[u8]) -> bool {
    let mut b = vec![0u8; want.len()];
    m.read(a, &mut b) && b == want
}

/// Murmur3 finaliser the table uses; the low 7 bits are the control byte.
pub fn fmix32(mut h: u32) -> u32 {
    h ^= h >> 16;
    h = h.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 13;
    h = h.wrapping_mul(0xc2b2_ae35);
    h ^ (h >> 16)
}

/// Why the content tag table gave nothing (or that it did).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TableReason {
    #[default]
    NotRun,
    /// No image base known.
    NoBase,
    /// The code bytes that load the table differ in the running image (`live_code` says how).
    CodeMismatch,
    /// The code matched but the group count or table pointer could not be read.
    ReadFailed,
    /// Group count 0, not a power of two or too large: the table is empty or not built yet.
    GroupsInvalid,
    /// The table memory could not be read.
    TableUnreadable,
    /// Control bytes disagree with the key hashes: not the layout we expect.
    KeyMismatch,
    Ok,
}

impl TableReason {
    pub fn name(self) -> &'static str {
        match self {
            Self::NotRun => "not_run",
            Self::NoBase => "no_base",
            Self::CodeMismatch => "code_mismatch",
            Self::ReadFailed => "read_failed",
            Self::GroupsInvalid => "groups_invalid",
            Self::TableUnreadable => "table_unreadable",
            Self::KeyMismatch => "key_mismatch",
            Self::Ok => "ok",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub flag_layout: bool,
    /// `None` when the flag could not be read or the layout did not match.
    pub mission_flag: Option<u8>,
    pub table_layout: bool,
    pub groups: u32,
    pub entries: u32,
    pub mismatches: u32,
    /// Indices into `TAGS` that are set.
    pub tags: Vec<usize>,
    pub table_reason: TableReason,
    /// Raw values at the table addresses, read for the log only and never trusted.
    pub groups_raw: Option<u32>,
    pub base_raw: Option<u64>,
    /// The 13 live bytes at the table code when they differ from the expected ones.
    pub live_code: Option<Vec<u8>>,
}

impl Report {
    pub fn log_line(&self) -> String {
        let names: Vec<&str> = self.tags.iter().map(|&i| TAGS[i]).collect();
        format!(
            "missions probe: flag_layout={} flag={:?} table_layout={} groups={} entries={} mismatches={} tags_set={} [{}] table_reason={} groups_raw={:?} base_raw={} live_code={}",
            self.flag_layout,
            self.mission_flag,
            self.table_layout,
            self.groups,
            self.entries,
            self.mismatches,
            names.len(),
            names.join(","),
            self.table_reason.name(),
            self.groups_raw,
            self.base_raw.map_or("none".into(), |b| format!("{b:#x}")),
            self.live_code.as_ref().map_or("none".into(), |c| c.iter().map(|b| format!("{b:02x}")).collect::<String>())
        )
    }
}

pub fn flag_layout_ok(m: &dyn Mem, base: usize) -> bool {
    base != 0 && code_matches(m, base + FLAG_CODE_RVA, &FLAG_CODE)
}

pub fn read_flag(m: &dyn Mem, base: usize) -> Option<u8> {
    if !flag_layout_ok(m, base) {
        return None;
    }
    let mut b = [0u8; 1];
    m.read(base + FLAG_RVA, &mut b).then_some(b[0])
}

pub fn run(m: &dyn Mem, base: usize) -> Report {
    let mut r = Report { flag_layout: flag_layout_ok(m, base), ..Default::default() };
    if r.flag_layout {
        r.mission_flag = read_flag(m, base);
    }
    if base == 0 {
        r.table_reason = TableReason::NoBase;
        return r;
    }
    // Raw values for the log; they are only used once the code bytes matched.
    r.groups_raw = read_u32(m, base + TABLE_GROUPS_RVA);
    r.base_raw = read_u64(m, base + TABLE_BASE_RVA);
    if !code_matches(m, base + TABLE_CODE_RVA, &TABLE_CODE) {
        r.table_reason = TableReason::CodeMismatch;
        let mut live = vec![0u8; TABLE_CODE.len()];
        r.live_code = m.read(base + TABLE_CODE_RVA, &mut live).then_some(live);
        return r;
    }
    let (Some(groups), Some(table)) = (r.groups_raw, r.base_raw) else {
        r.table_reason = TableReason::ReadFailed;
        return r;
    };
    if groups == 0 || groups > MAX_GROUPS || !groups.is_power_of_two() {
        r.table_reason = TableReason::GroupsInvalid;
        return r;
    }
    r.groups = groups;
    let mut data = vec![0u8; groups as usize * GROUP_BYTES];
    if !m.read(table as usize, &mut data) {
        r.table_reason = TableReason::TableUnreadable;
        return r;
    }
    let wanted: Vec<u32> = TAGS.iter().map(|t| joaat(t)).collect();
    let mut set = vec![false; TAGS.len()];
    for g in data.chunks_exact(GROUP_BYTES) {
        for slot in 0..16 {
            let ctrl = g[slot];
            if ctrl >= 0x80 {
                continue;
            }
            let e = &g[16 + slot * 0x20..];
            let key = u32::from_le_bytes([e[0], e[1], e[2], e[3]]);
            r.entries += 1;
            if (fmix32(key) & 0x7f) as u8 != ctrl {
                r.mismatches += 1;
            }
            if let Some(i) = wanted.iter().position(|&w| w == key) {
                set[i] = true;
            }
        }
    }
    // Control bytes must agree with the key hash everywhere, else the layout is not what we expect.
    r.table_layout = r.mismatches == 0;
    r.table_reason = if r.table_layout { TableReason::Ok } else { TableReason::KeyMismatch };
    if r.table_layout {
        r.tags = set.iter().enumerate().filter(|(_, s)| **s).map(|(i, _)| i).collect();
    }
    r
}

static BASE: AtomicUsize = AtomicUsize::new(0);
static RUNNING: AtomicBool = AtomicBool::new(false);
/// 0 = not probed, 1 = flag layout verified, 2 = mismatch.
static LAYOUT: AtomicU8 = AtomicU8::new(0);
static LAST: Mutex<Option<Report>> = Mutex::new(None);

/// Clears `RUNNING` when the probe thread ends, also when it panics.
struct ClearOnDrop;
impl Drop for ClearOnDrop {
    fn drop(&mut self) {
        RUNNING.store(false, Ordering::Release);
    }
}

pub fn set_base(base: usize) {
    BASE.store(base, Ordering::Release);
}

/// Image base of the game, 0 while unknown.
pub fn base() -> usize {
    BASE.load(Ordering::Acquire)
}

/// Starts one probe on a short-lived thread unless one is running. Without a
/// known image base (not in game) nothing happens.
pub fn start_once() {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 || RUNNING.swap(true, Ordering::AcqRel) {
        return;
    }
    let spawned = std::thread::Builder::new().name("missions-probe".into()).spawn(move || {
        let _running = ClearOnDrop;
        let r = run(&Live, base);
        LAYOUT.store(if r.flag_layout { 1 } else { 2 }, Ordering::Release);
        crate::log(r.log_line());
        *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
    });
    if spawned.is_err() {
        RUNNING.store(false, Ordering::Release);
    }
}

pub fn layout_verified() -> Option<bool> {
    match LAYOUT.load(Ordering::Acquire) {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    }
}

/// The cheap half of the probe: just the flag code bytes, once. Lets the
/// background flag watch start without the table scan; a mismatch is final until
/// the full probe (page opened) says otherwise. No-op without a base or once known.
pub fn verify_flag_layout() {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 || LAYOUT.load(Ordering::Acquire) != 0 {
        return;
    }
    let ok = flag_layout_ok(&Live, base);
    let _ = LAYOUT.compare_exchange(0, if ok { 1 } else { 2 }, Ordering::AcqRel, Ordering::Acquire);
}

/// Current mission flag; one guarded byte read, only after the layout check passed.
pub fn live_flag() -> Option<u8> {
    let base = BASE.load(Ordering::Acquire);
    (layout_verified() == Some(true)).then(|| read_flag(&Live, base)).flatten()
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// The background watch is two small reads of the game's memory per second;
    /// timed here on an ordinary buffer (run with --nocapture to see the figure).
    #[test]
    fn flag_read_cost_is_tiny() {
        let buf = vec![0u8; 4096];
        let at = buf.as_ptr() as usize;
        let start = std::time::Instant::now();
        let mut ok = 0u32;
        for _ in 0..20_000 {
            let mut code = vec![0u8; FLAG_CODE.len()];
            let mut b = [0u8; 1];
            ok += u32::from(Live.read(at, &mut code) && Live.read(at + 64, &mut b));
        }
        let per = start.elapsed().as_nanos() / 20_000;
        println!("flag watch: {per} ns per observation (2 reads), {ok} ok");
        assert_eq!(ok, 20_000);
        assert!(per < 200_000, "{per} ns");
    }

    /// Synthetic address space: sparse byte map.
    #[derive(Default)]
    pub struct Fake(pub BTreeMap<usize, u8>);
    impl Fake {
        pub fn put(&mut self, a: usize, b: &[u8]) {
            for (i, v) in b.iter().enumerate() {
                self.0.insert(a + i, *v);
            }
        }
    }
    impl Mem for Fake {
        fn read(&self, addr: usize, buf: &mut [u8]) -> bool {
            for (i, o) in buf.iter_mut().enumerate() {
                match self.0.get(&(addr + i)) {
                    Some(v) => *o = *v,
                    None => return false,
                }
            }
            true
        }
    }
    const BASE_AT: usize = 0x1_4000_0000;
    const TABLE_AT: usize = 0x2_0000_0000;

    /// Builds a table of `groups` groups holding `tags` in their home group.
    pub fn world(flag: u8, groups: u32, tags: &[&str], corrupt: bool) -> Fake {
        let mut f = Fake::default();
        f.put(BASE_AT + FLAG_CODE_RVA, &FLAG_CODE);
        f.put(BASE_AT + FLAG_RVA, &[flag]);
        f.put(BASE_AT + TABLE_CODE_RVA, &TABLE_CODE);
        f.put(BASE_AT + TABLE_GROUPS_RVA, &groups.to_le_bytes());
        f.put(BASE_AT + TABLE_BASE_RVA, &(TABLE_AT as u64).to_le_bytes());
        for g in 0..groups as usize {
            f.put(TABLE_AT + g * GROUP_BYTES, &[0x80; 16]);
            f.put(TABLE_AT + g * GROUP_BYTES + 16, &vec![0u8; 16 * 0x20]);
        }
        let mut used = vec![0usize; groups as usize];
        for t in tags {
            let key = joaat(t);
            let h = fmix32(key);
            let g = ((h >> 7) as usize) & (groups as usize - 1);
            let slot = used[g];
            used[g] += 1;
            let ctrl = (h & 0x7f) as u8 ^ u8::from(corrupt);
            f.put(TABLE_AT + g * GROUP_BYTES + slot, &[ctrl]);
            f.put(TABLE_AT + g * GROUP_BYTES + 16 + slot * 0x20, &key.to_le_bytes());
            f.put(TABLE_AT + g * GROUP_BYTES + 16 + slot * 0x20 + 4, &1u32.to_le_bytes());
        }
        f
    }

    #[test]
    fn tag_names_are_unique_and_hash_to_distinct_keys() {
        let mut h: Vec<u32> = TAGS.iter().map(|t| joaat(t)).collect();
        h.sort();
        h.dedup();
        assert_eq!(h.len(), TAGS.len());
        assert_eq!(joaat("FlowChapter1"), 0x0161_2DBB);
        assert_eq!(joaat("FlowIntroPrisonReleaseComplete"), 0x89F5_44F8);
    }

    #[test]
    fn probe_finds_set_tags_and_flag() {
        let f = world(1, 4, &["FlowChapter1", "FlowRobberBankJobComplete", "NotOurTag"], false);
        let r = run(&f, BASE_AT);
        assert!(r.flag_layout && r.table_layout);
        assert_eq!((r.mission_flag, r.groups, r.entries, r.mismatches), (Some(1), 4, 3, 0));
        assert_eq!(r.tags.iter().map(|&i| TAGS[i]).collect::<Vec<_>>(), ["FlowChapter1", "FlowRobberBankJobComplete"]);
        assert_eq!(read_flag(&f, BASE_AT), Some(1));
        assert!(r.log_line().contains("tags_set=2 [FlowChapter1,FlowRobberBankJobComplete]"));
    }

    #[test]
    fn wrong_code_bytes_or_corrupt_table_fail_closed() {
        // Unknown build: flag signature does not match.
        let mut f = world(1, 4, &["FlowChapter1"], false);
        f.put(BASE_AT + FLAG_CODE_RVA, &[0x90]);
        let r = run(&f, BASE_AT);
        assert_eq!((r.flag_layout, r.mission_flag), (false, None));
        assert!(r.table_layout);
        // Table code mismatch: no table read at all.
        let mut f = world(0, 4, &["FlowChapter1"], false);
        f.put(BASE_AT + TABLE_CODE_RVA, &[0x90]);
        let r = run(&f, BASE_AT);
        assert!(r.flag_layout && !r.table_layout && r.groups == 0 && r.tags.is_empty());
        assert_eq!(r.table_reason, TableReason::CodeMismatch);
        assert_eq!(r.live_code.as_deref().map(|c| c[0]), Some(0x90));
        assert_eq!(r.groups_raw, Some(4));
        assert!(r.log_line().contains("table_reason=code_mismatch groups_raw=Some(4)"));
        // Control bytes disagree with key hashes: layout rejected, no tags reported.
        let r = run(&world(0, 4, &["FlowChapter1"], true), BASE_AT);
        assert!(!r.table_layout && r.tags.is_empty() && r.mismatches == 1);
        assert_eq!(r.table_reason, TableReason::KeyMismatch);
        // Group count not a power of two / too large / unreadable table.
        for g in [3u32, MAX_GROUPS * 2, 0] {
            let mut f = world(0, 4, &[], false);
            f.put(BASE_AT + TABLE_GROUPS_RVA, &g.to_le_bytes());
            let r = run(&f, BASE_AT);
            assert!(!r.table_layout && r.entries == 0, "groups {g}");
            assert_eq!(r.table_reason, TableReason::GroupsInvalid, "groups {g}");
            assert!(r.log_line().contains("groups=0 entries=0"));
        }
        let mut f = world(0, 4, &[], false);
        f.put(BASE_AT + TABLE_BASE_RVA, &0x1234u64.to_le_bytes());
        assert!(!run(&f, BASE_AT).table_layout);
        assert_eq!(run(&f, BASE_AT).table_reason, TableReason::TableUnreadable);
        // Group count / pointer unreadable although the code matched.
        let mut f = world(0, 4, &[], false);
        f.0.remove(&(BASE_AT + TABLE_BASE_RVA));
        assert_eq!(run(&f, BASE_AT).table_reason, TableReason::ReadFailed);
        // No image base known: nothing is read.
        let r = run(&world(0, 4, &[], false), 0);
        assert_eq!(r, Report { table_reason: TableReason::NoBase, ..Report::default() });
        assert_eq!(run(&world(0, 4, &["FlowChapter1"], false), BASE_AT).table_reason, TableReason::Ok);
    }

    #[test]
    fn running_flag_is_cleared_when_the_thread_panics() {
        let _g = super::super::TEST_LOCK.lock().unwrap();
        RUNNING.store(true, Ordering::Release);
        let h = std::thread::spawn(|| {
            let _running = ClearOnDrop;
            panic!("probe failed");
        });
        assert!(h.join().is_err());
        assert!(!RUNNING.load(Ordering::Acquire));
    }

    #[test]
    fn fmix32_matches_known_values() {
        assert_eq!(fmix32(0), 0);
        assert_eq!(fmix32(1), 0x514E_28B7);
    }
}
