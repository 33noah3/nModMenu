//! Budgeted World extras: Freeze Traffic & Peds, Riot Mode and Reveal Map.
//!
//! Approach per Kerosene (MIT) for orientation only (which natives and call
//! order work in build 1.0.2.1); implementation, budgets, state tracking and
//! logging are our own. Every entity scan and action step shares a hard per-tick
//! cap (8 entities and a 2 ms wall clock), like clear.rs, so toggling a mode on
//! or off never bursts the fiber with native calls. Freeze/Riot state is tracked
//! by entity handle and restored on toggle off, Reset and unload.

use super::clear;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

type Entity = [u64; 2];

// Native hashes (build 1.0.2.1, ViceHook native table facts).
const FREEZE_ENTITY_POSITION: u64 = 0x294E68AB82610485;
const TASK_COMBAT_PED: u64 = 0xF8453B7B0E991B7B;
const CLEAR_PED_TASKS: u64 = 0xE9500D321E10C3ED;
const BLOCK_EVENTS: u64 = 0x9268240B607556B2;
const GIVE_WEAPON_COLLECTION: u64 = 0x338DA2FB7665FB50;
const IS_ENTITY_DEAD: u64 = 0x18AFB44582A4E077;
const IS_PED_IN_COMBAT: u64 = 0x9959D871B7A60E03;
const PED_IN_SEAT: u64 = 0x8F49AC9944BF22DD;
const VEHICLE_PED_USING: u64 = 0xE5D157829F6B52FE;
const FOW_REVEAL: u64 = 0xA99134918CCB7BFD;
const FOW_UPDATE: u64 = 0x0815AC2C9CD55EF4;

pub(crate) const FREEZE_RADIUS: f32 = 80.0;
pub(crate) const FREEZE_CAP: usize = 96;
pub(crate) const RIOT_RADIUS: f32 = 60.0;
pub(crate) const RIOT_CAP: usize = 24;
pub(crate) const MAX_OPS_PER_TICK: usize = 8;
pub(crate) const TICK_BUDGET: Duration = Duration::from_millis(2);
pub(crate) const RIOT_INTERVAL: Duration = Duration::from_secs(2);

const WEAPON_SETS: [&str; 4] = [
    "LOADOUT_CHEAT_BASIC_WEAPONS",
    "LOADOUT_CHEAT_GUNSLINGER_WEAPONS",
    "LOADOUT_CHEAT_HEAVY_WEAPONS",
    "LOADOUT_CHEAT_STEALTH_WEAPONS",
];

// Reveal Map facts (build 1.0.2.1): the fog manager has one map entry,
// 0x36548962; revealing 25 m grid points clears the pause-map fog and the
// result is kept in the save. RESET_MINIMAP_FOW would also fog explored areas,
// so the row asks for a second press instead of offering an undo.
pub(crate) const FOG_MAP: u32 = 0x36548962;
pub(crate) const MAP_X0: f32 = -10500.0;
pub(crate) const MAP_X1: f32 = 3800.0;
pub(crate) const MAP_Y0: f32 = -8700.0;
pub(crate) const MAP_Y1: f32 = 9600.0;
pub(crate) const FOW_STEP: f32 = 25.0;
pub(crate) const REVEAL_TICK_BUDGET: Duration = Duration::from_millis(4);
pub(crate) const REVEAL_TICK_MAX_POINTS: usize = 8192;

#[derive(Clone, Copy, Debug)]
pub(crate) struct TickBudget {
    remaining: usize,
    deadline: Option<Instant>,
    budget_ms: u64,
}

impl TickBudget {
    pub(crate) fn per_tick() -> Self {
        Self {
            remaining: MAX_OPS_PER_TICK,
            deadline: None,
            budget_ms: TICK_BUDGET.as_millis() as u64,
        }
    }
    pub(crate) fn allow(&mut self) -> bool {
        if self.remaining == 0 {
            return false;
        }
        let deadline = *self.deadline.get_or_insert_with(|| {
            Instant::now() + Duration::from_millis(self.budget_ms)
        });
        Instant::now() < deadline
    }
    pub(crate) fn spend(&mut self) {
        self.remaining = self.remaining.saturating_sub(1);
    }
    #[cfg(test)]
    fn for_test(remaining: usize, deadline: Option<Instant>) -> Self {
        Self {
            remaining,
            deadline,
            budget_ms: 0,
        }
    }
}

