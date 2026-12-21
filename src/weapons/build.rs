//! Drafts share the same mount rules and planner as live attachment changes.
use super::*;
use crate::weapons::data;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Build {
    pub view: View,
    pub finish: Option<usize>,
}

fn factory(hash: u32) -> BTreeMap<u32, u32> {
    data::STOCKS
        .iter()
        .filter_map(|&(w, s, h)| (w == hash && h != 0).then_some((s, h)))
        .collect()
}

impl Build {
    pub fn stock(hash: u32) -> Self {
        Self::from_parts(hash, &[], finish_meta::supported(hash).then_some(0)).0
    }

    pub fn parts(self) -> Vec<u32> {
        self.view
            .choices()
            .iter()
            .enumerate()
            .filter_map(|(i, &n)| {
                let c = &COMPONENTS[n];
                (self.view.bits & (1 << i) != 0 && stock_for(self.view.hash, c.slot) != c.hash)
                    .then_some(c.hash)
            })
            .collect()
    }

    /// The bit positions are process-local. Only stable hashes go on disk.
    pub fn from_parts(hash: u32, parts: &[u32], finish: Option<usize>) -> (Self, usize) {
        let mut map = factory(hash);
        for &part in parts {
            if let Some(slot) = slot_of_hash(part).filter(|&s| is_choice(hash, s, part)) {
                map.insert(slot, part);
            }
        }
        prune_invalid(hash, &mut map, None, &mut Vec::new());
        let valid = finish.filter(|&i| finish_meta::supported(hash) && i < finish_meta::COUNT);
        let draft = Self {
            view: snapshot(hash, &map.into_iter().collect()),
            finish: valid,
        };
        let filtered =
            parts.len().saturating_sub(draft.parts().len()) + usize::from(valid != finish);
        (draft, filtered)
    }

    fn desired(self) -> BTreeMap<u32, u32> {
        let hash = self.view.hash;
        let mut map = factory(hash);
        for h in self.parts() {
            if let Some(slot) = slot_of_hash(h) {
                map.insert(slot, h);
            }
        }
        prune_invalid(hash, &mut map, None, &mut Vec::new());
        map
    }

    pub fn change(&mut self, action: Action) -> bool {
        let hash = self.view.hash;
        let Some((list, _, _)) = simulate(hash, &self.desired().into_iter().collect(), action)
        else {
            return false;
        };
        self.view = snapshot(hash, &list);
        true
    }

    pub(super) fn overlay(self, hash: u32, live: &mut BTreeMap<u32, u32>) -> Option<()> {
        if self.view.hash != hash {
            return None;
        }
        let desired = self.desired();
        for &idx in self.view.choices() {
            let slot = COMPONENTS[idx].slot;
            let target = desired.get(&slot).copied().unwrap_or(0);
            set_slot_raw(hash, live, slot, target).ok()?;
        }
        if !self.parts().iter().all(|&h| rules_ok(hash, h, live)) {
            return None;
        }
        if let Some(i) = self.finish {
            if !finish_meta::supported(hash) || i >= finish_meta::COUNT {
                return None;
            }
            for (slot, h) in finish_meta::components(hash, i) {
                if h == 0 {
                    live.remove(&slot);
                } else {
                    live.insert(slot, h);
                }
            }
        }
        Some(())
    }

    pub(super) fn matches(self, hash: u32, list: &List) -> bool {
        hash == self.view.hash
            && snapshot(hash, list) == self.view
            && self
                .finish
                .is_none_or(|i| finish_meta::readback(hash, list) == Some(i))
    }
}

/// Only reverse changes belonging to this submission. Never replace a
/// third-party component which appeared between submit and readback.
pub(super) fn rollback(plan: &Plan, after: &List) -> Option<Plan> {
    let mut undo = Plan::default();
    for &(slot, old, new) in &plan.changes {
        let actual = after.iter().find(|p| p.0 == slot).map_or(0, |p| p.1);
        if actual == old {
            continue;
        }
        if actual != new && actual != 0 {
            return None;
        }
        undo.changes.push((slot, actual, old));
    }
    Some(undo)
}

#[derive(Clone, Copy)]
struct Job {
    id: u64,
    draft: Build,
    start: Instant,
    equipped: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Status {
    Pending,
    Applied,
    Failed,
}

#[derive(Default)]
struct Queue {
    serial: u64,
    job: Option<Job>,
    result: Option<Status>,
}

static QUEUE: Mutex<Queue> = Mutex::new(Queue {
    serial: 0,
    job: None,
    result: None,
});
fn queue() -> std::sync::MutexGuard<'static, Queue> {
    QUEUE.lock().unwrap_or_else(|e| e.into_inner())
}

impl Queue {
    fn end(&mut self, reason: &str) {
        if let Some(job) = self.job.take() {
            self.result = Some(if reason == "verified" {
                Status::Applied
            } else {
                Status::Failed
            });
            log(format!(
                "weapons: action=preset_apply weapon=0x{:08X} result={reason}",
                job.draft.view.hash
            ));
            TABLE_REV.fetch_add(1, Ordering::Release);
        }
    }
    fn watchdog(&mut self) {
        if self
            .job
            .is_some_and(|job| job.start.elapsed() >= Duration::from_secs(10))
        {
            self.end("timeout");
        }
    }
}

