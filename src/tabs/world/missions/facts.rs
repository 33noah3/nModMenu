//! Real values for the start guard. Natives are read on the script fiber only
//! (see `tick`) and cached with their age; anything that could not be read is
//! `None`, which refuses. Nothing here writes to the game.
use super::{guard::Snapshot, vh};
use crate::tabs::world::clear;
use std::sync::Mutex;

/// Teardown pause the story needs after a mission or jump ended.
pub const COOLDOWN_MS: u64 = 30_000;
/// A cached snapshot older than this counts as unknown.
pub const FRESH_MS: u64 = 1500;
/// Flag observations further apart than this leave a blind gap (a mission could
/// have started and ended unseen), which restarts the cooldown.
const GAP_MS: u64 = 3000;

const JASON: u32 = 0x072B_3FF4;
const LUCIA: u32 = 0xD058_819F;

const IS_CUTSCENE_PLAYING: u64 = 0x5729_0336_25ED_A6F2;
const IS_SAVE_IN_PROGRESS: u64 = 0xF5B0_5E48_C919_637E;
const LOADING_SCREEN: u64 = 0x6F9A_64F3_8E2B_40A7;
const INITIAL_LOADING_SCREEN: u64 = 0x24BA_3073_F323_F757;
const SCREEN_FADED_OUT: u64 = 0x20D0_07B8_0AB8_D37F;
const IS_PED_DEAD_OR_DYING: u64 = 0x7736_AFC7_CCE8_2124;
const IS_PED_BEING_ARRESTED: u64 = 0xBA01_2977_6F5F_60C5;
const GET_PLAYER_CHARACTER_HASH: u64 = 0x6BB6_83FC_651C_CE47;

/// Reads of the game's natives; faked in tests.
pub trait Natives {
    fn flag(&self, hash: u64, args: &[u64]) -> Option<bool>;
    fn value(&self, hash: u64, args: &[u64]) -> Option<u64>;
    fn player_ped(&self) -> Option<[u64; 2]>;
    /// ViceHook: story controller running, ticking, not busy.
    fn controller_ready(&self) -> Option<bool>;
    /// ViceHook: an autosave is queued or being written.
    fn autosave_running(&self) -> Option<bool>;
}

struct Live;
impl Natives for Live {
    fn flag(&self, hash: u64, args: &[u64]) -> Option<bool> {
        clear::has(hash).then(|| clear::yes(hash, args).ok()).flatten()
    }
    fn value(&self, hash: u64, args: &[u64]) -> Option<u64> {
        clear::has(hash).then(|| clear::call(hash, args).ok().map(|v| v[0])).flatten()
    }
    fn player_ped(&self) -> Option<[u64; 2]> {
        let ped = clear::call(clear::PLAYER, &[]).ok().filter(|p| *p != [0; 2])?;
        clear::yes(clear::EXISTS, &ped).ok()?.then_some(ped)
    }
    fn controller_ready(&self) -> Option<bool> {
        vh::controller_ready(&vh::Real)
    }
    fn autosave_running(&self) -> Option<bool> {
        vh::autosave_running(&vh::Real)
    }
}

/// Mission-flag history for the 30 s cooldown. Fail-closed: the cooldown only
/// counts as over after the flag was seen off, without gaps, for the full time.
#[derive(Clone, Copy, Debug, Default)]
pub struct Quiet {
    last_seen: Option<u64>,
    quiet_since: Option<u64>,
}

impl Quiet {
    pub const fn new() -> Self {
        Self { last_seen: None, quiet_since: None }
    }
    pub fn observe(&mut self, now: u64, active: Option<bool>) {
        let gap = self.last_seen.is_none_or(|t| now.saturating_sub(t) > GAP_MS);
        self.last_seen = Some(now);
        match active {
            Some(false) if gap || self.quiet_since.is_none() => self.quiet_since = Some(now),
            Some(false) => {}
            _ => self.quiet_since = None,
        }
    }
    /// A jump or mission just ended: the cooldown starts now.
    pub fn restart(&mut self, now: u64) {
        self.last_seen = Some(now);
        self.quiet_since = Some(now);
    }
    /// `Some(true)` = still cooling down or not observed long enough.
    pub fn cooling(&self, now: u64) -> Option<bool> {
        Some(self.quiet_since.is_none_or(|q| now.saturating_sub(q) < COOLDOWN_MS))
    }
    /// Time left of a running wait; `None` when it is over or no wait is running
    /// (flag active or unknown, nothing observed yet).
    pub fn remaining(&self, now: u64) -> Option<u64> {
        let left = COOLDOWN_MS.saturating_sub(now.saturating_sub(self.quiet_since?));
        (left > 0).then_some(left)
    }
}

