//! Shared ragdoll permission. Only Super Jump changes the additional impact flags.
use super::*;
use crate::tabs::sandbox::natives as n;
use std::time::Instant;

type Ped = [u64; 2];
const ON_VEHICLE: u64 = 0x8671_A054_988D_D514;
const ENTERING: u64 = 0xA8DD_B871_44F9_D4D4;
const REQUIRED: [u64; 14] = [
    ON_VEHICLE,
    ENTERING,
    NAT_IS_PED_JUMPING,
    NAT_IS_PED_DEAD_OR_DYING,
    NAT_IS_PED_IN_ANY_VEHICLE,
    NAT_IS_CUTSCENE_PLAYING,
    NAT_IS_PED_RAGDOLL,
    NAT_SET_PED_CAN_RAGDOLL,
    NAT_DOES_ENTITY_EXIST,
    n::NAT_GET_ENTITY_COORDS,
    n::NAT_GET_ENTITY_SPEED,
    n::NAT_START_SHAPE_TEST,
    n::NAT_GET_SHAPE_TEST_RESULT,
    n::NAT_IS_ENTITY_A_VEHICLE,
];

static CAP: AtomicBool = AtomicBool::new(false);
static ENABLED: AtomicBool = AtomicBool::new(false);
static PENDING: AtomicBool = AtomicBool::new(false);

fn available(has: impl Fn(u64) -> bool) -> bool {
    REQUIRED.into_iter().all(has)
}

pub(super) unsafe fn probe() {
    CAP.store(
        NAT_EXISTS.load(Ordering::Acquire) != 0 && available(|h| native_exists(h)),
        Ordering::Release,
    );
}

pub fn can_stay_on_vehicles() -> bool {
    CAP.load(Ordering::Acquire)
}
pub fn stay_on_vehicles() -> bool {
    ENABLED.load(Ordering::Acquire)
}
pub fn set_stay_on_vehicles(on: bool) {
    if ENABLED.swap(on, Ordering::AcqRel) != on {
        crate::log_tagged(
            "player",
            &format!(
                "No Ragdoll on Top of Vehicles on={on} available={}",
                can_stay_on_vehicles()
            ),
        );
    }
}

fn protected(never: bool, jump: bool, surf: bool) -> bool {
    never || jump || surf
}

fn hold(contact: bool, age_ms: Option<u128>, stop: bool) -> bool {
    !stop && (contact || age_ms.is_some_and(|age| age <= 200))
}

struct Ride {
    start: Instant,
    last: Instant,
    car: Option<Ped>,
    ragdoll: Option<bool>,
}

impl Ride {
    // Diagnostic only. Do not infer contact from proximity or drive physics from this hit.
    fn new(ped: Ped, now: Instant) -> Self {
        let car = n::coords(ped).ok().and_then(|[x, y, z]| {
            n::los_probe([x, y, z + 0.4], [x, y, z - 2.0], -1, ped)?
                .1
                .filter(|v| n::is_vehicle(*v))
        });
        Self {
            start: now,
            last: now,
            car,
            ragdoll: None,
        }
    }

    unsafe fn log(&self, event: &str, result: Option<bool>) {
        let speed = self
            .car
            .filter(|v| n::exists(*v))
            .and_then(|v| call_native(n::NAT_GET_ENTITY_SPEED, &v))
            .map(|r| f32::from_bits(r[0] as u32))
            .filter(|s| s.is_finite());
        crate::log_tagged(
            "player",
            &format!(
                "No Ragdoll on Top of Vehicles {event} vehicle_speed={speed:?} elapsed_ms={} IS_PED_RAGDOLL={:?} SET_PED_CAN_RAGDOLL_ok={result:?}",
                self.start.elapsed().as_millis(),
                self.ragdoll
            ),
        );
    }
}

#[derive(Default)]
struct State {
    ped: Option<Ped>,
    applied: bool,
    ride: Option<Ride>,
    last_failure: Option<Instant>,
    last_step: Option<Instant>,
    last_leave: Option<Instant>,
}