pub fn request_build(draft: Build) -> Option<u64> {
    let mut q = queue();
    q.watchdog();
    if q.job.is_some() {
        return None;
    }
    EQUIP_REQ.store(0, Ordering::Release);
    q.serial = q.serial.wrapping_add(1);
    q.job = Some(Job {
        id: q.serial,
        draft,
        start: Instant::now(),
        equipped: false,
    });
    q.result = Some(Status::Pending);
    log(format!(
        "weapons: action=preset_apply weapon=0x{:08X} parts={} finish={:?} result=queued",
        draft.view.hash,
        draft.parts().len(),
        draft.finish
    ));
    Some(q.serial)
}

pub fn status(id: u64) -> Status {
    let mut q = queue();
    q.watchdog();
    if id == q.serial {
        q.result.unwrap_or(Status::Failed)
    } else {
        Status::Failed
    }
}
pub(crate) fn cancel() {
    queue().end("cancelled");
}

unsafe fn advance(base: usize, job: &mut Job) -> Option<&'static str> {
    let draft = job.draft;
    let hash = draft.view.hash;
    let fit = !draft.view.choices().is_empty() || draft.finish.is_some();
    if FN_CURRENT_WEAPON.load(Ordering::Acquire) == 0
        || FN_WEAPON_MANAGER.load(Ordering::Acquire) == 0
        || !WEAPONS
            .iter()
            .position(|w| w.hash == hash)
            .is_some_and(weapon_valid)
        || fit && !supported()
    {
        return Some("unsupported");
    }
    if !job.equipped {
        if !equip_now(base, hash, true)? {
            return Some("equip_failed");
        }
        job.equipped = true;
        // These two automatic defaults must not overwrite an explicit build.
        *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = None;
        let mut r = REQUEST.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(*r, Some((_, Action::Kit | Action::All))) {
            *r = None;
        }
        return None;
    }
    let (_, ped) = local_ped(base)?;
    let held = current_weapon(ped);
    if !plausible_ptr(held) || read_u32(held + 0x10) != Some(hash) {
        return None;
    }
    if !fit {
        return Some("verified");
    }
    let (read, handled) = update(base, Some((hash, Action::Build(draft))))?;
    if !handled {
        return None;
    }
    *VIEW.lock().unwrap_or_else(|e| e.into_inner()) = read;
    Some(
        if read.0 == draft.view && draft.finish.is_none_or(|i| read.1 == Some(i)) {
            let current = current_weapon(ped);
            if current == held
                && read_u32(current + 0x10) == Some(hash)
                && WEAPONS.iter().any(|w| {
                    w.hash == hash && !matches!(w.category, Category::Melee | Category::Throwables)
                })
            {
                let filled = fill_clip(current);
                log(format!(
                    "weapons: action=preset_clip weapon=0x{hash:08X} filled={filled}"
                ));
            }
            "verified"
        } else {
            "fit_failed"
        },
    )
}

/// No UI lock or engine pointer is held across ticks or through an engine call.
pub(super) unsafe fn tick(base: usize) -> bool {
    let mut job = {
        let mut q = queue();
        q.watchdog();
        let Some(job) = q.job else { return false };
        job
    };
    let result = advance(base, &mut job);
    let mut q = queue();
    if q.job.is_some_and(|active| active.id == job.id) {
        if let Some(reason) = result {
            q.end(reason)
        } else {
            q.job = Some(job);
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_weapon_round_trips_and_fits_over_stock() {
        for w in WEAPONS {
            let mut draft = Build::stock(w.hash);
            let stock: List = draft.desired().into_iter().collect();
            draft.change(Action::Kit);
            let (saved, filtered) = Build::from_parts(w.hash, &draft.parts(), draft.finish);
            assert_eq!(filtered, 0, "{}", w.name);
            assert_eq!(saved, draft, "{}", w.name);
            let (live, _, _) = simulate(w.hash, &stock, Action::Build(saved)).unwrap();
            assert!(draft.matches(w.hash, &live), "{}", w.name);
            let (restored, _, _) =
                simulate(w.hash, &live, Action::Build(Build::stock(w.hash))).unwrap();
            assert!(Build::stock(w.hash).matches(w.hash, &restored));
        }
    }
    #[test]
    fn partial_rollback_ignores_unchanged_and_rejects_foreign_parts() {
        let plan = Plan {
            changes: vec![(1, 2, 3), (4, 5, 6)],
            ..Plan::default()
        };
        assert_eq!(
            rollback(&plan, &vec![(1, 3), (4, 5)]).unwrap().changes,
            [(1, 3, 2)]
        );
        assert!(rollback(&plan, &vec![(1, 9)]).is_none());
    }
    #[test]
    fn watchdog_ends_stale_work() {
        let mut q = Queue {
            job: Some(Job {
                id: 2,
                draft: Build::default(),
                start: Instant::now() - Duration::from_secs(11),
                equipped: true,
            }),
            ..Queue::default()
        };
        q.watchdog();
        assert_eq!(q.result, Some(Status::Failed));
        assert!(q.job.is_none());
    }
}

#[test]
fn every_individual_attachment_can_be_saved_and_restored() {
    for w in WEAPONS {
        for &idx in w.attachments {
            let component = &COMPONENTS[idx];
            let mut draft = Build::stock(w.hash);
            let before: List = draft.desired().into_iter().collect();
            assert!(
                draft.change(Action::Ensure(component.hash)),
                "{} {}",
                w.name,
                component.name
            );
            let (stored, bad) = Build::from_parts(w.hash, &draft.parts(), draft.finish);
            assert_eq!(bad, 0, "{} {}", w.name, component.name);
            assert_eq!(draft, stored, "{} {}", w.name, component.name);
            let (after, _, _) = simulate(w.hash, &before, Action::Build(stored)).unwrap();
            assert!(
                after.contains(&(component.slot, component.hash)),
                "{} {}",
                w.name,
                component.name
            );
        }
    }
}