/// "Ready in 12 s": whole seconds, rounded up so it never reads 0 while the wait
/// still runs. `None` once nothing is left. (i18n splits the " N s" suffix.)
pub fn countdown_text(left_ms: u64) -> Option<String> {
    (left_ms > 0).then(|| format!("Ready in {} s", left_ms.div_ceil(1000)))
}

/// The mission flag byte as the guard fact: unreadable or odd values are unknown.
fn flag_active(flag: Option<u8>) -> Option<bool> {
    match flag {
        Some(0) => Some(false),
        Some(1) => Some(true),
        _ => None,
    }
}

/// `Some(true)` if any is true, `Some(false)` if all are false, else unknown.
fn any_known(v: &[Option<bool>]) -> Option<bool> {
    if v.contains(&Some(true)) {
        Some(true)
    } else if v.iter().all(|x| *x == Some(false)) {
        Some(false)
    } else {
        None
    }
}

/// Builds one snapshot. `mission_flag` is the byte read by the probe (already
/// layout-checked); `swapped` is the Model Changer state.
pub fn read(
    n: &dyn Natives,
    layout_ok: Option<bool>,
    mission_flag: Option<u8>,
    swapped: bool,
    quiet: &mut Quiet,
    now: u64,
) -> Snapshot {
    let mission_active = flag_active(mission_flag);
    quiet.observe(now, mission_active);
    let ped = n.player_ped();
    let player_down = ped.and_then(|p| {
        any_known(&[
            n.flag(IS_PED_DEAD_OR_DYING, &[p[0], p[1], 1]),
            n.flag(IS_PED_BEING_ARRESTED, &[p[0], p[1]]),
        ])
    });
    // Protagonist: only Jason and Lucia can start the story flow; which of them a
    // particular mission wants is decided by the story controller, not here.
    let right_protagonist = n
        .value(GET_PLAYER_CHARACTER_HASH, &[0])
        .map(|h| h as u32)
        .map(|h| h == JASON || h == LUCIA);
    Snapshot {
        layout_ok,
        mission_active,
        cutscene: n.flag(IS_CUTSCENE_PLAYING, &[]),
        player_down,
        loading: any_known(&[
            n.flag(LOADING_SCREEN, &[]),
            n.flag(INITIAL_LOADING_SCREEN, &[]),
            n.flag(SCREEN_FADED_OUT, &[]),
        ]),
        swapped_model: Some(swapped),
        right_protagonist,
        save_in_progress: n.flag(IS_SAVE_IN_PROGRESS, &[]),
        autosave_running: n.autosave_running(),
        controller_ready: n.controller_ready(),
        cooldown: quiet.cooling(now),
    }
}

struct Cache {
    snap: Snapshot,
    at: Option<u64>,
    quiet: Quiet,
}

static CACHE: Mutex<Cache> = Mutex::new(Cache { snap: Snapshot::EMPTY, at: None, quiet: Quiet::new() });

/// Reads everything now. Only call on the script fiber (natives).
pub fn sample(now: u64) -> Snapshot {
    let swapped = crate::tabs::player::model_changer::suppress_protagonist_hooks()
        || crate::tabs::player::model_changer::changing_model();
    let mut c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let snap = read(&Live, super::probe::layout_verified(), super::probe::live_flag(), swapped, &mut c.quiet, now);
    c.snap = snap;
    c.at = Some(now);
    snap
}

/// Background watch: only the flag byte feeds the cooldown (no natives, no
/// snapshot), so a closed menu or another page keeps the history gap-free.
pub fn observe_flag(now: u64, flag: Option<u8>) {
    CACHE.lock().unwrap_or_else(|e| e.into_inner()).quiet.observe(now, flag_active(flag));
}

/// Live countdown text while the wait runs, else `None`.
pub fn cooldown_text(now: u64) -> Option<String> {
    let left = CACHE.lock().unwrap_or_else(|e| e.into_inner()).quiet.remaining(now)?;
    countdown_text(left)
}

#[cfg(test)]
pub(super) fn reset_for_test() {
    *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Cache { snap: Snapshot::EMPTY, at: None, quiet: Quiet::new() };
}

/// The last sample while it is fresh, else everything unknown.
pub fn cached(now: u64) -> Snapshot {
    let c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    match c.at {
        Some(t) if now.saturating_sub(t) <= FRESH_MS => c.snap,
        _ => Snapshot::default(),
    }
}

