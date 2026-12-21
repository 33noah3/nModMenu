//! Sandbox simulation engine (24 toys + Cleanup) driven solely through script
//! natives and ViceHook's spawn exports.
//! Calibration and native behaviour approach per Kerosene (MIT).
//!
//! Safety invariants:
//! - Never affects the player, the player's current vehicle, bodyguards, or
//!   story-mission entities in world/area/gun/chaos scans. Low-Gravity Cars
//!   explicitly includes the current vehicle outside that shared scan.
//! - Never deletes any entity Sandbox did not spawn; every spawned entity is
//!   tracked in `SpawnLedger` and verified with `DOES_ENTITY_EXIST`.
//! - Hard per-toy and global spawn caps prevent world flooding.
//! - Zero INI/preset persistence; Reset All and unload stop every toy and
//!   release all game-side state (gravity, freeze, tasks, particles, models).

use super::{catalog, natives as n};
use crate::tabs::world::clear::vehicle_gravity_state;
use n::{Entity, Vec3};
use std::collections::{HashSet, VecDeque};
use std::time::{Duration, Instant};

pub(crate) const MAX_TOTAL_SPAWNED: usize = 80;
pub(crate) const MAX_LAUNCHED_CAP: u8 = 24;
pub(crate) const MAX_CAR_RAIN_CAP: u8 = 24;
pub(crate) const MAX_PED_RAIN_CAP: u8 = 30;
pub(crate) const MAX_CASH_CAP: u8 = 40;
const MAX_CAUGHT: usize = 48;
const MAX_FLOATERS: usize = 48;
const MAX_ZOMBIES: usize = 36;
const MAX_FIRES: usize = 30;
const MODEL_TIMEOUT: Duration = Duration::from_secs(4);
const DELETE_RETRY_WINDOW: Duration = Duration::from_secs(2);
const SESSION_END_GRACE: Duration = Duration::from_secs(2);

// Rain / drop diagnostics and physics settling.
const DROP_SETTLE_DELAY: Duration = Duration::from_secs(1);
const DROP_SUMMARY_INTERVAL: Duration = Duration::from_secs(2);
const RAIN_FALL_SPEED: f32 = -12.0;
const SPAWN_REPOSITION_TOL: f32 = 0.75;
const DROP_STUCK_DROP: f32 = 0.75;
const DROP_MOVING_SPEED: f32 = 0.75;

/// Pure rain drop point: origin + radius * radial_sqrt at `angle`, `height` above.
pub(crate) fn rain_drop_point(
    origin: Vec3,
    radius: f32,
    height: f32,
    angle: f32,
    radial_sqrt: f32,
) -> Vec3 {
    let d = radius.max(0.0) * radial_sqrt.clamp(0.0, 1.0);
    [
        origin[0] + angle.cos() * d,
        origin[1] + angle.sin() * d,
        origin[2] + height,
    ]
}

/// Pure check whether a spawned entity was moved away from the intended spot.
pub(crate) fn spawn_moved(actual: Vec3, target: Vec3, tol: f32) -> bool {
    n::dist3(actual, target) > tol
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum DropKind {
    Car = 0,
    Ped = 1,
    Money = 2,
}

impl DropKind {
    fn idx(self) -> usize {
        self as usize
    }
    fn label(self) -> &'static str {
        match self {
            Self::Car => "car",
            Self::Ped => "ped",
            Self::Money => "money",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum DropOutcome {
    Gone,
    Falling,
    Stuck,
    StuckWaitingCollision,
}

impl DropOutcome {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Gone => "gone",
            Self::Falling => "falling",
            Self::Stuck => "stuck",
            Self::StuckWaitingCollision => "stuck_waiting_collision",
        }
    }
}

/// Entity/physics state readback attached to each resolved drop probe.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(crate) struct DropReadback {
    model: u64,
    assisted: bool,
    unparked: bool,
    pub(crate) frozen: bool,
    pub(crate) has_physics: bool,
    pub(crate) collision_disabled: bool,
    pub(crate) parked: bool,
    pub(crate) parked_unclaimed: bool,
    pub(crate) grounded: bool,
    pub(crate) ready_for_use: bool,
    pub(crate) mission: bool,
    pub(crate) in_air: bool,
    pub(crate) visible: bool,
}

fn read_drop_readback(e: Entity, kind: DropKind) -> DropReadback {
    let mut rb = DropReadback {
        frozen: n::is_frozen(e),
        has_physics: n::has_physics(e),
        collision_disabled: n::collision_disabled(e),
        mission: n::is_mission(e),
        in_air: n::is_in_air(e),
        visible: n::is_visible(e),
        ..DropReadback::default()
    };
    if kind == DropKind::Car || n::is_vehicle(e) {
        rb.parked = n::is_vehicle_parked(e);
        rb.parked_unclaimed = n::is_vehicle_parked_unclaimed(e);
        rb.grounded = n::is_vehicle_grounded(e);
        rb.ready_for_use = n::is_vehicle_ready_for_use(e);
    }
    rb
}

/// One diagnostic line per resolved drop probe.
pub(crate) fn format_drop_line(
    kind: DropKind,
    outcome: DropOutcome,
    e: Entity,
    from_z: f32,
    z: Option<f32>,
    speed: f32,
    waiting_collision: bool,
    rb: DropReadback,
) -> String {
    let z_text = z.map(|v| format!("{v:.2}")).unwrap_or_else(|| "unread".into());
    let dz_text = z
        .map(|v| format!("{:.2}", v - from_z))
        .unwrap_or_else(|| "unread".into());
    format!(
        "sandbox: drop kind={} result={} handle={:016x}:{:016x} from_z={from_z:.2} z={z_text} dz={dz_text} speed={speed:.2} waiting_collision={waiting_collision} frozen={} physics={} collision_disabled={} parked={} parked_unclaimed={} grounded={} ready={} mission={} in_air={} visible={} forward_assist={} unpark_requested={} model={:#x}",
        kind.label(),
        outcome.label(),
        e[0],
        e[1],
        rb.frozen,
        rb.has_physics,
        rb.collision_disabled,
        rb.parked,
        rb.parked_unclaimed,
        rb.grounded,
        rb.ready_for_use,
        rb.mission,
        rb.in_air,
        rb.visible,
        rb.assisted,
        rb.unparked,
        rb.model,
    )
}

