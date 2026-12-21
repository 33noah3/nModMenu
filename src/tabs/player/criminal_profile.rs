//! Story Criminal Profile (temperament) reader, setter, reset and session lock.
//!
//! Native ids / approach per VISE (MIT) and Kerosene (MIT): GTA VI stores a
//! per-character temperament score in `[-100, +10]` keyed by `joaat32("jason")`
//! (`0x257E5BAC`) and `joaat32("lucia")` (`0x2FE5AF54`), a game tier level
//! (`7/5/4/2` for Professional/Hardened/Violent/Psycho), and a separate
//! condition (`3` = Irredeemable, `0` = none).
//!
//! Unlike the existing Wanted page (`crime.rs`, which handles stars/heat/witnesses),
//! this module inspects and edits story temperament only. Writes are verified by
//! immediate readback; lock state is session-only (never persisted to `ModMenu.ini`
//! so startup never overwrites story progress).

use crate::player::{call_native, native_exists, native_ready};
use crate::tabs::player::protagonist::{
    NAT_GET_PLAYER_CHARACTER_HASH, PERSCHAR_JASON, PERSCHAR_LUCIA,
};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};

// joaat32("jason") / joaat32("lucia")
pub(crate) const KEY_JASON: u32 = 0x257E_5BAC;
pub(crate) const KEY_LUCIA: u32 = 0x2FE5_AF54;

pub(crate) const MIN_SCORE: f32 = -100.0;
pub(crate) const MAX_SCORE: f32 = 10.0;
pub(crate) const VALUE_TOLERANCE: f32 = 0.5;
pub(crate) const CONDITION_NONE: i32 = 0;
pub(crate) const CONDITION_IRREDEEMABLE: i32 = 3;

// Verified 1.0.2.1 native hashes (VISE profiles/natives.1.0.2.1.json & ragetools-diff-report.md).
pub(crate) const NAT_GET_TEMPERAMENT_VALUE: u64 = 0xDBC5_FD94_E329_B1B7;
pub(crate) const NAT_GET_TEMPERAMENT_LEVEL: u64 = 0x6FD0_83FF_CF8D_1155;
pub(crate) const NAT_GET_TEMPERAMENT_CONDITION: u64 = 0x8E7E_5529_D775_CC9F;
pub(crate) const NAT_SET_TEMPERAMENT_CONDITION: u64 = 0xB99B_A0E3_611E_FFBB;
pub(crate) const NAT_SET_TEMPERAMENT_VALUE: u64 = 0x4FA3_A918_D3A6_2600;
pub(crate) const NAT_ADD_TEMPERAMENT_DELTA: u64 = 0x4049_F64B_D992_2282;

const CAP_READ: u32 = 1 << 0;
const CAP_SET_COND: u32 = 1 << 1;
const CAP_SET_VAL: u32 = 1 << 2;
const CAP_ADD_DELTA: u32 = 1 << 3;
const CAP_CUR_CHAR: u32 = 1 << 4;

const POLL_TICKS: u32 = 10;
const LOCK_CHECK_TICKS: u32 = 20;

pub(crate) const CHARACTER_CHOICES: [&str; 3] = ["Current", "Jason", "Lucia"];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Tier {
    Professional = 0,
    Hardened = 1,
    Violent = 2,
    Psycho = 3,
    Irredeemable = 4,
}

impl Tier {
    pub(crate) const ALL: [Tier; 5] = [
        Self::Professional,
        Self::Hardened,
        Self::Violent,
        Self::Psycho,
        Self::Irredeemable,
    ];

