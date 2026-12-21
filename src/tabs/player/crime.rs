//! Crime record / heat / witnesses actions and the Crimes Add No Stars switch.
//!
//! Native ids / approach per VISE (MIT): "Clear Wanted Level Now", "Crimes Add
//! No Stars" and the "Criminal Record & Heat" page in trainer.cpp. The one-shot
//! actions are queued from the UI thread and run on the ViceHook script fiber
//! only; a missing capability leaves its row unavailable instead of crashing.
//!
//! Clear Wanted reuses the shared Player engine clear used by Clean Stolen
//! Vehicle (`apply_wanted(0)` -> SetWanted level 0 + CLEAR_PLAYER_WANTED_LEVEL
//! + clear_heat), retried for a short bounded window so an active chase cannot
//! re-raise it before the final readback. `result=ok` is emitted only when the
//! readback reaches wanted level 0 and heat floor 0.
//!
//! LAW::_ABSOLVE_PED_CRIMES is verified with LAW::GET_WANTED_SCORE readback.
//! VISE marks the other LAW:: calls (`_CLEAR_CRIME_RECORD_FOR_PED`,
//! `_ABSOLVE_PED_FROM_WITNESSES`) and their layouts unconfirmed on build
//! 1.0.2.1 and exposes no game-state getter for them here, so those actions log
//! `result=unverified reason=no_readback` instead of claiming success.
//!
//! Crimes Add No Stars pushes `SET_WANTED_ACTION_IGNORED_FOR_PED` (the same
//! hash the Never Wanted hold uses for its disable flag), once per change and
//! periodically while on so a Never Wanted release cannot silently drop it.

use crate::player::{WantedSnapshot, call_native, native_exists, native_ready};
use std::sync::{
    Mutex,
    atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering},
};

/// `PLAYER::PLAYER_PED_ID() -> Ped`.
pub(crate) const PLAYER_PED_ID: u64 = 0x6471_F11F_F69D_8A77;
/// `PLAYER::CLEAR_PLAYER_WANTED_LEVEL(Ped) -> void`, ids per VISE (MIT).
pub(crate) const CLEAR_WANTED_NATIVE: u64 = 0x6D73_8559_B1B4_6693;
/// `LAW::GET_WANTED_SCORE(Ped) -> i32`, ids per VISE (MIT).
pub(crate) const GET_WANTED_SCORE_NATIVE: u64 = 0xB7E0_9B74_22A0_29FE;
/// `LAW::_CLEAR_CRIME_RECORD_FOR_PED(Ped, b) -> void`, ids per VISE (MIT).
pub(crate) const CLEAR_CRIME_RECORD_NATIVE: u64 = 0xDE5E_897C_7604_1647;
/// `LAW::_ABSOLVE_PED_CRIMES(Ped, i32, h) -> void`, ids per VISE (MIT).
pub(crate) const ABSOLVE_CRIMES_NATIVE: u64 = 0x86C2_F731_EA52_8E4D;
/// `LAW::_ABSOLVE_PED_FROM_WITNESSES(Ped, i32, b) -> void`, ids per VISE (MIT).
pub(crate) const ABSOLVE_WITNESSES_NATIVE: u64 = 0x18C6_0475_1D80_CE34;
/// `LAW::_SET_WANTED_ACTION_IGNORED_FOR_PED(Ped, b) -> void`, ids per VISE (MIT).
pub(crate) const CRIMES_NO_STARS_NATIVE: u64 = 0xC6E0_04E4_798B_2EC7;

const CRIMES_NO_STARS_BIT: u32 = 1 << 4;
const NO_STARS_REFRESH_TICKS: u32 = 4;
// The script fiber runs about 8 times per second. Retry for a short bounded
// window so dispatch/witness updates cannot immediately re-raise the stars.
const CLEAR_WANTED_MAX_TRIES: u32 = 16;
const CLEAR_WANTED_STABLE_TRIES: u32 = 8;

pub(crate) const APPLIED_UNKNOWN: u8 = 0;
pub(crate) const APPLIED_OFF: u8 = 1;
pub(crate) const APPLIED_ON: u8 = 2;

/// One-shot crime actions exposed on Player > Wanted.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Action {
    ClearWanted = 0,
    ClearCrimeRecord = 1,
    ClearHeat = 2,
    ClearWitnesses = 3,
}