/// Pure ~1 s readback classification: gone, falling/landed, stuck, or stuck
/// specifically because the game is still waiting for world collision.
pub(crate) fn classify_drop(
    exists: bool,
    from_z: f32,
    z: Option<f32>,
    speed: f32,
    waiting_collision: bool,
) -> DropOutcome {
    if !exists {
        return DropOutcome::Gone;
    }
    if z.is_some_and(|z| z < from_z - DROP_STUCK_DROP) || speed >= DROP_MOVING_SPEED {
        return DropOutcome::Falling;
    }
    if waiting_collision {
        DropOutcome::StuckWaitingCollision
    } else {
        DropOutcome::Stuck
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
struct DropTally {
    spawned: u32,
    falling: u32,
    stuck: u32,
    waiting: u32,
}

impl DropTally {
    fn any(self) -> bool {
        self.spawned > 0 || self.falling > 0 || self.stuck > 0 || self.waiting > 0
    }

    fn record_outcome(&mut self, outcome: DropOutcome) {
        match outcome {
            DropOutcome::Gone => {}
            DropOutcome::Falling => self.falling += 1,
            DropOutcome::Stuck => self.stuck += 1,
            DropOutcome::StuckWaitingCollision => {
                self.stuck += 1;
                self.waiting += 1;
            }
        }
    }
}

fn format_drop_summary(
    window_secs: f32,
    car: DropTally,
    ped: DropTally,
    money: DropTally,
) -> String {
    format!(
        "sandbox: rain_drops window={window_secs:.1}s car_spawned={} car_falling={} car_stuck={} car_waiting_collision={} ped_spawned={} ped_falling={} ped_stuck={} ped_waiting_collision={} money_spawned={} money_falling={} money_stuck={} money_waiting_collision={}",
        car.spawned,
        car.falling,
        car.stuck,
        car.waiting,
        ped.spawned,
        ped.falling,
        ped.stuck,
        ped.waiting,
        money.spawned,
        money.falling,
        money.stuck,
        money.waiting,
    )
}

/// Pure session-end check: only stop active toys after the player ped has been
/// continuously missing for `SESSION_END_GRACE` (never on transient 1-frame hiccups).
pub(crate) fn should_stop_for_missing_player(
    missing_since: Option<Instant>,
    now: Instant,
    any_active: bool,
) -> bool {
    any_active
        && missing_since.is_some_and(|t| now.saturating_duration_since(t) >= SESSION_END_GRACE)
}

/// Pure shot trigger: rising edge fires immediately with zero delay; held trigger
/// repeats at `cooldown_secs`.
pub(crate) fn shot_triggered(
    shooting: bool,
    was_shooting: bool,
    last_trigger: Option<Instant>,
    now: Instant,
    cooldown_secs: f32,
) -> bool {
    if !shooting {
        return false;
    }
    if !was_shooting {
        return true;
    }
    due(last_trigger, now, cooldown_secs)
}

#[derive(Clone, Copy, Default, Debug)]
struct ScanStats {
    raw: usize,
    excluded: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum TargetFilter {
    All = 0,
    People = 1,
    Vehicles = 2,
}

impl TargetFilter {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::All => "People & Vehicles",
            Self::People => "People Only",
            Self::Vehicles => "Vehicles Only",
        }
    }
    pub(crate) fn step(self, dir: i32) -> Self {
        match (self as i32 + dir).rem_euclid(3) {
            0 => Self::All,
            1 => Self::People,
            _ => Self::Vehicles,
        }
    }
    pub(crate) fn wants_peds(self) -> bool {
        self != Self::Vehicles
    }
    pub(crate) fn wants_vehicles(self) -> bool {
        self != Self::People
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum TornadoMove {
    Wander = 0,
    Follow = 1,
    Stay = 2,
}

impl TornadoMove {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Wander => "Wander",
            Self::Follow => "Follow Player",
            Self::Stay => "Stay Put",
        }
    }
    pub(crate) fn step(self, dir: i32) -> Self {
        match (self as i32 + dir).rem_euclid(3) {
            0 => Self::Wander,
            1 => Self::Follow,
            _ => Self::Stay,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SpawnKind {
    VehicleLaunch,
    CarRain,
    PedRain,
    MoneyProp,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct SpawnRecord {
    pub(crate) entity: Entity,
    pub(crate) kind: SpawnKind,
    pub(crate) is_vehicle: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Action {
    Shockwave,
    TornadoPlace,
    BlackHolePlace,
    BlackHoleCollapse,
    GravityDropAll,
    VehicleLaunchNow,
    FreezeUnfreezeAll,
    TelekinesisGrabOrThrow,
    TelekinesisDrop,
    GroundSlam,
    Dash,
    EjectorSeat,
    StopAll(&'static str),
    DeleteSpawned,
}

/// Configurable toy toggles and settings (never persisted to INI).
#[derive(Clone, Debug)]
pub(crate) struct Config {
    // Forces
    pub(crate) tornado: bool,
    pub(crate) tornado_radius: f32,
    pub(crate) tornado_height: f32,
    pub(crate) tornado_spin: f32,
    pub(crate) tornado_move: TornadoMove,
    pub(crate) tornado_fx: bool,

    pub(crate) black_hole: bool,
    pub(crate) hole_radius: f32,
    pub(crate) hole_pull: f32,
    pub(crate) hole_fx: bool,

    pub(crate) wave_radius: f32,
    pub(crate) wave_strength: f32,
    pub(crate) wave_filter: TargetFilter,
    pub(crate) wave_blast: bool,

    pub(crate) field: bool,
    pub(crate) field_radius: f32,
    pub(crate) field_strength: f32,
    pub(crate) field_filter: TargetFilter,

    pub(crate) grav_flip: bool,
    pub(crate) grav_radius: f32,
    pub(crate) grav_ceiling: f32,
    pub(crate) grav_lift: f32,
    pub(crate) grav_filter: TargetFilter,

    pub(crate) quake: bool,
    pub(crate) quake_strength: f32,
    pub(crate) quake_radius: f32,

    // Gun Toys
    pub(crate) veh_gun: bool,
    pub(crate) veh_class: usize,
    pub(crate) veh_speed: f32,
    pub(crate) veh_cap: u8,

    pub(crate) freeze_gun: bool,

    pub(crate) grav_gun: bool,
    pub(crate) grav_gun_lift: f32,
    pub(crate) grav_gun_time: f32,

    pub(crate) ragdoll_gun: bool,
    pub(crate) ragdoll_speed: f32,
    pub(crate) ragdoll_down: f32,
    pub(crate) ragdoll_keep_alive: bool,

    pub(crate) money_gun: bool,
    pub(crate) money_style: usize,
    pub(crate) money_per_shot: u8,
    pub(crate) money_cap: u8,

    pub(crate) tk_distance: f32,
    pub(crate) tk_throw: f32,

    // Powers
    pub(crate) super_punch: bool,
    pub(crate) punch_speed: f32,
    pub(crate) punch_wave: bool,

    pub(crate) slam_speed: f32,
    pub(crate) slam_radius: f32,
    pub(crate) slam_strength: f32,
    pub(crate) slam_blast: bool,

    pub(crate) dash_distance: f32,

    pub(crate) ignition_touch: bool,
    pub(crate) ignite_range: f32,
    pub(crate) ignite_duration: f32,
    pub(crate) ignite_fireproof: bool,

    pub(crate) fire_trail: bool,
    pub(crate) fire_spacing: f32,
    pub(crate) fire_duration: f32,
    pub(crate) fire_max: u8,

    // Rain
    pub(crate) car_rain: bool,
    pub(crate) car_rain_class: usize,
    pub(crate) car_rain_radius: f32,
    pub(crate) car_rain_height: f32,
    pub(crate) car_rain_rate: f32,
    pub(crate) car_rain_cap: u8,

    pub(crate) ped_rain: bool,
    pub(crate) ped_rain_kind: usize,
    pub(crate) ped_rain_radius: f32,
    pub(crate) ped_rain_height: f32,
    pub(crate) ped_rain_rate: f32,
    pub(crate) ped_rain_cap: u8,

    pub(crate) meteor: bool,
    pub(crate) meteor_radius: f32,
    pub(crate) meteor_safe: f32,
    pub(crate) meteor_rate: f32,
    pub(crate) meteor_size: f32,

    // Vehicles
    pub(crate) eject_speed: f32,
    pub(crate) eject_safe: bool,
    pub(crate) eject_explode: bool,

    pub(crate) low_grav_cars: bool,
    pub(crate) low_grav_share: u8,
    pub(crate) low_grav_radius: f32,

    // Chaos
    pub(crate) chain_explosions: bool,
    pub(crate) chain_radius: f32,
    pub(crate) chain_delay: f32,

    pub(crate) zombie_mode: bool,
    pub(crate) zombie_share: u8,
    pub(crate) zombie_radius: f32,
    pub(crate) zombie_attack_player: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            tornado: false,
            tornado_radius: 18.0,
            tornado_height: 45.0,
            tornado_spin: 25.0,
            tornado_move: TornadoMove::Wander,
            tornado_fx: true,

            black_hole: false,
            hole_radius: 40.0,
            hole_pull: 20.0,
            hole_fx: true,

            wave_radius: 18.0,
            wave_strength: 45.0,
            wave_filter: TargetFilter::All,
            wave_blast: false,

            field: false,
            field_radius: 7.0,
            field_strength: 14.0,
            field_filter: TargetFilter::All,

            grav_flip: false,
            grav_radius: 30.0,
            grav_ceiling: 15.0,
            grav_lift: 6.0,
            grav_filter: TargetFilter::All,

            quake: false,
            quake_strength: 4.0,
            quake_radius: 60.0,

            veh_gun: false,
            veh_class: 0,
            veh_speed: 90.0,
            veh_cap: 12,

            freeze_gun: false,

            grav_gun: false,
            grav_gun_lift: 5.0,
            grav_gun_time: 6.0,

            ragdoll_gun: false,
            ragdoll_speed: 8.0,
            ragdoll_down: 3.0,
            ragdoll_keep_alive: true,

            money_gun: false,
            money_style: 0,
            money_per_shot: 2,
            money_cap: 24,

            tk_distance: 8.0,
            tk_throw: 55.0,

            super_punch: false,
            punch_speed: 32.0,
            punch_wave: false,

            slam_speed: 40.0,
            slam_radius: 14.0,
            slam_strength: 50.0,
            slam_blast: false,

            dash_distance: 12.0,

            ignition_touch: false,
            ignite_range: 1.8,
            ignite_duration: 6.0,
            ignite_fireproof: true,

            fire_trail: false,
            fire_spacing: 2.5,
            fire_duration: 8.0,
            fire_max: 24,

            car_rain: false,
            car_rain_class: 0,
            car_rain_radius: 40.0,
            car_rain_height: 40.0,
            car_rain_rate: 1.5,
            car_rain_cap: 16,

            ped_rain: false,
            ped_rain_kind: 0,
            ped_rain_radius: 40.0,
            ped_rain_height: 40.0,
            ped_rain_rate: 2.0,
            ped_rain_cap: 20,

            meteor: false,
            meteor_radius: 60.0,
            meteor_safe: 14.0,
            meteor_rate: 1.5,
            meteor_size: 1.0,

            eject_speed: 35.0,
            eject_safe: true,
            eject_explode: false,

            low_grav_cars: false,
            low_grav_share: 25,
            low_grav_radius: 100.0,

            chain_explosions: false,
            chain_radius: 10.0,
            chain_delay: 0.5,

            zombie_mode: false,
            zombie_share: 50,
            zombie_radius: 60.0,
            zombie_attack_player: true,
        }
    }
}

impl Config {
    pub(crate) fn any_toggle_active(&self) -> bool {
        self.tornado
            || self.black_hole
            || self.field
            || self.grav_flip
            || self.quake
            || self.veh_gun
            || self.freeze_gun
            || self.grav_gun
            || self.ragdoll_gun
            || self.money_gun
            || self.super_punch
            || self.ignition_touch
            || self.fire_trail
            || self.car_rain
            || self.ped_rain
            || self.meteor
            || self.low_grav_cars
            || self.chain_explosions
            || self.zombie_mode
    }

    pub(crate) fn disable_all_toggles(&mut self) {
        self.tornado = false;
        self.black_hole = false;
        self.field = false;
        self.grav_flip = false;
        self.quake = false;
        self.veh_gun = false;
        self.freeze_gun = false;
        self.grav_gun = false;
        self.ragdoll_gun = false;
        self.money_gun = false;
        self.super_punch = false;
        self.ignition_touch = false;
        self.fire_trail = false;
        self.car_rain = false;
        self.ped_rain = false;
        self.meteor = false;
        self.low_grav_cars = false;
        self.chain_explosions = false;
        self.zombie_mode = false;
    }
}

/// Pure exclusion predicate shared by every world/area/gun/chaos scan.
#[allow(clippy::too_many_arguments)]
pub(crate) fn is_target_allowed(
    entity: Entity,
    player: Entity,
    player_vehicle: Option<Entity>,
    guards: &[Entity],
    is_player_ped: bool,
    is_mission: bool,
    is_ambient: bool,
    is_object: bool,
    is_sandbox_spawned: bool,
    has_protected_occupant: bool,
) -> bool {
    if entity == [0, 0]
        || entity == player
        || player_vehicle == Some(entity)
        || guards.contains(&entity)
        || is_player_ped
        || has_protected_occupant
    {
        return false;
    }
    if is_sandbox_spawned {
        return true;
    }
    if is_mission {
        return false;
    }
    is_ambient || is_object
}

/// Pure tracked spawn registry with per-kind and global caps.
#[derive(Default, Debug)]
pub(crate) struct SpawnLedger {
    records: VecDeque<SpawnRecord>,
}

impl SpawnLedger {
    pub(crate) fn len(&self) -> usize {
        self.records.len()
    }

    pub(crate) fn contains(&self, e: Entity) -> bool {
        self.records.iter().any(|r| r.entity == e)
    }

    pub(crate) fn count_kind(&self, kind: SpawnKind) -> usize {
        self.records.iter().filter(|r| r.kind == kind).count()
    }

    pub(crate) fn record_and_evict(
        &mut self,
        record: SpawnRecord,
        kind_cap: usize,
        global_cap: usize,
    ) -> Vec<SpawnRecord> {
        let mut evicted = Vec::new();
        if !self.contains(record.entity) {
            self.records.push_back(record);
        }
        let kind_cap = kind_cap.max(1);
        while self.count_kind(record.kind) > kind_cap {
            if let Some(pos) = self.records.iter().position(|r| r.kind == record.kind) {
                if let Some(old) = self.records.remove(pos) {
                    evicted.push(old);
                }
            } else {
                break;
            }
        }
        let global_cap = global_cap.max(1);
        while self.records.len() > global_cap {
            if let Some(old) = self.records.pop_front() {
                evicted.push(old);
            }
        }
        evicted
    }

    pub(crate) fn remove_entity(&mut self, e: Entity) -> Option<SpawnRecord> {
        let pos = self.records.iter().position(|r| r.entity == e)?;
        self.records.remove(pos)
    }

    pub(crate) fn drain_all(&mut self) -> Vec<SpawnRecord> {
        self.records.drain(..).collect()
    }
}

struct PendingDelete {
    record: SpawnRecord,
    since: Instant,
}

struct Caught {
    e: Entity,
    ped: bool,
    kicked: Option<Instant>,
}

struct Floater {
    e: Entity,
    base_z: f32,
    kicked: Option<Instant>,
    ped: bool,
}

struct FloatingGun {
    c: Caught,
    until: Instant,
    born: Instant,
}

struct Flung {
    e: Entity,
    until: Instant,
}

struct Boost {
    e: Entity,
    vel: Vec3,
    until: Instant,
}

struct Falling {
    e: Entity,
    vehicle: bool,
    from_z: f32,
    until: Instant,
    min_until: Instant,
}

fn needs_vehicle_assist(now: Instant, after: Instant, from_z: f32, pos: Option<Vec3>) -> bool {
    now >= after && pos.is_some_and(|p| p[2] >= from_z - DROP_STUCK_DROP)
}

struct DropProbe {
    e: Entity,
    kind: DropKind,
    spawned_at: Instant,
    model: u64,
    assisted: bool,
    unparked: bool,
    from_z: f32,
}

struct Emitter {
    handle: i32,
    fx: u32,
    scale: f32,
    seed: [f32; 4],
}

struct FireSpot {
    at: Vec3,
    born: Instant,
    fx: i32,
}

struct LitPed {
    e: Entity,
    born: Instant,
    fx: i32,
}

struct Punched {
    e: Entity,
    dir: [f32; 2],
    at: Instant,
    kicked: Option<Instant>,
    thrown: Option<Instant>,
    ped: bool,
    speed: f32,
}

struct DownedPed {
    e: Entity,
    hp: i32,
    get_up: Instant,
}

struct SparedPed {
    e: Entity,
    until: Instant,
}

struct Fuse {
    v: Entity,
    at: Instant,
}

struct TurnedPed {
    p: Entity,
    zombie: bool,
}

#[derive(Clone, Copy)]
struct ModelSlot {
    key: u64,
    tag: usize,
    requested_at: Instant,
    loaded: bool,
}

/// Pure muzzle-to-crosshair launch math.
/// Computes `(spawn_pos, launch_dir, rot_rad)` from `origin_base` toward
/// `aim_target` with forward `clearance` and optional vertical `lift`.
/// Falls back to `fallback_dir` if `aim_target` is too close to `origin_base`.
pub(crate) fn compute_launch_ray(
    origin_base: Vec3,
    aim_target: Vec3,
    clearance: f32,
    lift: f32,
    fallback_dir: Vec3,
) -> (Vec3, Vec3, Vec3) {
    let vx = aim_target[0] - origin_base[0];
    let vy = aim_target[1] - origin_base[1];
    let vz = aim_target[2] - origin_base[2];
    let len = (vx * vx + vy * vy + vz * vz).sqrt();
    let dir = if len >= 1.5 {
        [vx / len, vy / len, vz / len]
    } else {
        let fl = (fallback_dir[0] * fallback_dir[0]
            + fallback_dir[1] * fallback_dir[1]
            + fallback_dir[2] * fallback_dir[2])
            .sqrt();
        if fl >= 1e-5 {
            [fallback_dir[0] / fl, fallback_dir[1] / fl, fallback_dir[2] / fl]
        } else {
            [0.0, 1.0, 0.0]
        }
    };
    let pos = [
        origin_base[0] + dir[0] * clearance,
        origin_base[1] + dir[1] * clearance,
        origin_base[2] + dir[2] * clearance + lift,
    ];
    let rot_rad = n::dir_to_rot_rad(dir);
    (pos, dir, rot_rad)
}

#[derive(Clone, Copy)]
struct VehicleShot {
    pos: Vec3,
    dir: Vec3,
    rot_rad: Vec3,
    speed: f32,
    class_idx: usize,
    origin_src: &'static str,
}

#[derive(Default)]
struct LowGravity {
    scan: Option<Instant>,
    report: Option<Instant>,
    frame: Option<u32>,
    own: Option<Entity>,
    vehicles: Vec<LightVehicle>,
    own_flight: FlightStats,
    other_adjustments: usize,
}

struct LightVehicle {
    e: Entity,
    last_air_vz: Option<f32>,
}

#[derive(Default)]
struct FlightStats {
    samples: usize,
    seconds: f32,
    down_dv: f32,
}

impl FlightStats {
    fn record(&mut self, previous: f32, after: f32, dt: f32) {
        self.samples += 1;
        self.seconds += dt;
        self.down_dv += previous - after;
    }

    fn down_accel(&self) -> String {
        if self.seconds > 0.0 {
            format!("{:.2}", self.down_dv / self.seconds)
        } else {
            "n/a".into()
        }
    }
}

// SET_VEHICLE_GRAVITY(false) also zeros the wheel-load input at +0x448
// (0x3d0238e -> 0x3d02447 -> clamp at 0x24f54e7). Keep both gravity
// settings intact. Cancel only part of an observed world-Z velocity loss,
// bounded by one frame of gravity so collisions retain their impulse.
fn lighter_velocity(previous: f32, mut velocity: Vec3, share: u8, dt: f32) -> Option<Vec3> {
    let loss = previous - velocity[2];
    if loss <= 0.0 || dt <= 0.0 {
        return None;
    }
    let fraction = 1.0 - f32::from(share.clamp(10, 75)) / 100.0;
    velocity[2] += loss.min(9.8 * dt) * fraction;
    Some(velocity)
}

impl LightVehicle {
    fn step(&mut self, share: u8, dt: f32, own: Option<&mut FlightStats>) -> bool {
        let previous = self.last_air_vz.take();
        if !n::exists(self.e) || !n::airborne_vehicle(self.e) {
            return false;
        }
        let Some(v) = n::world_velocity(self.e) else {
            return false;
        };
        self.last_air_vz = Some(v[2]);
        let Some(previous) = previous else {
            return false;
        };
        let Some(next) = lighter_velocity(previous, v, share, dt) else {
            return false;
        };
        n::set_velocity(self.e, next);
        // Use the actual post-write value as the next baseline. A rejected
        // write must not build up a larger correction on following frames.
        let after = n::world_velocity(self.e).map(|v| v[2]);
        self.last_air_vz = after;
        if let (Some(stats), Some(z)) = (own, after) {
            stats.record(previous, z, dt);
        }
        after.is_some_and(|z| z > v[2])
    }
}

fn gravity_targets(own: Option<Entity>, nearby: Vec<Near>, center: Vec3, radius: f32) -> Vec<Entity> {
    let mut vehicles: Vec<_> = own.into_iter().collect();
    for h in nearby {
        if Some(h.e) != own && h.d.hypot(h.at[2] - center[2]) <= radius {
            vehicles.push(h.e);
        }
    }
    vehicles
}

struct Scene {
    me: Entity,
    origin: Vec3,
    my_veh: Option<Entity>,
    guards: Vec<Entity>,
}

struct Near {
    e: Entity,
    at: Vec3,
    d: f32,
}

struct Rng(u64);
impl Rng {
    const fn new() -> Self {
        Self(0x5A4D_B0C1_9E37_79B9)
    }
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn f01(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) / ((1u32 << 24) as f32)
    }
    fn signed(&mut self, amp: f32) -> f32 {
        (self.f01() * 2.0 - 1.0) * amp
    }
}

pub(crate) struct Engine {
    pub(crate) cfg: Config,
    pub(crate) ledger: SpawnLedger,
    pub(crate) rev: u64,
    queue: VecDeque<Action>,
    pending_deletes: Vec<PendingDelete>,
    rng: Rng,
    started_at: Instant,
    last_frame: Option<Instant>,
    last_error: Option<Instant>,
    no_player_since: Option<Instant>,
    was_shooting: bool,
    gun_log_at: Option<Instant>,
    field_log_at: Option<Instant>,
    bind_log_at: Option<(Instant, usize)>,

    // Forces state
    field_next: Option<Instant>,
    grav_next: Option<Instant>,
    floaters: Vec<Floater>,

    tornado_pos: Option<Vec3>,
    tornado_target: Vec3,
    tornado_scan: Option<Instant>,
    tornado_retarget: Option<Instant>,
    tornado_caught: Vec<Caught>,
    tornado_flung: Vec<Flung>,
    tornado_fx: Vec<Emitter>,

    hole_pos: Option<Vec3>,
    hole_scan: Option<Instant>,
    hole_caught: Vec<Caught>,
    hole_fx: Vec<Emitter>,
    hole_swallowed: usize,

    quake_next: Option<Instant>,
    quake_cam: Option<Instant>,

    // Gun toys state
    gun_next: Option<Instant>,
    veh_gun_next: Option<Instant>,
    veh_shots: VecDeque<VehicleShot>,
    veh_slot: Option<ModelSlot>,
    veh_next_slot: Option<ModelSlot>,
    broken_models: Vec<u64>,
    boosts: Vec<Boost>,

    frozen: Vec<Entity>,
    floating_gun: Vec<FloatingGun>,
    downed: Vec<DownedPed>,
    spared: Vec<SparedPed>,

    money_shots: VecDeque<Vec3>,
    money_slot: Option<ModelSlot>,

    tk_held: Option<Entity>,
    tk_ped: bool,
    tk_kick: Option<Instant>,

    // Powers state
    punched: Vec<Punched>,
    punch_hp: Vec<(Entity, i32)>,
    last_shot: Option<Instant>,

    slam_armed_until: Option<Instant>,
    slam_started: Option<Instant>,
    slam_safe: bool,
    slam_safe_until: Option<Instant>,

    ignite_next: Option<Instant>,
    lit_peds: Vec<LitPed>,

    fire_next: Option<Instant>,
    fires: VecDeque<FireSpot>,
    fire_path: VecDeque<(Vec3, Instant)>,

    // Rain state
    car_rain_next: Option<Instant>,
    car_rain_slot: Option<ModelSlot>,
    ped_rain_next: Option<Instant>,
    ped_rain_slot: Option<ModelSlot>,
    falling: Vec<Falling>,
    drop_probes: Vec<DropProbe>,
    drop_summary: [DropTally; 3],
    drop_summary_at: Option<Instant>,
    meteor_next: Option<Instant>,

    // Vehicles state
    eject_started: Option<Instant>,
    eject_veh: Option<Entity>,
    eject_blow_at: Option<Instant>,
    eject_blow_veh: Option<Entity>,
    eject_safe: bool,
    eject_safe_from: Option<Instant>,

    low_grav: LowGravity,

    // Chaos state
    chain_next: Option<Instant>,
    chain_alive: Vec<Entity>,
    fuses: Vec<Fuse>,

    zombie_next: Option<Instant>,
    turned: Vec<TurnedPed>,
}

impl Engine {
    pub(crate) fn new() -> Self {
        Self {
            cfg: Config::default(),
            ledger: SpawnLedger::default(),
            rev: 0,
            queue: VecDeque::new(),
            pending_deletes: Vec::new(),
            rng: Rng::new(),
            started_at: Instant::now(),
            last_frame: None,
            last_error: None,
            no_player_since: None,
            was_shooting: false,
            gun_log_at: None,
            field_log_at: None,
            bind_log_at: None,
            field_next: None,
            grav_next: None,
            floaters: Vec::new(),
            tornado_pos: None,
            tornado_target: [0.0; 3],
            tornado_scan: None,
            tornado_retarget: None,
            tornado_caught: Vec::new(),
            tornado_flung: Vec::new(),
            tornado_fx: Vec::new(),
            hole_pos: None,
            hole_scan: None,
            hole_caught: Vec::new(),
            hole_fx: Vec::new(),
            hole_swallowed: 0,
            quake_next: None,
            quake_cam: None,
            gun_next: None,
            veh_gun_next: None,
            veh_shots: VecDeque::new(),
            veh_slot: None,
            veh_next_slot: None,
            broken_models: Vec::new(),
            boosts: Vec::new(),
            frozen: Vec::new(),
            floating_gun: Vec::new(),
            downed: Vec::new(),
            spared: Vec::new(),
            money_shots: VecDeque::new(),
            money_slot: None,
            tk_held: None,
            tk_ped: false,
            tk_kick: None,
            punched: Vec::new(),
            punch_hp: Vec::new(),
            last_shot: None,
            slam_armed_until: None,
            slam_started: None,
            slam_safe: false,
            slam_safe_until: None,
            ignite_next: None,
            lit_peds: Vec::new(),
            fire_next: None,
            fires: VecDeque::new(),
            fire_path: VecDeque::new(),
            car_rain_next: None,
            car_rain_slot: None,
            ped_rain_next: None,
            ped_rain_slot: None,
            falling: Vec::new(),
            drop_probes: Vec::new(),
            drop_summary: Default::default(),
            drop_summary_at: None,
            meteor_next: None,
            eject_started: None,
            eject_veh: None,
            eject_blow_at: None,
            eject_blow_veh: None,
            eject_safe: false,
            eject_safe_from: None,
            low_grav: LowGravity::default(),
            chain_next: None,
            chain_alive: Vec::new(),
            fuses: Vec::new(),
            zombie_next: None,
            turned: Vec::new(),
        }
    }

    pub(crate) fn queue_action(&mut self, action: Action) -> bool {
        if self.queue.len() < 16 {
            self.queue.push_back(action);
            true
        } else {
            false
        }
    }

    pub(crate) fn queue_len(&self) -> usize {
        self.queue.len()
    }

    #[cfg(test)]
    pub(crate) fn last_queued_action(&self) -> Option<Action> {
        self.queue.back().copied()
    }

    /// Rate-limits `sandbox: bind` logs: at most once per 150 ms for the same
    /// control, or once per 50 ms across different controls.
    pub(crate) fn can_log_bind(&mut self, action_id: usize, now: Instant) -> bool {
        let min_gap = match self.bind_log_at {
            Some((prev, prev_id)) if prev_id == action_id => {
                if now.duration_since(prev) < Duration::from_millis(150) {
                    return false;
                }
                Duration::from_millis(150)
            }
            Some((prev, _)) => {
                if now.duration_since(prev) < Duration::from_millis(50) {
                    return false;
                }
                Duration::from_millis(50)
            }
            None => Duration::ZERO,
        };
        let _ = min_gap;
        self.bind_log_at = Some((now, action_id));
        true
    }

    pub(crate) fn needs_fiber(&self) -> bool {
        self.cfg.any_toggle_active()
            || !self.queue.is_empty()
            || !self.pending_deletes.is_empty()
            || !self.floaters.is_empty()
            || !self.tornado_caught.is_empty()
            || !self.tornado_fx.is_empty()
            || !self.hole_caught.is_empty()
            || !self.hole_fx.is_empty()
            || !self.veh_shots.is_empty()
            || self.veh_slot.is_some()
            || self.veh_next_slot.is_some()
            || !self.boosts.is_empty()
            || !self.frozen.is_empty()
            || !self.floating_gun.is_empty()
            || !self.downed.is_empty()
            || !self.spared.is_empty()
            || !self.money_shots.is_empty()
            || self.money_slot.is_some()
            || self.tk_held.is_some()
            || !self.punched.is_empty()
            || self.slam_armed_until.is_some()
            || self.slam_started.is_some()
            || self.slam_safe
            || !self.lit_peds.is_empty()
            || !self.fires.is_empty()
            || self.car_rain_slot.is_some()
            || self.ped_rain_slot.is_some()
            || !self.falling.is_empty()
            || !self.drop_probes.is_empty()
            || self.drop_summary.iter().any(|t| t.any())
            || self.eject_started.is_some()
            || self.eject_blow_at.is_some()
            || self.eject_safe
            || self.low_grav.scan.is_some()
            || !self.fuses.is_empty()
            || !self.turned.is_empty()
    }

    pub(crate) fn bump_rev(&mut self) -> u64 {
        self.rev = self.rev.wrapping_add(1);
        self.rev
    }

    pub(crate) fn request_stop_all(&mut self, reason: &'static str) {
        self.cfg.disable_all_toggles();
        self.queue.clear();
        self.queue.push_back(Action::StopAll(reason));
        self.bump_rev();
    }

    /// Directly stops every toy and releases all live game state (safe on fiber/unload).
    pub(crate) fn stop_all_live(&mut self, reason: &'static str) {
        self.cfg.disable_all_toggles();
        self.queue.clear();
        self.bump_rev();
        if !n::ready() {
            self.clear_runtime_tables();
            return;
        }
        let me = n::player_ped().ok();
        for f in self.floaters.drain(..) {
            if n::exists(f.e) {
                n::set_gravity(f.e, true);
            }
        }
        for c in self.tornado_caught.drain(..) {
            if n::exists(c.e) {
                n::set_gravity(c.e, true);
            }
        }
        stop_emitters(&mut self.tornado_fx);
        self.tornado_pos = None;
        self.tornado_flung.clear();

        for c in self.hole_caught.drain(..) {
            if n::exists(c.e) {
                n::set_gravity(c.e, true);
            }
        }
        stop_emitters(&mut self.hole_fx);
        self.hole_pos = None;

        for e in self.frozen.drain(..) {
            if n::exists(e) {
                n::set_frozen(e, false);
            }
        }
        for f in self.floating_gun.drain(..) {
            if n::exists(f.c.e) {
                n::set_gravity(f.c.e, true);
            }
        }
        if let Some(held) = self.tk_held.take()
            && n::exists(held)
        {
            n::set_gravity(held, true);
        }
        for s in self.spared.drain(..) {
            if n::exists(s.e) {
                n::set_invincible(s.e, false);
            }
        }
        for d in self.downed.drain(..) {
            if n::exists(d.e) && !n::is_dead_or_dying(d.e) {
                n::clear_tasks(d.e, false);
            }
        }
        for mut l in self.lit_peds.drain(..) {
            n::ptfx_release(&mut l.fx);
        }
        for mut f in self.fires.drain(..) {
            n::stop_fire_in_range(f.at, 1.4);
            n::ptfx_release(&mut f.fx);
        }
        self.fire_path.clear();

        self.stop_low_gravity(reason);
        for t in self.turned.drain(..) {
            if t.zombie && n::exists(t.p) && !n::is_dead_or_dying(t.p) {
                n::set_zombie_combat(t.p, false);
            }
        }
        if let (Some(me), Some(ev)) = (me, self.eject_veh.take())
            && n::exists(ev)
        {
            n::set_no_collision(me, ev, false);
            n::set_no_collision(ev, me, false);
        }
        if (self.eject_safe || self.slam_safe)
            && !crate::player::invincible()
            && let Some(me) = me
        {
            n::set_invincible(me, false);
        }
        release_slot(&mut self.veh_slot);
        release_slot(&mut self.veh_next_slot);
        release_slot(&mut self.money_slot);
        release_slot(&mut self.car_rain_slot);
        release_slot(&mut self.ped_rain_slot);
        self.clear_runtime_tables();
        crate::log(format!("sandbox: stop_all reason={reason} path=release ok=true"));
    }

    fn clear_runtime_tables(&mut self) {
        self.floaters.clear();
        self.tornado_pos = None;
        self.tornado_caught.clear();
        self.tornado_flung.clear();
        self.tornado_fx.clear();
        self.hole_pos = None;
        self.hole_caught.clear();
        self.hole_fx.clear();
        self.veh_shots.clear();
        self.veh_slot = None;
        self.veh_next_slot = None;
        self.was_shooting = false;
        self.boosts.clear();
        self.frozen.clear();
        self.floating_gun.clear();
        self.downed.clear();
        self.spared.clear();
        self.money_shots.clear();
        self.money_slot = None;
        self.tk_held = None;
        self.punched.clear();
        self.punch_hp.clear();
        self.slam_armed_until = None;
        self.slam_started = None;
        self.slam_safe = false;
        self.slam_safe_until = None;
        self.lit_peds.clear();
        self.fires.clear();
        self.fire_path.clear();
        self.car_rain_slot = None;
        self.ped_rain_slot = None;
        self.falling.clear();
        self.drop_probes.clear();
        self.drop_summary = Default::default();
        self.drop_summary_at = None;
        self.eject_started = None;
        self.eject_veh = None;
        self.eject_blow_at = None;
        self.eject_blow_veh = None;
        self.eject_safe = false;
        self.eject_safe_from = None;
        self.low_grav = LowGravity::default();
        self.chain_alive.clear();
        self.fuses.clear();
        self.turned.clear();
    }

    fn log_error(&mut self, now: Instant, msg: &str) {
        if due(self.last_error, now, 3.0) {
            crate::log(format!("sandbox: error={msg}"));
            self.last_error = Some(now);
        }
    }

    pub(crate) fn tick(&mut self) {
        if !n::ready() || !self.needs_fiber() {
            return;
        }
        let now = Instant::now();
        let dt = self
            .last_frame
            .replace(now)
            .map_or(0.016, |t| now.duration_since(t).as_secs_f32())
            .clamp(0.001, 0.08);

        if !self.cfg.low_grav_cars {
            self.stop_low_gravity("toggle");
        }
        let Ok(scene) = read_scene() else {
            let since = *self.no_player_since.get_or_insert(now);
            if should_stop_for_missing_player(Some(since), now, self.needs_fiber()) {
                self.no_player_since = None;
                self.stop_all_live("session_end");
            }
            return;
        };
        self.no_player_since = None;

        // Process queued one-shot actions first.
        while let Some(act) = self.queue.pop_front() {
            self.run_action(act, &scene, now);
        }

        // Process deferred/queued deletions of Sandbox-spawned entities.
        self.tick_deletes(&scene, now);

        // Read shooting state once per tick for consistent rising-edge detection.
        let shooting = n::is_shooting(scene.me);
        let was_shooting = self.was_shooting;
        self.was_shooting = shooting;
        if shooting {
            self.last_shot = Some(now);
        }

        // Forces
        self.tick_force_field(&scene, now);
        self.tick_gravity_flip(&scene, now);
        self.tick_tornado(&scene, now, dt);
        self.tick_black_hole(&scene, now);
        self.tick_earthquake(&scene, now);

        // Gun toys
        self.tick_vehicle_launcher(&scene, now, shooting, was_shooting);
        self.tick_guns(&scene, now, shooting, was_shooting);
        self.tick_ragdoll_state(now);
        self.tick_money_gun(now);
        self.tick_telekinesis(&scene, now);

        // Powers
        self.tick_super_punch(&scene, now);
        self.tick_ground_slam(&scene, now, dt);
        self.tick_ignition_touch(&scene, now);
        self.tick_fire_trail(&scene, now);

        // Sample before this frame writes any velocity.
        self.tick_drop_diagnostics(now);

        // Rain
        self.tick_car_rain(&scene, now);
        self.tick_ped_rain(&scene, now);
        self.tick_falling(now);
        self.tick_meteor(&scene, now);

        // Vehicles
        self.tick_ejector(&scene, now);
        self.tick_low_grav_cars(&scene, now);

        // Chaos
        self.tick_chain_explosions(&scene, now);
        self.tick_zombies(&scene, now);

        // Shared physics wakes
        self.tick_boosts(now);
    }

    fn run_action(&mut self, act: Action, s: &Scene, now: Instant) {
        match act {
            Action::StopAll(reason) => self.stop_all_live(reason),
            Action::DeleteSpawned => self.delete_all_spawned(s, now),
            Action::Shockwave => self.do_shockwave(s),
            Action::TornadoPlace => self.do_tornado_place(s),
            Action::BlackHolePlace => self.do_black_hole_place(s),
            Action::BlackHoleCollapse => self.do_black_hole_collapse(s),
            Action::GravityDropAll => self.drop_all_floaters(),
            Action::VehicleLaunchNow => self.queue_vehicle_launch(s),
            Action::FreezeUnfreezeAll => self.unfreeze_all(),
            Action::TelekinesisGrabOrThrow => self.tk_grab_or_throw(s, now),
            Action::TelekinesisDrop => self.tk_drop(),
            Action::GroundSlam => self.start_ground_slam(s, now),
            Action::Dash => self.do_dash(s),
            Action::EjectorSeat => self.start_eject(s, now),
        }
    }

    fn allowed(&self, e: Entity, s: &Scene, allow_objects: bool) -> bool {
        if !n::exists(e) {
            return false;
        }
        let spawned = self.ledger.contains(e);
        let is_ped = n::is_ped(e);
        let is_veh = !is_ped && n::is_vehicle(e);
        let is_obj = allow_objects && !is_ped && !is_veh && n::is_object(e);
        if !is_ped && !is_veh && !is_obj {
            return false;
        }
        let is_player_ped = is_ped && n::is_ped_player(e);
        let has_prot_occ = is_veh && n::vehicle_has_protected_occupant(e, s.me, &s.guards);
        let is_mission = n::is_mission(e);
        let is_ambient = !is_obj && n::is_ambient(e);
        is_target_allowed(
            e,
            s.me,
            s.my_veh,
            &s.guards,
            is_player_ped,
            is_mission,
            is_ambient,
            is_obj,
            spawned,
            has_prot_occ,
        )
    }

    fn scan_around_stats(
        &self,
        s: &Scene,
        center: Vec3,
        radius: f32,
        below: f32,
        above: f32,
        filter: TargetFilter,
    ) -> (Vec<Near>, ScanStats) {
        let mut out = Vec::new();
        let mut stats = ScanStats::default();
        let mut seen: HashSet<Entity> = HashSet::new();
        let mut consider = |e: Entity| {
            if !seen.insert(e) {
                return;
            }
            stats.raw += 1;
            if !self.allowed(e, s, false) {
                stats.excluded += 1;
                return;
            }
            if let Ok(at) = n::coords(e) {
                let dx = at[0] - center[0];
                let dy = at[1] - center[1];
                let flat = (dx * dx + dy * dy).sqrt();
                if flat <= radius && at[2] >= center[2] - below && at[2] <= center[2] + above {
                    out.push(Near { e, at, d: flat });
                }
            }
        };
        if filter.wants_peds() {
            for p in n::nearby_peds(s.me, 48) {
                consider(p);
            }
        }
        if filter.wants_vehicles() {
            for v in n::nearby_vehicles(s.me, 32) {
                consider(v);
            }
        }
        (out, stats)
    }

    fn scan_around(&self, s: &Scene, center: Vec3, radius: f32, below: f32, above: f32, filter: TargetFilter) -> Vec<Near> {
        self.scan_around_stats(s, center, radius, below, above, filter).0
    }

    fn record_spawn(&mut self, entity: Entity, kind: SpawnKind, is_vehicle: bool, kind_cap: usize, now: Instant) {
        let evicted = self.ledger.record_and_evict(
            SpawnRecord {
                entity,
                kind,
                is_vehicle,
            },
            kind_cap,
            MAX_TOTAL_SPAWNED,
        );
        for rec in evicted {
            self.pending_deletes.push(PendingDelete {
                record: rec,
                since: now,
            });
        }
    }

    fn record_drop_probe(&mut self, e: Entity, kind: DropKind, model: u64, from_z: f32, now: Instant) {
        if self.drop_summary.iter().all(|t| !t.any()) {
            self.drop_summary_at = Some(now);
        }
        self.drop_summary[kind.idx()].spawned += 1;
        self.drop_probes.push(DropProbe {
            e,
            kind,
            spawned_at: now,
            model,
            assisted: false,
            unparked: false,
            from_z,
        });
    }

    fn delete_all_spawned(&mut self, s: &Scene, now: Instant) {
        let all = self.ledger.drain_all();
        let before = all.len();
        let mut deleted = 0usize;
        let mut gone = 0usize;
        let mut deferred = 0usize;
        let mut skipped = 0usize;
        for rec in all {
            if rec.entity == s.me || s.my_veh == Some(rec.entity) {
                skipped += 1;
                continue;
            }
            if !n::exists(rec.entity) {
                gone += 1;
                continue;
            }
            match n::delete_owned(rec.entity, rec.is_vehicle) {
                Ok(true) => deleted += 1,
                Ok(false) => {
                    deferred += 1;
                    self.pending_deletes.push(PendingDelete {
                        record: rec,
                        since: now,
                    });
                }
                Err(_) => skipped += 1,
            }
        }
        crate::log(format!(
            "sandbox: cleanup_spawned path=delete_owned before={before} deleted={deleted} gone={gone} deferred={deferred} skipped={skipped}"
        ));
    }

    fn tick_deletes(&mut self, s: &Scene, now: Instant) {
        if self.pending_deletes.is_empty() {
            return;
        }
        let mut i = 0;
        while i < self.pending_deletes.len() {
            let rec = self.pending_deletes[i].record;
            let expired = now.duration_since(self.pending_deletes[i].since) >= DELETE_RETRY_WINDOW;
            if rec.entity == s.me || s.my_veh == Some(rec.entity) || !n::exists(rec.entity) {
                self.pending_deletes.swap_remove(i);
                continue;
            }
            match n::delete_owned(rec.entity, rec.is_vehicle) {
                Ok(true) => {
                    self.pending_deletes.swap_remove(i);
                }
                _ if expired => {
                    self.pending_deletes.swap_remove(i);
                }
                _ => {
                    i += 1;
                }
            }
        }
    }

    // --- 1. Shockwave ---
    fn do_shockwave(&mut self, s: &Scene) {
        let r = self.cfg.wave_radius;
        let (hits, stats) = self.scan_around_stats(s, s.origin, r, r, r, self.cfg.wave_filter);
        for h in &hits {
            push_away(h, s.origin, r, self.cfg.wave_strength, 0.35);
        }
        if self.cfg.wave_blast {
            n::add_explosion(
                [s.origin[0], s.origin[1], s.origin[2] - 6.0],
                2,
                0.5,
                true,
                true,
                1.0,
            );
        }
        crate::log(format!(
            "sandbox: shockwave path=apply_impulse radius={r:.0} strength={:.0} found={} excluded={} pushed={}",
            self.cfg.wave_strength,
            stats.raw,
            stats.excluded,
            hits.len()
        ));
    }

    // --- 2. Force Field ---
    fn tick_force_field(&mut self, s: &Scene, now: Instant) {
        if !self.cfg.field || !due(self.field_next, now, 0.1) {
            return;
        }
        self.field_next = Some(now);
        let r = self.cfg.field_radius;
        let (hits, stats) = self.scan_around_stats(s, s.origin, r, r, r, self.cfg.field_filter);
        for h in &hits {
            push_away(h, s.origin, r, self.cfg.field_strength, 0.18);
        }
        if !hits.is_empty() && due(self.field_log_at, now, 4.0) {
            self.field_log_at = Some(now);
            crate::log(format!(
                "sandbox: force_field path=apply_impulse found={} excluded={} pushed={}",
                stats.raw,
                stats.excluded,
                hits.len()
            ));
        }
    }

    // --- 3. Gravity Flip ---
    fn drop_all_floaters(&mut self) {
        let count = self.floaters.len();
        for f in self.floaters.drain(..) {
            if n::exists(f.e) {
                n::set_gravity(f.e, true);
            }
        }
        crate::log(format!("sandbox: gravity_flip path=drop_all released={count}"));
    }

    fn tick_gravity_flip(&mut self, s: &Scene, now: Instant) {
        if !self.cfg.grav_flip {
            if !self.floaters.is_empty() {
                self.drop_all_floaters();
            }
            return;
        }
        if due(self.grav_next, now, 0.1) {
            self.grav_next = Some(now);
            self.floaters.retain(|f| n::exists(f.e));
            let r = self.cfg.grav_radius;
            for h in self.scan_around(s, s.origin, r, r, r, self.cfg.grav_filter) {
                if self.floaters.len() >= MAX_FLOATERS {
                    break;
                }
                if self.floaters.iter().any(|f| f.e == h.e) {
                    continue;
                }
                let ped = n::is_ped(h.e);
                n::set_gravity(h.e, false);
                if ped {
                    n::set_can_ragdoll(h.e, true);
                }
                n::apply_impulse(h.e, [0.0, 0.0, self.cfg.grav_lift]);
                self.floaters.push(Floater {
                    e: h.e,
                    base_z: h.at[2],
                    kicked: Some(now),
                    ped,
                });
            }
        }
        for f in &mut self.floaters {
            let Ok(pos) = n::coords(f.e) else {
                continue;
            };
            let at_top = pos[2] >= f.base_z + self.cfg.grav_ceiling;
            if !f.ped {
                if at_top {
                    n::set_velocity(f.e, [0.0, 0.0, 0.0]);
                } else if pos[2] < f.base_z + 0.5 && due(f.kicked, now, 0.6) {
                    n::apply_impulse(f.e, [0.0, 0.0, self.cfg.grav_lift]);
                    f.kicked = Some(now);
                }
            } else if pos[2] < f.base_z + 0.5 && !n::is_ragdoll(f.e) && due(f.kicked, now, 0.6) {
                n::apply_impulse(f.e, [0.0, 0.0, self.cfg.grav_lift]);
                f.kicked = Some(now);
            } else {
                n::set_velocity(f.e, [0.0, 0.0, if at_top { 0.0 } else { self.cfg.grav_lift }]);
            }
        }
    }

    // --- 4. Tornado ---
    fn place_tornado_ahead(&mut self, s: &Scene) {
        let base = if let Some(p) = n::front_placement(s.me, s.origin, 32.0, 0.0) {
            p.pos
        } else {
            [s.origin[0], s.origin[1] + 32.0, s.origin[2]]
        };
        let pos = [base[0], base[1], n::ground_z(base, base[2])];
        self.tornado_pos = Some(pos);
        self.tornado_target = pos;
    }

    fn do_tornado_place(&mut self, s: &Scene) {
        let ignore = s.my_veh.unwrap_or(s.me);
        if let Some((at, _)) = n::camera_hit(250.0, ignore) {
            let pos = [at[0], at[1], n::ground_z(at, at[2])];
            self.tornado_pos = Some(pos);
            self.tornado_target = pos;
        } else {
            self.place_tornado_ahead(s);
        }
        self.cfg.tornado = true;
        self.bump_rev();
        crate::log("sandbox: tornado path=place ok=true");
    }

    fn tick_tornado(&mut self, s: &Scene, now: Instant, dt: f32) {
        if !self.cfg.tornado {
            if !self.tornado_caught.is_empty() {
                for c in self.tornado_caught.drain(..) {
                    if n::exists(c.e) {
                        n::set_gravity(c.e, true);
                    }
                }
            }
            if !self.tornado_fx.is_empty() {
                stop_emitters(&mut self.tornado_fx);
            }
            self.tornado_pos = None;
            return;
        }
        if self.tornado_pos.is_none() {
            self.place_tornado_ahead(s);
        }
        let mut center = self.tornado_pos.unwrap();
        match self.cfg.tornado_move {
            TornadoMove::Wander => {
                if due(self.tornado_retarget, now, 8.0) || n::dist3(center, self.tornado_target) < 3.0 {
                    let a = self.rng.f01() * std::f32::consts::TAU;
                    let d = 55.0 * self.rng.f01().sqrt();
                    self.tornado_target = [s.origin[0] + a.cos() * d, s.origin[1] + a.sin() * d, s.origin[2]];
                    self.tornado_retarget = Some(now);
                }
            }
            TornadoMove::Follow => {
                self.tornado_target = s.origin;
            }
            TornadoMove::Stay => {}
        }
        let mut mv = [0.0f32; 2];
        if self.cfg.tornado_move != TornadoMove::Stay {
            let dx = self.tornado_target[0] - center[0];
            let dy = self.tornado_target[1] - center[1];
            let l = dx.hypot(dy);
            if l > 1.5 {
                let spd = 6.0;
                mv = [dx / l * spd, dy / l * spd];
                center[0] += mv[0] * dt;
                center[1] += mv[1] * dt;
            }
        }
        if due(self.tornado_scan, now, 0.1) {
            self.tornado_scan = Some(now);
            center[2] = n::ground_z(center, center[2]);
            self.tornado_flung.retain(|f| now < f.until && n::exists(f.e));
            let found = self.scan_around(
                s,
                center,
                self.cfg.tornado_radius,
                5.0,
                self.cfg.tornado_height,
                TargetFilter::All,
            );
            for h in found {
                if self.tornado_caught.len() >= MAX_CAUGHT {
                    break;
                }
                if self.tornado_flung.iter().any(|f| f.e == h.e)
                    || self.tornado_caught.iter().any(|c| c.e == h.e)
                {
                    continue;
                }
                let ped = n::is_ped(h.e);
                if ped {
                    n::set_can_ragdoll(h.e, true);
                }
                self.tornado_caught.push(Caught {
                    e: h.e,
                    ped,
                    kicked: None,
                });
            }
        }
        self.tornado_pos = Some(center);

        let r = self.cfg.tornado_radius;
        let h_max = self.cfg.tornado_height.max(5.0);
        let spin = self.cfg.tornado_spin;
        let mut i = 0;
        while i < self.tornado_caught.len() {
            let e = self.tornado_caught[i].e;
            if !n::exists(e) {
                self.tornado_caught.swap_remove(i);
                continue;
            }
            let Ok(p) = n::coords(e) else {
                self.tornado_caught.swap_remove(i);
                continue;
            };
            let mut rx = p[0] - center[0];
            let mut ry = p[1] - center[1];
            let mut l = rx.hypot(ry);
            if l < 0.3 {
                rx = 1.0;
                ry = 0.0;
                l = 1.0;
            } else {
                rx /= l;
                ry /= l;
            }
            let h = p[2] - center[2];
            if l > r * 1.6 || h > h_max {
                if h > h_max {
                    n::set_velocity(e, [rx * spin * 0.8, ry * spin * 0.8, 4.0]);
                    self.tornado_flung.push(Flung {
                        e,
                        until: now + Duration::from_secs(4),
                    });
                }
                n::set_gravity(e, true);
                self.tornado_caught.swap_remove(i);
                continue;
            }
            let share = (h / h_max).clamp(0.0, 1.0);
            let ring = r * (0.25 + 0.6 * share);
            let pull_in = ((ring - l) * 1.5).clamp(-spin * 0.5, spin * 0.5);
            let vel = [
                -ry * spin + rx * pull_in + mv[0],
                rx * spin + ry * pull_in + mv[1],
                12.0,
            ];
            steer_entity(&mut self.tornado_caught[i], vel, now);
            i += 1;
        }

        // Visuals via core particle emitters
        if !self.cfg.tornado_fx {
            if !self.tornado_fx.is_empty() {
                stop_emitters(&mut self.tornado_fx);
            }
            return;
        }
        if self.tornado_fx.is_empty() {
            let smoke = n::joaat("veh_engine_smoke_plane");
            let dirt = n::joaat("veh_air_downwash_dirt");
            for lv in 0..4 {
                let share = 0.04 + 0.86 * (lv as f32) / 3.0;
                for _ in 0..4 {
                    self.tornado_fx.push(make_emitter(smoke, 2.0 + 1.5 * share, &mut self.rng));
                }
            }
            self.tornado_fx
                .push(make_emitter(dirt, (r / 8.0).max(1.0), &mut self.rng));
        }
        let phase = now.duration_since(self.started_at).as_secs_f32();
        let count = self.tornado_fx.len().saturating_sub(1);
        for idx in 0..count {
            let lv = idx / 4;
            let arm = idx % 4;
            let share = 0.04 + 0.86 * (lv as f32) / 3.0;
            let ring = r * (0.25 + 0.6 * share);
            let a = phase * spin / ring.max(1.0)
                + (arm as f32) * std::f32::consts::TAU / 4.0
                + share * 2.0;
            let sway = (phase * 0.9 + share * 3.0).sin() * r * 0.12 * share;
            let bob = (phase * 1.3 + (arm as f32) * 2.4 + (lv as f32) * 1.1).sin() * h_max * 0.12;
            place_emitter(
                &mut self.tornado_fx[idx],
                [
                    center[0] + a.cos() * ring + sway,
                    center[1] + a.sin() * ring,
                    center[2] + (share * h_max + bob).max(1.0),
                ],
            );
        }
        if let Some(dirt) = self.tornado_fx.last_mut() {
            place_emitter(dirt, [center[0], center[1], center[2] + 0.5]);
        }
    }

    // --- 5. Black Hole ---
    fn do_black_hole_place(&mut self, s: &Scene) {
        let ignore = s.my_veh.unwrap_or(s.me);
        let base = if let Some((at, _)) = n::camera_hit(250.0, ignore) {
            at
        } else if let Some(p) = n::front_placement(s.me, s.origin, 32.0, 0.0) {
            p.pos
        } else {
            [s.origin[0], s.origin[1] + 32.0, s.origin[2]]
        };
        let gz = n::ground_z(base, base[2]);
        self.hole_pos = Some([base[0], base[1], gz + 8.0]);
        self.cfg.black_hole = true;
        self.bump_rev();
        crate::log("sandbox: black_hole path=place ok=true");
    }

    fn do_black_hole_collapse(&mut self, s: &Scene) {
        let Some(center) = self.hole_pos.take() else {
            return;
        };
        self.cfg.black_hole = false;
        self.bump_rev();
        stop_emitters(&mut self.hole_fx);
        for c in self.hole_caught.drain(..) {
            if n::exists(c.e) {
                n::set_gravity(c.e, true);
            }
        }
        n::add_explosion(center, 2, 3.0, true, false, 1.5);
        let r = self.cfg.hole_radius;
        for h in self.scan_around(s, center, r, r, r, TargetFilter::All) {
            push_away(&h, center, r, 75.0, 0.5);
        }
        crate::log(format!(
            "sandbox: black_hole path=collapse swallowed_spawned={}",
            self.hole_swallowed
        ));
        self.hole_swallowed = 0;
    }

    fn tick_black_hole(&mut self, s: &Scene, now: Instant) {
        if !self.cfg.black_hole {
            if !self.hole_caught.is_empty() {
                for c in self.hole_caught.drain(..) {
                    if n::exists(c.e) {
                        n::set_gravity(c.e, true);
                    }
                }
            }
            if !self.hole_fx.is_empty() {
                stop_emitters(&mut self.hole_fx);
            }
            self.hole_pos = None;
            return;
        }
        if self.hole_pos.is_none() {
            self.do_black_hole_place(s);
        }
        let center = self.hole_pos.unwrap();
        let r = self.cfg.hole_radius;
        if due(self.hole_scan, now, 0.1) {
            self.hole_scan = Some(now);
            for h in self.scan_around(s, center, r, r, r, TargetFilter::All) {
                if self.hole_caught.len() >= MAX_CAUGHT {
                    break;
                }
                if self.hole_caught.iter().any(|c| c.e == h.e) {
                    continue;
                }
                let ped = n::is_ped(h.e);
                if ped {
                    n::set_can_ragdoll(h.e, true);
                }
                self.hole_caught.push(Caught {
                    e: h.e,
                    ped,
                    kicked: None,
                });
            }
        }

        let core = 3.0f32;
        let pull = self.cfg.hole_pull;
        let mut i = 0;
        while i < self.hole_caught.len() {
            let e = self.hole_caught[i].e;
            if !n::exists(e) {
                self.hole_caught.swap_remove(i);
                continue;
            }
            let Ok(p) = n::coords(e) else {
                self.hole_caught.swap_remove(i);
                continue;
            };
            let dx = center[0] - p[0];
            let dy = center[1] - p[1];
            let dz = center[2] - p[2];
            let d = (dx * dx + dy * dy + dz * dz).sqrt();
            if d > r * 1.3 {
                n::set_gravity(e, true);
                self.hole_caught.swap_remove(i);
                continue;
            }
            if d < core {
                // Safety rule: ONLY delete entities Sandbox spawned. Hold ambient ones at core.
                if let Some(rec) = self.ledger.remove_entity(e) {
                    self.pending_deletes.push(PendingDelete {
                        record: rec,
                        since: now,
                    });
                    self.hole_swallowed += 1;
                    self.hole_caught.swap_remove(i);
                    continue;
                }
                n::set_gravity(e, false);
                n::set_velocity(e, [dx, dy, dz]);
                i += 1;
                continue;
            }
            let (ux, uy, uz) = (dx / d, dy / d, dz / d);
            let spd = pull * (0.4 + 0.6 * (1.0 - (d / r).min(1.0))) + 2.0;
            let sw = spd * 0.3;
            steer_entity(
                &mut self.hole_caught[i],
                [ux * spd - uy * sw, uy * spd + ux * sw, uz * spd],
                now,
            );
            i += 1;
        }

        if !self.cfg.hole_fx {
            if !self.hole_fx.is_empty() {
                stop_emitters(&mut self.hole_fx);
            }
            return;
        }
        if self.hole_fx.is_empty() {
            let smoke = n::joaat("veh_engine_smoke_plane");
            let sparks = n::joaat("ent_amb_electric_sparks_lrg");
            let crackle = n::joaat("ent_amb_electric_crackle");
            for _ in 0..6 {
                self.hole_fx.push(make_emitter(smoke, 2.5, &mut self.rng));
            }
            for k in 0..8 {
                self.hole_fx.push(make_emitter(
                    if k % 3 == 2 { sparks } else { smoke },
                    1.8,
                    &mut self.rng,
                ));
            }
            self.hole_fx.push(make_emitter(crackle, 2.0, &mut self.rng));
        }
        let phase = now.duration_since(self.started_at).as_secs_f32();
        for i in 0..6 {
            let sd = self.hole_fx[i].seed;
            let rad = core * (0.4 + 0.3 * sd[0]);
            let a = phase * (4.0 + 3.0 * sd[1]) + sd[2] * std::f32::consts::TAU;
            let tilt = sd[3] * std::f32::consts::PI;
            let rot = sd[0] * std::f32::consts::TAU;
            let x = a.cos() * rad;
            let y = a.sin() * rad * tilt.cos();
            let z = a.sin() * rad * tilt.sin();
            place_emitter(
                &mut self.hole_fx[i],
                [
                    center[0] + x * rot.cos() - y * rot.sin(),
                    center[1] + x * rot.sin() + y * rot.cos(),
                    center[2] + z,
                ],
            );
        }
        let ring = core * 2.5 + 2.0;
        for i in 0..8 {
            let sd = self.hole_fx[6 + i].seed;
            let rr = ring * (0.75 + 0.5 * sd[0]);
            let a = phase * 2.2 * ring / rr + (i as f32) * std::f32::consts::TAU / 8.0 + sd[1];
            place_emitter(
                &mut self.hole_fx[6 + i],
                [
                    center[0] + a.cos() * rr,
                    center[1] + a.sin() * rr,
                    center[2] + (a * 2.0 + phase).sin() * 0.6,
                ],
            );
        }
        if let Some(crackle) = self.hole_fx.get_mut(14) {
            place_emitter(crackle, center);
        }
        let flick = 0.75 + 0.25 * (phase * 23.0).sin() * (phase * 7.0).sin();
        n::draw_light(center, 150, 60, 255, core * 8.0 + 15.0, 250.0 * flick);
    }

    // --- 6. Earthquake ---
    fn tick_earthquake(&mut self, s: &Scene, now: Instant) {
        if !self.cfg.quake {
            return;
        }
        let strength = self.cfg.quake_strength;
        if due(self.quake_cam, now, 0.4) {
            self.quake_cam = Some(now);
            n::shake_cam(0.15 * strength);
        }
        if !due(self.quake_next, now, 0.14) {
            return;
        }
        self.quake_next = Some(now);
        let r = self.cfg.quake_radius;
        for h in self.scan_around(s, s.origin, r, r, r, TargetFilter::All) {
            let k = strength * (1.0 - 0.6 * h.d / r.max(1.0));
            if n::is_ped(h.e) {
                if n::is_in_any_vehicle(h.e) {
                    continue;
                }
                if self.rng.f01() < (k * 0.006).min(0.25) {
                    n::set_can_ragdoll(h.e, true);
                    n::apply_impulse(
                        h.e,
                        [self.rng.signed(k * 0.8), self.rng.signed(k * 0.8), k * 0.9],
                    );
                }
            } else if self.rng.next_u64() % 3 == 0 {
                n::apply_impulse(
                    h.e,
                    [
                        self.rng.signed(k * 0.35),
                        self.rng.signed(k * 0.35),
                        k * (0.2 + self.rng.f01() * 0.4),
                    ],
                );
            }
        }
    }

    // --- 7. Vehicle Launcher ---
    fn queue_vehicle_launch(&mut self, s: &Scene) {
        if self.veh_shots.len() >= 8 {
            return;
        }
        let ignore = s.my_veh.unwrap_or(s.me);
        let shot = if let Ok((cam_from, _, cam_dir)) = n::cam_pose() {
            // Aim target: crosshair LOS hit point if clear of the player, else far point along camera ray.
            let aim_target = n::camera_hit(250.0, ignore)
                .map(|(hit, _)| hit)
                .filter(|&hit| n::dist3(hit, s.origin) >= 6.0)
                .unwrap_or([
                    cam_from[0] + cam_dir[0] * 120.0,
                    cam_from[1] + cam_dir[1] * 120.0,
                    cam_from[2] + cam_dir[2] * 120.0,
                ]);
            // Prefer weapon muzzle (or right-hand bone) on foot; fall back to camera origin.
            let (pos, dir, rot_rad, origin_src) = if s.my_veh.is_none()
                && let Some((muzzle, src)) = n::weapon_muzzle_pos(s.me, s.origin)
            {
                let (p, d, r) = compute_launch_ray(muzzle, aim_target, 5.5, 0.35, cam_dir);
                (p, d, r, src)
            } else {
                let (p, d, r) = compute_launch_ray(cam_from, aim_target, 9.0, 0.0, cam_dir);
                (p, d, r, "camera")
            };
            VehicleShot {
                pos,
                dir,
                rot_rad,
                speed: self.cfg.veh_speed,
                class_idx: self.cfg.veh_class,
                origin_src,
            }
        } else if let Some(p) = n::front_placement(s.me, s.origin, 8.0, 0.5) {
            let dir = [-p.heading.sin(), p.heading.cos(), 0.05];
            let rot_rad = n::dir_to_rot_rad(dir);
            VehicleShot {
                pos: p.pos,
                dir,
                rot_rad,
                speed: self.cfg.veh_speed,
                class_idx: self.cfg.veh_class,
                origin_src: "front",
            }
        } else {
            return;
        };
        self.veh_shots.push_back(shot);
    }

    fn poll_vehicle_slot(
        slot: &mut Option<ModelSlot>,
        class_idx: usize,
        now: Instant,
        rng: &mut Rng,
        broken: &mut Vec<u64>,
        avoid: Option<u64>,
    ) -> Option<u64> {
        if let Some(s) = slot.as_mut() {
            if s.tag != class_idx {
                let old = s.key;
                *slot = None;
                n::release_model(old);
            } else if s.loaded || n::model_loaded(s.key) {
                s.loaded = true;
                return Some(s.key);
            } else if now.duration_since(s.requested_at) >= MODEL_TIMEOUT {
                let bad = s.key;
                *slot = None;
                n::release_model(bad);
                broken.push(bad);
            } else {
                return None;
            }
        }
        let seed = rng.next_u64();
        let mut key = catalog::pick_vehicle(class_idx, seed, broken)?;
        if Some(key) == avoid
            && let Some(alt) = catalog::pick_vehicle(class_idx, seed.wrapping_add(1), broken)
        {
            key = alt;
        }
        if !n::model_valid_vehicle(key) {
            broken.push(key);
            return None;
        }
        n::request_model(key);
        let loaded = n::model_loaded(key);
        *slot = Some(ModelSlot {
            key,
            tag: class_idx,
            requested_at: now,
            loaded,
        });
        loaded.then_some(key)
    }

    fn tick_vehicle_launcher(&mut self, s: &Scene, now: Instant, shooting: bool, was_shooting: bool) {
        if self.cfg.veh_gun {
            let active_key = Self::poll_vehicle_slot(
                &mut self.veh_slot,
                self.cfg.veh_class,
                now,
                &mut self.rng,
                &mut self.broken_models,
                None,
            );
            if active_key.is_some() {
                let _ = Self::poll_vehicle_slot(
                    &mut self.veh_next_slot,
                    self.cfg.veh_class,
                    now,
                    &mut self.rng,
                    &mut self.broken_models,
                    active_key,
                );
            }
            if shot_triggered(shooting, was_shooting, self.veh_gun_next, now, 0.20) {
                self.veh_gun_next = Some(now);
                self.queue_vehicle_launch(s);
                if due(self.gun_log_at, now, 0.25) {
                    self.gun_log_at = Some(now);
                    crate::log(format!(
                        "sandbox: vehicle_launcher path=shot queued={} model_ready={}",
                        self.veh_shots.len(),
                        active_key.is_some()
                    ));
                }
            }
        } else if self.veh_shots.is_empty() {
            if self.veh_slot.is_some() {
                release_slot(&mut self.veh_slot);
            }
            if self.veh_next_slot.is_some() {
                release_slot(&mut self.veh_next_slot);
            }
        }

        if let Some(shot) = self.veh_shots.front().copied()
            && let Some(key) = Self::poll_vehicle_slot(
                &mut self.veh_slot,
                shot.class_idx,
                now,
                &mut self.rng,
                &mut self.broken_models,
                None,
            )
        {
            self.veh_shots.pop_front();
            let heading = shot.rot_rad[2];
            match n::spawn_vehicle(key, shot.pos, heading) {
                Ok(v) => {
                    // SET_ENTITY_ROTATION takes radians on GTA VI 1.0.2.1 (matching GET_GAMEPLAY_CAM_ROT).
                    n::set_rotation(v, [shot.rot_rad[0], 0.0, shot.rot_rad[2]]);
                    n::repair_vehicle(v);
                    n::prepare_spawn_physics(v, true);
                    let vel = [
                        shot.dir[0] * shot.speed,
                        shot.dir[1] * shot.speed,
                        shot.dir[2] * shot.speed,
                    ];
                    self.start_boost(v, vel, now);
                    self.record_spawn(v, SpawnKind::VehicleLaunch, true, self.cfg.veh_cap as usize, now);
                    // Swap in preloaded backup model if ready for instant variety; otherwise keep active loaded.
                    if self.veh_next_slot.is_some_and(|sl| sl.loaded && sl.tag == shot.class_idx) {
                        release_slot(&mut self.veh_slot);
                        self.veh_slot = self.veh_next_slot.take();
                    } else if !self.cfg.veh_gun {
                        release_slot(&mut self.veh_slot);
                    }
                    let deg = n::rot_rad_to_deg(shot.rot_rad);
                    crate::log(format!(
                        "sandbox: vehicle_launcher path=spawnVehicle origin={} model={key:#x} speed={:.0} yaw_deg={:.1} pitch_deg={:.1} tracked={}",
                        shot.origin_src,
                        shot.speed,
                        deg[2],
                        deg[0],
                        self.ledger.len()
                    ));
                }
                Err(err) => {
                    self.broken_models.push(key);
                    release_slot(&mut self.veh_slot);
                    if let Some(next) = self.veh_next_slot.take() {
                        self.veh_slot = Some(next);
                    }
                    self.log_error(now, err);
                }
            }
        }
    }

    fn start_boost(&mut self, e: Entity, vel: Vec3, now: Instant) {
        n::wake_physics(e);
        n::set_velocity(e, vel);
        self.boosts.push(Boost {
            e,
            vel,
            until: now + Duration::from_millis(300),
        });
    }

    fn tick_boosts(&mut self, now: Instant) {
        let mut i = 0;
        while i < self.boosts.len() {
            let b = &self.boosts[i];
            if now > b.until || !n::exists(b.e) {
                self.boosts.swap_remove(i);
                continue;
            }
            n::set_frozen(b.e, false);
            n::set_velocity(b.e, b.vel);
            i += 1;
        }
    }

    // --- 8, 9, 10, 11. Freeze Gun / Gravity Gun / Ragdoll Gun / Money Gun ---
    fn cone_target(&self, s: &Scene, max_dist: f32, max_off: f32) -> Option<Entity> {
        let (from, _, dir) = n::cam_pose().ok()?;
        let mut best: Option<(f32, Entity)> = None;
        for h in self.scan_around(s, s.origin, max_dist, max_dist, max_dist, TargetFilter::All) {
            let vx = h.at[0] - from[0];
            let vy = h.at[1] - from[1];
            let vz = h.at[2] - from[2];
            let along = vx * dir[0] + vy * dir[1] + vz * dir[2];
            if along < 1.5 || along > max_dist {
                continue;
            }
            let px = vx - along * dir[0];
            let py = vy - along * dir[1];
            let pz = vz - along * dir[2];
            let perp = (px * px + py * py + pz * pz).sqrt();
            if perp <= max_off && best.is_none_or(|(bd, _)| perp < bd) {
                best = Some((perp, h.e));
            }
        }
        best.map(|(_, e)| e)
    }

    fn shot_target(&self, s: &Scene, allow_objects: bool, promote_driver: bool) -> Option<(Entity, &'static str)> {
        let ignore = s.my_veh.unwrap_or(s.me);
        for (src, cand) in [
            ("aim", n::aimed_entity()),
            ("ray", n::camera_hit(250.0, ignore).and_then(|(_, e)| e)),
            ("cone", self.cone_target(s, 60.0, 2.0)),
        ] {
            if let Some(mut e) = cand {
                if promote_driver
                    && n::is_ped(e)
                    && n::is_in_any_vehicle(e)
                    && let Some(v) = n::current_vehicle(e)
                {
                    e = v;
                }
                if self.allowed(e, s, allow_objects) {
                    return Some((e, src));
                }
            }
        }
        None
    }

    fn unfreeze_all(&mut self) {
        let count = self.frozen.len();
        for e in self.frozen.drain(..) {
            if n::exists(e) {
                n::set_frozen(e, false);
            }
        }
        crate::log(format!("sandbox: freeze_gun path=unfreeze_all count={count}"));
    }

    fn tick_guns(&mut self, s: &Scene, now: Instant, shooting: bool, was_shooting: bool) {
        let any_gun =
            self.cfg.freeze_gun || self.cfg.grav_gun || self.cfg.ragdoll_gun || self.cfg.money_gun;
        if any_gun && shot_triggered(shooting, was_shooting, self.gun_next, now, 0.15) {
            self.gun_next = Some(now);
            let log_shot = due(self.gun_log_at, now, 0.25);
            if log_shot {
                self.gun_log_at = Some(now);
            }
            if self.cfg.freeze_gun {
                if let Some((e, src)) = self.shot_target(s, true, true) {
                    let frozen = if let Some(pos) = self.frozen.iter().position(|&x| x == e) {
                        n::set_frozen(e, false);
                        self.frozen.swap_remove(pos);
                        false
                    } else {
                        n::set_velocity(e, [0.0, 0.0, 0.0]);
                        n::set_frozen(e, true);
                        if self.frozen.len() < 48 {
                            self.frozen.push(e);
                        }
                        true
                    };
                    if log_shot {
                        crate::log(format!(
                            "sandbox: freeze_gun path=shot target_src={src} frozen={frozen} total_frozen={}",
                            self.frozen.len()
                        ));
                    }
                } else if log_shot {
                    crate::log("sandbox: freeze_gun path=shot result=no_target");
                }
            } else if self.cfg.grav_gun {
                if let Some((e, src)) = self.shot_target(s, true, true) {
                    let dur = Duration::from_secs_f32(self.cfg.grav_gun_time);
                    if let Some(f) = self.floating_gun.iter_mut().find(|f| f.c.e == e) {
                        f.until = now + dur;
                    } else if self.floating_gun.len() < 48 {
                        let ped = n::is_ped(e);
                        if ped {
                            n::set_can_ragdoll(e, true);
                        }
                        n::wake_physics(e);
                        n::set_gravity(e, false);
                        self.floating_gun.push(FloatingGun {
                            c: Caught {
                                e,
                                ped,
                                kicked: None,
                            },
                            until: now + dur,
                            born: now,
                        });
                    }
                    if log_shot {
                        crate::log(format!(
                            "sandbox: gravity_gun path=shot target_src={src} floating={}",
                            self.floating_gun.len()
                        ));
                    }
                } else if log_shot {
                    crate::log("sandbox: gravity_gun path=shot result=no_target");
                }
            } else if self.cfg.ragdoll_gun {
                if let Some((e, src)) = self.shot_target(s, false, false)
                    && n::is_ped(e)
                    && !n::is_dead_or_dying(e)
                {
                    self.apply_ragdoll_shot(e, now);
                    if log_shot {
                        crate::log(format!(
                            "sandbox: ragdoll_gun path=shot target_src={src} downed={}",
                            self.downed.len()
                        ));
                    }
                } else if log_shot {
                    crate::log("sandbox: ragdoll_gun path=shot result=no_ped_target");
                }
            }

            if self.cfg.money_gun {
                let ignore = s.my_veh.unwrap_or(s.me);
                let drop_at = if let Some((mut at, _)) = n::camera_hit(150.0, ignore) {
                    if let Ok((from, _, _)) = n::cam_pose() {
                        let d = n::dist3(from, at);
                        if d > 0.5 {
                            at = [
                                at[0] + (from[0] - at[0]) / d * 0.3,
                                at[1] + (from[1] - at[1]) / d * 0.3,
                                at[2] + (from[2] - at[2]) / d * 0.3,
                            ];
                        }
                    }
                    Some((at, "ray"))
                } else if let Ok((from, _, dir)) = n::cam_pose() {
                    Some(([from[0] + dir[0] * 8.0, from[1] + dir[1] * 8.0, from[2] + dir[2] * 8.0], "sky"))
                } else {
                    None
                };
                if let Some((at, src)) = drop_at {
                    if self.money_shots.len() < 8 {
                        self.money_shots.push_back(at);
                    }
                    if log_shot {
                        crate::log(format!(
                            "sandbox: money_gun path=shot target_src={src} queued={}",
                            self.money_shots.len()
                        ));
                    }
                }
            }
        }

        // Update floating gravity-gun targets
        let lift = self.cfg.grav_gun_lift;
        let mut i = 0;
        while i < self.floating_gun.len() {
            let e = self.floating_gun[i].c.e;
            if !n::exists(e) || now > self.floating_gun[i].until {
                if n::exists(e) {
                    n::set_gravity(e, true);
                }
                self.floating_gun.swap_remove(i);
                continue;
            }
            let age = now.duration_since(self.floating_gun[i].born).as_secs_f32();
            let vz = if age < 1.5 { lift } else { lift * 0.08 };
            steer_entity(&mut self.floating_gun[i].c, [0.0, 0.0, vz], now);
            i += 1;
        }
        self.frozen.retain(|&e| n::exists(e));
    }

    fn spare_ped(&mut self, e: Entity, until: Instant) {
        if let Some(sp) = self.spared.iter_mut().find(|s| s.e == e) {
            if until > sp.until {
                sp.until = until;
            }
            return;
        }
        if self.spared.len() < 24 {
            n::set_invincible(e, true);
            self.spared.push(SparedPed { e, until });
        }
    }

    fn apply_ragdoll_shot(&mut self, e: Entity, now: Instant) {
        if self.cfg.ragdoll_keep_alive {
            self.spare_ped(e, now + Duration::from_millis(1500));
        }
        let get_up = now + Duration::from_secs_f32(self.cfg.ragdoll_down);
        if let Some(d) = self.downed.iter_mut().find(|d| d.e == e) {
            d.get_up = get_up;
        } else {
            let hp = n::health(e);
            n::set_can_ragdoll(e, true);
            n::knock_out_ped(e);
            self.downed.push(DownedPed { e, hp, get_up });
        }
        let from = n::cam_pose().map(|(c, _, _)| c).unwrap_or([0.0; 3]);
        self.queue_throw(e, from, now, self.cfg.ragdoll_speed);
    }

    fn tick_ragdoll_state(&mut self, now: Instant) {
        // Restore health dropped by TASK_KNOCKED_OUT and let downed peds stand up.
        let mut i = 0;
        while i < self.downed.len() {
            let d = &self.downed[i];
            let alive = n::exists(d.e) && !n::is_dead_or_dying(d.e);
            if alive {
                let hp = n::health(d.e);
                if hp < d.hp && hp <= 10 {
                    n::set_health(d.e, d.hp);
                }
            }
            if alive && now < d.get_up {
                i += 1;
                continue;
            }
            if alive {
                n::clear_tasks(d.e, false);
            }
            self.downed.swap_remove(i);
        }

        // Pre-spare aimed ped while Ragdoll Gun + Keep Alive is enabled.
        if self.cfg.ragdoll_gun && self.cfg.ragdoll_keep_alive && n::is_free_aiming()
            && let Ok(s) = read_scene()
            && let Some((e, _)) = self.shot_target(&s, false, false)
            && n::is_ped(e)
        {
            self.spare_ped(e, now + Duration::from_secs(1));
        }

        let mut j = 0;
        while j < self.spared.len() {
            let sp = &self.spared[j];
            if n::exists(sp.e) && now < sp.until {
                j += 1;
                continue;
            }
            if n::exists(sp.e) {
                n::set_invincible(sp.e, false);
            }
            self.spared.swap_remove(j);
        }
    }

    fn ensure_money_slot(&mut self, style: usize, now: Instant) -> Option<u64> {
        let key = catalog::cash_model_key(style);
        if let Some(slot) = &mut self.money_slot {
            if slot.key != key {
                let old = slot.key;
                self.money_slot = None;
                n::release_model(old);
            } else if slot.loaded || n::model_loaded(slot.key) {
                slot.loaded = true;
                return Some(slot.key);
            } else if now.duration_since(slot.requested_at) >= MODEL_TIMEOUT {
                let bad = slot.key;
                self.money_slot = None;
                n::release_model(bad);
                return None;
            } else {
                return None;
            }
        }
        if !n::model_valid_object(key) {
            return None;
        }
        n::request_model(key);
        let loaded = n::model_loaded(key);
        self.money_slot = Some(ModelSlot {
            key,
            tag: style,
            requested_at: now,
            loaded,
        });
        loaded.then_some(key)
    }

    fn tick_money_gun(&mut self, now: Instant) {
        if self.cfg.money_gun {
            let _ = self.ensure_money_slot(self.cfg.money_style, now);
        } else if self.money_shots.is_empty() && self.money_slot.is_some() {
            release_slot(&mut self.money_slot);
            return;
        }
        if let Some(at) = self.money_shots.front().copied()
            && let Some(key) = self.ensure_money_slot(self.cfg.money_style, now)
        {
            self.money_shots.pop_front();
            let count = self.cfg.money_per_shot.clamp(1, 5);
            let mut spawned = 0usize;
            n::request_collision_at(at);
            for _ in 0..count {
                let a = self.rng.f01() * std::f32::consts::TAU;
                let r = if count > 1 { 0.3 + self.rng.f01() * 0.5 } else { 0.0 };
                let pos = [at[0] + a.cos() * r, at[1] + a.sin() * r, at[2] + 0.4];
                if let Ok(obj) = n::spawn_object(key, pos) {
                    n::prepare_spawn_physics(obj, false);
                    n::set_velocity(obj, [a.cos() * 1.5, a.sin() * 1.5, 3.0]);
                    self.record_spawn(obj, SpawnKind::MoneyProp, false, self.cfg.money_cap as usize, now);
                    self.record_drop_probe(obj, DropKind::Money, key, pos[2], now);
                    spawned += 1;
                }
            }
            if spawned > 0 {
                crate::log(format!(
                    "sandbox: money_gun path=spawnObject dropped={spawned} tracked={}",
                    self.ledger.len()
                ));
            }
        }
    }

    // --- 12. Telekinesis ---
    fn tk_drop(&mut self) {
        if let Some(e) = self.tk_held.take() {
            if n::exists(e) {
                n::set_gravity(e, true);
            }
            crate::log("sandbox: telekinesis path=drop ok=true");
        }
    }

    fn tk_grab_or_throw(&mut self, s: &Scene, now: Instant) {
        if let Some(e) = self.tk_held.take() {
            if n::exists(e) {
                n::set_gravity(e, true);
                if let Ok((_, _, dir)) = n::cam_pose() {
                    let spd = self.cfg.tk_throw;
                    self.start_boost(e, [dir[0] * spd, dir[1] * spd, dir[2] * spd], now);
                    crate::log(format!("sandbox: telekinesis path=throw speed={spd:.0}"));
                }
            } else {
                crate::log("sandbox: telekinesis path=throw result=gone");
            }
            return;
        }
        let ignore = s.my_veh.unwrap_or(s.me);
        let picked = [
            ("ray", n::camera_hit(80.0, ignore).and_then(|(_, e)| e)),
            ("aim", n::aimed_entity()),
            ("cone", self.cone_target(s, 35.0, 2.5)),
        ]
        .into_iter()
        .find_map(|(src, e)| e.map(|ent| (ent, src)));
        let Some((mut cand, src)) = picked else {
            crate::log("sandbox: telekinesis path=grab_miss reason=no_target");
            return;
        };
        if n::is_ped(cand) && n::is_in_any_vehicle(cand)
            && let Some(v) = n::current_vehicle(cand)
        {
            cand = v;
        }
        if !self.allowed(cand, s, true) {
            crate::log(format!("sandbox: telekinesis path=grab_miss target_src={src} reason=excluded"));
            return;
        }
        let ped = n::is_ped(cand);
        if ped {
            n::set_can_ragdoll(cand, true);
        }
        n::wake_physics(cand);
        n::set_gravity(cand, false);
        self.tk_held = Some(cand);
        self.tk_ped = ped;
        self.tk_kick = None;
        let kind = if ped { "ped" } else if n::is_vehicle(cand) { "veh" } else { "obj" };
        crate::log(format!("sandbox: telekinesis path=grab target_src={src} kind={kind} ok=true"));
    }

    fn tick_telekinesis(&mut self, s: &Scene, now: Instant) {
        let Some(e) = self.tk_held else {
            return;
        };
        if !n::exists(e) {
            self.tk_held = None;
            return;
        }
        if self.tk_ped && !n::is_ragdoll(e) && due(self.tk_kick, now, 0.6) {
            n::apply_impulse(e, [0.0, 0.0, 5.0]);
            self.tk_kick = Some(now);
        }
        let Ok((from, _, dir)) = n::cam_pose() else {
            return;
        };
        let reach = self.cfg.tk_distance + n::dist3(from, s.origin);
        let want = [
            from[0] + dir[0] * reach,
            from[1] + dir[1] * reach,
            from[2] + dir[2] * reach,
        ];
        let Ok(p) = n::coords(e) else {
            return;
        };
        let (mut vx, mut vy, mut vz) = (
            (want[0] - p[0]) * 8.0,
            (want[1] - p[1]) * 8.0,
            (want[2] - p[2]) * 8.0,
        );
        let l = (vx * vx + vy * vy + vz * vz).sqrt();
        if l > 60.0 {
            let sc = 60.0 / l;
            vx *= sc;
            vy *= sc;
            vz *= sc;
        }
        n::set_velocity(e, [vx, vy, vz]);
    }

    // --- 13. Super Punch ---
    fn queue_throw(&mut self, e: Entity, from: Vec3, now: Instant, speed: f32) {
        if self.punched.iter().any(|p| p.e == e) {
            return;
        }
        let Ok(at) = n::coords(e) else {
            return;
        };
        let mut dx = at[0] - from[0];
        let mut dy = at[1] - from[1];
        let l = dx.hypot(dy);
        if l < 0.05 {
            dx = 0.0;
            dy = 1.0;
        } else {
            dx /= l;
            dy /= l;
        }
        let ped = n::is_ped(e);
        if ped {
            n::set_can_ragdoll(e, true);
        }
        self.punched.push(Punched {
            e,
            dir: [dx, dy],
            at: now,
            kicked: None,
            thrown: (!ped).then_some(now),
            ped,
            speed,
        });
    }

    fn tick_super_punch(&mut self, s: &Scene, now: Instant) {
        let mut i = 0;
        while i < self.punched.len() {
            let p = &mut self.punched[i];
            let mut done = !n::exists(p.e) || now.duration_since(p.at).as_secs_f32() > 1.6;
            if !done && p.thrown.is_none() {
                if !p.ped || n::is_ragdoll(p.e) || now.duration_since(p.at).as_secs_f32() > 1.2 {
                    p.thrown = Some(now);
                } else if due(p.kicked, now, 0.25) {
                    n::apply_impulse(p.e, [p.dir[0] * 4.0, p.dir[1] * 4.0, 6.0]);
                    p.kicked = Some(now);
                }
            }
            if !done
                && let Some(t0) = p.thrown
            {
                n::set_velocity(p.e, [p.dir[0] * p.speed, p.dir[1] * p.speed, p.speed * 0.4]);
                done = now.duration_since(t0).as_secs_f32() > 0.2;
            }
            if done {
                self.punched.swap_remove(i);
            } else {
                i += 1;
            }
        }

        if !self.cfg.super_punch {
            self.punch_hp.clear();
            return;
        }
        let melee = n::is_melee(s.me);
        let target = n::melee_target(s.me);
        let mut next_hp = Vec::new();
        for h in self.scan_around(s, s.origin, 6.0, 4.0, 4.0, TargetFilter::All) {
            let hp = n::health(h.e);
            let prev = self
                .punch_hp
                .iter()
                .find(|(e, _)| *e == h.e)
                .map_or(hp, |&(_, old)| old);
            next_hp.push((h.e, hp));
            let is_veh = n::is_vehicle(h.e);
            if !is_veh && hp >= prev {
                continue;
            }
            if !n::damaged_by(h.e, s.me) {
                continue;
            }
            let close_no_gun = h.d < 3.5 && due(self.last_shot, now, 0.5);
            if !melee && target != Some(h.e) && !close_no_gun {
                continue;
            }
            n::clear_last_damage(h.e);
            self.queue_throw(h.e, s.origin, now, self.cfg.punch_speed);
            let mut wave_pushed = 0usize;
            if self.cfg.punch_wave {
                for other in self.scan_around(s, h.at, 6.0, 4.0, 4.0, TargetFilter::All) {
                    if other.e != h.e {
                        push_away(&other, h.at, 6.0, self.cfg.punch_speed * 1.1, 0.4);
                        wave_pushed += 1;
                    }
                }
            }
            crate::log(format!(
                "sandbox: super_punch path=hit kind={} dist={:.1} hp={prev}->{hp} melee={melee} wave={wave_pushed}",
                if is_veh { "veh" } else { "ped" },
                h.d
            ));
        }
        self.punch_hp = next_hp;
    }

    // --- 14. Ground Slam ---
    fn slam_airborne(me: Entity, pos: Vec3) -> bool {
        if n::is_in_air(me) || n::is_falling(me) {
            return true;
        }
        match n::los_probe(pos, [pos[0], pos[1], pos[2] - 300.0], 1 | 2 | 16, me) {
            Some((hit, _)) => pos[2] - hit[2] > 1.5,
            None => true,
        }
    }

    fn start_ground_slam(&mut self, s: &Scene, now: Instant) {
        if s.my_veh.is_some() {
            crate::log("sandbox: ground_slam path=skip reason=in_vehicle");
            return;
        }
        if Self::slam_airborne(s.me, s.origin) {
            self.begin_slam(s.me, now);
            crate::log("sandbox: ground_slam path=start ok=true");
        } else if n::is_jumping(s.me) {
            self.slam_armed_until = Some(now + Duration::from_secs(1));
            crate::log("sandbox: ground_slam path=armed ok=true");
        } else {
            crate::log("sandbox: ground_slam path=skip reason=not_airborne");
        }
    }

    fn begin_slam(&mut self, me: Entity, now: Instant) {
        self.slam_armed_until = None;
        self.slam_started = Some(now);
        if !crate::player::invincible() && !self.slam_safe {
            n::set_invincible(me, true);
            self.slam_safe = true;
        }
        self.slam_safe_until = None;
    }

    fn tick_ground_slam(&mut self, s: &Scene, now: Instant, dt: f32) {
        if let Some(until) = self.slam_armed_until {
            if now > until || s.my_veh.is_some() {
                self.slam_armed_until = None;
            } else if Self::slam_airborne(s.me, s.origin) {
                self.begin_slam(s.me, now);
            }
        }
        if let Some(t0) = self.slam_started {
            let elapsed = now.duration_since(t0).as_secs_f32();
            let floor = floor_under(s.origin, s.me);
            let landing = floor.is_some_and(|fz| s.origin[2] - fz < 1.3);
            if landing || (elapsed > 0.3 && !n::is_in_air(s.me)) || elapsed > 6.0 {
                self.slam_started = None;
                self.slam_safe_until = Some(now + Duration::from_millis(600));
                let r = self.cfg.slam_radius;
                for h in self.scan_around(s, s.origin, r, r, r, TargetFilter::All) {
                    push_away(&h, s.origin, r, self.cfg.slam_strength, 0.5);
                }
                n::shake_cam(1.5);
                if self.cfg.slam_blast {
                    n::add_explosion(
                        [s.origin[0], s.origin[1], s.origin[2] - 0.8],
                        0,
                        1.0,
                        true,
                        false,
                        1.0,
                    );
                }
                crate::log(format!("sandbox: ground_slam path=impact elapsed={elapsed:.2}s"));
            } else {
                let mut z = s.origin[2] - self.cfg.slam_speed * dt;
                if let Some(fz) = floor {
                    z = z.max(fz + 1.0);
                }
                n::set_coords_no_offset(s.me, [s.origin[0], s.origin[1], z]);
                n::set_velocity(s.me, [0.0, 0.0, -self.cfg.slam_speed]);
            }
        }
        if self.slam_safe
            && self.slam_started.is_none()
            && self.slam_safe_until.is_some_and(|u| now > u)
        {
            self.slam_safe = false;
            if !crate::player::invincible() {
                n::set_invincible(s.me, false);
            }
        }
    }

    // --- 15. Dash ---
    fn do_dash(&mut self, s: &Scene) {
        let mover = s.my_veh.unwrap_or(s.me);
        let Ok(c) = n::coords(mover) else {
            return;
        };
        let raw_dir = if s.my_veh.is_some() {
            let Ok(fwd) = n::offset_world(mover, [0.0, 1.0, 0.0]) else {
                return;
            };
            [fwd[0] - c[0], fwd[1] - c[1]]
        } else {
            let Ok((_, _, d)) = n::cam_pose() else {
                return;
            };
            [d[0], d[1]]
        };
        let l = raw_dir[0].hypot(raw_dir[1]);
        if l < 0.01 {
            return;
        }
        let (dx, dy) = (raw_dir[0] / l, raw_dir[1] / l);
        let half = if s.my_veh.is_some() { 2.8 } else { 0.4 };
        let from = [c[0] + dx * half, c[1] + dy * half, c[2] + 0.3];
        let mut d = self.cfg.dash_distance;
        if let Some((hit, _)) = n::los_probe(
            from,
            [from[0] + dx * d, from[1] + dy * d, from[2]],
            1 | 2 | 16,
            mover,
        ) {
            d = (hit[0] - from[0]).hypot(hit[1] - from[1]) - 0.6;
        }
        if d < 0.5 {
            crate::log("sandbox: dash path=blocked dist=0");
            return;
        }
        let mut to = [c[0] + dx * d, c[1] + dy * d, c[2]];
        if !n::is_in_air(mover)
            && let (Some(here), Some(there)) = (floor_under(c, mover), floor_under(to, mover))
        {
            to[2] = there + (c[2] - here);
        }
        let spd = n::speed(mover);
        n::set_coords_no_offset(mover, to);
        if let Some(v) = s.my_veh
            && spd > 1.0
        {
            n::set_vehicle_forward_speed(v, spd);
        }
        crate::log(format!("sandbox: dash path=coords dist={d:.1}"));
    }

    // --- 16. Ignition Touch ---
    fn tick_ignition_touch(&mut self, s: &Scene, now: Instant) {
        let mut i = 0;
        while i < self.lit_peds.len() {
            let expired = now.duration_since(self.lit_peds[i].born).as_secs_f32()
                > self.cfg.ignite_duration;
            if !n::exists(self.lit_peds[i].e) || expired {
                let mut l = self.lit_peds.swap_remove(i);
                n::ptfx_release(&mut l.fx);
            } else {
                i += 1;
            }
        }
        if !self.cfg.ignition_touch || !due(self.ignite_next, now, 0.1) {
            return;
        }
        self.ignite_next = Some(now);
        if self.cfg.ignite_fireproof && n::is_on_fire(s.me) {
            n::stop_entity_fire(s.me);
        }
        let mover = s.my_veh.unwrap_or(s.me);
        let center = n::coords(mover).unwrap_or(s.origin);
        let fast = s.my_veh.is_some() && n::speed(mover) > 3.0;
        let scan_r = if s.my_veh.is_some() { 8.0 } else { self.cfg.ignite_range + 2.0 };
        let torch = n::joaat("ent_amb_fire_torch");
        for h in self.scan_around(s, center, scan_r, 4.0, 4.0, TargetFilter::People) {
            if self.lit_peds.iter().any(|l| l.e == h.e) {
                continue;
            }
            let touching = if let Some(v) = s.my_veh {
                n::yes(n::NAT_IS_ENTITY_TOUCHING_ENTITY, &[v[0], v[1], h.e[0], h.e[1]])
                    .unwrap_or(false)
                    || (fast && h.d < 3.0)
            } else {
                h.d <= self.cfg.ignite_range
            };
            if touching {
                n::start_entity_fire(h.e);
                let fx = n::ptfx_start_on_entity(torch, h.e, [0.0, 0.0, 0.2], 2.0);
                self.lit_peds.push(LitPed {
                    e: h.e,
                    born: now,
                    fx,
                });
            }
        }
    }

    // --- 17. Fire Trail ---
    fn tick_fire_trail(&mut self, s: &Scene, now: Instant) {
        let max_fires = (self.cfg.fire_max as usize).min(MAX_FIRES);
        while let Some(front) = self.fires.front() {
            let expired =
                now.duration_since(front.born).as_secs_f32() > self.cfg.fire_duration;
            if expired || self.fires.len() > max_fires {
                if let Some(mut old) = self.fires.pop_front() {
                    n::stop_fire_in_range(old.at, 1.4);
                    n::ptfx_release(&mut old.fx);
                }
            } else {
                break;
            }
        }
        if !self.cfg.fire_trail {
            self.fire_path.clear();
            return;
        }
        if !due(self.fire_next, now, 0.06) {
            return;
        }
        self.fire_next = Some(now);
        let mover = s.my_veh.unwrap_or(s.me);
        let Ok(here) = n::coords(mover) else {
            return;
        };
        self.fire_path.push_back((here, now));
        while let Some(&(_, t)) = self.fire_path.front() {
            if now.duration_since(t).as_secs_f32() > 1.0 {
                self.fire_path.pop_front();
            } else {
                break;
            }
        }
        let clear = if s.my_veh.is_some() { 5.0 } else { 2.5 };
        let Some(&(spot, _)) = self
            .fire_path
            .iter()
            .rev()
            .find(|&&(p, _)| n::dist3(p, here) >= clear)
        else {
            return;
        };
        if let Some(last) = self.fires.back()
            && n::dist3(last.at, spot) < self.cfg.fire_spacing
        {
            return;
        }
        let at = [spot[0], spot[1], n::ground_z(spot, spot[2] - 1.0)];
        n::start_script_fire(at);
        let bonfire = n::joaat("ent_amb_fire_bonfire");
        let fx = n::ptfx_start_at(bonfire, at, 0.6);
        self.fires.push_back(FireSpot { at, born: now, fx });
    }

    // --- 18. Car Rain ---
    fn tick_car_rain(&mut self, s: &Scene, now: Instant) {
        if !self.cfg.car_rain {
            release_slot(&mut self.car_rain_slot);
            return;
        }
        let interval = 1.0 / self.cfg.car_rain_rate.max(0.2);
        let cls = self.cfg.car_rain_class;
        if let Some(slot) = &mut self.car_rain_slot {
            if slot.tag != cls {
                let old = slot.key;
                self.car_rain_slot = None;
                n::release_model(old);
            } else if !slot.loaded {
                if n::model_loaded(slot.key) {
                    slot.loaded = true;
                } else if now.duration_since(slot.requested_at) >= MODEL_TIMEOUT {
                    let bad = slot.key;
                    self.car_rain_slot = None;
                    n::release_model(bad);
                    self.broken_models.push(bad);
                }
            }
        }
        if self.car_rain_slot.is_none() {
            let seed = self.rng.next_u64();
            if let Some(key) = catalog::pick_vehicle(cls, seed, &self.broken_models) {
                if n::model_valid_vehicle(key) {
                    n::request_model(key);
                    let loaded = n::model_loaded(key);
                    self.car_rain_slot = Some(ModelSlot {
                        key,
                        tag: cls,
                        requested_at: now,
                        loaded,
                    });
                } else {
                    self.broken_models.push(key);
                }
            }
        }
        if !due(self.car_rain_next, now, interval) {
            return;
        }
        let Some(slot) = self.car_rain_slot.filter(|sl| sl.loaded) else {
            return;
        };
        self.car_rain_next = Some(now);
        let a = self.rng.f01() * std::f32::consts::TAU;
        let at = rain_drop_point(
            s.origin,
            self.cfg.car_rain_radius,
            self.cfg.car_rain_height,
            a,
            self.rng.f01().sqrt(),
        );
        let heading = self.rng.f01() * std::f32::consts::TAU;
        match n::spawn_vehicle(slot.key, at, heading) {
            Ok(v) => {
                // spawn_vehicle waits for the game's create task and can yield
                // for a few frames, so take a fresh timestamp after it returns.
                let t = Instant::now();
                // Reassert the airborne transform even if the coordinates
                // already match (approach per Kerosene (MIT)). Avoid ground
                // placement, which can displace nearby traffic or the player.
                n::set_coords_no_offset(v, at);
                n::wake_vehicle_physics(v);
                // tick_falling runs below, including on the creation frame.
                self.falling.push(Falling {
                    e: v,
                    vehicle: true,
                    from_z: at[2],
                    until: t + Duration::from_secs(5),
                    min_until: t + Duration::from_millis(400),
                });
                self.record_spawn(v, SpawnKind::CarRain, true, self.cfg.car_rain_cap as usize, t);
                self.record_drop_probe(v, DropKind::Car, slot.key, at[2], t);
                self.car_rain_next = Some(t);
                release_slot(&mut self.car_rain_slot);
            }
            Err(err) => {
                self.broken_models.push(slot.key);
                release_slot(&mut self.car_rain_slot);
                self.log_error(now, err);
            }
        }
    }

    // --- 19. Ped Rain ---
    fn tick_ped_rain(&mut self, s: &Scene, now: Instant) {
        if !self.cfg.ped_rain {
            release_slot(&mut self.ped_rain_slot);
            return;
        }
        let interval = 1.0 / self.cfg.ped_rain_rate.max(0.2);
        let kind = self.cfg.ped_rain_kind;
        if let Some(slot) = &mut self.ped_rain_slot {
            if slot.tag != kind {
                let old = slot.key;
                self.ped_rain_slot = None;
                n::release_model(old);
            } else if !slot.loaded {
                if n::model_loaded(slot.key) {
                    slot.loaded = true;
                } else if now.duration_since(slot.requested_at) >= MODEL_TIMEOUT {
                    let bad = slot.key;
                    self.ped_rain_slot = None;
                    n::release_model(bad);
                    self.broken_models.push(bad);
                }
            }
        }
        if self.ped_rain_slot.is_none() {
            let seed = self.rng.next_u64();
            if let Some(key) = catalog::pick_ped(kind, seed, &self.broken_models) {
                if n::model_valid_ped(key) {
                    n::request_model(key);
                    let loaded = n::model_loaded(key);
                    self.ped_rain_slot = Some(ModelSlot {
                        key,
                        tag: kind,
                        requested_at: now,
                        loaded,
                    });
                } else {
                    self.broken_models.push(key);
                }
            }
        }
        if !due(self.ped_rain_next, now, interval) {
            return;
        }
        let Some(slot) = self.ped_rain_slot.filter(|sl| sl.loaded) else {
            return;
        };
        self.ped_rain_next = Some(now);
        let a = self.rng.f01() * std::f32::consts::TAU;
        let at = rain_drop_point(
            s.origin,
            self.cfg.ped_rain_radius,
            self.cfg.ped_rain_height,
            a,
            self.rng.f01().sqrt(),
        );
        let heading = self.rng.f01() * std::f32::consts::TAU;
        match n::spawn_ped(slot.key, at, heading) {
            Ok(p) => {
                let t = Instant::now();
                n::set_can_ragdoll(p, true);
                if n::coords(p).is_ok_and(|c| spawn_moved(c, at, SPAWN_REPOSITION_TOL)) {
                    n::set_coords_no_offset(p, at);
                }
                n::prepare_spawn_physics(p, false);
                self.start_boost(p, [0.0, 0.0, RAIN_FALL_SPEED], t);
                self.falling.push(Falling {
                    e: p,
                    vehicle: false,
                    from_z: at[2],
                    until: t + Duration::from_secs(5),
                    min_until: t + Duration::from_millis(400),
                });
                self.record_spawn(p, SpawnKind::PedRain, false, self.cfg.ped_rain_cap as usize, t);
                self.record_drop_probe(p, DropKind::Ped, slot.key, at[2], t);
                self.ped_rain_next = Some(t);
                release_slot(&mut self.ped_rain_slot);
            }
            Err(err) => {
                self.broken_models.push(slot.key);
                release_slot(&mut self.ped_rain_slot);
                self.log_error(now, err);
            }
        }
    }

    fn tick_falling(&mut self, now: Instant) {
        let mut i = 0;
        while i < self.falling.len() {
            let e = self.falling[i].e;
            if now > self.falling[i].until || !n::exists(e) {
                self.falling.swap_remove(i);
                continue;
            }
            let pos = n::coords(e).ok();
            let dropped = pos.is_some_and(|c| c[2] < self.falling[i].from_z - 2.0);
            if dropped && now >= self.falling[i].min_until {
                self.falling.swap_remove(i);
                continue;
            }
            let down = [0.0, 0.0, RAIN_FALL_SPEED];
            n::wake_physics(e);
            let drop = &self.falling[i];
            if drop.vehicle && needs_vehicle_assist(now, drop.min_until, drop.from_z, pos) {
                let parked = n::is_vehicle_parked(e);
                if parked {
                    n::unpark_drop(e);
                }
                // Forward speed reads the current velocity (RVA 0x1e38f4),
                // preserves its up-axis projection and can update a second
                // component at 0x1e3a16 that generic velocity skips. Seed
                // that projection, then use the VISE cannon order with a
                // small nonzero speed and restore straight down last.
                n::set_velocity(e, down);
                n::set_vehicle_forward_speed(e, 1.0);
                if let Some(probe) = self.drop_probes.iter_mut().find(|p| p.e == e) {
                    probe.assisted = true;
                    probe.unparked |= parked;
                }
            }
            n::set_velocity(e, down);
            i += 1;
        }
    }

    fn tick_drop_diagnostics(&mut self, now: Instant) {
        let mut i = 0;
        while i < self.drop_probes.len() {
            if now.duration_since(self.drop_probes[i].spawned_at) < DROP_SETTLE_DELAY {
                i += 1;
                continue;
            }
            let p = self.drop_probes.swap_remove(i);
            let exists = n::exists(p.e);
            let (z, speed, waiting, mut readback) = if exists {
                (
                    n::coords(p.e).ok().map(|c| c[2]),
                    n::speed(p.e),
                    n::is_waiting_for_world_collision(p.e),
                    read_drop_readback(p.e, p.kind),
                )
            } else {
                (None, 0.0, false, DropReadback::default())
            };
            if self.drop_summary.iter().all(|t| !t.any()) {
                self.drop_summary_at = Some(now);
            }
            readback.model = p.model;
            readback.assisted = p.assisted;
            readback.unparked = p.unparked;
            // The forward assist can produce horizontal speed without descent.
            let evidence = if p.kind == DropKind::Car { 0.0 } else { speed };
            let outcome = classify_drop(exists, p.from_z, z, evidence, waiting);
            crate::log(format_drop_line(
                p.kind, outcome, p.e, p.from_z, z, speed, waiting, readback,
            ));
            self.drop_summary[p.kind.idx()].record_outcome(outcome);
        }
        if self.drop_probes.is_empty() && self.drop_summary.iter().all(|t| !t.any()) {
            self.drop_summary_at = None;
            return;
        }
        if self.drop_summary.iter().any(|t| t.any())
            && due(self.drop_summary_at, now, DROP_SUMMARY_INTERVAL.as_secs_f32())
        {
            let [car, ped, money] = self.drop_summary;
            crate::log(format_drop_summary(
                DROP_SUMMARY_INTERVAL.as_secs_f32(),
                car,
                ped,
                money,
            ));
            self.drop_summary = Default::default();
            self.drop_summary_at = None;
        }
    }

    // --- 20. Meteor Shower ---
    fn tick_meteor(&mut self, s: &Scene, now: Instant) {
        if !self.cfg.meteor {
            return;
        }
        let interval = 1.0 / self.cfg.meteor_rate.max(0.2);
        if !due(self.meteor_next, now, interval) {
            return;
        }
        self.meteor_next = Some(now);
        let lo = self.cfg.meteor_safe.min((self.cfg.meteor_radius - 2.0).max(4.0));
        let hi = self.cfg.meteor_radius.max(lo + 1.0);
        let a = self.rng.f01() * std::f32::consts::TAU;
        let d = lo + (hi - lo) * self.rng.f01().sqrt();
        let mut at = [s.origin[0] + a.cos() * d, s.origin[1] + a.sin() * d, s.origin[2]];
        n::request_collision_at(at);
        let gz = n::ground_z(at, s.origin[2]);
        if (gz - s.origin[2]).abs() < 40.0 {
            at[2] = gz;
        }
        n::add_explosion(at, 0, self.cfg.meteor_size, true, false, 0.4);
    }

    // --- 21. Ejector Seat ---
    fn start_eject(&mut self, s: &Scene, now: Instant) {
        let Some(v) = s.my_veh else {
            crate::log("sandbox: ejector_seat path=skip reason=not_in_vehicle");
            return;
        };
        n::set_no_collision(s.me, v, true);
        n::set_no_collision(v, s.me, true);
        n::clear_tasks(s.me, true);
        n::set_coords_no_offset(s.me, s.origin);
        n::set_velocity(s.me, [0.0, 0.0, self.cfg.eject_speed * 0.4]);
        self.eject_veh = Some(v);
        self.eject_started = Some(now);
        if self.cfg.eject_safe && !crate::player::invincible() {
            n::set_invincible(s.me, true);
            self.eject_safe = true;
            self.eject_safe_from = Some(now);
        }
        if self.cfg.eject_explode {
            self.eject_blow_veh = Some(v);
            self.eject_blow_at = Some(now + Duration::from_millis(450));
        }
        crate::log(format!(
            "sandbox: ejector_seat path=launch speed={:.0} safe={} explode={}",
            self.cfg.eject_speed, self.cfg.eject_safe, self.cfg.eject_explode
        ));
    }

    fn tick_ejector(&mut self, s: &Scene, now: Instant) {
        if let Some(t0) = self.eject_started {
            let t = now.duration_since(t0).as_secs_f32();
            if t < 0.4 {
                let k = (0.4 + (t / 0.1) * 0.6).min(1.0);
                n::set_velocity(s.me, [0.0, 0.0, self.cfg.eject_speed * k]);
            } else if t > 1.0 {
                if let Some(v) = self.eject_veh.take()
                    && n::exists(v)
                {
                    n::set_no_collision(s.me, v, false);
                    n::set_no_collision(v, s.me, false);
                }
                self.eject_started = None;
            }
        }
        if let Some(at) = self.eject_blow_at
            && now >= at
        {
            self.eject_blow_at = None;
            if let Some(v) = self.eject_blow_veh.take()
                && n::exists(v)
            {
                n::explode_vehicle(v);
            }
        }
        if self.eject_safe
            && let Some(t0) = self.eject_safe_from
        {
            let t = now.duration_since(t0).as_secs_f32();
            if t > 1.0 && (!n::is_in_air(s.me) || t > 20.0) {
                self.eject_safe = false;
                self.eject_safe_from = None;
                if !crate::player::invincible() {
                    n::set_invincible(s.me, false);
                }
            }
        }
    }

    // --- 22. Low-Gravity Cars ---
    fn stop_low_gravity(&mut self, reason: &str) {
        if self.low_grav.scan.is_none() {
            return;
        }
        let state = std::mem::take(&mut self.low_grav);
        // No persistent gravity edits. Stopping the corrections is enough,
        // including on radius exit, reset, and unload.
        let normal = state.vehicles.iter()
            .filter(|v| n::exists(v.e) && vehicle_gravity_state(v.e) == Some((true, true)))
            .count();
        crate::log(format!(
            "sandbox: low_grav off share={} radius={} result=stopped reason={reason} gravity_on_ok={normal} vehicles={} own_down_mps2={} own_samples={}",
            self.cfg.low_grav_share, self.cfg.low_grav_radius, state.vehicles.len(),
            state.own_flight.down_accel(), state.own_flight.samples,
        ));
    }

    fn tick_low_grav_cars(&mut self, s: &Scene, now: Instant) {
        if !self.cfg.low_grav_cars {
            return;
        }
        let share = self.cfg.low_grav_share;
        let radius = self.cfg.low_grav_radius;
        let first = self.low_grav.scan.is_none();
        if first && !n::low_gravity_available() {
            self.cfg.low_grav_cars = false;
            crate::log(format!("sandbox: low_grav on share={share} radius={radius} result=missing_native"));
            return;
        }
        let report = due(self.low_grav.report, now, 5.0);
        if report || self.low_grav.own != s.my_veh || due(self.low_grav.scan, now, 0.45) {
            let (nearby, stats) = self.scan_around_stats(
                s, s.origin, radius, radius, radius, TargetFilter::Vehicles,
            );
            let want = gravity_targets(s.my_veh, nearby, s.origin, radius);
            let state = &mut self.low_grav;
            state.scan = Some(now);
            if state.own != s.my_veh {
                state.own_flight = FlightStats::default();
                state.own = s.my_veh;
            }
            let mut normal = 0;
            let old = std::mem::take(&mut state.vehicles);
            for e in want {
                if !n::exists(e) {
                    continue;
                }
                match vehicle_gravity_state(e) {
                    Some((true, true)) => normal += 1,
                    Some(_) => continue, // respect other gravity features
                    None => {}
                }
                // Keep the previous sample across scans, never across exits.
                let last_air_vz = old.iter().find(|v| v.e == e).and_then(|v| v.last_air_vz);
                state.vehicles.push(LightVehicle { e, last_air_vz });
            }
            if report {
                state.report = Some(now);
                let vehicles = state.vehicles.len();
                let own_car = state.vehicles.iter().any(|v| Some(v.e) == s.my_veh);
                let flight = std::mem::take(&mut state.own_flight);
                let other = std::mem::take(&mut state.other_adjustments);
                let counts = format!(
                    "vehicles={vehicles} own_car={own_car} gravity_off_ok=0 method=airborne_velocity gravity_on_ok={normal} own_down_mps2={} own_samples={} target_down_mps2={:.2} other_adjustments={other} raw={} excluded={}",
                    flight.down_accel(), flight.samples, 9.8 * f32::from(share) / 100.0,
                    stats.raw, stats.excluded,
                );
                if first {
                    let result = if vehicles == 0 { "no_targets" } else { "active" };
                    crate::log(format!("sandbox: low_grav on share={share} radius={radius} result={result} {counts}"));
                } else {
                    crate::log(format!("sandbox: low_grav {counts} share={share} radius={radius}"));
                }
            }
        }
        let state = &mut self.low_grav;
        let Some((frame, dt)) = n::simulation_frame() else {
            return;
        };
        if state.frame.replace(frame) == Some(frame) {
            return;
        }
        for v in &mut state.vehicles {
            let own = Some(v.e) == state.own;
            if v.step(share, dt, own.then_some(&mut state.own_flight)) && !own {
                state.other_adjustments += 1;
            }
        }
    }

    // --- 23. Chain Explosions ---
    fn tick_chain_explosions(&mut self, s: &Scene, now: Instant) {
        let mut i = 0;
        while i < self.fuses.len() {
            if now < self.fuses[i].at {
                i += 1;
                continue;
            }
            let v = self.fuses.swap_remove(i).v;
            if self.allowed(v, s, false) && !n::is_dead(v) {
                n::explode_vehicle(v);
            }
        }
        if !self.cfg.chain_explosions {
            self.chain_alive.clear();
            return;
        }
        if !due(self.chain_next, now, 0.12) {
            return;
        }
        self.chain_next = Some(now);
        let mut alive = Vec::new();
        let mut blasts = Vec::new();
        for h in self.scan_around(s, s.origin, 140.0, 60.0, 60.0, TargetFilter::Vehicles) {
            if !n::is_dead(h.e) {
                alive.push((h.e, h.at));
            } else if self.chain_alive.contains(&h.e) {
                blasts.push(h.at);
            }
        }
        for b in blasts {
            for &(v, pos) in &alive {
                if n::dist3(pos, b) <= self.cfg.chain_radius
                    && !self.fuses.iter().any(|f| f.v == v)
                {
                    let jitter = 0.6 + 0.8 * self.rng.f01();
                    self.fuses.push(Fuse {
                        v,
                        at: now + Duration::from_secs_f32(self.cfg.chain_delay * jitter),
                    });
                }
            }
        }
        self.chain_alive = alive.into_iter().map(|(v, _)| v).collect();
    }

    // --- 24. Zombie Mode ---
    fn tick_zombies(&mut self, s: &Scene, now: Instant) {
        if !self.cfg.zombie_mode {
            if !self.turned.is_empty() {
                for t in self.turned.drain(..) {
                    if t.zombie && n::exists(t.p) && !n::is_dead_or_dying(t.p) {
                        n::set_zombie_combat(t.p, false);
                    }
                }
            }
            return;
        }
        if !due(self.zombie_next, now, 1.0) {
            return;
        }
        self.zombie_next = Some(now);
        self.turned.retain(|t| n::exists(t.p));
        let r = self.cfg.zombie_radius;
        for h in self.scan_around(s, s.origin, r, 40.0, 40.0, TargetFilter::People) {
            if self.turned.len() >= MAX_ZOMBIES
                || n::is_dead_or_dying(h.e)
                || self.turned.iter().any(|t| t.p == h.e)
            {
                continue;
            }
            let zombie = (self.rng.next_u64() % 100) < (self.cfg.zombie_share as u64);
            if zombie {
                n::equip_unarmed(h.e);
                n::set_zombie_combat(h.e, true);
            }
            self.turned.push(TurnedPed { p: h.e, zombie });
        }

        for z in &self.turned {
            if !z.zombie || n::is_dead_or_dying(z.p) {
                continue;
            }
            let Ok(at) = n::coords(z.p) else {
                continue;
            };
            let mut best = if self.cfg.zombie_attack_player {
                n::dist3(at, s.origin)
            } else {
                f32::MAX
            };
            let mut target = self.cfg.zombie_attack_player.then_some(s.me);
            for other in &self.turned {
                if other.zombie || n::is_dead_or_dying(other.p) {
                    continue;
                }
                if let Ok(oat) = n::coords(other.p) {
                    let d = n::dist3(at, oat);
                    if d < best {
                        best = d;
                        target = Some(other.p);
                    }
                }
            }
            if let Some(t) = target {
                n::task_combat(z.p, t);
            }
        }
    }
}

fn release_slot(slot: &mut Option<ModelSlot>) {
    if let Some(s) = slot.take() {
        n::release_model(s.key);
    }
}

fn read_scene() -> n::Result<Scene> {
    let me = n::player_ped()?;
    let origin = n::coords(me)?;
    let my_veh = n::current_vehicle(me);
    let guards = crate::tabs::world::sandbox_guards().unwrap_or_default();
    Ok(Scene {
        me,
        origin,
        my_veh,
        guards,
    })
}

fn push_away(h: &Near, center: Vec3, radius: f32, strength: f32, up_share: f32) {
    let mut dx = h.at[0] - center[0];
    let mut dy = h.at[1] - center[1];
    let l = dx.hypot(dy);
    if l < 0.05 {
        dx = 0.0;
        dy = 1.0;
    } else {
        dx /= l;
        dy /= l;
    }
    let k = strength * (1.0 - 0.5 * (h.d / radius.max(0.1)).min(1.0));
    n::apply_impulse(h.e, [dx * k, dy * k, k * up_share]);
}

fn steer_entity(c: &mut Caught, vel: Vec3, now: Instant) {
    if c.ped && !n::is_ragdoll(c.e) {
        if due(c.kicked, now, 0.6) {
            n::apply_impulse(c.e, [vel[0] * 0.3, vel[1] * 0.3, 6.0]);
            c.kicked = Some(now);
        }
        return;
    }
    n::set_frozen(c.e, false);
    n::set_velocity(c.e, vel);
}

fn floor_under(at: Vec3, ignore: Entity) -> Option<f32> {
    n::los_probe(
        [at[0], at[1], at[2] + 2.0],
        [at[0], at[1], at[2] - 8.0],
        1 | 2 | 16,
        ignore,
    )
    .map(|(hit, _)| hit[2])
}

fn make_emitter(fx: u32, scale: f32, rng: &mut Rng) -> Emitter {
    Emitter {
        handle: 0,
        fx,
        scale,
        seed: [rng.f01(), rng.f01(), rng.f01(), rng.f01()],
    }
}

fn place_emitter(e: &mut Emitter, at: Vec3) {
    if e.handle > 0 && !n::ptfx_exists(e.handle) {
        n::ptfx_stop(&mut e.handle);
    }
    if e.handle <= 0 {
        e.handle = n::ptfx_start_at(e.fx, at, e.scale);
    } else {
        n::ptfx_move(e.handle, at);
    }
}

fn stop_emitters(set: &mut Vec<Emitter>) {
    for e in set.iter_mut() {
        n::ptfx_stop(&mut e.handle);
    }
    set.clear();
}

fn due(last: Option<Instant>, now: Instant, secs: f32) -> bool {
    last.is_none_or(|t| now.duration_since(t).as_secs_f32() >= secs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gravity_share_is_remaining_gravity_at_different_frame_rates() {
        for share in [10, 25, 75] {
            for fps in [20, 60, 120] {
                let dt = 1.0 / fps as f32;
                let mut v = [17.0, -4.0, 3.0];
                for _ in 0..fps {
                    let previous = v[2];
                    v[2] -= 9.8 * dt;
                    v = lighter_velocity(previous, v, share, dt).unwrap();
                    assert_eq!(&v[..2], &[17.0, -4.0]);
                }
                assert!((v[2] - (3.0 - 9.8 * share as f32 / 100.0)).abs() < 0.0001);
            }
        }
    }

    #[test]
    fn gravity_can_only_reduce_a_loss_and_never_undo_a_crash() {
        let at = |z| [0.0, 0.0, z];
        assert_eq!(lighter_velocity(0.0, at(0.0), 25, 0.02), None);
        assert_eq!(lighter_velocity(0.0, at(3.0), 25, 0.02), None);
        assert_eq!(lighter_velocity(1.0, at(0.0), 25, 0.0), None);
        let hit = lighter_velocity(1.0, at(-10.0), 25, 0.02).unwrap();
        assert!((-10.0..-9.85).contains(&hit[2]));
        let small = lighter_velocity(0.0, at(-0.02), 25, 0.02).unwrap();
        assert!(small[2] > -0.02 && small[2] < 0.0);
    }

    #[test]
    fn low_gravity_includes_own_once_and_uses_spherical_radius() {
        let own = [1, 0];
        let near = |id, z| Near { e: [id, 0], at: [3.0, 0.0, z], d: 3.0 };
        let hits = vec![near(1, 0.0), near(2, 4.0), near(3, 5.0)];
        assert_eq!(gravity_targets(Some(own), hits, [0.0; 3], 5.0), vec![own, [2, 0]]);
        assert_eq!(gravity_targets(Some(own), vec![], [0.0; 3], 5.0), vec![own]);
        assert!(gravity_targets(None, vec![], [0.0; 3], 5.0).is_empty());
    }

    #[test]
    fn flight_readback_is_time_weighted_and_distinguishes_no_samples() {
        let mut flight = FlightStats::default();
        assert_eq!(flight.down_accel(), "n/a");
        flight.record(1.0, 0.951, 0.02);
        flight.record(-1.0, -1.098, 0.04);
        assert_eq!(flight.down_accel(), "2.45");
        assert_eq!(flight.samples, 2);
    }

    #[test]
    fn low_gravity_pending_off_keeps_fiber_alive_even_without_targets() {
        let mut eng = Engine::new();
        eng.low_grav.scan = Some(Instant::now());
        assert!(eng.needs_fiber());
        eng.stop_low_gravity("test");
        assert!(!eng.needs_fiber());
        assert!(eng.low_grav.report.is_none());
    }

    #[test]
    fn target_exclusion_protects_player_vehicle_guards_and_missions() {
        let me = [1, 0];
        let my_car = Some([2, 0]);
        let guards = [[3, 0], [4, 0]];

        // Player, current vehicle, and guards are always excluded even if ambient/spawned.
        assert!(!is_target_allowed(me, me, my_car, &guards, true, false, true, false, false, false));
        assert!(!is_target_allowed([2, 0], me, my_car, &guards, false, false, true, false, true, false));
        assert!(!is_target_allowed([3, 0], me, my_car, &guards, false, false, true, false, false, false));
        assert!(!is_target_allowed([4, 0], me, my_car, &guards, false, false, true, false, false, false));
        // Any other player ped or vehicle with protected occupant is excluded.
        assert!(!is_target_allowed([9, 0], me, my_car, &guards, true, false, true, false, false, false));
        assert!(!is_target_allowed([9, 0], me, my_car, &guards, false, false, true, false, false, true));
        // Story-mission entities not spawned by Sandbox are excluded.
        assert!(!is_target_allowed([10, 0], me, my_car, &guards, false, true, true, false, false, false));
        // Non-ambient non-object entities are excluded.
        assert!(!is_target_allowed([11, 0], me, my_car, &guards, false, false, false, false, false, false));
        // Ambient non-mission targets and Sandbox-spawned entities are allowed.
        assert!(is_target_allowed([12, 0], me, my_car, &guards, false, false, true, false, false, false));
        assert!(is_target_allowed([13, 0], me, my_car, &guards, false, true, false, false, true, false));
        assert!(is_target_allowed([14, 0], me, my_car, &guards, false, false, false, true, false, false));
    }

    #[test]
    fn spawn_ledger_enforces_per_kind_and_global_caps() {
        let mut ledger = SpawnLedger::default();
        let mut evicted_total = 0usize;
        for i in 1..=20u64 {
            let ev = ledger.record_and_evict(
                SpawnRecord {
                    entity: [i, 1],
                    kind: SpawnKind::CarRain,
                    is_vehicle: true,
                },
                6,
                10,
            );
            evicted_total += ev.len();
        }
        assert_eq!(ledger.count_kind(SpawnKind::CarRain), 6);
        assert_eq!(evicted_total, 14);

        for i in 1..=10u64 {
            let _ = ledger.record_and_evict(
                SpawnRecord {
                    entity: [i, 2],
                    kind: SpawnKind::PedRain,
                    is_vehicle: false,
                },
                8,
                10,
            );
        }
        assert!(ledger.len() <= 10);
        let drained = ledger.drain_all();
        assert_eq!(drained.len(), 10);
        assert_eq!(ledger.len(), 0);
    }

    #[test]
    fn stop_all_turns_off_every_toy_and_clears_state() {
        let mut eng = Engine::new();
        eng.cfg.tornado = true;
        eng.cfg.black_hole = true;
        eng.cfg.field = true;
        eng.cfg.grav_flip = true;
        eng.cfg.quake = true;
        eng.cfg.veh_gun = true;
        eng.cfg.freeze_gun = true;
        eng.cfg.grav_gun = true;
        eng.cfg.ragdoll_gun = true;
        eng.cfg.money_gun = true;
        eng.cfg.super_punch = true;
        eng.cfg.ignition_touch = true;
        eng.cfg.fire_trail = true;
        eng.cfg.car_rain = true;
        eng.cfg.ped_rain = true;
        eng.cfg.meteor = true;
        eng.cfg.low_grav_cars = true;
        eng.cfg.chain_explosions = true;
        eng.cfg.zombie_mode = true;
        assert!(eng.cfg.any_toggle_active());
        assert!(eng.needs_fiber());

        eng.stop_all_live("test");
        assert!(!eng.cfg.any_toggle_active());
        assert!(!eng.needs_fiber());
    }

    #[test]
    fn session_end_requires_sustained_missing_player_not_transient_miss() {
        let t0 = Instant::now();
        // Transient miss (0.1s) must NOT trigger stop_all.
        assert!(!should_stop_for_missing_player(Some(t0), t0 + Duration::from_millis(100), true));
        assert!(!should_stop_for_missing_player(Some(t0), t0 + Duration::from_millis(1900), true));
        // Sustained >= 2s miss triggers stop_all when active, not when idle.
        assert!(should_stop_for_missing_player(Some(t0), t0 + Duration::from_secs(2), true));
        assert!(!should_stop_for_missing_player(Some(t0), t0 + Duration::from_secs(5), false));
        assert!(!should_stop_for_missing_player(None, t0 + Duration::from_secs(5), true));
    }

    #[test]
    fn shot_trigger_fires_immediately_on_rising_edge_and_throttles_held() {
        let t0 = Instant::now();
        // Rising edge fires immediately even if last_trigger was just set.
        assert!(shot_triggered(true, false, Some(t0), t0, 0.2));
        // Held shot waits for cooldown.
        assert!(!shot_triggered(true, true, Some(t0), t0 + Duration::from_millis(100), 0.2));
        assert!(shot_triggered(true, true, Some(t0), t0 + Duration::from_millis(210), 0.2));
        // Not shooting never triggers.
        assert!(!shot_triggered(false, false, None, t0, 0.2));
    }

    #[test]
    fn managed_array_parser_reads_count_at_0x10_and_handles_at_0x28() {
        // GTA VI managed array layout: q[0]=type, q[1]=0, q[2]=count (+0x10),
        // q[3]=cap, q[4]=elem_type, q[5..]=16-byte entity pairs (+0x28 + i*16).
        let base: usize = 0x1000_0000;
        let words: [u64; 11] = [
            0xDEAD_BEEF, // +0x00 type
            0,           // +0x08 reserved (was wrongly read as count before!)
            3,           // +0x10 count
            16,          // +0x18 capacity
            1,           // +0x20 elem_type
            0x11, 0x22,  // +0x28 entity 0
            0x33, 0x44,  // +0x38 entity 1
            0x11, 0x22,  // +0x48 duplicate of entity 0 (deduped)
        ];
        let parsed = n::parse_managed_array(base, 32, |addr| {
            let idx = (addr.checked_sub(base)?) / 8;
            words.get(idx).copied()
        });
        assert_eq!(parsed, vec![[0x11, 0x22], [0x33, 0x44]]);
    }

    #[test]
    fn cam_dir_from_rad_cardinal_and_pitch() {
        use std::f32::consts::{FRAC_PI_2, FRAC_PI_6, PI};
        let approx = |a: Vec3, b: Vec3| {
            (a[0] - b[0]).abs() < 1e-4 && (a[1] - b[1]).abs() < 1e-4 && (a[2] - b[2]).abs() < 1e-4
        };
        assert!(approx(n::cam_dir_from_rad([0.0, 0.0, 0.0]), [0.0, 1.0, 0.0]));
        assert!(approx(n::cam_dir_from_rad([0.0, 0.0, FRAC_PI_2]), [-1.0, 0.0, 0.0]));
        assert!(approx(n::cam_dir_from_rad([0.0, 0.0, PI]), [0.0, -1.0, 0.0]));
        assert!(approx(n::cam_dir_from_rad([0.0, 0.0, -FRAC_PI_2]), [1.0, 0.0, 0.0]));
        assert!(approx(
            n::cam_dir_from_rad([FRAC_PI_6, 0.0, 0.0]),
            [0.0, FRAC_PI_6.cos(), 0.5]
        ));
    }

    #[test]
    fn dir_to_rot_rad_roundtrips_and_converts_to_degrees_for_logs() {
        for (pitch_deg, yaw_deg) in [(0.0f32, 0.0f32), (20.0, 90.0), (-15.0, -135.0), (45.0, 170.0)] {
            let rot_in = [pitch_deg.to_radians(), 0.0, yaw_deg.to_radians()];
            let dir = n::cam_dir_from_rad(rot_in);
            let rot_out = n::dir_to_rot_rad(dir);
            assert!((rot_out[0] - rot_in[0]).abs() < 1e-4, "pitch mismatch");
            assert!((rot_out[2] - rot_in[2]).abs() < 1e-4, "yaw mismatch");
            let deg = n::rot_rad_to_deg(rot_out);
            assert!((deg[0] - pitch_deg).abs() < 1e-3);
            assert!((deg[2] - yaw_deg).abs() < 1e-3);
        }
    }

    #[test]
    fn compute_launch_ray_aims_from_muzzle_to_crosshair_with_clearance() {
        // Muzzle is 1 m right of player; crosshair hits a target 20 m straight ahead on +Y.
        let muzzle = [1.0, 0.0, 1.4];
        let crosshair_hit = [0.0, 20.0, 1.4];
        let (pos, dir, rot_rad) = compute_launch_ray(muzzle, crosshair_hit, 5.5, 0.35, [0.0, 1.0, 0.0]);
        // Launch direction converges slightly left (-X) toward the crosshair hit point.
        assert!(dir[0] < -0.04 && dir[1] > 0.99 && dir[2].abs() < 1e-4);
        // Spawn position is 5.5 m ahead of the muzzle along launch_dir (+0.35 m lift).
        assert!((pos[0] - (muzzle[0] + dir[0] * 5.5)).abs() < 1e-4);
        assert!((pos[1] - (muzzle[1] + dir[1] * 5.5)).abs() < 1e-4);
        assert!((pos[2] - (muzzle[2] + 0.35)).abs() < 1e-4);
        // Rotation yaw is positive small radians (pointing slightly -X of +Y).
        assert!(rot_rad[2] > 0.04 && rot_rad[2] < 0.06);

        // Degenerate close hit (< 1.5 m from muzzle) safely falls back to camera forward dir.
        let (_, fb_dir, _) = compute_launch_ray(muzzle, [1.2, 0.2, 1.4], 5.5, 0.35, [-1.0, 0.0, 0.0]);
        assert!((fb_dir[0] - (-1.0)).abs() < 1e-4 && fb_dir[1].abs() < 1e-4);
    }

    #[test]
    fn rain_drop_point_respects_radius_height_and_angles() {
        let origin = [10.0, 20.0, 30.0];
        let at0 = rain_drop_point(origin, 40.0, 40.0, 0.0, 1.0);
        assert!((at0[0] - 50.0).abs() < 1e-4 && (at0[1] - 20.0).abs() < 1e-4 && (at0[2] - 70.0).abs() < 1e-4);
        let at90 = rain_drop_point(origin, 40.0, 20.0, std::f32::consts::FRAC_PI_2, 1.0);
        assert!((at90[0] - 10.0).abs() < 1e-4 && (at90[1] - 60.0).abs() < 1e-4 && (at90[2] - 50.0).abs() < 1e-4);
        let center = rain_drop_point(origin, 40.0, 40.0, 1.234, 0.0);
        assert_eq!(center, [10.0, 20.0, 70.0]);
        let clamped = rain_drop_point(origin, 40.0, 40.0, 0.0, 2.0);
        assert!((clamped[0] - 50.0).abs() < 1e-4, "radial fraction must clamp to 1");
    }

    #[test]
    fn spawn_moved_checks_reposition_tolerance() {
        let target = [0.0, 0.0, 40.0];
        assert!(!spawn_moved([0.2, 0.2, 40.0], target, SPAWN_REPOSITION_TOL));
        assert!(spawn_moved([1.0, 0.0, 40.0], target, SPAWN_REPOSITION_TOL));
    }

    #[test]
    fn classify_drop_readback_separates_falling_stuck_and_waiting_collision() {
        let from = 40.0;
        assert_eq!(classify_drop(false, from, None, 0.0, false), DropOutcome::Gone);
        assert_eq!(
            classify_drop(true, from, Some(from), 0.0, true),
            DropOutcome::StuckWaitingCollision
        );
        assert_eq!(
            classify_drop(true, from, Some(from - 1.0), 0.0, false),
            DropOutcome::Falling
        );
        assert_eq!(
            classify_drop(true, from, Some(from), 2.0, false),
            DropOutcome::Falling
        );
        assert_eq!(
            classify_drop(true, from, Some(from - 0.1), 0.1, false),
            DropOutcome::Stuck
        );
        assert_eq!(
            classify_drop(true, from, None, 0.0, false),
            DropOutcome::Stuck
        );
        // Dropped while collision is still streaming: still counted as falling.
        assert_eq!(
            classify_drop(true, from, Some(from - 2.0), 0.0, true),
            DropOutcome::Falling
        );
    }

    #[test]
    fn drop_tally_counts_spawns_outcomes_and_summary_fields() {
        let mut car = DropTally::default();
        assert!(!car.any());
        car.spawned += 1;
        car.record_outcome(DropOutcome::Falling);
        car.spawned += 2;
        car.record_outcome(DropOutcome::Stuck);
        car.record_outcome(DropOutcome::StuckWaitingCollision);
        car.record_outcome(DropOutcome::Gone);
        assert_eq!(
            car,
            DropTally {
                spawned: 3,
                falling: 1,
                stuck: 2,
                waiting: 1
            }
        );
        let mut ped = DropTally::default();
        ped.spawned = 1;
        ped.record_outcome(DropOutcome::Falling);
        let mut money = DropTally::default();
        money.spawned = 2;
        let line = format_drop_summary(2.0, car, ped, money);
        assert!(line.contains("window=2.0s"));
        assert!(line.contains("car_spawned=3 car_falling=1 car_stuck=2 car_waiting_collision=1"));
        assert!(line.contains("ped_spawned=1 ped_falling=1 ped_stuck=0 ped_waiting_collision=0"));
        assert!(line.contains("money_spawned=2 money_falling=0 money_stuck=0 money_waiting_collision=0"));
    }

    #[test]
    fn only_stalled_or_rising_vehicles_get_forward_assist_after_grace() {
        let start = Instant::now();
        let after = start + Duration::from_millis(400);
        let at = |z| Some([0.0, 0.0, z]);
        assert!(!needs_vehicle_assist(start, after, 40.0, at(40.0)));
        assert!(!needs_vehicle_assist(after, after, 40.0, None));
        assert!(!needs_vehicle_assist(after, after, 40.0, at(38.0)));
        assert!(needs_vehicle_assist(after, after, 40.0, at(40.0)));
        assert!(needs_vehicle_assist(after, after, 40.0, at(43.0)));
    }

    #[test]
    fn drop_line_reports_kind_result_and_readback() {
        assert_eq!(DropOutcome::Gone.label(), "gone");
        assert_eq!(DropOutcome::Falling.label(), "falling");
        assert_eq!(DropOutcome::Stuck.label(), "stuck");
        assert_eq!(
            DropOutcome::StuckWaitingCollision.label(),
            "stuck_waiting_collision"
        );
        let rb = DropReadback {
            model: 0x1234,
            assisted: true,
            unparked: false,
            frozen: false,
            has_physics: true,
            collision_disabled: false,
            parked: false,
            parked_unclaimed: false,
            grounded: false,
            ready_for_use: true,
            mission: true,
            in_air: true,
            visible: true,
        };
        let line = format_drop_line(
            DropKind::Car,
            DropOutcome::Falling,
            [0x12, 0x34],
            42.5,
            Some(40.25),
            12.0,
            false,
            rb,
        );
        assert!(line.contains("forward_assist=true unpark_requested=false model=0x1234"));
        assert!(line.starts_with("sandbox: drop kind=car result=falling "), "{line}");
        assert!(line.contains("handle=0000000000000012:0000000000000034"), "{line}");
        assert!(line.contains("from_z=42.50 z=40.25 dz=-2.25 speed=12.00 waiting_collision=false"), "{line}");
        assert!(
            line.contains(
                "frozen=false physics=true collision_disabled=false parked=false parked_unclaimed=false grounded=false ready=true mission=true in_air=true visible=true"
            ),
            "{line}"
        );
        let unread = format_drop_line(
            DropKind::Ped,
            DropOutcome::Gone,
            [0, 0],
            10.0,
            None,
            0.0,
            false,
            DropReadback::default(),
        );
        assert!(unread.contains("kind=ped result=gone"), "{unread}");
        assert!(unread.contains("z=unread dz=unread"), "{unread}");
        assert!(unread.contains("parked=false parked_unclaimed=false"), "{unread}");
    }

    #[test]
    fn stop_all_clears_drop_diagnostics_state() {
        let mut eng = Engine::new();
        let now = Instant::now();
        eng.record_drop_probe([7, 1], DropKind::Car, 0x1234, 40.0, now);
        assert!(eng.needs_fiber());
        assert!(eng.drop_summary_at.is_some());
        eng.stop_all_live("test");
        assert!(!eng.needs_fiber());
        assert!(eng.drop_probes.is_empty());
        assert!(eng.drop_summary.iter().all(|t| !t.any()));
        assert!(eng.drop_summary_at.is_none());
    }
}
