//! Jason & Lucia Relationship reader, setter, and level lock/unlock for GTA VI 1.0.2.1.
//!
//! Native ids / approach per VISE (MIT) and Kerosene (MIT):
//! - Read via `PLAYER::_GET_RELATIONSHIP_VALUE` (`0x90E741FD01D39097`, `-> f32`),
//!   `PLAYER::_GET_RELATIONSHIP_TIER` (`0x1042FF45EADB37E1`, `-> u32`), and
//!   `PLAYER::_IS_PROTAGONIST_RELATIONSHIP_LEVEL_LOCKED` (`0x7FDE211BF54D8DD8`, `-> bool`).
//! - Write via VISE's 5-step pure-native apply plan: widen lower/upper bounds to `0..100`
//!   (`0x2A5FB5EBF1CD7145`, `0xB73A05ABFF4ED420`), set value (`0xE511D254B392363D`),
//!   then clear both bounds (`0x415CCE4D7FD22084`, `0x1801667A89FC9FD1`), plus sync grade
//!   via `PLAYER::_SET_RELATIONSHIP_STATE` (`0x3F29BC097139E9E0`) when available.
//! - Lock uses `PLAYER::_LOCK_PROTAGONIST_RELATIONSHIP_LEVEL` (`0x792FBBF0DA35D0F9`)
//!   behind a 3-second double-press confirmation. The 1.0.2.1 implementation
//!   (`0x04515230` -> `0x02852000`) sets the lock byte `*(g_PlayerStoryMgr @ 0x0A94B7A8) + 0x191 = 1`
//!   and dispatches an event; it does not latch the value separately.
//! - Unlock clears that same lock flag (gated by PE image size + timestamp and field sanity
//!   `0 <= low <= high <= 100`, `locked <= 1`, without reading or hashing `.text` in memory).
//! - Locked Apply: the engine's set-value (`0x02851BD0`) and set-state (`0x02853590`)
//!   implementations early-return while `mgr+0x191 != 0` (or `mgr+0x190 != 0`), so the
//!   bounds/state writes are no-ops while locked. Apply therefore uses the gated unlock,
//!   runs the apply plan, re-locks through `_LOCK_PROTAGONIST_RELATIONSHIP_LEVEL` (with a
//!   guarded flag write as fallback) and requires readback `value == target` and the
//!   original lock state (locked stays locked) before logging `result=ok`.
//! - Readback runs after every write and emits one log line per action. Never persisted
//!   to `ModMenu.ini` (story progress stays under the player's control).

use crate::player::{call_native, native_exists, native_ready, plausible_ptr, safe_read};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use windows::Win32::System::Threading::GetCurrentProcess;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn WriteProcessMemory(
        process: isize,
        address: usize,
        data: *const u8,
        size: usize,
        written: *mut usize,
    ) -> i32;
}

pub(crate) const MIN_VALUE: i32 = 0;
pub(crate) const MAX_VALUE: i32 = 100;
pub(crate) const VALUE_STEP: i32 = 5;
pub(crate) const DEFAULT_TARGET: i32 = 50;
pub(crate) const LOCK_CONFIRM_MS: u64 = 3_000;

// Verified 1.0.2.1 native hashes (VISE profiles/natives.1.0.2.1.json).
pub(crate) const NAT_GET_RELATIONSHIP_VALUE: u64 = 0x90E7_41FD_01D3_9097;
pub(crate) const NAT_GET_RELATIONSHIP_TIER: u64 = 0x1042_FF45_EADB_37E1;
pub(crate) const NAT_SET_RELATIONSHIP_VALUE: u64 = 0xE511_D254_B392_363D;
pub(crate) const NAT_SET_RELATIONSHIP_STATE: u64 = 0x3F29_BC09_7139_E9E0;
pub(crate) const NAT_SET_LOWER_BOUND: u64 = 0x2A5F_B5EB_F1CD_7145;
pub(crate) const NAT_SET_UPPER_BOUND: u64 = 0xB73A_05AB_FF4E_D420;
pub(crate) const NAT_CLEAR_LOWER_BOUND: u64 = 0x415C_CE4D_7FD2_2084;
pub(crate) const NAT_CLEAR_UPPER_BOUND: u64 = 0x1801_667A_89FC_9FD1;
pub(crate) const NAT_LOCK_LEVEL: u64 = 0x792F_BBF0_DA35_D0F9;
pub(crate) const NAT_IS_LEVEL_LOCKED: u64 = 0x7FDE_211B_F54D_8DD8;

