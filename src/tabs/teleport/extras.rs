//! Extra teleport actions: history-backed Back/Undo, Nearest Road and
//! Teleport Up. All native calls run on the ViceHook script fiber.
//! The live 1.0.2.1 handler for PATH::GET_CLOSEST_VEHICLE_NODE_WITH_HEADING
//! returned false for every city probe (its 5-cell layout matched VISE but
//! the node search produced none), so Nearest Road uses the pointer-free
//! approach per VISE (MIT) from its Luau example: PATH::IS_POINT_ON_ROAD +
//! PATH::GET_APPROX_HEIGHT_FOR_POINT ring search, then
//! PATH::_FIND_CLOSEST_NAVMESH_POINT fallback.
#![allow(unsafe_op_in_unsafe_fn)]
use crate::log;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::LibraryLoader::GetProcAddress;
use windows::core::s;

// Script native hashes (GTA VI build 1.0.2.1, natives-1794606036.json).
const NAT_PLAYER_PED_ID: u64 = 0x6471_F11F_F69D_8A77;
const NAT_DOES_ENTITY_EXIST: u64 = 0xD1F0_E988_2BD4_2914;
const NAT_IS_PED_IN_ANY_VEHICLE: u64 = 0xE2DA_35F4_6685_4298;
const NAT_GET_VEHICLE_PED_IS_USING: u64 = 0xE5D1_5782_9F6B_52FE;
const NAT_GET_ENTITY_COORDS: u64 = 0x6C66_0BB2_5792_A0F9;
const NAT_DRIVER: u64 = 0x8F49_AC99_44BF_22DD;
const NAT_MOVE: u64 = 0x53E2_5C7A_DC65_CCAE; // SET_ENTITY_COORDS_NO_OFFSET
const NAT_SNAP: u64 = 0xFE1F_80AD_8D9C_CCDA; // SET_VEHICLE_ON_GROUND_PROPERLY
const NAT_COLLISION: u64 = 0x9D5F_CC36_F5C8_DF0E;
const NAT_FOCUS: u64 = 0x99BA_BF1D_DA09_1077;
const NAT_CLEAR: u64 = 0x1B6C_1041_7933_5083;
const NAT_GROUND: u64 = 0x9CE6_1954_D5D6_3565;
const NAT_IS_POINT_ON_ROAD: u64 = 0x03AC_94F6_EDA4_0B54; // PATH::IS_POINT_ON_ROAD (2 cells)
const NAT_APPROX_HEIGHT: u64 = 0x1275_4704_D63D_B404; // PATH::GET_APPROX_HEIGHT_FOR_POINT (unpacked f32 cells)
const NAT_CLOSEST_NAVMESH_POINT: u64 = 0x46B2_A15A_F2D2_2DCF; // PATH::_FIND_CLOSEST_NAVMESH_POINT (value return)

type NativeInitFn = unsafe extern "C-unwind" fn(u64);
type NativePush64Fn = unsafe extern "C-unwind" fn(u64);
type NativeCallFn = unsafe extern "C-unwind" fn() -> *mut u64;
type NativeExistsFn = unsafe extern "C-unwind" fn(u64) -> u8;

static NAT_INIT: AtomicUsize = AtomicUsize::new(0);
static NAT_PUSH: AtomicUsize = AtomicUsize::new(0);
static NAT_CALL: AtomicUsize = AtomicUsize::new(0);
static NAT_EXISTS: AtomicUsize = AtomicUsize::new(0);
static INIT_DONE: AtomicBool = AtomicBool::new(false);
static SERVICE_OK: AtomicBool = AtomicBool::new(false);
static CAPS: AtomicUsize = AtomicUsize::new(0);

const CAP_BASE: usize = 1 << 0;
const CAP_PLACE: usize = 1 << 1;
const CAP_ROAD: usize = 1 << 2;
const CAP_UP: usize = 1 << 3;

pub(super) type Pos = [f32; 3];
type Entity = [u64; 2];
type Outcome<T> = Result<T, &'static str>;

const UP_LIFT: f32 = 50.0;
const HISTORY_HOLD_MS: u128 = 8_000;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum ExtraAction {
    Undo(Pos),
    NearestRoad,
    TeleportUp,
}