pub(crate) fn freeze_available() -> bool {
    clear::pool_ready()
        && clear::has(FREEZE_ENTITY_POSITION)
        && clear::has(PED_IN_SEAT)
        && clear::has(VEHICLE_PED_USING)
}

pub(crate) fn riot_available() -> bool {
    clear::pool_ready()
        && clear::has(TASK_COMBAT_PED)
        && clear::has(CLEAR_PED_TASKS)
        && clear::has(BLOCK_EVENTS)
        && clear::has(GIVE_WEAPON_COLLECTION)
        && clear::has(IS_PED_IN_COMBAT)
        && clear::has(IS_ENTITY_DEAD)
        && clear::has(VEHICLE_PED_USING)
}

pub(crate) fn reveal_available() -> bool {
    clear::has(FOW_REVEAL) && clear::has(FOW_UPDATE)
}

fn player() -> Option<Entity> {
    let p = clear::call(clear::PLAYER, &[]).ok()?;
    (p != [0; 2] && clear::yes(clear::EXISTS, &p) == Ok(true)).then_some(p)
}

fn exists(e: Entity) -> bool {
    clear::yes(clear::EXISTS, &e) == Ok(true)
}

fn dead(e: Entity) -> bool {
    clear::yes(IS_ENTITY_DEAD, &[e[0], e[1], 0, 0]) == Ok(true)
}

fn is_player_ped(e: Entity) -> bool {
    clear::yes(clear::IS_PLAYER, &e) == Ok(true)
}

fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    (dx * dx + dy * dy + dz * dz).sqrt()
}

fn vehicle_using(e: Entity) -> Option<Entity> {
    let v = clear::call(VEHICLE_PED_USING, &[e[0], e[1], 0]).ok()?;
    Some(if v == [0; 2] { [0; 2] } else { v })
}

fn freeze_call(e: Entity, on: bool) -> bool {
    clear::call(FREEZE_ENTITY_POSITION, &[e[0], e[1], on as u64]).is_ok()
}

pub(crate) fn should_freeze_ped(
    is_player: bool,
    is_guard: bool,
    in_vehicle: bool,
    dist: f32,
    already: bool,
    tracked: usize,
) -> bool {
    !is_player
        && !is_guard
        && !in_vehicle
        && dist.is_finite()
        && dist <= FREEZE_RADIUS
        && !already
        && tracked < FREEZE_CAP
}

pub(crate) fn vehicle_carries_yours<F>(
    mut occupant: F,
    player: Entity,
    guards: &[Entity],
) -> bool
where
    F: FnMut(i64) -> Option<Entity>,
{
    for seat in [-1i64, 0, 1, 2] {
        if let Some(p) = occupant(seat)
            && p != [0; 2]
            && (p == player || guards.contains(&p) || is_player_ped(p))
        {
            return true;
        }
    }
    false
}

pub(crate) struct FreezeMode {
    pub(crate) frozen: Vec<Entity>,
    scan: Option<VecDeque<(Entity, bool)>>,
    next_scan: Instant,
    unfreeze: VecDeque<Entity>,
    unfreeze_ok: usize,
    unfreeze_failed: usize,
    unfreeze_missing: usize,
    unfreeze_total: usize,
}