// Build 1.0.2.1 data offsets (statically verified in game_scarlett_master.exe).
const BUILD_1021_IMAGE_SIZE: usize = 0x0B06_D000;
const BUILD_1021_TIMESTAMP: u32 = 0x6AF7_83D4;
const RVA_PLAYER_STORY_MGR: usize = 0x0A94_B7A8;
const OFF_UPPER_BOUND: usize = 0x188;
const OFF_LOWER_BOUND: usize = 0x18C;
const OFF_LOCKED_FLAG: usize = 0x191;

const CAP_READ: u32 = 1 << 0;
const CAP_WRITE: u32 = 1 << 1;
const CAP_SET_STATE: u32 = 1 << 2;
const CAP_LOCK: u32 = 1 << 3;
const CAP_UNLOCK: u32 = 1 << 4;

const POLL_TICKS: u32 = 10;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) struct Snapshot {
    pub valid: bool,
    pub value: i32,
    pub tier: u32,
    pub locked: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ApplyOp {
    SetLowerBound,
    SetUpperBound,
    SetValue,
    ClearLowerBound,
    ClearUpperBound,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct ApplyStep {
    pub op: ApplyOp,
    pub arg: i32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ApplyLockMode {
    StayUnlocked,
    UnlockApplyRelock,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct ApplyVerdict {
    pub result: &'static str,
    pub reason: Option<&'static str>,
}

/// How Apply handles the level lock: locked state is temporarily cleared (only
/// through the gated 1.0.2.1 flag path) so the engine accepts the value/state
/// writes, then restored. Unlocked Apply stays as it was. Locked Apply without
/// the gated unlock path is refused instead of pretending to write.
pub(crate) const fn apply_lock_mode(
    was_locked: bool,
    can_unlock: bool,
) -> Result<ApplyLockMode, &'static str> {
    if was_locked {
        if can_unlock {
            Ok(ApplyLockMode::UnlockApplyRelock)
        } else {
            Err("unlock_unavailable")
        }
    } else {
        Ok(ApplyLockMode::StayUnlocked)
    }
}

/// `result=ok` only when the value reached the target AND the final lock state
/// matches the original one (locked stays locked; unlocked stays unlocked).
/// A relock failure is reported as `failed`/`relock_failed` even if the value
/// moved, because the game was left unlocked. A failed value write while the
/// lock was restored stays `unconfirmed`/`readback_mismatch` with locked=true.
pub(crate) fn apply_verdict(
    target: i32,
    before_locked: Option<bool>,
    after: Option<Snapshot>,
    relock_failed: bool,
) -> ApplyVerdict {
    if relock_failed {
        return ApplyVerdict {
            result: "failed",
            reason: Some("relock_failed"),
        };
    }
    let Some(after) = after else {
        return ApplyVerdict {
            result: "unconfirmed",
            reason: Some("readback_mismatch"),
        };
    };
    if after.value != target {
        return ApplyVerdict {
            result: "unconfirmed",
            reason: Some("readback_mismatch"),
        };
    }
    match before_locked {
        Some(true) if !after.locked => ApplyVerdict {
            result: "failed",
            reason: Some("relock_failed"),
        },
        Some(false) if after.locked => ApplyVerdict {
            result: "unconfirmed",
            reason: Some("locked_mismatch"),
        },
        _ => ApplyVerdict {
            result: "ok",
            reason: None,
        },
    }
}

pub(crate) fn clamp_value(v: i32) -> i32 {
    v.clamp(MIN_VALUE, MAX_VALUE)
}

pub(crate) fn value_from_game(raw: f32) -> i32 {
    if !raw.is_finite() {
        return MIN_VALUE;
    }
    clamp_value(raw.clamp(MIN_VALUE as f32, MAX_VALUE as f32).round() as i32)
}

/// Grade/tier matching Kerosene's in-game verified thresholds for `0..=100`.
pub(crate) const fn grade_for_value(points: i32) -> i32 {
    if points < 21 {
        0
    } else if points < 61 {
        1
    } else if points < 86 {
        2
    } else {
        3
    }
}

pub(crate) const fn build_apply_plan(target: i32) -> [ApplyStep; 5] {
    let clamped = if target < MIN_VALUE {
        MIN_VALUE
    } else if target > MAX_VALUE {
        MAX_VALUE
    } else {
        target
    };
    [
        ApplyStep { op: ApplyOp::SetLowerBound, arg: MIN_VALUE },
        ApplyStep { op: ApplyOp::SetUpperBound, arg: MAX_VALUE },
        ApplyStep { op: ApplyOp::SetValue, arg: clamped },
        ApplyStep { op: ApplyOp::ClearLowerBound, arg: 0 },
        ApplyStep { op: ApplyOp::ClearUpperBound, arg: 0 },
    ]
}

pub(crate) fn fields_sane(low: i32, high: i32, locked: u8) -> bool {
    low >= MIN_VALUE && high <= MAX_VALUE && low <= high && locked <= 1
}

/// Live value for the merged "Lock Relationship Level" switch: strictly from
/// `_IS_PROTAGONIST_RELATIONSHIP_LEVEL_LOCKED` readback, never a stored guess.
/// Returns `None` (Not Available) when the readback is invalid or the required
/// lock/unlock path is unavailable.
pub(crate) fn lock_switch_value(snap: Snapshot, can_lock: bool, can_unlock: bool) -> Option<bool> {
    if !snap.valid {
        return None;
    }
    if snap.locked {
        can_unlock.then_some(true)
    } else {
        can_lock.then_some(false)
    }
}

pub(crate) fn format_status_text(snap: Snapshot, lang: crate::i18n::Language) -> String {
    if !snap.valid {
        return crate::i18n::tr(lang, "Unknown").to_string();
    }
    let tier_word = crate::i18n::tr(lang, "Tier");
    if snap.locked {
        let locked_word = crate::i18n::tr(lang, "Locked");
        format!("{} | {tier_word} {} | {locked_word}", clamp_value(snap.value), snap.tier)
    } else {
        format!("{} | {tier_word} {}", clamp_value(snap.value), snap.tier)
    }
}

pub(crate) fn format_action_log(
    op: &str,
    target: Option<i32>,
    before: Option<Snapshot>,
    after: Option<Snapshot>,
    result: &str,
    reason: Option<&str>,
) -> String {
    let mut s = format!("player: relationship_{op}");
    if let Some(t) = target {
        s.push_str(&format!(" target={t}"));
    }
    if let Some(b) = before {
        s.push_str(&format!(
            " before={}(tier={},locked={})",
            b.value, b.tier, b.locked
        ));
    }
    if let Some(a) = after {
        s.push_str(&format!(
            " after={}(tier={},locked={})",
            a.value, a.tier, a.locked
        ));
    }
    s.push_str(&format!(" result={result}"));
    if let Some(r) = reason {
        s.push_str(&format!(" reason={r}"));
    }
    s
}

#[derive(Clone, Copy, Debug)]
enum PendingCmd {
    Read,
    Apply(i32),
    Lock,
    Unlock,
}

static CAP_MASK: AtomicU32 = AtomicU32::new(0);
static BUILD_1021: AtomicBool = AtomicBool::new(false);
static GAME_BASE: AtomicUsize = AtomicUsize::new(0);
static FRAME: AtomicU32 = AtomicU32::new(0);
static SNAPSHOT: Mutex<Snapshot> = Mutex::new(Snapshot {
    valid: false,
    value: 0,
    tier: 0,
    locked: false,
});
static PENDING: Mutex<Option<PendingCmd>> = Mutex::new(None);

unsafe fn is_build_1021(base: usize, image_size: usize) -> bool {
    if base == 0 || image_size != BUILD_1021_IMAGE_SIZE {
        return false;
    }
    let Some(mz): Option<u16> = safe_read(base) else {
        return false;
    };
    if mz != 0x5A4D {
        return false;
    }
    let Some(pe_off): Option<u32> = safe_read(base.wrapping_add(0x3C)) else {
        return false;
    };
    let pe = pe_off as usize;
    if pe > 0x1000 || pe + 12 > image_size {
        return false;
    }
    let Some(sig): Option<u32> = safe_read(base.wrapping_add(pe)) else {
        return false;
    };
    let Some(stamp): Option<u32> = safe_read(base.wrapping_add(pe + 8)) else {
        return false;
    };
    sig == 0x0000_4550 && stamp == BUILD_1021_TIMESTAMP
}

unsafe fn safe_write_u8(addr: usize, value: u8) -> bool {
    if addr < 0x10000 {
        return false;
    }
    let mut written = 0usize;
    WriteProcessMemory(
        GetCurrentProcess().0 as isize,
        addr,
        &value as *const u8,
        1,
        &mut written,
    ) != 0
        && written == 1
}

pub(crate) unsafe fn init(base: usize, image_size: usize) {
    let ready = native_ready();
    let has = |h: u64| ready && native_exists(h);
    let mut caps = 0u32;

    if has(NAT_GET_RELATIONSHIP_VALUE)
        && has(NAT_GET_RELATIONSHIP_TIER)
        && has(NAT_IS_LEVEL_LOCKED)
    {
        caps |= CAP_READ;
    }
    if (caps & CAP_READ != 0)
        && has(NAT_SET_RELATIONSHIP_VALUE)
        && has(NAT_SET_LOWER_BOUND)
        && has(NAT_SET_UPPER_BOUND)
        && has(NAT_CLEAR_LOWER_BOUND)
        && has(NAT_CLEAR_UPPER_BOUND)
    {
        caps |= CAP_WRITE;
    }
    if has(NAT_SET_RELATIONSHIP_STATE) {
        caps |= CAP_SET_STATE;
    }
    if (caps & CAP_READ != 0) && has(NAT_LOCK_LEVEL) {
        caps |= CAP_LOCK;
    }
    let b1021 = is_build_1021(base, image_size);
    if (caps & CAP_READ != 0) && b1021 {
        caps |= CAP_UNLOCK;
    }

    BUILD_1021.store(b1021, Ordering::Release);
    GAME_BASE.store(base, Ordering::Release);
    CAP_MASK.store(caps, Ordering::Release);

    crate::log(format!(
        "player: relationship init read={} write={} set_state={} lock={} unlock_1021={} result={}",
        caps & CAP_READ != 0,
        caps & CAP_WRITE != 0,
        caps & CAP_SET_STATE != 0,
        caps & CAP_LOCK != 0,
        caps & CAP_UNLOCK != 0,
        if caps & CAP_READ != 0 { "ok" } else { "unavailable" },
    ));
}

pub(crate) fn can_read() -> bool {
    CAP_MASK.load(Ordering::Acquire) & CAP_READ != 0
}

pub(crate) fn can_write() -> bool {
    CAP_MASK.load(Ordering::Acquire) & CAP_WRITE != 0
}

pub(crate) fn can_lock() -> bool {
    CAP_MASK.load(Ordering::Acquire) & CAP_LOCK != 0
}

pub(crate) fn can_unlock() -> bool {
    CAP_MASK.load(Ordering::Acquire) & CAP_UNLOCK != 0
}

pub(crate) fn snapshot() -> Snapshot {
    *SNAPSHOT.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn lock_switch_state() -> Option<bool> {
    lock_switch_value(snapshot(), can_lock(), can_unlock())
}

#[cfg(test)]
pub(crate) static TEST_LOCK: Mutex<()> = Mutex::new(());

#[cfg(test)]
pub(crate) fn set_test_state(snap: Snapshot, lock_ok: bool, unlock_ok: bool) {
    let mut caps = if snap.valid {
        CAP_READ | CAP_WRITE | CAP_SET_STATE
    } else {
        0
    };
    if lock_ok {
        caps |= CAP_LOCK;
    }
    if unlock_ok {
        caps |= CAP_UNLOCK;
    }
    CAP_MASK.store(caps, Ordering::Release);
    *SNAPSHOT.lock().unwrap_or_else(|e| e.into_inner()) = snap;
}

#[cfg(test)]
pub(crate) fn clear_test_state() {
    CAP_MASK.store(0, Ordering::Release);
    *SNAPSHOT.lock().unwrap_or_else(|e| e.into_inner()) = Snapshot::default();
    *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

pub(crate) fn request_read() -> bool {
    if !can_read() {
        return false;
    }
    *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = Some(PendingCmd::Read);
    true
}

pub(crate) fn request_apply(target: i32) -> bool {
    let clamped = clamp_value(target);
    if !can_write() {
        crate::log(format_action_log(
            "apply",
            Some(clamped),
            None,
            None,
            "failed",
            Some("native_unavailable"),
        ));
        return false;
    }
    *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = Some(PendingCmd::Apply(clamped));
    true
}

pub(crate) fn request_lock() -> bool {
    if !can_lock() {
        crate::log(format_action_log(
            "lock",
            None,
            None,
            None,
            "failed",
            Some("native_unavailable"),
        ));
        return false;
    }
    *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = Some(PendingCmd::Lock);
    true
}

pub(crate) fn request_unlock() -> bool {
    if !can_unlock() {
        crate::log(format_action_log(
            "unlock",
            None,
            None,
            None,
            "failed",
            Some("build_unsupported"),
        ));
        return false;
    }
    *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = Some(PendingCmd::Unlock);
    true
}

unsafe fn sample_live() -> Option<Snapshot> {
    let Some(raw_v) = call_native(NAT_GET_RELATIONSHIP_VALUE, &[]) else {
        *SNAPSHOT.lock().unwrap_or_else(|e| e.into_inner()) = Snapshot::default();
        return None;
    };
    let Some(raw_locked) = call_native(NAT_IS_LEVEL_LOCKED, &[]) else {
        *SNAPSHOT.lock().unwrap_or_else(|e| e.into_inner()) = Snapshot::default();
        return None;
    };
    let val = value_from_game(f32::from_bits(raw_v[0] as u32));
    let tier = call_native(NAT_GET_RELATIONSHIP_TIER, &[])
        .map(|v| v[0] as u32)
        .unwrap_or(0);
    let locked = raw_locked[0] & 0xFF != 0;
    let snap = Snapshot {
        valid: true,
        value: val,
        tier,
        locked,
    };
    *SNAPSHOT.lock().unwrap_or_else(|e| e.into_inner()) = snap;
    Some(snap)
}

unsafe fn write_lock_flag_1021(locked: bool) -> Result<(), &'static str> {
    if !BUILD_1021.load(Ordering::Acquire) {
        return Err("build_unsupported");
    }
    let base = GAME_BASE.load(Ordering::Acquire);
    if base == 0 {
        return Err("no_image_base");
    }
    let Some(mgr): Option<usize> = safe_read(base.wrapping_add(RVA_PLAYER_STORY_MGR)) else {
        return Err("mgr_unreadable");
    };
    if !plausible_ptr(mgr) {
        return Err("mgr_null");
    }
    let Some(high): Option<i32> = safe_read(mgr.wrapping_add(OFF_UPPER_BOUND)) else {
        return Err("fields_unreadable");
    };
    let Some(low): Option<i32> = safe_read(mgr.wrapping_add(OFF_LOWER_BOUND)) else {
        return Err("fields_unreadable");
    };
    let Some(cur_locked): Option<u8> = safe_read(mgr.wrapping_add(OFF_LOCKED_FLAG)) else {
        return Err("fields_unreadable");
    };
    if !fields_sane(low, high, cur_locked) {
        return Err("fields_insane");
    }
    if !safe_write_u8(mgr.wrapping_add(OFF_LOCKED_FLAG), u8::from(locked)) {
        return Err("write_failed");
    }
    Ok(())
}

unsafe fn unlock_flag_1021() -> Result<(), &'static str> {
    write_lock_flag_1021(false)
}

unsafe fn apply_value_writes(caps: u32, target: i32) {
    for step in build_apply_plan(target) {
        match step.op {
            ApplyOp::SetLowerBound => {
                let _ = call_native(NAT_SET_LOWER_BOUND, &[step.arg as u32 as u64]);
            }
            ApplyOp::SetUpperBound => {
                let _ = call_native(NAT_SET_UPPER_BOUND, &[step.arg as u32 as u64]);
            }
            ApplyOp::SetValue => {
                let _ = call_native(NAT_SET_RELATIONSHIP_VALUE, &[step.arg as u32 as u64, 0]);
            }
            ApplyOp::ClearLowerBound => {
                let _ = call_native(NAT_CLEAR_LOWER_BOUND, &[]);
            }
            ApplyOp::ClearUpperBound => {
                let _ = call_native(NAT_CLEAR_UPPER_BOUND, &[]);
            }
        }
    }
    if caps & CAP_SET_STATE != 0 {
        let grade = grade_for_value(target);
        let _ = call_native(NAT_SET_RELATIONSHIP_STATE, &[grade as u32 as u64]);
    }
}

unsafe fn run_cmd(caps: u32, cmd: PendingCmd) {
    match cmd {
        PendingCmd::Read => {
            let snap = sample_live();
            crate::log(format_action_log(
                "read",
                None,
                None,
                snap,
                if snap.is_some() { "ok" } else { "failed" },
                if snap.is_some() { None } else { Some("native_call_failed") },
            ));
        }
        PendingCmd::Apply(target) => {
            let before = sample_live();
            let was_locked = before.is_some_and(|b| b.locked);
            let mode = match apply_lock_mode(was_locked, caps & CAP_UNLOCK != 0) {
                Ok(mode) => mode,
                Err(reason) => {
                    crate::log(format_action_log(
                        "apply",
                        Some(target),
                        before,
                        before,
                        "refused",
                        Some(reason),
                    ));
                    return;
                }
            };
            if mode == ApplyLockMode::UnlockApplyRelock {
                if let Err(reason) = write_lock_flag_1021(false) {
                    crate::log(format_action_log(
                        "apply",
                        Some(target),
                        before,
                        before,
                        "failed",
                        Some(reason),
                    ));
                    return;
                }
            }
            apply_value_writes(caps, target);
            let mut relock_failed = false;
            let after = if mode == ApplyLockMode::UnlockApplyRelock {
                // Re-lock through the game's own native first (same event/state as
                // the Lock switch); fall back to the gated flag write only if the
                // native did not latch, and always verify by readback.
                if caps & CAP_LOCK != 0 {
                    let _ = call_native(NAT_LOCK_LEVEL, &[]);
                }
                let mut probe = sample_live();
                if !probe.is_some_and(|a| a.locked) {
                    if write_lock_flag_1021(true).is_ok() {
                        probe = sample_live();
                    }
                    if !probe.is_some_and(|a| a.locked) {
                        relock_failed = true;
                    }
                }
                probe
            } else {
                sample_live()
            };
            let after_locked = before.map(|b| b.locked);
            let verdict = apply_verdict(target, after_locked, after, relock_failed);
            crate::log(format_action_log(
                "apply",
                Some(target),
                before,
                after,
                verdict.result,
                verdict.reason,
            ));
        }
        PendingCmd::Lock => {
            let before = sample_live();
            if before.is_some_and(|b| b.locked) {
                crate::log(format_action_log(
                    "lock",
                    None,
                    before,
                    before,
                    "noop",
                    Some("already_locked"),
                ));
                return;
            }
            let _ = call_native(NAT_LOCK_LEVEL, &[]);
            let after = sample_live();
            let locked = after.is_some_and(|a| a.locked);
            crate::log(format_action_log(
                "lock",
                None,
                before,
                after,
                if locked { "ok" } else { "unconfirmed" },
                if locked { None } else { Some("did_not_lock") },
            ));
        }
        PendingCmd::Unlock => {
            let before = sample_live();
            if before.is_some_and(|b| !b.locked) {
                crate::log(format_action_log(
                    "unlock",
                    None,
                    before,
                    before,
                    "noop",
                    Some("already_unlocked"),
                ));
                return;
            }
            match unlock_flag_1021() {
                Ok(()) => {
                    let after = sample_live();
                    let unlocked = after.is_some_and(|a| !a.locked);
                    crate::log(format_action_log(
                        "unlock",
                        None,
                        before,
                        after,
                        if unlocked { "ok" } else { "unconfirmed" },
                        if unlocked { None } else { Some("readback_still_locked") },
                    ));
                }
                Err(reason) => {
                    crate::log(format_action_log(
                        "unlock",
                        None,
                        before,
                        before,
                        "failed",
                        Some(reason),
                    ));
                }
            }
        }
    }
}

pub(crate) fn tick() {
    let caps = CAP_MASK.load(Ordering::Acquire);
    if caps & CAP_READ == 0 {
        return;
    }
    let frame = FRAME.fetch_add(1, Ordering::Relaxed);
    unsafe {
        if let Some(cmd) = PENDING.lock().unwrap_or_else(|e| e.into_inner()).take() {
            run_cmd(caps, cmd);
        } else if frame % POLL_TICKS == 0 {
            let _ = sample_live();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_hashes_and_offsets_match_1021_db() {
        assert_eq!(NAT_GET_RELATIONSHIP_VALUE, 0x90E741FD01D39097);
        assert_eq!(NAT_GET_RELATIONSHIP_TIER, 0x1042FF45EADB37E1);
        assert_eq!(NAT_SET_RELATIONSHIP_VALUE, 0xE511D254B392363D);
        assert_eq!(NAT_SET_RELATIONSHIP_STATE, 0x3F29BC097139E9E0);
        assert_eq!(NAT_SET_LOWER_BOUND, 0x2A5FB5EBF1CD7145);
        assert_eq!(NAT_SET_UPPER_BOUND, 0xB73A05ABFF4ED420);
        assert_eq!(NAT_CLEAR_LOWER_BOUND, 0x415CCE4D7FD22084);
        assert_eq!(NAT_CLEAR_UPPER_BOUND, 0x1801667A89FC9FD1);
        assert_eq!(NAT_LOCK_LEVEL, 0x792FBBF0DA35D0F9);
        assert_eq!(NAT_IS_LEVEL_LOCKED, 0x7FDE211BF54D8DD8);
        assert_eq!(RVA_PLAYER_STORY_MGR, 0x0A94B7A8);
        assert_eq!(OFF_UPPER_BOUND, 0x188);
        assert_eq!(OFF_LOWER_BOUND, 0x18C);
        assert_eq!(OFF_LOCKED_FLAG, 0x191);
    }

    #[test]
    fn apply_plan_and_grade_thresholds_are_exact() {
        let plan = build_apply_plan(135);
        assert_eq!(
            plan,
            [
                ApplyStep { op: ApplyOp::SetLowerBound, arg: 0 },
                ApplyStep { op: ApplyOp::SetUpperBound, arg: 100 },
                ApplyStep { op: ApplyOp::SetValue, arg: 100 },
                ApplyStep { op: ApplyOp::ClearLowerBound, arg: 0 },
                ApplyStep { op: ApplyOp::ClearUpperBound, arg: 0 },
            ]
        );
        assert_eq!(build_apply_plan(-12)[2].arg, 0);

        assert_eq!(value_from_game(f32::NAN), 0);
        assert_eq!(value_from_game(-5.0), 0);
        assert_eq!(value_from_game(69.6), 70);
        assert_eq!(value_from_game(120.0), 100);

        assert_eq!(grade_for_value(0), 0);
        assert_eq!(grade_for_value(20), 0);
        assert_eq!(grade_for_value(21), 1);
        assert_eq!(grade_for_value(60), 1);
        assert_eq!(grade_for_value(61), 2);
        assert_eq!(grade_for_value(85), 2);
        assert_eq!(grade_for_value(86), 3);
        assert_eq!(grade_for_value(100), 3);
    }

    #[test]
    fn sanity_check_and_formatting_are_stable() {
        assert!(fields_sane(0, 100, 0));
        assert!(fields_sane(22, 69, 1));
        assert!(!fields_sane(-1, 69, 0));
        assert!(!fields_sane(0, 101, 0));
        assert!(!fields_sane(70, 69, 0));
        assert!(!fields_sane(0, 100, 2));

        let invalid = Snapshot::default();
        assert_eq!(
            format_status_text(invalid, crate::i18n::Language::En),
            "Unknown"
        );
        let unlocked = Snapshot { valid: true, value: 75, tier: 2, locked: false };
        assert_eq!(
            format_status_text(unlocked, crate::i18n::Language::En),
            "75 | Tier 2"
        );
        let locked = Snapshot { valid: true, value: 75, tier: 2, locked: true };
        assert_eq!(
            format_status_text(locked, crate::i18n::Language::En),
            "75 | Tier 2 | Locked"
        );

        let line = format_action_log(
            "apply",
            Some(80),
            Some(Snapshot { valid: true, value: 50, tier: 1, locked: false }),
            Some(Snapshot { valid: true, value: 80, tier: 2, locked: false }),
            "ok",
            None,
        );
        assert_eq!(line.lines().count(), 1);
        assert!(line.contains("relationship_apply target=80"));
        assert!(line.contains("before=50(tier=1,locked=false)"));
        assert!(line.contains("after=80(tier=2,locked=false)"));
        assert!(line.contains("result=ok"));
    }

    #[test]
    fn lock_switch_state_follows_live_readback_never_guesses() {
        let invalid = Snapshot::default();
        assert_eq!(lock_switch_value(invalid, true, true), None);

        let unlocked = Snapshot { valid: true, value: 50, tier: 1, locked: false };
        assert_eq!(lock_switch_value(unlocked, true, true), Some(false));
        assert_eq!(lock_switch_value(unlocked, true, false), Some(false));
        assert_eq!(lock_switch_value(unlocked, false, true), None);

        let locked = Snapshot { valid: true, value: 50, tier: 1, locked: true };
        assert_eq!(lock_switch_value(locked, true, true), Some(true));
        assert_eq!(lock_switch_value(locked, false, true), Some(true));
        assert_eq!(lock_switch_value(locked, true, false), None);
    }

    #[test]
    fn locked_apply_uses_unlock_apply_relock_and_unlocked_stays_unchanged() {
        assert_eq!(
            apply_lock_mode(true, true),
            Ok(ApplyLockMode::UnlockApplyRelock)
        );
        assert_eq!(apply_lock_mode(true, false), Err("unlock_unavailable"));
        assert_eq!(apply_lock_mode(false, true), Ok(ApplyLockMode::StayUnlocked));
        assert_eq!(
            apply_lock_mode(false, false),
            Ok(ApplyLockMode::StayUnlocked)
        );
    }

    #[test]
    fn apply_verdict_requires_target_value_and_preserved_lock_state() {
        let locked_ok = Snapshot { valid: true, value: 0, tier: 0, locked: true };
        let v = apply_verdict(0, Some(true), Some(locked_ok), false);
        assert_eq!(v.result, "ok");
        assert_eq!(v.reason, None);

        // Locked apply that ends unlocked must be reported as failed, never ok.
        let leaked = Snapshot { valid: true, value: 0, tier: 0, locked: false };
        let v = apply_verdict(0, Some(true), Some(leaked), true);
        assert_eq!(v.result, "failed");
        assert_eq!(v.reason, Some("relock_failed"));
        let v = apply_verdict(0, Some(true), Some(leaked), false);
        assert_eq!(v.result, "failed");
        assert_eq!(v.reason, Some("relock_failed"));

        // Value write failed while locked: lock stays on, result is not ok.
        let unchanged = Snapshot { valid: true, value: 100, tier: 2, locked: true };
        let v = apply_verdict(0, Some(true), Some(unchanged), false);
        assert_eq!(v.result, "unconfirmed");
        assert_eq!(v.reason, Some("readback_mismatch"));
        assert_eq!(unchanged.locked, true);

        // Missing readback is never reported as ok.
        let v = apply_verdict(0, Some(true), None, true);
        assert_eq!(v.result, "failed");
        assert_eq!(v.reason, Some("relock_failed"));
        let v = apply_verdict(0, Some(false), None, false);
        assert_eq!(v.result, "unconfirmed");
        assert_eq!(v.reason, Some("readback_mismatch"));

        // Unlocked apply behaves as before: value must match and stay unlocked.
        let unlocked_ok = Snapshot { valid: true, value: 0, tier: 0, locked: false };
        let v = apply_verdict(0, Some(false), Some(unlocked_ok), false);
        assert_eq!(v.result, "ok");
        assert_eq!(v.reason, None);
        let v = apply_verdict(0, Some(false), Some(locked_ok), false);
        assert_eq!(v.result, "unconfirmed");
        assert_eq!(v.reason, Some("locked_mismatch"));
    }
}