impl ExtraAction {
    pub(super) fn name(self) -> &'static str {
        match self {
            ExtraAction::Undo(_) => "undo",
            ExtraAction::NearestRoad => "nearest_road",
            ExtraAction::TeleportUp => "teleport_up",
        }
    }
    fn cap_mask(self) -> usize {
        match self {
            ExtraAction::Undo(_) => CAP_BASE | CAP_PLACE,
            ExtraAction::NearestRoad => CAP_BASE | CAP_PLACE | CAP_ROAD,
            ExtraAction::TeleportUp => CAP_BASE | CAP_UP,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum HistoryEvent {
    Push(Pos),
    Pop(Pos),
}

fn caps_ok(mask: usize) -> bool {
    if !INIT_DONE.load(Ordering::Acquire) {
        return true;
    }
    SERVICE_OK.load(Ordering::Acquire) && CAPS.load(Ordering::Acquire) & mask == mask
}

pub(super) fn capable(action: ExtraAction) -> bool {
    caps_ok(action.cap_mask())
}

pub(super) unsafe fn init(vh: HMODULE) {
    if INIT_DONE.swap(true, Ordering::AcqRel) {
        return;
    }
    let init_fn = GetProcAddress(vh, s!("nativeInit")).map(|f| f as usize).unwrap_or(0);
    let push_fn = GetProcAddress(vh, s!("nativePush64")).map(|f| f as usize).unwrap_or(0);
    let call_fn = GetProcAddress(vh, s!("nativeCall")).map(|f| f as usize).unwrap_or(0);
    let exists_fn = GetProcAddress(vh, s!("nativeExists")).map(|f| f as usize).unwrap_or(0);
    if init_fn == 0 || push_fn == 0 || call_fn == 0 || exists_fn == 0 {
        log("teleport: extras disabled (ViceHook missing nativeInit/nativePush64/nativeCall/nativeExists)");
        return;
    }
    NAT_INIT.store(init_fn, Ordering::Release);
    NAT_PUSH.store(push_fn, Ordering::Release);
    NAT_CALL.store(call_fn, Ordering::Release);
    NAT_EXISTS.store(exists_fn, Ordering::Release);
    let mut mask = 0usize;
    let mut add = |cap: usize, natives: &[u64]| {
        if natives.iter().all(|&h| native_exists(h)) {
            mask |= cap;
        }
    };
    add(
        CAP_BASE,
        &[
            NAT_PLAYER_PED_ID,
            NAT_DOES_ENTITY_EXIST,
            NAT_IS_PED_IN_ANY_VEHICLE,
            NAT_GET_VEHICLE_PED_IS_USING,
            NAT_GET_ENTITY_COORDS,
            NAT_DRIVER,
        ],
    );
    add(
        CAP_PLACE,
        &[NAT_MOVE, NAT_SNAP, NAT_COLLISION, NAT_GROUND],
    );
    add(
        CAP_ROAD,
        &[
            NAT_IS_POINT_ON_ROAD,
            NAT_APPROX_HEIGHT,
            NAT_CLOSEST_NAVMESH_POINT,
        ],
    );
    add(CAP_UP, &[NAT_MOVE]);
    CAPS.store(mask, Ordering::Release);
    SERVICE_OK.store(true, Ordering::Release);
    log(format!(
        "teleport: extras ready (base={} undo={} nearest_road={} teleport_up={})",
        mask & CAP_BASE != 0,
        caps_ok(CAP_BASE | CAP_PLACE),
        caps_ok(CAP_BASE | CAP_PLACE | CAP_ROAD),
        caps_ok(CAP_BASE | CAP_UP),
    ));
}

unsafe fn native_exists(hash: u64) -> bool {
    let f = NAT_EXISTS.load(Ordering::Acquire);
    if f == 0 {
        return false;
    }
    let exists: NativeExistsFn = core::mem::transmute(f);
    exists(hash) != 0
}

unsafe fn call_native(hash: u64, args: &[u64]) -> Option<[u64; 2]> {
    if !native_exists(hash) {
        return None;
    }
    let init_addr = NAT_INIT.load(Ordering::Acquire);
    let push_addr = NAT_PUSH.load(Ordering::Acquire);
    let call_addr = NAT_CALL.load(Ordering::Acquire);
    if init_addr == 0 || push_addr == 0 || call_addr == 0 {
        return None;
    }
    let init_fn: NativeInitFn = core::mem::transmute(init_addr);
    let push_fn: NativePush64Fn = core::mem::transmute(push_addr);
    let call_fn: NativeCallFn = core::mem::transmute(call_addr);
    init_fn(hash);
    for &a in args {
        push_fn(a);
    }
    let ret = call_fn();
    if ret.is_null() {
        return None;
    }
    Some([*ret, *ret.add(1)])
}

#[inline]
fn fbits(v: f32) -> u64 {
    v.to_bits() as u64
}

#[inline]
fn pack_xy(x: f32, y: f32) -> u64 {
    (x.to_bits() as u64) | ((y.to_bits() as u64) << 32)
}

#[inline]
fn unpack_vec3(raw: [u64; 2]) -> Pos {
    [
        f32::from_bits(raw[0] as u32),
        f32::from_bits((raw[0] >> 32) as u32),
        f32::from_bits(raw[1] as u32),
    ]
}

fn valid(p: Pos) -> bool {
    p.iter().all(|v| v.is_finite() && v.abs() < 50000.) && p[2].abs() < 5000. && p != [0.; 3]
}

fn distance(a: Pos, b: Pos) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1]).hypot(a[2] - b[2])
}