impl FreezeMode {
    pub(crate) fn new() -> Self {
        Self {
            frozen: Vec::new(),
            scan: None,
            next_scan: Instant::now(),
            unfreeze: VecDeque::new(),
            unfreeze_ok: 0,
            unfreeze_failed: 0,
            unfreeze_missing: 0,
            unfreeze_total: 0,
        }
    }
    pub(crate) fn active(&self) -> bool {
        !self.frozen.is_empty() || self.scan.is_some() || !self.unfreeze.is_empty()
    }
    pub(crate) fn enable(&mut self, now: Instant) {
        // Entities still waiting in the unfreeze queue were never unfrozen:
        // take them back instead of freezing them twice.
        if !self.unfreeze.is_empty() {
            self.frozen.extend(self.unfreeze.drain(..));
            self.unfreeze_ok = 0;
            self.unfreeze_failed = 0;
            self.unfreeze_missing = 0;
            self.unfreeze_total = 0;
        }
        self.scan = None;
        self.next_scan = now;
    }
    /// Starts a budgeted unfreeze. Returns the completion line when nothing
    /// was tracked, otherwise None and the frame tick reports when done.
    pub(crate) fn disable(&mut self) -> Option<String> {
        self.scan = None;
        if self.frozen.is_empty() {
            if self.unfreeze.is_empty() {
                return Some("off unfrozen=0 failed=0 missing=0 tracked=0".into());
            }
            return None;
        }
        let total = self.frozen.len();
        self.unfreeze = VecDeque::from(std::mem::take(&mut self.frozen));
        self.unfreeze_ok = 0;
        self.unfreeze_failed = 0;
        self.unfreeze_missing = 0;
        self.unfreeze_total = total;
        None
    }
    fn start_scan(&mut self) {
        let mut queue = VecDeque::new();
        if let Ok(peds) = clear::pool_handles(clear::Kind::Ped) {
            queue.extend(peds.into_iter().map(|p| (p, false)));
        }
        if let Ok(vehs) = clear::pool_handles(clear::Kind::Vehicle) {
            queue.extend(vehs.into_iter().map(|v| (v, true)));
        }
        self.scan = Some(queue);
    }
    /// Advance scan/freeze or unfreeze within the shared tick budget.
    /// Returns a completion log line for the action that just finished.
    pub(crate) fn tick(
        &mut self,
        enabled: bool,
        now: Instant,
        guards: &[Entity],
        budget: &mut TickBudget,
    ) -> Option<String> {
        if enabled {
            if self.scan.is_none() && now >= self.next_scan {
                self.start_scan();
            }
            let Some(player) = player() else {
                return None;
            };
            let Ok(origin) = clear::coords_of(player) else {
                return None;
            };
            let own_vehicle = vehicle_using(player).unwrap_or([0; 2]);
            while budget.allow() {
                let Some(&(e, is_vehicle)) = self.scan.as_ref().and_then(|q| q.front()) else {
                    break;
                };
                budget.spend();
                self.scan.as_mut().unwrap().pop_front();
                if self.frozen.len() >= FREEZE_CAP {
                    self.scan = None;
                    self.next_scan = now + Duration::from_secs(1);
                    return None;
                }
                if !exists(e) || self.frozen.contains(&e) {
                    continue;
                }
                let Ok(pos) = clear::coords_of(e) else { continue };
                let dist = distance(pos, origin);
                if is_vehicle {
                    if e == own_vehicle {
                        continue;
                    }
                    let carries = vehicle_carries_yours(
                        |seat| {
                            clear::call(PED_IN_SEAT, &[e[0], e[1], seat as u64])
                                .ok()
                                .filter(|p| *p != [0; 2])
                        },
                        player,
                        guards,
                    );
                    if carries {
                        continue;
                    }
                    if dist <= FREEZE_RADIUS && freeze_call(e, true) {
                        self.frozen.push(e);
                    }
                } else {
                    let in_vehicle = vehicle_using(e).is_some_and(|v| v != [0; 2]);
                    let guard = guards.contains(&e);
                    if should_freeze_ped(
                        e == player || is_player_ped(e),
                        guard,
                        in_vehicle,
                        dist,
                        false,
                        self.frozen.len(),
                    ) && freeze_call(e, true)
                    {
                        self.frozen.push(e);
                    }
                }
            }
            if self.scan.as_ref().is_some_and(VecDeque::is_empty) {
                self.scan = None;
                self.next_scan = now + Duration::from_secs(1);
            }
            return None;
        }
        if self.unfreeze.is_empty() {
            return None;
        }
        while budget.allow() {
            let Some(e) = self.unfreeze.front().copied() else {
                break;
            };
            budget.spend();
            self.unfreeze.pop_front();
            if !exists(e) {
                self.unfreeze_missing += 1;
            } else if freeze_call(e, false) {
                self.unfreeze_ok += 1;
            } else {
                self.unfreeze_failed += 1;
            }
        }
        if self.unfreeze.is_empty() {
            let line = format!(
                "world freeze: off unfrozen={} failed={} missing={} tracked={}",
                self.unfreeze_ok,
                self.unfreeze_failed,
                self.unfreeze_missing,
                self.unfreeze_total
            );
            self.unfreeze_total = 0;
            return Some(line);
        }
        let _ = now;
        None
    }
    pub(crate) fn release_all(&mut self, reason: &str) -> String {
        self.scan = None;
        let mut list: Vec<Entity> = std::mem::take(&mut self.frozen);
        list.extend(self.unfreeze.drain(..));
        let total = list.len();
        let (mut ok, mut failed, mut missing) = (0usize, 0usize, 0usize);
        for e in list {
            if !exists(e) {
                missing += 1;
            } else if freeze_call(e, false) {
                ok += 1;
            } else {
                failed += 1;
            }
        }
        format!(
            "world freeze: {reason} unfrozen={ok} failed={failed} missing={missing} tracked={total}"
        )
    }
}

