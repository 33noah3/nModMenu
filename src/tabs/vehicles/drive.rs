use super::*;
use std::sync::Mutex;
use std::time::{Duration, Instant};

// IDs and argument widths from natives-1794606036.json.
const SEAT: u64 = 0x61E3F9C208A4F29D;
const DRIVER_PED: u64 = 0x8F49AC9944BF22DD;
const DRIVER: u64 = u64::MAX;
static CAN_SEAT: AtomicBool = AtomicBool::new(true);
static READY: AtomicBool = AtomicBool::new(false);
const PENDING_STALE_TIMEOUT: Duration = Duration::from_secs(15);

pub(super) unsafe fn init() {
    CAN_SEAT.store(native_exists(SEAT), Ordering::Release);
    READY.store(
        CAP_PLAYER_COORDS.load(Ordering::Acquire)
            && (native_exists(spawn_placement::FORWARD) || native_exists(spawn_placement::HEADING)),
        Ordering::Release,
    );
}
pub fn seat_available() -> bool {
    CAN_SEAT.load(Ordering::Acquire)
}

#[derive(Clone)]
struct SavedSpawn {
    slot: usize,
    saved: crate::vehicle_saved::SavedVehicle,
}

#[derive(Clone)]
struct Job {
    model: u64,
    title: &'static str,
    version: u32,
    inside: bool,
    created: Instant,
    started: Option<u64>,
    saved: Option<SavedSpawn>,
}
static PENDING: Mutex<Option<Job>> = Mutex::new(None);

fn take_stale_pending_at(
    slot: &mut Option<Job>,
    now: Instant,
    limit: Duration,
) -> Option<(Job, Duration)> {
    let stale = slot.as_ref().is_some_and(|job| {
        now.checked_duration_since(job.created)
            .is_some_and(|age| age >= limit)
    });
    if !stale {
        return None;
    }
    let age = slot
        .as_ref()
        .and_then(|job| now.checked_duration_since(job.created))
        .unwrap_or_default();
    slot.take().map(|job| (job, age))
}

fn log_stale_pending(job: &Job, age: Duration) {
    if let Some(saved) = &job.saved {
        log(format!(
            "Vehicles/Saved spawn slot={} title=\"{}\" model=0x{:016x} stale_reset age_ms={} result=failed reason=pending_timeout",
            saved.slot,
            saved.saved.name,
            job.model,
            age.as_millis()
        ));
    } else {
        log(format!(
            "Vehicles/{} spawnVehicle stale_reset model=0x{:016x} age_ms={} result=failed reason=pending_timeout",
            job.title,
            job.model,
            age.as_millis()
        ));
    }
}

/// Clears a spawn job that has been pending for too long (for example because
/// the script fiber stopped), so `reason=busy` cannot persist forever.
fn clear_stale_pending() {
    let now = Instant::now();
    let stale = {
        let mut guard = PENDING.lock().unwrap_or_else(|e| e.into_inner());
        take_stale_pending_at(&mut guard, now, PENDING_STALE_TIMEOUT)
    };
    if let Some((job, age)) = stale {
        log_stale_pending(&job, age);
    }
}

/// UI-thread watchdog called from VehiclesTab::poll_idle.
pub fn watchdog() {
    clear_stale_pending();
}

pub fn spawn(model: u64, title: &'static str, version: u32, inside: bool) {
    hide();
    if crate::vehicle_saved::restore_busy() {
        log(format!(
            "Vehicles/{title} spawnVehicle result=failed reason=restore_busy"
        ));
        return;
    }
    clear_stale_pending();
    let mut slot = PENDING.lock().unwrap_or_else(|e| e.into_inner());
    if !READY.load(Ordering::Acquire) {
        log(format!("Vehicles/{title} spawnVehicle unavailable"))
    } else if slot.is_some() {
        log(format!("Vehicles/{title} spawnVehicle busy"))
    } else {
        *slot = Some(Job {
            model,
            title,
            version,
            inside: inside && seat_available(),
            created: Instant::now(),
            started: None,
            saved: None,
        })
    }
}

/// Same spawn path as the vehicle list rows, with a Saved Vehicles restore
/// queued for the entity once it exists (Spawn Inside still honoured).
pub fn spawn_saved(
    saved: crate::vehicle_saved::SavedVehicle,
    saved_slot: usize,
    inside: bool,
) -> bool {
    hide();
    if crate::vehicle_saved::restore_busy() {
        log(format!(
            "Vehicles/Saved spawn slot={saved_slot} title=\"{}\" model=0x{:016x} result=failed reason=restore_busy",
            saved.name, saved.key
        ));
        return false;
    }
    clear_stale_pending();
    let mut slot = PENDING.lock().unwrap_or_else(|e| e.into_inner());
    if !READY.load(Ordering::Acquire) {
        log(format!(
            "Vehicles/Saved spawn slot={saved_slot} title=\"{}\" model=0x{:016x} result=failed reason=spawn_unavailable",
            saved.name, saved.key
        ));
        false
    } else if slot.is_some() {
        log(format!(
            "Vehicles/Saved spawn slot={saved_slot} title=\"{}\" model=0x{:016x} result=failed reason=busy",
            saved.name, saved.key
        ));
        false
    } else {
        *slot = Some(Job {
            model: saved.key,
            title: "Saved Vehicle",
            version: 0,
            inside: inside && seat_available(),
            created: Instant::now(),
            started: None,
            saved: Some(SavedSpawn {
                slot: saved_slot,
                saved,
            }),
        });
        true
    }
}