impl Action {
    pub(crate) const ALL: [Action; 4] = [
        Self::ClearWanted,
        Self::ClearCrimeRecord,
        Self::ClearHeat,
        Self::ClearWitnesses,
    ];

    pub(crate) const fn index(self) -> usize {
        self as usize
    }

    pub(crate) const fn bit(self) -> u32 {
        1u32 << self.index()
    }

    pub(crate) const fn log_name(self) -> &'static str {
        match self {
            Self::ClearWanted => "clear_wanted",
            Self::ClearCrimeRecord => "clear_crime_record",
            Self::ClearHeat => "clear_heat",
            Self::ClearWitnesses => "clear_witnesses",
        }
    }

    pub(crate) const fn native_hash(self) -> u64 {
        match self {
            Self::ClearWanted => CLEAR_WANTED_NATIVE,
            Self::ClearCrimeRecord => CLEAR_CRIME_RECORD_NATIVE,
            Self::ClearHeat => ABSOLVE_CRIMES_NATIVE,
            Self::ClearWitnesses => ABSOLVE_WITNESSES_NATIVE,
        }
    }

    pub(crate) const fn native_name(self) -> &'static str {
        match self {
            Self::ClearWanted => "PLAYER::CLEAR_PLAYER_WANTED_LEVEL",
            Self::ClearCrimeRecord => "LAW::_CLEAR_CRIME_RECORD_FOR_PED",
            Self::ClearHeat => "LAW::_ABSOLVE_PED_CRIMES",
            Self::ClearWitnesses => "LAW::_ABSOLVE_PED_FROM_WITNESSES",
        }
    }

    /// Native argument cells for `ped` (a Ped handle is two u64 cells; bool,
    /// i32 and a default NativeHandle are pushed like ViceHook/VISE do).
    pub(crate) const fn args(self, ped: [u64; 2]) -> ([u64; 5], usize) {
        match self {
            Self::ClearWanted => ([ped[0], ped[1], 0, 0, 0], 2),
            Self::ClearCrimeRecord => ([ped[0], ped[1], 1, 0, 0], 3),
            Self::ClearHeat => ([ped[0], ped[1], 0, 0, 0], 5),
            Self::ClearWitnesses => ([ped[0], ped[1], 0, 1, 0], 4),
        }
    }
}

static CAP_MASK: AtomicU32 = AtomicU32::new(0);
static PENDING: AtomicU32 = AtomicU32::new(0);
static FRAME: AtomicU32 = AtomicU32::new(0);
static NO_STARS_DESIRED: AtomicBool = AtomicBool::new(false);
static NO_STARS_APPLIED: AtomicU8 = AtomicU8::new(APPLIED_UNKNOWN);
static NO_STARS_FAILED: AtomicBool = AtomicBool::new(false);

/// Resolves the ViceHook native exports through the Player engine and probes
/// each crime native (called once on the fiber after `engine::init`).
pub(crate) unsafe fn init() {
    let ready = native_ready();
    let has = |h: u64| ready && native_exists(h);
    let has_ped = has(PLAYER_PED_ID);
    let mut caps = 0u32;
    for action in Action::ALL {
        let supported = match action {
            // Clear Wanted runs through the shared Player engine clear path.
            Action::ClearWanted => crate::player::can_wanted(),
            _ => has(action.native_hash()),
        };
        if has_ped && supported {
            caps |= action.bit();
        }
    }
    if has_ped && has(CRIMES_NO_STARS_NATIVE) {
        caps |= CRIMES_NO_STARS_BIT;
    }
    CAP_MASK.store(caps, Ordering::Release);
    crate::log(format!(
        "player: crime init clear_wanted={} clear_crime_record={} clear_heat={} clear_witnesses={} crimes_add_no_stars={} result={}",
        available_in(caps, Action::ClearWanted),
        available_in(caps, Action::ClearCrimeRecord),
        available_in(caps, Action::ClearHeat),
        available_in(caps, Action::ClearWitnesses),
        caps & CRIMES_NO_STARS_BIT != 0,
        if caps != 0 { "ok" } else { "unavailable" },
    ));
}

pub(crate) fn available_in(mask: u32, action: Action) -> bool {
    mask & action.bit() != 0
}

pub(crate) fn available(action: Action) -> bool {
    available_in(CAP_MASK.load(Ordering::Acquire), action)
}