    pub(crate) fn from_index(idx: usize) -> Self {
        Self::ALL.get(idx).copied().unwrap_or(Self::Professional)
    }

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Professional => "Professional",
            Self::Hardened => "Hardened",
            Self::Violent => "Violent",
            Self::Psycho => "Psycho",
            Self::Irredeemable => "Irredeemable",
        }
    }

    pub(crate) const fn target_score(self) -> Option<f32> {
        match self {
            Self::Professional => Some(0.0),
            Self::Hardened => Some(-26.0),
            Self::Violent => Some(-56.0),
            Self::Psycho => Some(-85.0),
            Self::Irredeemable => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(crate) struct Reading {
    pub valid: bool,
    pub value: f32,
    pub level: i32,
    pub condition: i32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct ApplyPlan {
    pub set_condition: bool,
    pub condition: i32,
    pub set_score: bool,
    pub target_score: f32,
    pub delta: i32,
}

pub(crate) fn clamp_score(v: f32) -> f32 {
    if !v.is_finite() {
        return 0.0;
    }
    v.clamp(MIN_SCORE, MAX_SCORE)
}

pub(crate) fn tier_from_score(score: f32) -> Tier {
    if !score.is_finite() || score > -11.0 {
        Tier::Professional
    } else if score > -41.0 {
        Tier::Hardened
    } else if score > -71.0 {
        Tier::Violent
    } else {
        Tier::Psycho
    }
}

pub(crate) fn tier_from_game(level: i32, condition: i32, value: f32) -> Tier {
    if condition == CONDITION_IRREDEEMABLE {
        return Tier::Irredeemable;
    }
    match level {
        7 => Tier::Professional,
        5 => Tier::Hardened,
        4 => Tier::Violent,
        2 => Tier::Psycho,
        _ => tier_from_score(value),
    }
}

pub(crate) const fn key_for_perschar(perschar_hash: u32) -> u32 {
    match perschar_hash {
        PERSCHAR_JASON => KEY_JASON,
        PERSCHAR_LUCIA => KEY_LUCIA,
        _ => 0,
    }
}

pub(crate) const fn key_for_character_choice(choice: usize, current_perschar: u32) -> u32 {
    match choice {
        1 => KEY_JASON,
        2 => KEY_LUCIA,
        _ => key_for_perschar(current_perschar),
    }
}

pub(crate) const fn name_for_key(key: u32) -> &'static str {
    match key {
        KEY_JASON => "Jason",
        KEY_LUCIA => "Lucia",
        _ => "Unknown",
    }
}

pub(crate) fn score_delta(current: f32, target: f32) -> i32 {
    let d = clamp_score(target) - clamp_score(current);
    let span = MAX_SCORE - MIN_SCORE;
    d.clamp(-span, span).round() as i32
}

pub(crate) fn build_plan(current: Reading, target: Tier) -> ApplyPlan {
    match target.target_score() {
        None => ApplyPlan {
            set_condition: current.condition != CONDITION_IRREDEEMABLE,
            condition: CONDITION_IRREDEEMABLE,
            set_score: false,
            target_score: clamp_score(current.value),
            delta: 0,
        },
        Some(score) => {
            let delta = score_delta(current.value, score);
            let moved = (clamp_score(current.value) - score).abs() >= VALUE_TOLERANCE;
            ApplyPlan {
                set_condition: current.condition != CONDITION_NONE,
                condition: CONDITION_NONE,
                set_score: moved || delta != 0,
                target_score: score,
                delta,
            }
        }
    }
}

pub(crate) fn plan_has_work(plan: ApplyPlan) -> bool {
    plan.set_condition || plan.set_score
}

pub(crate) fn format_reading_text(r: Reading, lang: crate::i18n::Language) -> String {
    if !r.valid || !r.value.is_finite() {
        return crate::i18n::tr(lang, "Unknown").to_string();
    }
    let tier = tier_from_game(r.level, r.condition, r.value);
    format!("{} ({:.0})", crate::i18n::tr(lang, tier.label()), r.value)
}

pub(crate) fn format_write_log(
    op: &str,
    key: u32,
    target: Tier,
    before: Option<Reading>,
    after: Option<Reading>,
    result: &str,
    reason: Option<&str>,
) -> String {
    let mut s = format!(
        "player: criminal_profile_{op} who={} target={}",
        name_for_key(key),
        target.label()
    );
    if let Some(b) = before {
        s.push_str(&format!(
            " before={:.1}(lvl={},cond={})",
            b.value, b.level, b.condition
        ));
    }
    if let Some(a) = after {
        let tier = tier_from_game(a.level, a.condition, a.value);
        s.push_str(&format!(
            " after={:.1}(tier={},lvl={},cond={})",
            a.value,
            tier.label(),
            a.level,
            a.condition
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
    Apply { character: usize, target: Tier },
    Reset { character: usize },
}

#[derive(Clone, Copy, Debug, Default)]
struct LockState {
    active: bool,
    key: u32,
    value: f32,
    condition: i32,
    needs_capture: bool,
    character: usize,
}

static CAP_MASK: AtomicU32 = AtomicU32::new(0);
static FRAME: AtomicU32 = AtomicU32::new(0);
static LOCK_DESIRED: AtomicBool = AtomicBool::new(false);
static LOCK_CHAR: AtomicU8 = AtomicU8::new(0);
static READINGS: Mutex<[Reading; 2]> = Mutex::new([
    Reading { valid: false, value: 0.0, level: 0, condition: 0 },
    Reading { valid: false, value: 0.0, level: 0, condition: 0 },
]);
static PENDING: Mutex<Option<PendingCmd>> = Mutex::new(None);
static LOCK_STATE: Mutex<LockState> = Mutex::new(LockState {
    active: false,
    key: 0,
    value: 0.0,
    condition: 0,
    needs_capture: false,
    character: 0,
});

pub(crate) unsafe fn init() {
    let ready = native_ready();
    let has = |h: u64| ready && native_exists(h);
    let mut caps = 0u32;

    if has(NAT_GET_TEMPERAMENT_VALUE)
        && has(NAT_GET_TEMPERAMENT_LEVEL)
        && has(NAT_GET_TEMPERAMENT_CONDITION)
    {
        caps |= CAP_READ;
    }
    if has(NAT_SET_TEMPERAMENT_CONDITION) {
        caps |= CAP_SET_COND;
    }
    if has(NAT_SET_TEMPERAMENT_VALUE) {
        caps |= CAP_SET_VAL;
    }
    if has(NAT_ADD_TEMPERAMENT_DELTA) {
        caps |= CAP_ADD_DELTA;
    }
    if has(NAT_GET_PLAYER_CHARACTER_HASH) {
        caps |= CAP_CUR_CHAR;
    }

    CAP_MASK.store(caps, Ordering::Release);
    crate::log(format!(
        "player: criminal_profile init read={} set_cond={} set_val={} add_delta={} result={}",
        caps & CAP_READ != 0,
        caps & CAP_SET_COND != 0,
        caps & CAP_SET_VAL != 0,
        caps & CAP_ADD_DELTA != 0,
        if caps & CAP_READ != 0 { "ok" } else { "unavailable" },
    ));
}

pub(crate) fn can_read() -> bool {
    CAP_MASK.load(Ordering::Acquire) & CAP_READ != 0
}

pub(crate) fn can_write() -> bool {
    let caps = CAP_MASK.load(Ordering::Acquire);
    (caps & CAP_READ != 0)
        && (caps & CAP_SET_COND != 0)
        && (caps & (CAP_SET_VAL | CAP_ADD_DELTA) != 0)
}

pub(crate) fn reading_jason() -> Reading {
    READINGS.lock().unwrap_or_else(|e| e.into_inner())[0]
}

pub(crate) fn reading_lucia() -> Reading {
    READINGS.lock().unwrap_or_else(|e| e.into_inner())[1]
}

pub(crate) fn locked() -> bool {
    LOCK_DESIRED.load(Ordering::Acquire)
}

pub(crate) fn set_lock(on: bool, character: usize) -> bool {
    if on && !can_write() {
        return false;
    }
    LOCK_CHAR.store(character.min(2) as u8, Ordering::Release);
    LOCK_DESIRED.store(on, Ordering::Release);
    let mut st = LOCK_STATE.lock().unwrap_or_else(|e| e.into_inner());
    if on {
        st.active = true;
        st.needs_capture = true;
        st.character = character.min(2);
    } else {
        st.active = false;
        st.needs_capture = false;
        st.key = 0;
        crate::log("player: criminal_profile_lock state=off result=ok".to_string());
    }
    true
}

pub(crate) fn request_apply(character: usize, target: Tier) -> bool {
    if !can_write() {
        crate::log(format!(
            "player: criminal_profile_apply target={} result=failed reason=native_unavailable",
            target.label()
        ));
        return false;
    }
    *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = Some(PendingCmd::Apply {
        character: character.min(2),
        target,
    });
    true
}

pub(crate) fn request_reset(character: usize) -> bool {
    if !can_write() {
        crate::log(
            "player: criminal_profile_reset target=Professional result=failed reason=native_unavailable"
                .to_string(),
        );
        return false;
    }
    *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = Some(PendingCmd::Reset {
        character: character.min(2),
    });
    true
}

unsafe fn read_key(key: u32) -> Option<Reading> {
    if key == 0 {
        return None;
    }
    let v_raw = call_native(NAT_GET_TEMPERAMENT_VALUE, &[u64::from(key)])?;
    let value = f32::from_bits(v_raw[0] as u32);
    if !value.is_finite() {
        return None;
    }
    let level = call_native(NAT_GET_TEMPERAMENT_LEVEL, &[u64::from(key)])
        .map(|v| v[0] as i32)
        .unwrap_or(0);
    let condition = call_native(NAT_GET_TEMPERAMENT_CONDITION, &[u64::from(key)])
        .map(|v| v[0] as i32)
        .unwrap_or(CONDITION_NONE);
    Some(Reading {
        valid: true,
        value,
        level,
        condition,
    })
}

unsafe fn resolve_key(caps: u32, character: usize) -> u32 {
    if character == 1 || character == 2 {
        return key_for_character_choice(character, 0);
    }
    let cur = if caps & CAP_CUR_CHAR != 0 {
        call_native(NAT_GET_PLAYER_CHARACTER_HASH, &[0])
            .map(|v| v[0] as u32)
            .unwrap_or(0)
    } else {
        0
    };
    key_for_character_choice(0, cur)
}

unsafe fn execute_plan(caps: u32, key: u32, before: Reading, plan: ApplyPlan) -> Option<Reading> {
    if plan.set_condition && (caps & CAP_SET_COND != 0) {
        let _ = call_native(
            NAT_SET_TEMPERAMENT_CONDITION,
            &[u64::from(key), plan.condition as u32 as u64],
        );
    }
    if plan.set_score {
        if caps & CAP_SET_VAL != 0 {
            let _ = call_native(
                NAT_SET_TEMPERAMENT_VALUE,
                &[u64::from(key), clamp_score(plan.target_score).to_bits() as u64],
            );
        }
        let after_direct = read_key(key);
        let moved = after_direct
            .is_some_and(|a| (a.value - plan.target_score).abs() < VALUE_TOLERANCE);
        if !moved && plan.delta != 0 && (caps & CAP_ADD_DELTA != 0) {
            let _ = call_native(
                NAT_ADD_TEMPERAMENT_DELTA,
                &[
                    u64::from(key),
                    plan.delta as u32 as u64,
                    0.0f32.to_bits() as u64,
                ],
            );
        }
        let _ = before;
    }
    read_key(key)
}

unsafe fn refresh_both() {
    let j = read_key(KEY_JASON).unwrap_or_default();
    let l = read_key(KEY_LUCIA).unwrap_or_default();
    let mut r = READINGS.lock().unwrap_or_else(|e| e.into_inner());
    r[0] = j;
    r[1] = l;
}

unsafe fn run_cmd(caps: u32, cmd: PendingCmd) {
    let (op, character, target) = match cmd {
        PendingCmd::Apply { character, target } => ("apply", character, target),
        PendingCmd::Reset { character } => ("reset", character, Tier::Professional),
    };
    let key = resolve_key(caps, character);
    if key == 0 {
        crate::log(format_write_log(
            op,
            0,
            target,
            None,
            None,
            "refused",
            Some("no_story_protagonist"),
        ));
        return;
    }
    let Some(before) = read_key(key) else {
        crate::log(format_write_log(
            op,
            key,
            target,
            None,
            None,
            "failed",
            Some("read_failed"),
        ));
        return;
    };
    let plan = build_plan(before, target);
    if !plan_has_work(plan) {
        crate::log(format_write_log(
            op,
            key,
            target,
            Some(before),
            Some(before),
            "noop",
            Some("already_at_target"),
        ));
        refresh_both();
        return;
    }
    let after = execute_plan(caps, key, before, plan);
    refresh_both();

    let ok = after.is_some_and(|a| {
        let got_tier = tier_from_game(a.level, a.condition, a.value);
        got_tier == target
    });
    if ok {
        if let Some(a) = after {
            let mut lock = LOCK_STATE.lock().unwrap_or_else(|e| e.into_inner());
            if lock.active && lock.key == key {
                lock.value = a.value;
                lock.condition = a.condition;
            }
        }
    }
    crate::log(format_write_log(
        op,
        key,
        target,
        Some(before),
        after,
        if ok { "ok" } else { "unconfirmed" },
        if ok { None } else { Some("readback_mismatch") },
    ));
}

unsafe fn tick_lock(caps: u32, frame: u32) {
    let mut lock = *LOCK_STATE.lock().unwrap_or_else(|e| e.into_inner());
    if !lock.active {
        return;
    }
    if lock.needs_capture {
        let key = resolve_key(caps, lock.character);
        if let Some(cur) = read_key(key) {
            lock.key = key;
            lock.value = cur.value;
            lock.condition = cur.condition;
            lock.needs_capture = false;
            *LOCK_STATE.lock().unwrap_or_else(|e| e.into_inner()) = lock;
            let tier = tier_from_game(cur.level, cur.condition, cur.value);
            crate::log(format!(
                "player: criminal_profile_lock state=on who={} tier={} value={:.1} cond={} result=ok",
                name_for_key(key),
                tier.label(),
                cur.value,
                cur.condition
            ));
        } else {
            LOCK_DESIRED.store(false, Ordering::Release);
            let mut g = LOCK_STATE.lock().unwrap_or_else(|e| e.into_inner());
            g.active = false;
            g.needs_capture = false;
            crate::log(
                "player: criminal_profile_lock state=on result=failed reason=no_story_protagonist"
                    .to_string(),
            );
        }
        return;
    }
    if frame % LOCK_CHECK_TICKS != 0 || lock.key == 0 {
        return;
    }
    let Some(cur) = read_key(lock.key) else {
        return;
    };
    let drift = (cur.value - lock.value).abs() >= VALUE_TOLERANCE;
    let cond_changed = cur.condition != lock.condition;
    if drift || cond_changed {
        let plan = ApplyPlan {
            set_condition: cond_changed,
            condition: lock.condition,
            set_score: drift,
            target_score: lock.value,
            delta: score_delta(cur.value, lock.value),
        };
        let after = execute_plan(caps, lock.key, cur, plan);
        refresh_both();
        if let Some(a) = after {
            crate::log(format!(
                "player: criminal_profile_relock who={} drifted={:.1}(cond={}) restored={:.1}(cond={}) result=ok",
                name_for_key(lock.key),
                cur.value,
                cur.condition,
                a.value,
                a.condition
            ));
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
        }
        tick_lock(caps, frame);
        if frame % POLL_TICKS == 0 {
            refresh_both();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_hashes_and_character_keys_match_1021_db() {
        assert_eq!(KEY_JASON, 0x257E5BAC);
        assert_eq!(KEY_LUCIA, 0x2FE5AF54);
        assert_eq!(NAT_GET_TEMPERAMENT_VALUE, 0xDBC5FD94E329B1B7);
        assert_eq!(NAT_GET_TEMPERAMENT_LEVEL, 0x6FD083FFCF8D1155);
        assert_eq!(NAT_GET_TEMPERAMENT_CONDITION, 0x8E7E5529D775CC9F);
        assert_eq!(NAT_SET_TEMPERAMENT_CONDITION, 0xB99BA0E3611EFFBB);
        assert_eq!(NAT_SET_TEMPERAMENT_VALUE, 0x4FA3A918D3A62600);
        assert_eq!(NAT_ADD_TEMPERAMENT_DELTA, 0x4049F64BD9922282);
    }

    #[test]
    fn tier_classification_handles_condition_level_and_score_bands() {
        assert_eq!(tier_from_game(7, CONDITION_IRREDEEMABLE, 5.0), Tier::Irredeemable);
        assert_eq!(tier_from_game(7, 0, -50.0), Tier::Professional);
        assert_eq!(tier_from_game(5, 0, 0.0), Tier::Hardened);
        assert_eq!(tier_from_game(4, 0, 0.0), Tier::Violent);
        assert_eq!(tier_from_game(2, 0, 0.0), Tier::Psycho);
        // Unknown level falls back to score bands
        assert_eq!(tier_from_game(0, 0, 5.0), Tier::Professional);
        assert_eq!(tier_from_game(0, 0, -11.0), Tier::Hardened);
        assert_eq!(tier_from_game(0, 0, -41.0), Tier::Violent);
        assert_eq!(tier_from_game(0, 0, -71.0), Tier::Psycho);
        assert_eq!(tier_from_score(f32::NAN), Tier::Professional);
    }

    #[test]
    fn apply_plan_clears_irredeemable_and_computes_deltas() {
        let cur = Reading {
            valid: true,
            value: -85.0,
            level: 2,
            condition: CONDITION_IRREDEEMABLE,
        };
        let to_pro = build_plan(cur, Tier::Professional);
        assert!(plan_has_work(to_pro));
        assert!(to_pro.set_condition);
        assert_eq!(to_pro.condition, CONDITION_NONE);
        assert!(to_pro.set_score);
        assert_eq!(to_pro.target_score, 0.0);
        assert_eq!(to_pro.delta, 85);

        let to_irred = build_plan(cur, Tier::Irredeemable);
        assert!(!plan_has_work(to_irred));

        let clean_pro = Reading {
            valid: true,
            value: 0.0,
            level: 7,
            condition: CONDITION_NONE,
        };
        assert!(!plan_has_work(build_plan(clean_pro, Tier::Professional)));
        let set_irred = build_plan(clean_pro, Tier::Irredeemable);
        assert!(set_irred.set_condition);
        assert_eq!(set_irred.condition, CONDITION_IRREDEEMABLE);
        assert!(!set_irred.set_score);
    }

    #[test]
    fn key_resolution_and_single_line_logging() {
        assert_eq!(key_for_character_choice(0, PERSCHAR_JASON), KEY_JASON);
        assert_eq!(key_for_character_choice(0, PERSCHAR_LUCIA), KEY_LUCIA);
        assert_eq!(key_for_character_choice(0, 0), 0);
        assert_eq!(key_for_character_choice(1, PERSCHAR_LUCIA), KEY_JASON);
        assert_eq!(key_for_character_choice(2, PERSCHAR_JASON), KEY_LUCIA);

        let before = Reading { valid: true, value: 0.0, level: 7, condition: 0 };
        let after = Reading { valid: true, value: -26.0, level: 5, condition: 0 };
        let line = format_write_log(
            "apply",
            KEY_LUCIA,
            Tier::Hardened,
            Some(before),
            Some(after),
            "ok",
            None,
        );
        assert_eq!(line.lines().count(), 1);
        assert!(line.contains("who=Lucia target=Hardened"));
        assert!(line.contains("after=-26.0(tier=Hardened,lvl=5,cond=0)"));
        assert!(line.contains("result=ok"));
    }
}