unsafe fn create(job: Job, path: &mut String) -> Result<([u64; 2], Option<bool>), &'static str> {
    let (ped, place) = vehicle_placement(job.model).ok_or("invalid player transform")?;
    *path = place.report(None);
    let spawn_fn: SpawnVehicleFn = core::mem::transmute(VH_SPAWN_VEHICLE.load(Ordering::Acquire));
    let mut ent = [0; 2];
    if spawn_fn(job.model, &place.pos.into(), place.heading, &mut ent) == 0 || !entity_exists(ent) {
        return Err("creation failed");
    }
    let snap = ground_vehicle(ent);
    *path = format!("{} snap={snap:?}", place.report(entity_position(ent)));
    crate::vehicle_tools::garage::on_spawn(ent);
    let tracker_source = if job.saved.is_some() { "saved" } else { "vehicles" };
    crate::vehicle_tools::garage::queue_tracker_removal(ent, job.model, tracker_source);
    let mut seated = None;
    if job.inside && call_native(NAT_PLAYER_PED_ID, &[]) == Some(ped) {
        call_native(SEAT, &[ped[0], ped[1], ent[0], ent[1], DRIVER]);
        if native_exists(DRIVER_PED) {
            seated = Some(call_native(DRIVER_PED, &[ent[0], ent[1], DRIVER]) == Some(ped));
        }
    }
    Ok((ent, seated))
}

// Only the script fiber consumes requests. Release the lock before yielding to ViceHook.
pub(super) unsafe fn poll(ctrl: &mut Controller, pending_del: &mut Option<PendingDelete>) -> bool {
    clear_stale_pending();
    let Some(job) = PENDING
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
    else {
        return false;
    };
    let model = job.model;
    let mut path = String::new();
    let result = if let Some(start) = job.started {
        if call_native(NAT_HAS_MODEL_LOADED, &[model]).is_some_and(|r| r[0] != 0) {
            create(job.clone(), &mut path)
        } else if now_ms().saturating_sub(start) >= MODEL_TIMEOUT_MS {
            Err("load timeout")
        } else {
            return true;
        }
    } else {
        match ctrl.step(
            Target {
                model: 0,
                since_ms: 0,
                seq: 0,
            },
            now_ms(),
        ) {
            StepAction::DeleteAndRelease { entity, model } => {
                delete_preview_vehicle_queued(entity, pending_del);
                release_model(model);
            }
            StepAction::ReleaseModel(model) => release_model(model),
            _ => {}
        }
        // Wait for GTA VI's deferred vehicle deletion ring buffer to drain on the next frame
        // instead of failing immediately with "preview still exists".
        if pending_del.is_some() {
            return true;
        }
        if [NAT_IS_MODEL_VALID, NAT_IS_MODEL_A_VEHICLE]
            .into_iter()
            .all(|id| call_native(id, &[model]).is_some_and(|r| r[0] != 0))
        {
            call_native(NAT_REQUEST_MODEL, &[model]);
            if let Some(pending) = PENDING
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_mut()
            {
                pending.started = Some(now_ms());
            }
            return true;
        } else {
            Err("invalid vehicle")
        }
    };
    if job.started.is_some() {
        release_model(model)
    }
    *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = None;
    log(format!(
        "vehicle place kind=drive {path} title={} path=spawnVehicle model={model:#x} inside={} result=(entity,driver_check) {result:?}",
        job.title, job.inside
    ));
    if job.version != 0
        && let Ok((ent, _)) = result
    {
        crate::vehicle_saved::begin_version(ent, model, job.title, job.version);
    }
    if let Some(saved) = &job.saved {
        match result {
            Ok((ent, seated)) => {
                log(format!(
                    "Vehicles/Saved spawn slot={} title=\"{}\" model=0x{model:016x} vehicle=0x{:x}:0x{:x} seated={seated:?} result=ok path={path}",
                    saved.slot, saved.saved.name, ent[0], ent[1]
                ));
                crate::vehicle_saved::begin_restore(ent, saved.slot, saved.saved.clone());
            }
            Err(reason) => {
                log(format!(
                    "Vehicles/Saved spawn slot={} title=\"{}\" model=0x{model:016x} result=failed reason={reason} path={path}",
                    saved.slot, saved.saved.name
                ));
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(created: Instant, saved: bool) -> Job {
        Job {
            model: 0xB6D4_DCD1_E5AC_CBE0,
            title: "Saved Vehicle",
            version: 0,
            inside: true,
            created,
            started: None,
            saved: saved.then(|| SavedSpawn {
                slot: 1,
                saved: crate::vehicle_saved::SavedVehicle::default(),
            }),
        }
    }

    #[test]
    fn stale_pending_is_taken_after_timeout_and_fresh_is_kept() {
        let now = Instant::now();
        let old = now.checked_sub(PENDING_STALE_TIMEOUT + Duration::from_millis(1)).unwrap();
        let mut slot = Some(job(old, true));
        let (taken, age) = take_stale_pending_at(&mut slot, now, PENDING_STALE_TIMEOUT)
            .expect("old job must be cleared");
        assert!(taken.saved.is_some());
        assert!(age >= PENDING_STALE_TIMEOUT);
        assert!(slot.is_none(), "stale slot must be empty after clearing");

        let mut fresh = Some(job(now, false));
        assert!(take_stale_pending_at(&mut fresh, now, PENDING_STALE_TIMEOUT).is_none());
        assert!(fresh.is_some(), "fresh pending spawn must stay queued");

        let mut boundary = Some(job(now, true));
        assert!(
            take_stale_pending_at(
                &mut boundary,
                now + PENDING_STALE_TIMEOUT,
                PENDING_STALE_TIMEOUT
            )
            .is_some()
        );
    }
}