pub(crate) fn can_crimes_no_stars() -> bool {
    CAP_MASK.load(Ordering::Acquire) & CRIMES_NO_STARS_BIT != 0
}

/// UI thread: queues one action for the next fiber tick. Returns false when
/// the native is unavailable or the request could not be queued.
pub(crate) fn request(action: Action) -> bool {
    if !available(action) {
        return false;
    }
    PENDING.fetch_or(action.bit(), Ordering::AcqRel);
    true
}

pub(crate) fn crimes_no_stars() -> bool {
    NO_STARS_DESIRED.load(Ordering::Acquire)
}

/// UI thread: desired Crimes Add No Stars state; the fiber applies it.
pub(crate) fn set_crimes_no_stars(on: bool) {
    NO_STARS_DESIRED.store(on, Ordering::Release);
}

/// Pure transition for Crimes Add No Stars: `Some(on)` is the state to push,
/// `None` when nothing needs calling. While on, refresh periodically so the
/// Never Wanted release (`SET_WANTED_ACTION_IGNORED_FOR_PED(ped, false)`) is
/// overwritten again.
pub(crate) fn no_stars_step(desired: bool, applied: u8, refresh_due: bool) -> Option<bool> {
    match (desired, applied) {
        (true, APPLIED_ON) => refresh_due.then_some(true),
        (true, _) => Some(true),
        (false, APPLIED_ON) => Some(false),
        (false, _) => None,
    }
}

pub(crate) fn action_failure_reason(
    available: bool,
    ped_present: bool,
    call_ok: bool,
) -> Option<&'static str> {
    if !available {
        Some("native_unavailable")
    } else if !ped_present {
        Some("no_player_ped")
    } else if !call_ok {
        Some("native_call_failed")
    } else {
        None
    }
}

pub(crate) fn format_action_failure(action: Action, reason: &str) -> String {
    let hash = action.native_hash();
    let name = action.native_name();
    format!(
        "player: {} result=failed reason={reason} natives=0x{hash:016X}({name})",
        action.log_name()
    )
}

/// LAW actions without a verified game-state getter must not claim `ok`.
pub(crate) fn format_unverified_log(action: Action) -> String {
    let hash = action.native_hash();
    let name = action.native_name();
    format!(
        "player: {} result=unverified reason=no_readback natives=0x{hash:016X}({name})",
        action.log_name()
    )
}

fn wanted_value(snapshot: Option<WantedSnapshot>) -> String {
    snapshot.map_or_else(|| "unknown".to_string(), |s| s.combined().to_string())
}

fn heat_value(snapshot: Option<WantedSnapshot>) -> String {
    snapshot.map_or_else(|| "unknown".to_string(), |s| s.heat.to_string())
}

fn floor_value(snapshot: Option<WantedSnapshot>) -> String {
    match snapshot {
        None => "unknown".to_string(),
        Some(s) => s
            .floor
            .map_or_else(|| "none".to_string(), |v| v.to_string()),
    }
}

pub(crate) fn wanted_clear_reason(
    before: Option<WantedSnapshot>,
    after: Option<WantedSnapshot>,
) -> Option<&'static str> {
    if before.is_none() && after.is_none() {
        return Some("no_player_ped");
    }
    let Some(after) = after else {
        return Some("readback_unavailable");
    };
    if before.is_none() {
        return Some("readback_unavailable");
    }
    if after.combined() > 0 {
        Some("wanted_not_cleared")
    } else if after.floor.unwrap_or(0) != 0 {
        Some("floor_not_cleared")
    } else {
        None
    }
}

pub(crate) fn format_clear_wanted_log(
    before: Option<WantedSnapshot>,
    after: Option<WantedSnapshot>,
    tries: u32,
    reason: Option<&str>,
) -> String {
    let hash = CLEAR_WANTED_NATIVE;
    let name = Action::ClearWanted.native_name();
    let result = match reason {
        None => "result=ok".to_string(),
        Some(reason) => format!("result=failed reason={reason}"),
    };
    format!(
        "player: clear_wanted wanted={}->{} heat={}->{} floor={}->{} tries={tries} path=player_shared {result} natives=0x{hash:016X}({name})",
        wanted_value(before),
        wanted_value(after),
        heat_value(before),
        heat_value(after),
        floor_value(before),
        floor_value(after),
    )
}