static STATE: std::sync::LazyLock<std::sync::Mutex<State>> =
    std::sync::LazyLock::new(Default::default);

unsafe fn set(ped: Ped, block: bool) -> bool {
    call_native(
        NAT_SET_PED_CAN_RAGDOLL,
        &[ped[0], ped[1], u64::from(!block)],
    )
    .is_some()
}

pub(super) unsafe fn tick(me: Option<Ped>, frame: u32) {
    let never = never_ragdoll() && can_never_ragdoll();
    let jump = crate::player_plus::JUMP_PROTECTED.load(Ordering::Acquire);
    let enabled = stay_on_vehicles() && can_stay_on_vehicles();
    if !protected(never, jump, enabled) && !PENDING.load(Ordering::Acquire) {
        return;
    }
    let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if s.ped != me {
        let result = s
            .ped
            .filter(|p| s.applied && size_cam_byte(call_native(NAT_DOES_ENTITY_EXIST, p)))
            .map(|p| set(p, false));
        if let Some(r) = s.ride.take() {
            r.log("left (ped changed or unload)", result);
        }
        s.applied = false;
        s.ped = me;
        PENDING.store(false, Ordering::Release);
    }
    let Some(p) = me else { return };
    let now = Instant::now();
    let was = s.ride.is_some();
    let query = |h, args: &[u64]| call_native(h, args).map(|r| r[0] & 255 != 0);
    let contact = enabled
        .then(|| query(ON_VEHICLE, &[p[0], p[1], 0]))
        .flatten();
    let stop = contact.is_none()
        || ((was || contact == Some(true))
            && (query(NAT_IS_PED_DEAD_OR_DYING, &[p[0], p[1], 1]) != Some(false)
                || query(NAT_IS_CUTSCENE_PLAYING, &[]) != Some(false)
                || query(NAT_IS_PED_IN_ANY_VEHICLE, &[p[0], p[1], 0, 0, 0]) != Some(false)
                || query(ENTERING, &p) != Some(false)
                || query(NAT_IS_PED_JUMPING, &p) != Some(false)));
    let surf = hold(
        contact == Some(true),
        s.ride
            .as_ref()
            .map(|r| now.duration_since(r.last).as_millis()),
        stop,
    );
    let desired = protected(never, jump, surf);
    let result = if desired != s.applied
        || surf
        || jump
        || (never && frame % HELD_REFRESH_TICKS == 0)
        || was != surf
    {
        let ok = set(p, desired);
        if ok {
            s.applied = desired;
        }
        Some(ok)
    } else {
        None
    };
    if surf && !was {
        s.ride = Some(Ride::new(p, now));
    }
    let can_report = s
        .last_failure
        .is_none_or(|t| now.duration_since(t).as_secs() >= 1);
    let mut failure = result == Some(false);
    let step = surf
        && !was
        && s.last_step
            .is_none_or(|t| now.duration_since(t).as_secs() >= 1);
    let leave = was
        && !surf
        && s.last_leave
            .is_none_or(|t| now.duration_since(t).as_secs() >= 1);
    if step {
        s.last_step = Some(now);
    }
    if leave {
        s.last_leave = Some(now);
    }
    if let Some(r) = s.ride.as_mut() {
        if contact == Some(true) {
            r.last = now;
        }
        let rag = query(NAT_IS_PED_RAGDOLL, &p);
        failure |= rag == Some(true) && r.ragdoll != Some(true);
        r.ragdoll = rag;
        if step {
            r.log("stepped on IS_PED_ON_VEHICLE(ped,0)=true", result);
        }
        if failure && can_report {
            r.log("protection failure", result);
        }
        if leave {
            r.log("left", result);
        }
    } else if failure && can_report {
        crate::log_tagged("player", "SET_PED_CAN_RAGDOLL failed, retrying");
    }
    if failure && can_report {
        s.last_failure = Some(now);
    }
    if !surf {
        s.ride = None;
    }
    PENDING.store(s.applied || surf, Ordering::Release);
}

#[cfg(test)]
#[path = "surf_tests.rs"]
mod tests;