struct RiotArm {
    crowd: Vec<Entity>,
    cursor: usize,
}

enum RiotStage {
    Scan { queue: VecDeque<Entity>, crowd: Vec<Entity> },
    Arm(RiotArm),
}

pub(crate) struct RiotMode {
    pub(crate) rioters: Vec<Entity>,
    stage: Option<RiotStage>,
    next_scan: Instant,
    seed: u64,
}

pub(crate) fn riot_target_index(index: usize, len: usize, seed: u64) -> Option<usize> {
    if len < 2 || index >= len {
        return None;
    }
    Some((index + 1 + (seed as usize % (len - 1))) % len)
}

impl RiotMode {
    pub(crate) fn new() -> Self {
        Self {
            rioters: Vec::new(),
            stage: None,
            next_scan: Instant::now(),
            seed: 0x9e37_79b9_7f4a_7c15,
        }
    }
    pub(crate) fn active(&self) -> bool {
        !self.rioters.is_empty() || self.stage.is_some()
    }
    pub(crate) fn enable(&mut self, now: Instant) {
        self.stage = None;
        self.next_scan = now;
    }
    pub(crate) fn stop(&mut self) -> String {
        self.stage = None;
        let list = std::mem::take(&mut self.rioters);
        let (mut restored, mut failed, mut missing) = (0usize, 0usize, 0usize);
        for p in &list {
            if !exists(*p) {
                missing += 1;
                continue;
            }
            let block = clear::call(BLOCK_EVENTS, &[p[0], p[1], 0]).is_ok();
            let clear = clear::call(CLEAR_PED_TASKS, &[p[0], p[1], 0, 0]).is_ok();
            if block && clear {
                restored += 1;
            } else {
                failed += 1;
            }
        }
        format!(
            "world riot: off restored={restored} failed={failed} missing={missing} tracked={} block_events=false tasks=cleared weapons=kept",
            list.len()
        )
    }
    fn start_scan(&mut self, now: Instant) -> bool {
        match clear::pool_handles(clear::Kind::Ped) {
            Ok(peds) => {
                self.stage = Some(RiotStage::Scan {
                    queue: VecDeque::from(peds),
                    crowd: Vec::new(),
                });
                self.seed = self
                    .seed
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(now.elapsed().as_nanos() as u64 | 1);
                true
            }
            Err(_) => false,
        }
    }
    pub(crate) fn tick(
        &mut self,
        enabled: bool,
        now: Instant,
        guards: &[Entity],
        budget: &mut TickBudget,
    ) -> Option<String> {
        if !enabled {
            return None;
        }
        if self.stage.is_none() {
            if now < self.next_scan {
                return None;
            }
            if !self.start_scan(now) {
                self.next_scan = now + RIOT_INTERVAL;
                return None;
            }
        }
        let Some(player) = player() else {
            return None;
        };
        let Ok(origin) = clear::coords_of(player) else {
            return None;
        };
        loop {
            if !budget.allow() {
                return None;
            }
            let done = match self.stage.as_mut().unwrap() {
                RiotStage::Scan { queue, crowd } => {
                    let Some(e) = queue.pop_front() else {
                        let crowd = std::mem::take(crowd);
                        self.stage = Some(RiotStage::Arm(RiotArm { crowd, cursor: 0 }));
                        continue;
                    };
                    budget.spend();
                    if crowd.len() >= RIOT_CAP {
                        queue.clear();
                        continue;
                    }
                    if e == player || guards.contains(&e) || !exists(e) || dead(e) {
                        continue;
                    }
                    if is_player_ped(e) {
                        continue;
                    }
                    let Ok(pos) = clear::coords_of(e) else { continue };
                    if distance(pos, origin) <= RIOT_RADIUS {
                        crowd.push(e);
                    }
                    false
                }
                RiotStage::Arm(arm) => {
                    if arm.cursor >= arm.crowd.len() {
                        true
                    } else {
                        budget.spend();
                        let i = arm.cursor;
                        arm.cursor += 1;
                        let p = arm.crowd[i];
                        if !exists(p) || dead(p) {
                            continue;
                        }
                        if !self.rioters.contains(&p) {
                            let set = crate::vehicle_tools::garage::owner::joaat(
                                WEAPON_SETS[i % WEAPON_SETS.len()],
                            );
                            let loadout = crate::vehicle_tools::garage::owner::joaat("loadout");
                            let _ = clear::call(
                                GIVE_WEAPON_COLLECTION,
                                &[p[0], p[1], set as u64, loadout as u64],
                            );
                            let _ = clear::call(BLOCK_EVENTS, &[p[0], p[1], 1]);
                            self.rioters.push(p);
                        }
                        if let Some(ti) = riot_target_index(i, arm.crowd.len(), self.seed)
                            && let Some(&target) = arm.crowd.get(ti)
                            && target != p
                            && clear::yes(IS_PED_IN_COMBAT, &[p[0], p[1], target[0], target[1]])
                                != Ok(true)
                        {
                            let _ = clear::call(
                                TASK_COMBAT_PED,
                                &[p[0], p[1], target[0], target[1], 0, 0, 0, 0],
                            );
                        }
                        false
                    }
                }
            };
            if done {
                self.stage = None;
                self.next_scan = now + RIOT_INTERVAL;
                self.rioters.retain(|p| exists(*p));
                return None;
            }
        }
    }
    pub(crate) fn release_all(&mut self, reason: &str) -> String {
        let line = self.stop();
        format!("world riot: {reason} {}", line.strip_prefix("world riot: ").unwrap_or(&line))
    }
}