fn wanted_score_text(value: Option<i32>) -> String {
    value.map_or_else(|| "unknown".to_string(), |v| v.to_string())
}

pub(crate) fn format_heat_action_log(before: Option<i32>, after: Option<i32>) -> String {
    let hash = ABSOLVE_CRIMES_NATIVE;
    let name = Action::ClearHeat.native_name();
    let reason = if before.is_none() || after.is_none() {
        Some("readback_unavailable")
    } else if after != Some(0) {
        Some("heat_not_cleared")
    } else {
        None
    };
    let result = match reason {
        None => "result=ok".to_string(),
        Some(reason) => format!("result=failed reason={reason}"),
    };
    format!(
        "player: clear_heat heat_score={}->{} {result} natives=0x{hash:016X}({name})",
        wanted_score_text(before),
        wanted_score_text(after),
    )
}

pub(crate) fn wanted_clear_done(tries: u32, zero_streak: u32, cleared: bool) -> bool {
    (cleared && zero_streak >= CLEAR_WANTED_STABLE_TRIES) || tries >= CLEAR_WANTED_MAX_TRIES
}

pub(crate) fn format_no_stars_log(on: bool, reason: Option<&str>) -> String {
    let state = if on { "on" } else { "off" };
    match reason {
        None => format!(
            "player: crimes_no_stars={state} result=ok natives=0x{:016X}(LAW::_SET_WANTED_ACTION_IGNORED_FOR_PED)",
            CRIMES_NO_STARS_NATIVE
        ),
        Some(reason) => format!(
            "player: crimes_no_stars={state} result=failed reason={reason} natives=0x{:016X}(LAW::_SET_WANTED_ACTION_IGNORED_FOR_PED)",
            CRIMES_NO_STARS_NATIVE
        ),
    }
}

unsafe fn player_handle() -> Option<[u64; 2]> {
    let out = call_native(PLAYER_PED_ID, &[])?;
    (out[0] != 0 || out[1] != 0).then_some(out)
}

unsafe fn wanted_score(ped: [u64; 2]) -> Option<i32> {
    if !native_exists(GET_WANTED_SCORE_NATIVE) {
        return None;
    }
    let out = call_native(GET_WANTED_SCORE_NATIVE, &[ped[0], ped[1]])?;
    let score = out[0] as i32;
    (score >= 0).then_some(score)
}

#[derive(Clone, Copy)]
struct ClearWantedJob {
    before: Option<WantedSnapshot>,
    tries: u32,
    zero_streak: u32,
}

static CLEAR_WANTED_JOB: Mutex<Option<ClearWantedJob>> = Mutex::new(None);

fn start_clear_wanted_job() {
    let mut job = CLEAR_WANTED_JOB
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if job.is_none() {
        *job = Some(ClearWantedJob {
            before: unsafe { crate::player::wanted_snapshot() },
            tries: 0,
            zero_streak: 0,
        });
    }
}

fn step_clear_wanted_job() {
    let mut guard = CLEAR_WANTED_JOB
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let Some(job) = guard.as_mut() else {
        return;
    };
    let peek = unsafe { crate::player::wanted_snapshot() };
    let should_clear = job.tries == 0 || !peek.is_some_and(WantedSnapshot::cleared);
    job.tries = job.tries.saturating_add(1);
    let after = if should_clear {
        unsafe { crate::player::clear_wanted_once() }
    } else {
        peek
    };
    let cleared = after.is_some_and(WantedSnapshot::cleared);
    if cleared {
        job.zero_streak = job.zero_streak.saturating_add(1);
    } else {
        job.zero_streak = 0;
    }
    if !wanted_clear_done(job.tries, job.zero_streak, cleared) {
        return;
    }
    let reason = wanted_clear_reason(job.before, after);
    crate::log(format_clear_wanted_log(
        job.before,
        after,
        job.tries,
        reason,
    ));
    *guard = None;
}