unsafe fn invoke(hash: u64, args: &[u64]) -> Outcome<Entity> {
    call_native(hash, args).ok_or("native unavailable")
}

unsafe fn entity_exists(ent: Entity) -> bool {
    ent != [0; 2] && call_native(NAT_DOES_ENTITY_EXIST, &ent).is_some_and(|r| r[0] as u8 != 0)
}

unsafe fn coords([a, b]: Entity) -> Outcome<Pos> {
    let p = unpack_vec3(invoke(NAT_GET_ENTITY_COORDS, &[a, b, 0])?);
    valid(p).then_some(p).ok_or("invalid coords")
}

unsafe fn actor() -> Outcome<(Entity, Entity)> {
    let ped = invoke(NAT_PLAYER_PED_ID, &[])?;
    if !entity_exists(ped) {
        return Err("no player");
    }
    let [a, b] = ped;
    if invoke(NAT_IS_PED_IN_ANY_VEHICLE, &[a, b, 0, 0, 0])?[0] as u8 == 0 {
        return Ok((ped, ped));
    }
    let car = invoke(NAT_GET_VEHICLE_PED_IS_USING, &[a, b, 0])?;
    if !entity_exists(car) || invoke(NAT_DRIVER, &[car[0], car[1], u64::MAX])? != ped {
        return Err("not driver");
    }
    Ok((ped, car))
}

unsafe fn actor_position() -> Option<Pos> {
    let (_, ent) = actor().ok()?;
    coords(ent).ok()
}

unsafe fn ground([x, y, z]: Pos) -> Outcome<Option<f32>> {
    #[repr(align(16))]
    struct Normal([f32; 4]);
    let mut normal = Normal([0.; 4]);
    for top in [z + 6., 100., 500., 1500.] {
        let mut height = f32::NAN;
        let ok = invoke(
            NAT_GROUND,
            &[
                pack_xy(x, y),
                fbits(top),
                (&raw mut height) as u64,
                (&raw mut normal.0) as u64,
            ],
        )?;
        if ok[0] as u8 != 0
            && height.is_finite()
            && height <= top
            && height > -500.
            && normal.0[2] > 0.5
        {
            return Ok(Some(height));
        }
    }
    Ok(None)
}

const ROAD_SEARCH_RADII: [f32; 10] = [3., 6., 10., 15., 22., 30., 40., 55., 75., 100.];
const ROAD_SEARCH_DIRS: usize = 8;

