//! Script-fiber session. The queue lock must never span a yielding ViceHook call.
use super::*;
use crate::core::spawn_task::{self, PendingTask, PollOutcome, StartOutcome};
use crate::tabs::spawner::{Command, QUEUE};
pub(super) type ObjectFn = unsafe extern "C-unwind" fn(
    u64,
    *const crate::spawn_placement::NativeVector,
    *mut Entity,
) -> i32;
const PLACE_OBJECT: u64 = 0x11DF055CA757AF15;
const SET_HEADING: u64 = 0xBA3B9AE430D463F9;
const OBJECT: u64 = 0xF3059961D8B11E46;
const DELETE: u64 = 0x42E65B68B32C7387;
struct Request {
    kind: &'static str,
    name: &'static str,
    key: u64,
    owner: Entity,
    start: Instant,
    place: Option<crate::spawn_placement::Placement>,
    task: Option<PendingTask>,
    retries: u16,
    wait_reason: Option<&'static str>,
    detail: String,
    extra: String,
}
impl Request {
    fn compose(&self, detail: &str) -> String {
        if self.extra.is_empty() {
            detail.to_string()
        } else if detail.is_empty() {
            self.extra.clone()
        } else {
            format!("{detail} {}", self.extra)
        }
    }
    fn apply_entity(
        &self,
        e: Entity,
        place: crate::spawn_placement::Placement,
        detail: &mut String,
    ) -> Result<Entity> {
        let owner = player()?;
        if owner != self.owner {
            return Err("player changed");
        }
        if !yes(EXISTS, &e)? || call(ENTITY_MODEL, &e)?[0] != self.key {
            return Err("model readback failed");
        }
        present(e)?;
        let snap = if self.kind == "Objects" {
            // spawnObject has no yaw argument. Align before the terrain snap.
            let _ = call(SET_HEADING, &[e[0], e[1], float(place.heading)]);
            yes(PLACE_OBJECT, &[e[0], e[1], 0, 0]).ok()
        } else {
            None
        };
        *detail = format!("{} snap={snap:?}", place.report(coords(e).ok()));
        if self.kind == "People" {
            call(WANDER, &[e[0], e[1], float(10.), 0])?;
        }
        Ok(e)
    }
    fn finish(self, result: Result<Entity>, tracked: usize, detail: &str) -> bool {
        let freed = call(FREE, &[self.key]).is_ok();
        let path = if self.kind == "Objects" {
            "spawnObject"
        } else {
            "spawnPed"
        };
        log(format!(
            "spawner place kind={} {detail} model={} key={:016x} path={path} result={result:?} model_released={freed} tracked={tracked}",
            self.kind, self.name, self.key
        ));
        freed
    }
}
#[derive(Default)]
struct DeleteStats {
    removed: usize,
    gone: usize,
    skipped: usize,
    last_error: Option<&'static str>,
}
#[derive(Default)]
pub(super) struct Session {
    pending: Option<Request>,
    owned: Vec<(Entity, u64)>,
}
impl Session {
    pub(super) fn tracked(&self) -> usize {
        self.owned.len()
    }
    fn track(&mut self, key: u64, result: Result<Entity>) {
        if let Ok(e) = result {
            self.owned.push((e, key));
        }
    }
    fn complete(&mut self, r: Request, result: Result<Entity>, detail: String) {
        self.track(r.key, result);
        let tracked = self.tracked();
        r.finish(result, tracked, &detail);
    }
    // Reset World restores settings. It must not release the script's mission
    // entities or forget the handles needed by a subsequent Delete action.
    pub(super) fn reset_pending(&mut self) -> bool {
        self.reset_with(&QUEUE)
    }
    fn reset_with(&mut self, queue: &Mutex<VecDeque<Command>>) -> bool {
        queue.lock().unwrap().retain(|cmd| match cmd {
            Command::Delete(_) => true,
            Command::Spawn(..) => {
                log(format!("spawner {cmd:?} path=queue result=cancelled"));
                false
            }
        });
        self.pending
            .take()
            .is_none_or(|r| {
                if r.task.is_some() {
                    log(format!(
                        "spawner cancel kind={} task=pinned_unreleased",
                        r.kind
                    ));
                }
                r.finish(Err("cancelled"), self.tracked(), "placement=cancelled")
            })
    }
    pub(super) fn unload(&mut self) {
        let mut released = 0;
        let count = self.tracked();
        for (e, k) in self.owned.drain(..) {
            if yes(EXISTS, &e) == Ok(true)
                && call(ENTITY_MODEL, &e).map(|v| v[0]) == Ok(k)
                && player().is_ok_and(|p| p != e)
            {
                released += usize::from(release(e).is_ok());
            }
        }
        if count > 0 {
            log(format!(
                "spawner unload path=release tracked={count} released={released}"
            ));
        }
    }
    fn request(&mut self, kind: &'static str, name: &'static str) -> Result<()> {
        let owner = player()?;
        let key = crate::vehicle_preview::model_hash(name);
        let object = kind == "Objects";
        if !all(&[
            LOADED,
            FREE,
            ENTITY_MODEL,
            MISSION_ENTITY,
            IS_MISSION_ENTITY,
            VISIBLE,
            IS_VISIBLE,
            LET_GO,
            DELETE,
        ]) {
            return Err("missing native");
        }
        if !yes(VALID, &[key])? || !yes(if object { OBJECT } else { PERSON }, &[key])? {
            return Err("invalid model or type");
        }
        self.owned.retain(|(e, _)| yes(EXISTS, e) != Ok(false));
        if self.owned.len() >= 32 {
            return Err("32 entity limit");
        }
        call(REQUEST, &[key, 0])?;
        self.pending = Some(Request {
            kind,
            name,
            key,
            owner,
            start: Instant::now(),
            place: None,
            task: None,
            retries: 0,
            wait_reason: None,
            detail: String::from("placement=unavailable"),
            extra: String::new(),
        });
        Ok(())
    }
    fn delete(&mut self, all: bool) {
        let before = self.tracked();
        let stats = self.delete_with(all, player(), call);
        log(format!(
            "spawner delete all={all} path=DELETE_ENTITY readback=DOES_ENTITY_EXIST before={before} removed={} gone={} skipped={} remaining={} last_error={:?}",
            stats.removed,
            stats.gone,
            stats.skipped,
            self.tracked(),
            stats.last_error
        ));
    }
    fn delete_with(
        &mut self,
        all: bool,
        owner: Result<Entity>,
        mut native: impl FnMut(u64, &[u64]) -> Result<Entity>,
    ) -> DeleteStats {
        let mut stats = DeleteStats::default();
        for i in (0..self.owned.len()).rev() {
            let (e, key) = self.owned[i];
            let attempt = (|| {
                if native(EXISTS, &e)?[0] as u32 == 0 {
                    return Ok(false);
                }
                if owner? == e {
                    return Err("player");
                }
                if native(ENTITY_MODEL, &e)?[0] != key {
                    return Err("model mismatch");
                }
                if native(IS_MISSION_ENTITY, &e)?[0] as u32 == 0 {
                    return Err("not mission owned");
                }
                // The native may zero its argument even on failure. Only an
                // existence check on the original full handle confirms removal.
                let mut arg = e;
                native(DELETE, &[std::ptr::addr_of_mut!(arg) as u64])?;
                if native(EXISTS, &e)?[0] as u32 != 0 {
                    return Err("still exists");
                }
                Ok(true)
            })();
            match attempt {
                Ok(false) => {
                    self.owned.remove(i);
                    stats.gone += 1;
                    continue;
                }
                Ok(true) => {
                    self.owned.remove(i);
                    stats.removed += 1;
                }
                Err(reason) => {
                    stats.skipped += 1;
                    stats.last_error = Some(reason);
                }
            }
            if !all {
                break;
            }
        }
        stats
    }
    pub(super) fn step(&mut self) {
        if let Some(mut r) = self.pending.take() {
            if r.start.elapsed().as_secs() >= 12 {
                if r.task.is_some() {
                    // A running task must stay pinned; dropping PendingTask
                    // leaves it held (shortcut: timed-out tasks are not watched
                    // for late completion; upgrade to a retire queue if
                    // timeouts appear).
                    r.extra.push_str(" spawn_err=task_timeout_pinned");
                } else if r.retries > 0 {
                    r.extra.push_str(&format!(
                        " start_retries={} spawn_err=start_timeout last_start_err={}",
                        r.retries,
                        r.wait_reason.unwrap_or("unknown")
                    ));
                } else {
                    r.extra.push_str(" spawn_err=timeout");
                }
                r.task = None;
                let detail = r.compose(&r.detail);
                self.complete(r, Err("timeout"), detail);
                return;
            }
            if let Some(task) = r.task.as_mut() {
                match spawn_task::poll_task(task, api().base) {
                    PollOutcome::Running => {
                        self.pending = Some(r);
                        return;
                    }
                    PollOutcome::Done(e) => {
                        r.task = None;
                        let Some(place) = r.place else {
                            let _ = release(e);
                            r.extra.push_str(" spawn_err=placement_lost");
                            let detail = r.compose(&r.detail);
                            self.complete(r, Err("creation refused"), detail);
                            return;
                        };
                        let mut detail = String::new();
                        let result = r.apply_entity(e, place, &mut detail);
                        if let Err(err) = result {
                            let _ = release(e);
                            r.extra.push_str(&format!(" spawn_err={err}"));
                        }
                        let full = r.compose(&detail);
                        self.complete(r, result, full);
                        return;
                    }
                    PollOutcome::Failed(reason) => {
                        r.task = None;
                        r.extra.push_str(&format!(" spawn_err={reason}"));
                        let detail = r.compose(&r.detail);
                        self.complete(r, Err("creation refused"), detail);
                        return;
                    }
                }
            }
            match yes(LOADED, &[r.key]) {
                Ok(false) => {
                    self.pending = Some(r);
                    return;
                }
                Err(e) => {
                    let detail = r.compose(&r.detail);
                    self.complete(r, Err(e), detail);
                    return;
                }
                Ok(true) => {}
            }
            let place = match r.place {
                Some(p) => p,
                None => match spawn_placement(r.owner, 0.) {
                    Ok(p) => {
                        r.place = Some(p);
                        r.detail = p.report(None);
                        p
                    }
                    Err(e) => {
                        let detail = r.compose(&r.detail);
                        self.complete(r, Err(e), detail);
                        return;
                    }
                },
            };
            match player() {
                Ok(owner) if owner == r.owner => {}
                Ok(_) => {
                    r.extra.push_str(" spawn_err=player_changed");
                    let detail = r.compose(&r.detail);
                    self.complete(r, Err("player changed"), detail);
                    return;
                }
                Err(e) => {
                    let detail = r.compose(&r.detail);
                    self.complete(r, Err(e), detail);
                    return;
                }
            }
            match spawn_task::start(
                r.kind,
                r.key,
                place.pos,
                place.heading,
                api().base,
                api().size,
            ) {
                StartOutcome::Started(task) => {
                    r.extra = task.summary();
                    r.task = Some(task);
                    r.retries = 0;
                    r.wait_reason = None;
                    self.pending = Some(r);
                    return;
                }
                StartOutcome::Retry(reason) => {
                    // Program/token availability changes between fiber ticks;
                    // keep waiting until the request's 12s overall timeout.
                    r.retries = r.retries.saturating_add(1);
                    if r.wait_reason != Some(reason) {
                        r.wait_reason = Some(reason);
                        log(format!(
                            "spawner waiting kind={} name={} reason={reason} retry={} elapsed_ms={}",
                            r.kind,
                            r.name,
                            r.retries,
                            r.start.elapsed().as_millis()
                        ));
                    }
                    self.pending = Some(r);
                    return;
                }
                StartOutcome::Failed(reason) => {
                    r.extra.push_str(&format!(" spawn_err={reason}"));
                    let detail = r.compose(&r.detail);
                    self.complete(r, Err("creation refused"), detail);
                    return;
                }
            }
        }
        let cmd = QUEUE.lock().unwrap().pop_front();
        match cmd {
            Some(Command::Spawn(kind, name)) => {
                if let Err(e) = self.request(kind, name) {
                    log(format!(
                        "spawner {kind} model={name} path=validate/request result={e}"
                    ))
                }
            }
            Some(Command::Delete(all)) => self.delete(all),
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ME: Entity = [8, 1];
    const PERSON_HANDLE: Entity = [8, 2];
    const ANIMAL: Entity = [8, 3];
    const SHELF: Entity = [6198973236675154161, 565807904281898];

    #[test]
    fn two_world_resets_preserve_targets_for_last_then_all() {
        let mut session = Session::default();
        let mut live = vec![
            (PERSON_HANDLE, 10),
            (ANIMAL, 20),
            (SHELF, 0xc630afe3b14b95cb),
        ];
        for &(e, k) in &live {
            session.track(k, Ok(e));
        }
        session.track(99, Err("creation refused"));
        let queue = Mutex::new(VecDeque::from([
            Command::Delete(false),
            Command::Delete(true),
        ]));
        for _ in 0..2 {
            assert!(session.reset_with(&queue));
            assert_eq!(session.tracked(), 3);
            assert_eq!(queue.lock().unwrap().len(), 2);
        }
        let mut deleted = Vec::new();
        let mut native = |h, args: &[u64]| {
            if h == DELETE {
                // Simulate clearing the pointer argument and removing the entity.
                let e = unsafe { (args[0] as *mut Entity).replace([0; 2]) };
                deleted.push(e);
                live.retain(|&(id, _)| id != e);
                return Ok([0; 2]);
            }
            assert_ne!(args, [0; 2]);
            let entry = live.iter().find(|(id, _)| id == args);
            Ok([
                match h {
                    EXISTS => u64::from(entry.is_some()),
                    ENTITY_MODEL => entry.unwrap().1,
                    IS_MISSION_ENTITY => 1,
                    _ => panic!("unexpected native"),
                },
                0,
            ])
        };
        let last = session.delete_with(false, Ok(ME), &mut native);
        assert_eq!((last.removed, session.tracked()), (1, 2));
        let all = session.delete_with(true, Ok(ME), &mut native);
        assert_eq!((all.removed, session.tracked()), (2, 0));
        assert_eq!(deleted, [SHELF, ANIMAL, PERSON_HANDLE]);
    }

    #[test]
    fn failed_readback_retains_original_handle_and_does_not_delete_older_entry() {
        let mut session = Session::default();
        session.track(1, Ok(ANIMAL));
        session.track(1, Ok(SHELF));
        session.track(1, Ok([8, 4]));
        let stats = session.delete_with(false, Ok(ME), |h, args| {
            if h == DELETE {
                assert_eq!(unsafe { (args[0] as *mut Entity).replace([0; 2]) }, SHELF);
            } else if args == [8, 4] {
                return Ok([0; 2]);
            } else {
                assert_eq!(args, SHELF)
            }
            Ok([1, 0])
        });
        assert_eq!((stats.gone, stats.skipped, stats.removed), (1, 1, 0));
        assert_eq!(stats.last_error, Some("still exists"));
        assert_eq!(session.owned, [(ANIMAL, 1), (SHELF, 1)]);
    }

    #[test]
    fn player_wrong_model_missing_ownership_and_native_errors_fail_closed() {
        let mut session = Session::default();
        for e in [ME, PERSON_HANDLE, ANIMAL, SHELF] {
            session.track(5, Ok(e))
        }
        let stats = session.delete_with(true, Ok(ME), |h, args| match h {
            EXISTS if args == SHELF => Err("read error"),
            EXISTS => Ok([1, 0]),
            ENTITY_MODEL if args == PERSON_HANDLE => Ok([6, 0]),
            ENTITY_MODEL if args == ANIMAL => Ok([5, 0]),
            IS_MISSION_ENTITY if args == ANIMAL => Ok([0; 2]),
            _ => panic!("unexpected native {h:x} for {args:?}"),
        });
        assert_eq!((stats.skipped, session.tracked()), (4, 4));
        let stats = session.delete_with(true, Err("no player"), |h, _| {
            assert_eq!(h, EXISTS);
            Ok([1, 0])
        });
        assert_eq!((stats.skipped, session.tracked()), (4, 4));
    }
}