/// A jump ended or was handed to the game: restart the cooldown.
pub fn note_jump(now: u64) {
    CACHE.lock().unwrap_or_else(|e| e.into_inner()).quiet.restart(now);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[derive(Default)]
    struct Fake {
        flags: HashMap<u64, bool>,
        values: HashMap<u64, u64>,
        ped: Option<[u64; 2]>,
        controller: Option<bool>,
        autosave: Option<bool>,
    }
    impl Natives for Fake {
        fn flag(&self, h: u64, _: &[u64]) -> Option<bool> {
            self.flags.get(&h).copied()
        }
        fn value(&self, h: u64, _: &[u64]) -> Option<u64> {
            self.values.get(&h).copied()
        }
        fn player_ped(&self) -> Option<[u64; 2]> {
            self.ped
        }
        fn controller_ready(&self) -> Option<bool> {
            self.controller
        }
        fn autosave_running(&self) -> Option<bool> {
            self.autosave
        }
    }

    fn calm() -> Fake {
        let mut f = Fake { ped: Some([1, 2]), controller: Some(true), autosave: Some(false), ..Default::default() };
        for h in [IS_CUTSCENE_PLAYING, IS_SAVE_IN_PROGRESS, LOADING_SCREEN, INITIAL_LOADING_SCREEN, SCREEN_FADED_OUT, IS_PED_DEAD_OR_DYING, IS_PED_BEING_ARRESTED] {
            f.flags.insert(h, false);
        }
        f.values.insert(GET_PLAYER_CHARACTER_HASH, u64::from(JASON));
        f
    }

    fn quiet_for(ms: u64) -> Quiet {
        let mut q = Quiet::new();
        q.observe(0, Some(false));
        for t in (1000..=ms).step_by(1000) {
            q.observe(t, Some(false));
        }
        q
    }

    #[test]
    fn calm_game_gives_real_values_and_a_ready_guard_once_the_cooldown_is_over() {
        let mut q = quiet_for(31_000);
        let s = read(&calm(), Some(true), Some(0), false, &mut q, 31_000);
        assert_eq!(
            (s.mission_active, s.cutscene, s.player_down, s.loading, s.swapped_model, s.right_protagonist, s.save_in_progress, s.cooldown),
            (Some(false), Some(false), Some(false), Some(false), Some(false), Some(true), Some(false), Some(false))
        );
        assert_eq!((s.controller_ready, s.autosave_running), (Some(true), Some(false)));
        assert_eq!(super::super::guard::check(&s), Ok(()));
    }

    #[test]
    fn each_fact_follows_its_native_and_unknown_stays_unknown() {
        let q0 = quiet_for(31_000);
        let run = |f: &Fake| read(f, Some(true), Some(0), false, &mut q0.clone(), 31_000);
        let mut f = calm();
        f.flags.insert(IS_CUTSCENE_PLAYING, true);
        assert_eq!(run(&f).cutscene, Some(true));
        let mut f = calm();
        f.flags.insert(IS_SAVE_IN_PROGRESS, true);
        assert_eq!(run(&f).save_in_progress, Some(true));
        let mut f = calm();
        f.controller = Some(false);
        assert_eq!(run(&f).controller_ready, Some(false));
        f.controller = None;
        assert_eq!(run(&f).controller_ready, None);
        let mut f = calm();
        f.autosave = Some(true);
        assert_eq!(run(&f).autosave_running, Some(true));
        f.autosave = None;
        assert_eq!(run(&f).autosave_running, None);
        let mut f = calm();
        f.flags.insert(IS_PED_BEING_ARRESTED, true);
        assert_eq!(run(&f).player_down, Some(true));
        let mut f = calm();
        f.flags.insert(IS_PED_DEAD_OR_DYING, true);
        assert_eq!(run(&f).player_down, Some(true));
        for h in [LOADING_SCREEN, INITIAL_LOADING_SCREEN, SCREEN_FADED_OUT] {
            let mut f = calm();
            f.flags.insert(h, true);
            assert_eq!(run(&f).loading, Some(true));
            f.flags.remove(&h); // one unreadable source plus a true one stays true; alone it is unknown
        }
        let mut f = calm();
        f.flags.remove(&SCREEN_FADED_OUT);
        assert_eq!(run(&f).loading, None);
        let mut f = calm();
        f.flags.remove(&IS_CUTSCENE_PLAYING);
        assert_eq!(run(&f).cutscene, None);
        // No player ped: down is unknown. Unknown or foreign protagonist hash.
        let mut f = calm();
        f.ped = None;
        assert_eq!(run(&f).player_down, None);
        let mut f = calm();
        f.values.insert(GET_PLAYER_CHARACTER_HASH, 0x1234);
        assert_eq!(run(&f).right_protagonist, Some(false));
        f.values.insert(GET_PLAYER_CHARACTER_HASH, u64::from(LUCIA));
        assert_eq!(run(&f).right_protagonist, Some(true));
        f.values.clear();
        assert_eq!(run(&f).right_protagonist, None);
        // Swapped model and unreadable mission flag.
        assert_eq!(read(&calm(), Some(true), Some(0), true, &mut q0.clone(), 31_000).swapped_model, Some(true));
        assert_eq!(read(&calm(), Some(true), Some(7), false, &mut q0.clone(), 31_000).mission_active, None);
        assert_eq!(read(&calm(), None, Some(0), false, &mut q0.clone(), 31_000).layout_ok, None);
    }

    #[test]
    fn cooldown_lasts_thirty_seconds_after_the_mission_flag_falls() {
        let mut q = Quiet::new();
        assert_eq!(q.cooling(0), Some(true));
        q.observe(0, Some(true));
        q.observe(1000, Some(false));
        assert_eq!(q.cooling(1000), Some(true));
        for t in (2000..=30_000).step_by(1000) {
            q.observe(t, Some(false));
        }
        assert_eq!(q.cooling(30_999), Some(true));
        assert_eq!(q.cooling(31_000), Some(false));
        // A mission starting restarts it; unknown flag restarts it.
        q.observe(32_000, Some(true));
        q.observe(33_000, Some(false));
        assert_eq!(q.cooling(33_000 + COOLDOWN_MS - 1), Some(true));
        q.observe(40_000, None);
        assert_eq!(q.cooling(90_000), Some(true));
        // An observation gap restarts it too, and so does a finished jump.
        let mut q = quiet_for(31_000);
        assert_eq!(q.cooling(31_000), Some(false));
        q.observe(31_000 + GAP_MS + 1, Some(false));
        assert_eq!(q.cooling(31_000 + GAP_MS + 1), Some(true));
        let mut q = quiet_for(31_000);
        q.restart(31_500);
        assert_eq!(q.cooling(32_000), Some(true));
    }

    #[test]
    fn countdown_rounds_up_and_never_reads_zero_while_waiting() {
        for (ms, want) in [(30_000, Some("Ready in 30 s")), (29_999, Some("Ready in 30 s")), (29_000, Some("Ready in 29 s")), (1_001, Some("Ready in 2 s")), (1_000, Some("Ready in 1 s")), (1, Some("Ready in 1 s")), (0, None)] {
            assert_eq!(countdown_text(ms).as_deref(), want, "{ms}");
        }
        // The text and the guard agree to the millisecond.
        let q = quiet_for(0);
        for now in [0, 1, 15_000, 29_999, 30_000, 45_000] {
            assert_eq!(q.remaining(now).is_some(), q.cooling(now) == Some(true), "{now}");
        }
        assert_eq!(q.remaining(0), Some(COOLDOWN_MS));
        assert_eq!(q.remaining(1), Some(COOLDOWN_MS - 1));
        assert_eq!(q.remaining(COOLDOWN_MS), None);
        // No wait running when the flag is up, unknown, or was never seen.
        let mut q = Quiet::new();
        assert_eq!(q.remaining(0), None);
        q.observe(0, Some(true));
        assert_eq!(q.remaining(1), None);
        q.observe(1000, None);
        assert_eq!(q.remaining(1001), None);
    }

    #[test]
    fn a_flag_watched_in_the_background_makes_start_ready_at_once() {
        // Observed once a second with no page open for 31 s: nothing left to wait.
        let mut q = Quiet::new();
        for t in (0..=31_000).step_by(1000) {
            q.observe(t, flag_active(Some(0)));
        }
        let s = read(&calm(), Some(true), Some(0), false, &mut q, 31_500);
        assert_eq!(s.cooldown, Some(false));
        assert_eq!(super::super::guard::check(&s), Ok(()));
        // The same moment with a mission seen 10 s ago is still waiting.
        q.observe(32_000, flag_active(Some(1)));
        for t in (33_000..=42_000).step_by(1000) {
            q.observe(t, flag_active(Some(0)));
        }
        let s = read(&calm(), Some(true), Some(0), false, &mut q, 43_000);
        assert_eq!(super::super::guard::check(&s), Err(super::super::guard::Refusal::Cooldown));
        assert_eq!(q.remaining(43_000), Some(COOLDOWN_MS - 10_000));
        // An unreadable flag refuses, as an odd byte does.
        assert_eq!(flag_active(None), None);
        assert_eq!(flag_active(Some(2)), None);
        let s = read(&calm(), Some(true), None, false, &mut q, 80_000);
        assert_eq!(super::super::guard::check(&s), Err(super::super::guard::Refusal::Unknown));
    }

    #[test]
    fn stale_cache_is_unknown() {
        let mut c = CACHE.lock().unwrap();
        c.snap = Snapshot { layout_ok: Some(true), ..Snapshot::default() };
        c.at = Some(10_000);
        drop(c);
        assert_eq!(cached(10_000 + FRESH_MS).layout_ok, Some(true));
        assert_eq!(cached(10_000 + FRESH_MS + 1), Snapshot::default());
        CACHE.lock().unwrap().at = None;
        assert_eq!(cached(10_000), Snapshot::default());
    }
}