// Pointer-free road ring search: IS_POINT_ON_ROAD takes only the packed Vec3
// (2 cells); GET_APPROX_HEIGHT_FOR_POINT takes x and y as unpacked f32 cells.
unsafe fn nearest_road_point(pos: Pos) -> Outcome<(Pos, &'static str)> {
    for radius in ROAD_SEARCH_RADII {
        for i in 0..ROAD_SEARCH_DIRS {
            let angle = i as f32 * std::f32::consts::TAU / ROAD_SEARCH_DIRS as f32;
            let (sin, cos) = angle.sin_cos();
            let x = pos[0] + cos * radius;
            let y = pos[1] + sin * radius;
            let cz = call_native(NAT_APPROX_HEIGHT, &[fbits(x), fbits(y)])
                .map(|r| f32::from_bits(r[0] as u32))
                .filter(|z| z.is_finite() && *z > -100. && *z < 2000.)
                .unwrap_or(pos[2]);
            let on_road = call_native(NAT_IS_POINT_ON_ROAD, &[pack_xy(x, y), fbits(cz)])
                .is_some_and(|r| r[0] as u8 != 0);
            let target = [x, y, cz];
            if on_road && valid(target) {
                return Ok((target, "nearest_road/road"));
            }
        }
    }
    // Fallback: value-returning navmesh lookup (no raw Vector3* out-pointer).
    let nav = call_native(
        NAT_CLOSEST_NAVMESH_POINT,
        &[pack_xy(pos[0], pos[1]), fbits(pos[2]), fbits(120.0), 0],
    )
    .map(unpack_vec3)
    .filter(|p| {
        valid(*p) && (p[0].abs() > 0.01 || p[1].abs() > 0.01 || p[2].abs() > 0.01)
    });
    match nav {
        Some(point) => Ok((point, "nearest_road/navmesh")),
        None => Err("no road point found"),
    }
}

// --- Undo history capture for teleports requested through the existing service ---

struct Arm {
    before: Pos,
    started: std::time::Instant,
}

static ARM_REQUESTED: AtomicBool = AtomicBool::new(false);
static ARM: Mutex<Option<Arm>> = Mutex::new(None);

/// Called on the UI thread right before queueing a menu teleport. The next
/// fiber tick samples the pre-teleport position before the teleport job runs.
pub(super) fn arm_capture() {
    ARM_REQUESTED.store(true, Ordering::Release);
}

/// Runs on the fiber before the existing teleport service's tick.
pub(super) unsafe fn pre_tick() {
    if !ARM_REQUESTED.swap(false, Ordering::AcqRel) {
        return;
    }
    if !SERVICE_OK.load(Ordering::Acquire) {
        return;
    }
    let mut arm = ARM.lock().unwrap_or_else(|e| e.into_inner());
    if arm.is_some() {
        return; // a pending teleport is already being tracked
    }
    if let Some(before) = actor_position() {
        *arm = Some(Arm {
            before,
            started: std::time::Instant::now(),
        });
    }
}