struct RevealProgress {
    ix: usize,
    iy: usize,
    sent: usize,
    frames: u32,
    started: Instant,
}

pub(crate) struct RevealMode {
    progress: Option<RevealProgress>,
}

pub(crate) fn reveal_grid() -> (usize, usize) {
    let nx = ((MAP_X1 - MAP_X0) / FOW_STEP).floor() as usize + 1;
    let ny = ((MAP_Y1 - MAP_Y0) / FOW_STEP).floor() as usize + 1;
    (nx, ny)
}

pub(crate) fn reveal_point(ix: usize, iy: usize) -> [f32; 3] {
    [
        MAP_X0 + ix as f32 * FOW_STEP,
        MAP_Y0 + iy as f32 * FOW_STEP,
        0.0,
    ]
}

impl RevealMode {
    pub(crate) fn new() -> Self {
        Self { progress: None }
    }
    pub(crate) fn active(&self) -> bool {
        self.progress.is_some()
    }
    pub(crate) fn start(&mut self) -> Option<(usize, usize)> {
        if self.progress.is_some() {
            return None;
        }
        let (nx, ny) = reveal_grid();
        self.progress = Some(RevealProgress {
            ix: 0,
            iy: 0,
            sent: 0,
            frames: 0,
            started: Instant::now(),
        });
        Some((nx, ny))
    }
    pub(crate) fn cancel(&mut self) -> usize {
        self.progress.take().map(|p| p.sent).unwrap_or(0)
    }
    /// Send a 4 ms slice of fog points. Returns a completion/error log line
    /// when the reveal ends or fails.
    pub(crate) fn tick(&mut self) -> Option<String> {
        let p = self.progress.as_mut()?;
        let (nx, ny) = reveal_grid();
        let slice = Instant::now();
        let mut points = 0usize;
        while p.iy < ny {
            while p.ix < nx {
                let [x, y, z] = reveal_point(p.ix, p.iy);
                let xy = (x.to_bits() as u64) | ((y.to_bits() as u64) << 32);
                if let Err(e) = clear::call(
                    FOW_REVEAL,
                    &[xy, z.to_bits() as u64, FOG_MAP as u64],
                ) {
                    let p = self.progress.take().unwrap();
                    return Some(format!(
                        "world reveal map: failed sent={} grid={}x{} error={e} result=err",
                        p.sent, nx, ny
                    ));
                }
                p.sent += 1;
                p.ix += 1;
                points += 1;
                if (points & 63) == 0
                    && (slice.elapsed() >= REVEAL_TICK_BUDGET
                        || points >= REVEAL_TICK_MAX_POINTS)
                {
                    p.frames += 1;
                    return None;
                }
            }
            p.ix = 0;
            p.iy += 1;
        }
        let _ = clear::call(FOW_UPDATE, &[1, FOG_MAP as u64]);
        let p = self.progress.take().unwrap();
        Some(format!(
            "world reveal map: done points={} grid={}x{} span_x={:.0} span_y={:.0} elapsed_ms={} frames={} path=minimap_fow saved_in_game=true cannot_undo=true result=ok",
            p.sent,
            nx,
            ny,
            MAP_X1 - MAP_X0,
            MAP_Y1 - MAP_Y0,
            p.started.elapsed().as_millis(),
            p.frames + 1
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn freeze_selection_protects_player_guards_vehicles_and_cap() {
        assert!(should_freeze_ped(false, false, false, 10.0, false, 0));
        assert!(should_freeze_ped(false, false, false, FREEZE_RADIUS, false, 0));
        assert!(!should_freeze_ped(true, false, false, 1.0, false, 0));
        assert!(!should_freeze_ped(false, true, false, 1.0, false, 0));
        assert!(!should_freeze_ped(false, false, true, 1.0, false, 0));
        assert!(!should_freeze_ped(false, false, false, FREEZE_RADIUS + 0.1, false, 0));
        assert!(!should_freeze_ped(false, false, false, 1.0, true, 0));
        assert!(!should_freeze_ped(false, false, false, 1.0, false, FREEZE_CAP));
    }

    #[test]
    fn freeze_vehicle_skips_player_guards_and_passengers() {
        let player = [1, 0];
        let guard = [2, 0];
        let guard_present = [guard];
        assert!(vehicle_carries_yours(
            |s| (s == -1).then_some(player),
            player,
            &guard_present
        ));
        assert!(vehicle_carries_yours(
            |s| (s == 1).then_some(guard),
            player,
            &guard_present
        ));
        assert!(!vehicle_carries_yours(
            |s| (s == 0).then_some([9, 0]),
            player,
            &guard_present
        ));
        assert!(!vehicle_carries_yours(|_| None, player, &guard_present));
    }

    #[test]
    fn tick_budget_caps_entity_count_and_time() {
        let mut b = TickBudget::per_tick();
        for _ in 0..MAX_OPS_PER_TICK {
            assert!(b.allow());
            b.spend();
        }
        assert!(!b.allow());
        let expired = Instant::now() - Duration::from_millis(1);
        let mut timed = TickBudget::for_test(MAX_OPS_PER_TICK, Some(expired));
        assert!(!timed.allow());
    }

    #[test]
    fn riot_targets_another_crowd_member() {
        assert_eq!(riot_target_index(0, 0, 1), None);
        assert_eq!(riot_target_index(0, 1, 1), None);
        for len in 2..8 {
            for i in 0..len {
                for seed in [0u64, 1, 2, 0xffff] {
                    let t = riot_target_index(i, len, seed).unwrap();
                    assert_ne!(t, i);
                    assert!(t < len);
                }
            }
        }
    }

    #[test]
    fn freeze_disable_queues_tracked_entities_and_reenable_adopts_them() {
        let mut f = FreezeMode::new();
        assert_eq!(
            f.disable().as_deref(),
            Some("off unfrozen=0 failed=0 missing=0 tracked=0")
        );
        f.frozen.push([7, 0]);
        f.frozen.push([8, 0]);
        assert!(f.active());
        assert!(f.disable().is_none());
        assert!(f.active());
        f.enable(Instant::now());
        assert_eq!(f.frozen, vec![[7, 0], [8, 0]]);
        assert!(f.scan.is_none());
    }

    #[test]
    fn riot_stop_clears_arm_state_without_native_api() {
        let mut r = RiotMode::new();
        assert!(!r.active());
        r.enable(Instant::now());
        assert!(r.stage.is_none());
        let line = r.stop();
        assert!(line.starts_with("world riot: off restored=0 failed=0 missing=0 tracked=0"), "{line}");
        assert!(line.contains("block_events=false"));
    }

    #[test]
    fn reveal_grid_covers_map_extent_and_budget_is_bounded() {
        let (nx, ny) = reveal_grid();
        assert!(nx > 500 && ny > 700);
        assert_eq!(reveal_point(0, 0), [MAP_X0, MAP_Y0, 0.0]);
        assert!(reveal_point(nx - 1, ny - 1)[0] <= MAP_X1);
        assert!(reveal_point(nx - 1, ny - 1)[1] <= MAP_Y1);
        assert_eq!(FOG_MAP, 0x36548962);
        assert!(REVEAL_TICK_MAX_POINTS >= 64);
    }
}