fn run_actions(mask: u32) {
    let ped = unsafe { player_handle() };
    for action in Action::ALL {
        if action == Action::ClearWanted || mask & action.bit() == 0 {
            continue;
        }
        if !available(action) {
            crate::log(format_action_failure(action, "native_unavailable"));
            continue;
        }
        let Some(me) = ped else {
            crate::log(format_action_failure(action, "no_player_ped"));
            continue;
        };
        let (args, len) = action.args(me);
        let before_heat = if action == Action::ClearHeat {
            unsafe { wanted_score(me) }
        } else {
            None
        };
        let call_ok = unsafe { call_native(action.native_hash(), &args[..len]).is_some() };
        if !call_ok {
            crate::log(format_action_failure(action, "native_call_failed"));
            continue;
        }
        match action {
            Action::ClearHeat => {
                let after_heat = unsafe { wanted_score(me) };
                crate::log(format_heat_action_log(before_heat, after_heat));
            }
            Action::ClearCrimeRecord | Action::ClearWitnesses => {
                crate::log(format_unverified_log(action));
            }
            Action::ClearWanted => {}
        }
    }
}

fn tick_crimes_no_stars(frame: u32) {
    let desired = NO_STARS_DESIRED.load(Ordering::Acquire);
    let applied = NO_STARS_APPLIED.load(Ordering::Acquire);
    let refresh_due = frame % NO_STARS_REFRESH_TICKS == 0;
    let Some(push_on) = no_stars_step(desired, applied, refresh_due) else {
        return;
    };
    if !can_crimes_no_stars() {
        return;
    }
    let announce = !(desired && applied == APPLIED_ON);
    let Some(me) = (unsafe { player_handle() }) else {
        if !NO_STARS_FAILED.swap(true, Ordering::AcqRel) {
            crate::log(format_no_stars_log(desired, Some("no_player_ped")));
        }
        return;
    };
    let call_ok = unsafe {
        call_native(CRIMES_NO_STARS_NATIVE, &[me[0], me[1], u64::from(push_on)]).is_some()
    };
    if call_ok {
        NO_STARS_APPLIED.store(
            if push_on { APPLIED_ON } else { APPLIED_OFF },
            Ordering::Release,
        );
        NO_STARS_FAILED.store(false, Ordering::Release);
        if announce {
            crate::log(format_no_stars_log(desired, None));
        }
    } else if !NO_STARS_FAILED.swap(true, Ordering::AcqRel) {
        crate::log(format_no_stars_log(desired, Some("native_call_failed")));
    }
}