// shortcut: history capture for teleports requested through the existing
// service detects the completed move by a >1 m position delta plus an 8 s
// arming timeout (the legacy service keeps its job state private); upgrade by
// adding a completion callback to src/teleport.rs if failures/moves need to
// be told apart exactly.
unsafe fn poll_capture() {
    let (before, started) = {
        let arm = ARM.lock().unwrap_or_else(|e| e.into_inner());
        let Some(arm) = arm.as_ref() else { return };
        (arm.before, arm.started)
    };
    let moved = actor_position().is_some_and(|p| distance(p, before) > 1.0);
    if moved {
        HISTORY_EVENTS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(HistoryEvent::Push(before));
        *ARM.lock().unwrap_or_else(|e| e.into_inner()) = None;
    } else if started.elapsed().as_millis() > HISTORY_HOLD_MS {
        *ARM.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

// --- Extra action job ---

static HISTORY_EVENTS: Mutex<Vec<HistoryEvent>> = Mutex::new(Vec::new());
pub(super) fn take_history_events() -> Vec<HistoryEvent> {
    std::mem::take(&mut *HISTORY_EVENTS.lock().unwrap_or_else(|e| e.into_inner()))
}
pub(super) fn clear_pending_history() {
    HISTORY_EVENTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
    *ARM.lock().unwrap_or_else(|e| e.into_inner()) = None;
    ARM_REQUESTED.store(false, Ordering::Release);
    // Drop a queued extra action so a reset cannot move the player afterward.
    let mut job = JOB.lock().unwrap_or_else(|e| e.into_inner());
    if job.action.is_some() {
        *job = Job::default();
    }
}

#[derive(Default)]
struct Job {
    action: Option<ExtraAction>,
    actor: Option<(Entity, Entity)>,
    from: Option<Pos>,
    to: Option<Pos>,
    read: Option<Pos>,
    path: &'static str,
    focused: bool,
    attempts: u16,
}

static JOB: std::sync::LazyLock<Mutex<Job>> = std::sync::LazyLock::new(|| Mutex::new(Job::default()));

pub(super) fn request(action: ExtraAction) {
    let name = action.name();
    if !SERVICE_OK.load(Ordering::Acquire) || !capable(action) {
        log(format!(
            "teleport: {name} from=- to=- path=queue result=unavailable readback=-"
        ));
        return;
    }
    let mut job = JOB.lock().unwrap_or_else(|e| e.into_inner());
    if job.action.is_some() {
        log(format!(
            "teleport: {name} from=- to=- path=queue result=busy readback=-"
        ));
        return;
    }
    *job = Job {
        action: Some(action),
        path: "resolve",
        ..Job::default()
    };
}

impl Job {
    // False means yield to the game and retry next fiber tick.
    unsafe fn step(&mut self, action: ExtraAction) -> Outcome<bool> {
        let (ped, ent) = actor()?;
        if *self.actor.get_or_insert((ped, ent)) != (ped, ent) {
            return Err("actor changed");
        }
        let origin = coords(ent)?;
        self.from = Some(origin);
        let driving = ped != ent;
        let mut target = match action {
            ExtraAction::Undo(p) => {
                self.path = "undo";
                p
            }
            ExtraAction::NearestRoad => {
                self.path = "nearest_road";
                if let Some(t) = self.to {
                    t
                } else {
                    let (node, path) = nearest_road_point(origin)?;
                    self.path = path;
                    node
                }
            }
            ExtraAction::TeleportUp => {
                self.path = "teleport_up";
                if !native_exists(NAT_MOVE) {
                    return Err("missing placement native");
                }
                let target = [origin[0], origin[1], origin[2] + UP_LIFT];
                if !valid(target) {
                    return Err("invalid target");
                }
                self.to = Some(target);
                invoke(
                    NAT_MOVE,
                    &[
                        ent[0],
                        ent[1],
                        pack_xy(target[0], target[1]),
                        fbits(target[2]),
                        0,
                        0,
                        1,
                        0,
                    ],
                )?;
                let read = coords(ent)?;
                self.read = Some(read);
                if distance(read, target) > 5.0 {
                    return Err("position unconfirmed");
                }
                return Ok(true);
            }
        };
        if !valid(target) {
            return Err("invalid target");
        }
        self.to = Some(target);
        let [x, y, z] = target;
        let xy = pack_xy(x, y);
        if !native_exists(NAT_MOVE) || driving && !native_exists(NAT_SNAP) {
            return Err("missing placement native");
        }
        invoke(NAT_COLLISION, &[xy, fbits(z)])?;
        let Some(floor) = ground(target)? else {
            if self.attempts >= 180 {
                return Err("ground timeout");
            }
            if !self.focused && self.attempts >= 3 && native_exists(NAT_CLEAR) && native_exists(NAT_FOCUS) {
                self.focused = true;
                invoke(NAT_FOCUS, &[xy, fbits(z), 0, 0])?;
            }
            self.attempts += 1;
            return Ok(false);
        };
        target[2] = floor + if driving { 1.5 } else { 1. };
        self.to = Some(target);
        invoke(
            NAT_MOVE,
            &[ent[0], ent[1], xy, fbits(target[2]), 0, 0, 1, 0],
        )?;
        if driving {
            invoke(NAT_SNAP, &[ent[0], ent[1], 0, 0, 0])?;
        }
        let read = coords(ent)?;
        self.read = Some(read);
        if distance(read, target) > 2.0 {
            return Err("position unconfirmed");
        }
        Ok(true)
    }
}

unsafe fn poll_job() {
    let mut job = JOB.lock().unwrap_or_else(|e| e.into_inner());
    let Some(action) = job.action else { return };
    let result = job.step(action);
    if result == Ok(false) {
        return;
    }
    if job.focused {
        let _ = invoke(NAT_CLEAR, &[]);
    }
    job.action = None;
    if result.is_ok() {
        match action {
            ExtraAction::Undo(target) => HISTORY_EVENTS
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(HistoryEvent::Pop(target)),
            ExtraAction::NearestRoad | ExtraAction::TeleportUp => {
                if let Some(from) = job.from {
                    HISTORY_EVENTS
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .push(HistoryEvent::Push(from));
                }
            }
        }
    }
    let result_text = result.err().unwrap_or("ok");
    log(format!(
        "teleport: {} from={:?} to={:?} path={} result={} readback={:?}",
        action.name(),
        job.from,
        job.to,
        job.path,
        result_text,
        job.read
    ));
    *job = Job::default();
}

pub(super) unsafe fn tick() {
    if !SERVICE_OK.load(Ordering::Acquire) {
        return;
    }
    poll_capture();
    poll_job();
}