/// Called on the ViceHook script fiber after the Player engine tick.
pub(crate) fn tick() {
    if CAP_MASK.load(Ordering::Acquire) == 0 {
        return;
    }
    let frame = FRAME.fetch_add(1, Ordering::Relaxed);
    let mask = PENDING.swap(0, Ordering::AcqRel);
    if mask & Action::ClearWanted.bit() != 0 {
        start_clear_wanted_job();
    }
    let law_mask = mask & !Action::ClearWanted.bit();
    if law_mask != 0 {
        run_actions(law_mask);
    }
    step_clear_wanted_job();
    tick_crimes_no_stars(frame);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::tab::{Tab, Widget};
    use crate::keys::ENTER;
    use crate::menu::Menu;
    use crate::tabs::player::{
        self, CLEAR_CRIME_RECORD, CLEAR_HEAT, CLEAR_WANTED, CLEAR_WITNESSES, CRIMES_NO_STARS,
        LOCAL_WANTED, LONG_GUNS_ROW, PLAYER_NO_POLICE, PLAYER_WANTED_LEVEL, TAB, WANTED_PAGE,
    };

    #[test]
    fn native_ids_and_argument_layouts_match_vise() {
        assert_eq!(PLAYER_PED_ID, 0x6471F11FF69D8A77);
        assert_eq!(CLEAR_WANTED_NATIVE, 0x6D738559B1B46693);
        assert_eq!(GET_WANTED_SCORE_NATIVE, 0xB7E09B7422A029FE);
        assert_eq!(CLEAR_CRIME_RECORD_NATIVE, 0xDE5E897C76041647);
        assert_eq!(ABSOLVE_CRIMES_NATIVE, 0x86C2F731EA528E4D);
        assert_eq!(ABSOLVE_WITNESSES_NATIVE, 0x18C604751D80CE34);
        assert_eq!(CRIMES_NO_STARS_NATIVE, 0xC6E004E4798B2EC7);
        assert_eq!(
            Action::ALL.map(Action::native_hash),
            [
                CLEAR_WANTED_NATIVE,
                CLEAR_CRIME_RECORD_NATIVE,
                ABSOLVE_CRIMES_NATIVE,
                ABSOLVE_WITNESSES_NATIVE
            ]
        );

        let ped = [0x1122_3344_5566_7788u64, 0x99AA_BBCC_DDEE_FF00u64];
        let (args, len) = Action::ClearWanted.args(ped);
        assert_eq!(&args[..len], &ped);
        let (args, len) = Action::ClearCrimeRecord.args(ped);
        assert_eq!(&args[..len], &[ped[0], ped[1], 1]);
        // ABSOLVE_PED_CRIMES: Ped (2 cells), i32 0, empty NativeHandle (2 cells).
        let (args, len) = Action::ClearHeat.args(ped);
        assert_eq!(&args[..len], &[ped[0], ped[1], 0, 0, 0]);
        // ABSOLVE_PED_FROM_WITNESSES: Ped (2 cells), i32 0, bool true.
        let (args, len) = Action::ClearWitnesses.args(ped);
        assert_eq!(&args[..len], &[ped[0], ped[1], 0, 1]);

        let mut bits = 0u32;
        for action in Action::ALL {
            assert_eq!(bits & action.bit(), 0, "duplicate action bit");
            bits |= action.bit();
            assert!(available_in(u32::MAX, action));
        }
        assert_eq!(bits & CRIMES_NO_STARS_BIT, 0);
        assert_eq!(bits.count_ones(), 4);
    }

    #[test]
    fn crimes_no_stars_transitions_push_only_on_change_or_refresh() {
        assert_eq!(no_stars_step(false, APPLIED_UNKNOWN, false), None);
        assert_eq!(no_stars_step(false, APPLIED_OFF, true), None);
        assert_eq!(no_stars_step(true, APPLIED_UNKNOWN, false), Some(true));
        assert_eq!(no_stars_step(true, APPLIED_OFF, false), Some(true));
        assert_eq!(no_stars_step(true, APPLIED_ON, false), None);
        assert_eq!(no_stars_step(true, APPLIED_ON, true), Some(true));
        assert_eq!(no_stars_step(false, APPLIED_ON, false), Some(false));
        assert_eq!(no_stars_step(false, APPLIED_ON, true), Some(false));
    }

    #[test]
    fn action_outcomes_and_one_line_logs_are_stable() {
        assert_eq!(action_failure_reason(true, true, true), None);
        assert_eq!(
            action_failure_reason(false, true, false),
            Some("native_unavailable")
        );
        assert_eq!(
            action_failure_reason(true, false, false),
            Some("no_player_ped")
        );
        assert_eq!(
            action_failure_reason(true, true, false),
            Some("native_call_failed")
        );

        let failed = format_action_failure(Action::ClearHeat, "no_player_ped");
        assert_eq!(
            failed,
            "player: clear_heat result=failed reason=no_player_ped natives=0x86C2F731EA528E4D(LAW::_ABSOLVE_PED_CRIMES)"
        );
        assert_eq!(failed.lines().count(), 1);

        assert_eq!(
            format_unverified_log(Action::ClearCrimeRecord),
            "player: clear_crime_record result=unverified reason=no_readback natives=0xDE5E897C76041647(LAW::_CLEAR_CRIME_RECORD_FOR_PED)"
        );
        assert_eq!(
            format_unverified_log(Action::ClearWitnesses),
            "player: clear_witnesses result=unverified reason=no_readback natives=0x18C604751D80CE34(LAW::_ABSOLVE_PED_FROM_WITNESSES)"
        );
        assert_eq!(
            format_heat_action_log(Some(1000), Some(0)),
            "player: clear_heat heat_score=1000->0 result=ok natives=0x86C2F731EA528E4D(LAW::_ABSOLVE_PED_CRIMES)"
        );
        assert_eq!(
            format_heat_action_log(Some(1000), Some(400)),
            "player: clear_heat heat_score=1000->400 result=failed reason=heat_not_cleared natives=0x86C2F731EA528E4D(LAW::_ABSOLVE_PED_CRIMES)"
        );
        assert_eq!(
            format_heat_action_log(Some(1000), None),
            "player: clear_heat heat_score=1000->unknown result=failed reason=readback_unavailable natives=0x86C2F731EA528E4D(LAW::_ABSOLVE_PED_CRIMES)"
        );

        assert_eq!(
            format_no_stars_log(true, None),
            "player: crimes_no_stars=on result=ok natives=0xC6E004E4798B2EC7(LAW::_SET_WANTED_ACTION_IGNORED_FOR_PED)"
        );
        assert_eq!(
            format_no_stars_log(false, Some("native_call_failed")),
            "player: crimes_no_stars=off result=failed reason=native_call_failed natives=0xC6E004E4798B2EC7(LAW::_SET_WANTED_ACTION_IGNORED_FOR_PED)"
        );
    }

    #[test]
    fn clear_wanted_logs_readback_and_only_reports_ok_at_zero() {
        let before = WantedSnapshot {
            level: 3,
            heat: 3,
            floor: Some(3),
        };
        let cleared = WantedSnapshot {
            level: 0,
            heat: 0,
            floor: None,
        };
        assert!(cleared.cleared());
        assert!(WantedSnapshot {
            level: 0,
            heat: 0,
            floor: Some(0)
        }
        .cleared());
        assert_eq!(wanted_clear_reason(Some(before), Some(cleared)), None);
        let line = format_clear_wanted_log(Some(before), Some(cleared), 8, None);
        assert_eq!(
            line,
            "player: clear_wanted wanted=3->0 heat=3->0 floor=3->none tries=8 path=player_shared result=ok natives=0x6D738559B1B46693(PLAYER::CLEAR_PLAYER_WANTED_LEVEL)"
        );
        assert_eq!(line.lines().count(), 1);

        let still = WantedSnapshot {
            level: 2,
            heat: 2,
            floor: Some(2),
        };
        let reason = wanted_clear_reason(Some(before), Some(still));
        assert_eq!(reason, Some("wanted_not_cleared"));
        let failed = format_clear_wanted_log(Some(before), Some(still), 16, reason);
        assert!(failed.contains(
            "wanted=3->2 heat=3->2 floor=3->2 tries=16 path=player_shared result=failed reason=wanted_not_cleared natives=0x6D738559B1B46693"
        ));
        assert_eq!(failed.lines().count(), 1);

        let floor_left = WantedSnapshot {
            level: 0,
            heat: 0,
            floor: Some(2),
        };
        assert!(!floor_left.cleared());
        assert_eq!(
            wanted_clear_reason(Some(before), Some(floor_left)),
            Some("floor_not_cleared")
        );
        assert_eq!(wanted_clear_reason(None, None), Some("no_player_ped"));
        assert_eq!(
            wanted_clear_reason(Some(before), None),
            Some("readback_unavailable")
        );
        assert_eq!(
            wanted_clear_reason(None, Some(cleared)),
            Some("readback_unavailable")
        );
    }

    #[test]
    fn wanted_clear_followup_is_bounded_and_requires_stable_zero() {
        assert!(!wanted_clear_done(1, 1, true));
        assert!(!wanted_clear_done(3, 3, true));
        assert!(!wanted_clear_done(5, 0, false));
        assert!(wanted_clear_done(8, CLEAR_WANTED_STABLE_TRIES, true));
        assert!(wanted_clear_done(CLEAR_WANTED_MAX_TRIES, 0, false));
        assert!(wanted_clear_done(CLEAR_WANTED_MAX_TRIES, 1, true));
        assert!(CLEAR_WANTED_STABLE_TRIES < CLEAR_WANTED_MAX_TRIES);
    }

    #[test]
    fn wanted_page_rows_show_actions_and_switch_next_to_never_wanted() {
        let mut m = Menu::fake();
        m.page = WANTED_PAGE;
        let expected = [
            ("Wanted Level", 0u8, PLAYER_WANTED_LEVEL),
            ("Never Wanted", 0, PLAYER_NO_POLICE),
            ("Clear Wanted", 1, CLEAR_WANTED),
            ("Clear Crime Record", 1, CLEAR_CRIME_RECORD),
            ("Clear Heat", 1, CLEAR_HEAT),
            ("Clear Witnesses", 1, CLEAR_WITNESSES),
            ("Crimes Add No Stars", 2, CRIMES_NO_STARS),
            ("NPCs Ignore Slung Guns", 0, LONG_GUNS_ROW),
        ];
        assert_eq!(m.count(), expected.len());
        let defaults = player::default_values();
        for (row, &(label, kind, id)) in expected.iter().enumerate() {
            assert_eq!(m.index(row), id, "row {row}");
            let view = m.row_view(row);
            assert_eq!(view.label, label);
            assert!(view.available, "row {row} ({label}) available");
            match kind {
                1 => {
                    assert!(matches!(view.widget, Widget::Action { .. }), "{label}");
                    assert!(player::is_action(id));
                    assert!(!player::player_saved(id));
                }
                2 => {
                    assert!(matches!(view.widget, Widget::Switch { on: false }), "{label}");
                    assert!(player::is_switch(id));
                    assert!(player::player_saved(id));
                    assert!(player::is_resettable_row(id));
                }
                _ => {}
            }
            assert_eq!(m.tabs.player.values[id], defaults[id]);
        }
        assert_eq!(
            player::player_rows(LOCAL_WANTED).unwrap(),
            &[
                PLAYER_WANTED_LEVEL,
                PLAYER_NO_POLICE,
                CLEAR_WANTED,
                CLEAR_CRIME_RECORD,
                CLEAR_HEAT,
                CLEAR_WITNESSES,
                CRIMES_NO_STARS,
                LONG_GUNS_ROW
            ]
        );
        assert!(
            !TAB.entries(&m, LOCAL_WANTED)
                .iter()
                .any(|e| matches!(e, crate::core::tab::Entry::Header(_)))
        );

        // Favourites/keybinds use the usual row:Player.<Key> tokens.
        for (id, key) in [
            (CLEAR_WANTED, "ClearWanted"),
            (CLEAR_CRIME_RECORD, "ClearCrimeRecord"),
            (CLEAR_HEAT, "ClearHeat"),
            (CLEAR_WITNESSES, "ClearWitnesses"),
            (CRIMES_NO_STARS, "CrimesAddNoStars"),
        ] {
            let token = TAB.encode_row(id).expect("row token");
            assert_eq!(token, format!("row:Player.{key}"));
            assert_eq!(TAB.decode_row("Player", key), Some(id));
            assert!(TAB.favorite_row_ids().contains(&id));
        }

        // An unavailable native renders as a disabled row; a queued request is refused.
        m.tabs.player.values[CLEAR_HEAT] = None;
        let row = expected.iter().position(|e| e.2 == CLEAR_HEAT).unwrap();
        let view = m.row_view(row);
        assert!(!view.available);
        assert!(matches!(view.widget, Widget::Action { .. }));
        assert!(!request(Action::ClearHeat));
        assert_eq!(PENDING.load(Ordering::Acquire) & Action::ClearHeat.bit(), 0);

        // Switch interaction in the static menu toggles its stored value only.
        m.page = WANTED_PAGE;
        m.row = expected.iter().position(|e| e.2 == CRIMES_NO_STARS).unwrap();
        m.press(ENTER);
        assert_eq!(m.tabs.player.values[CRIMES_NO_STARS], Some(1.));
        m.press(ENTER);
        assert_eq!(m.tabs.player.values[CRIMES_NO_STARS], Some(0.));
    }

    #[test]
    fn crimes_add_no_stars_ini_roundtrip_and_reset() {
        let path = std::env::temp_dir().join(format!("modmenu-crime-{}.ini", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut m = Menu::fake();
        m.tabs.player.values[CRIMES_NO_STARS] = Some(1.);
        m.tabs.player.dirty[CRIMES_NO_STARS] = Some(1.);
        assert!(m.save_to(&path));
        let ini = std::fs::read_to_string(&path).unwrap();
        assert!(ini.contains("CrimesAddNoStars = 1"), "{ini}");
        let mut loaded = Menu::fake();
        TAB.load(&mut loaded, &path);
        assert_eq!(loaded.tabs.player.values[CRIMES_NO_STARS], Some(1.));
        assert!(crimes_no_stars());
        set_crimes_no_stars(false);
        let _ = std::fs::remove_file(&path);

        // Reset restores the switch default (off).
        loaded.tabs.player.values[CRIMES_NO_STARS] = Some(1.);
        TAB.reset_defaults(&mut loaded);
        assert_eq!(loaded.tabs.player.values[CRIMES_NO_STARS], Some(0.));
        assert_eq!(loaded.tabs.player.values[CLEAR_WANTED], Some(0.));
        assert_eq!(loaded.tabs.player.values[CLEAR_CRIME_RECORD], Some(0.));
        assert_eq!(loaded.tabs.player.values[CLEAR_HEAT], Some(0.));
        assert_eq!(loaded.tabs.player.values[CLEAR_WITNESSES], Some(0.));
    }
}
