//! Single-flight teleport requests. All native calls run on the script fiber.
#![allow(unsafe_op_in_unsafe_fn)]
use crate::log;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::LibraryLoader::GetProcAddress;
use windows::core::s;

// Script native hashes (GTA VI build 1.0.2.1, natives-1794606036.json).
const NAT_PLAYER_PED_ID: u64 = 0x6471_F11F_F69D_8A77;
const NAT_DOES_ENTITY_EXIST: u64 = 0xD1F0_E988_2BD4_2914;
const NAT_IS_PED_IN_ANY_VEHICLE: u64 = 0xE2DA_35F4_6685_4298;
const NAT_GET_VEHICLE_PED_IS_USING: u64 = 0xE5D1_5782_9F6B_52FE;
const NAT_GET_ENTITY_COORDS: u64 = 0x6C66_0BB2_5792_A0F9;
const NAT_GET_OFFSET_FROM_ENTITY_IN_WORLD_COORDS: u64 = 0x4F1E_D7B7_E766_0CD7;
const NAT_GET_PLAYERS_LAST_VEHICLE: u64 = 0xF4F4_E615_D069_188D;
type NativeInitFn = unsafe extern "C-unwind" fn(u64);
type NativePush64Fn = unsafe extern "C-unwind" fn(u64);
type NativeCallFn = unsafe extern "C-unwind" fn() -> *mut u64;
type NativeExistsFn = unsafe extern "C-unwind" fn(u64) -> u8;

static NAT_INIT: AtomicUsize = AtomicUsize::new(0);
static NAT_PUSH: AtomicUsize = AtomicUsize::new(0);
static NAT_CALL: AtomicUsize = AtomicUsize::new(0);
static NAT_EXISTS: AtomicUsize = AtomicUsize::new(0);
pub(super) unsafe fn init(vh: HMODULE) {
    let init_fn = GetProcAddress(vh, s!("nativeInit"))
        .map(|f| f as usize)
        .unwrap_or(0);
    let push_fn = GetProcAddress(vh, s!("nativePush64"))
        .map(|f| f as usize)
        .unwrap_or(0);
    let call_fn = GetProcAddress(vh, s!("nativeCall"))
        .map(|f| f as usize)
        .unwrap_or(0);
    let exists_fn = GetProcAddress(vh, s!("nativeExists"))
        .map(|f| f as usize)
        .unwrap_or(0);
    if init_fn == 0 || push_fn == 0 || call_fn == 0 || exists_fn == 0 {
        log(
            "teleport: disabled (ViceHook missing nativeInit/nativePush64/nativeCall/nativeExists)",
        );
        return;
    }
    NAT_INIT.store(init_fn, Ordering::Release);
    NAT_PUSH.store(push_fn, Ordering::Release);
    NAT_CALL.store(call_fn, Ordering::Release);
    NAT_EXISTS.store(exists_fn, Ordering::Release);
}
unsafe fn native_exists(hash: u64) -> bool {
    #[cfg(test)]
    if mock::enabled() {
        return mock::exists(hash);
    }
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
    #[cfg(test)]
    if mock::enabled() {
        return mock::call(hash, args);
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
fn unpack_vec3(raw: [u64; 2]) -> [f32; 3] {
    [
        f32::from_bits(raw[0] as u32),
        f32::from_bits((raw[0] >> 32) as u32),
        f32::from_bits(raw[1] as u32),
    ]
}

unsafe fn entity_exists(ent: [u64; 2]) -> bool {
    ent != [0; 2] && call_native(NAT_DOES_ENTITY_EXIST, &ent).is_some_and(|r| r[0] as u8 != 0)
}
const ACTIVE: u64 = 0x3954A11BDFD4E440;
const WAYPOINT: u64 = 0x3C0878C4D64CF2F8;
const COLLISION: u64 = 0x9D5FCC36F5C8DF0E;
const FOCUS: u64 = 0x99BABF1DDA091077;
const CLEAR: u64 = 0x1B6C104179335083;
const GROUND: u64 = 0x9CE61954D5D63565;
const DRIVER: u64 = 0x8F49AC9944BF22DD;
const FREE: u64 = 0x355B131B1FAD3E4E;
const SEAT: u64 = 0x61E3F9C208A4F29D;
const MOVE: u64 = 0x53E25C7ADC65CCAE; // SET_ENTITY_COORDS_NO_OFFSET
const SNAP: u64 = 0xFE1F80AD8D9CCCDA;
type Entity = [u64; 2];
pub(super) type Pos = [f32; 3];
type Outcome<T> = Result<T, &'static str>;

#[derive(Debug, Clone, Copy)]
pub(super) enum Action {
    Waypoint,
    Last,
    Forward,
    Back,
    Save,
    Saved(Pos),
    Preset(&'static super::locations::Place),
}
#[derive(Default)]
struct Job {
    action: Option<Action>,
    previous: Option<Pos>,
    actor: Option<(Entity, Entity)>,
    from: Option<Pos>,
    to: Option<Pos>,
    read: Option<Pos>,
    path: &'static str,
    focused: bool,
    attempts: u16,
    captured: Option<Pos>,
}
static JOB: std::sync::LazyLock<Mutex<Job>> =
    std::sync::LazyLock::new(|| Mutex::new(Job::default()));
pub(super) fn take_capture() -> Option<Pos> {
    JOB.lock().unwrap().captured.take()
}
pub(super) fn describe(action: Action) -> String {
    if let Action::Preset(place) = action {
        let [x, y, z] = place.pos;
        format!(
            "location id={} name={:?} x={x} y={y} z={z} ground={}",
            place.id,
            place.name,
            z == 0.
        )
    } else {
        format!("action={action:?}")
    }
}
pub(super) fn request(action: Action) {
    let mut job = JOB.lock().unwrap();
    if NAT_EXISTS.load(Ordering::Acquire) == 0 {
        if matches!(action, Action::Preset(_)) {
            log(format!(
                "teleport {} result=unavailable from=- to=- path=queue readback=-",
                describe(action)
            ));
        } else {
            log(format!(
                "teleport action={action:?} from=- to=- path=queue result=unavailable readback=-"
            ));
        }
        return;
    }
    if job.action.is_some() || job.captured.is_some() {
        if matches!(action, Action::Preset(_)) {
            log(format!(
                "teleport {} result=busy from=- to=- path=queue readback=-",
                describe(action)
            ));
        } else {
            log(format!(
                "teleport action={action:?} from=- to=- path=queue result=busy readback=-"
            ));
        }
    } else {
        *job = Job {
            action: Some(action),
            previous: job.previous,
            path: "resolve",
            ..Job::default()
        };
    }
}
pub(super) fn valid(p: Pos) -> bool {
    p.iter().all(|v| v.is_finite() && v.abs() < 50000.) && p[2].abs() < 5000. && p != [0.; 3]
}
fn distance(a: Pos, b: Pos) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1]).hypot(a[2] - b[2])
}
unsafe fn invoke(hash: u64, args: &[u64]) -> Outcome<Entity> {
    call_native(hash, args).ok_or("native unavailable")
}
unsafe fn vector(hash: u64, args: &[u64]) -> Outcome<Pos> {
    let p = unpack_vec3(invoke(hash, args)?);
    valid(p).then_some(p).ok_or("invalid coords")
}
unsafe fn coords([a, b]: Entity) -> Outcome<Pos> {
    vector(NAT_GET_ENTITY_COORDS, &[a, b, 0])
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
    if !entity_exists(car) || invoke(DRIVER, &[car[0], car[1], u64::MAX])? != ped {
        return Err("not driver");
    }
    Ok((ped, car))
}
unsafe fn ground([x, y, z]: Pos) -> Outcome<Option<f32>> {
    #[cfg(test)]
    if mock::enabled() {
        return Ok(mock::floor());
    }
    #[repr(align(16))]
    struct Normal([f32; 4]);
    let mut normal = Normal([0.; 4]);
    for top in [z + 6., 100., 500., 1500.] {
        let mut height = f32::NAN;
        let ok = invoke(
            GROUND,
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
unsafe fn waypoint() -> Outcome<Pos> {
    if invoke(ACTIVE, &[])?[0] as u8 == 0 {
        return Err("no waypoint");
    }
    // VI exposes the active map pin directly, without a sprite lookup.
    let p = vector(WAYPOINT, &[])?;
    if p[0] == 0. && p[1] == 0. {
        return Err("invalid waypoint");
    }
    Ok(p)
}
impl Job {
    // False means yield to the game and retry next fiber tick.
    unsafe fn step(&mut self, action: Action) -> Outcome<bool> {
        let (ped, ent) = actor()?;
        if *self.actor.get_or_insert((ped, ent)) != (ped, ent) {
            return Err("actor changed");
        }
        let origin = coords(ent)?;
        self.from = Some(origin);
        let driving = ped != ent;
        let mut target = match action {
            Action::Save => {
                self.path = "capture";
                self.captured = Some(origin);
                return Ok(true);
            }
            Action::Waypoint => {
                self.path = if driving {
                    "waypoint/vehicle"
                } else {
                    "waypoint/ped"
                };
                let pin = waypoint()?;
                if self.to.is_some_and(|old| distance(old, pin) > 1.) {
                    return Err("pin changed");
                }
                pin
            }
            Action::Back => {
                self.path = "undo";
                self.previous.ok_or("no previous position")?
            }
            Action::Preset(place) => {
                self.path = if driving { "preset/vehicle" } else { "preset/ped" };
                place.pos
            }
            Action::Saved(p) => {
                self.path = "location";
                p
            }
            Action::Forward => {
                self.path = "forward";
                let p = vector(
                    NAT_GET_OFFSET_FROM_ENTITY_IN_WORLD_COORDS,
                    &[ent[0], ent[1], pack_xy(0., 5.), 0],
                )?;
                if (distance(p, origin) - 5.).abs() > 0.5 {
                    return Err("bad offset");
                }
                p
            }
            Action::Last => {
                self.path = "last";
                if driving {
                    return Err("already driving");
                }
                let car = invoke(NAT_GET_PLAYERS_LAST_VEHICLE, &[])?;
                if !entity_exists(car) {
                    return Err("no last vehicle");
                }
                self.to = Some(coords(car)?);
                let seat = [car[0], car[1], u64::MAX];
                if invoke(FREE, &seat)?[0] as u8 != 0 {
                    self.path = "last/driver";
                    if !native_exists(DRIVER) {
                        return Err("no seat readback");
                    }
                    invoke(SEAT, &[ped[0], ped[1], car[0], car[1], u64::MAX])?;
                    self.read = coords(ped).ok();
                    return (invoke(DRIVER, &seat)? == ped)
                        .then_some(true)
                        .ok_or("seat unconfirmed");
                }
                self.path = "last/beside";
                let p = vector(
                    NAT_GET_OFFSET_FROM_ENTITY_IN_WORLD_COORDS,
                    &[car[0], car[1], pack_xy(-3., 0.), 0],
                )?;
                if (distance(p, self.to.unwrap()) - 3.).abs() > 0.5 {
                    return Err("bad offset");
                }
                p
            }
        };
        if !valid(target) {
            return Err("invalid target");
        }
        self.to = Some(target);
        let [x, y, z] = target;
        let xy = pack_xy(x, y);
        let snap = matches!(action, Action::Waypoint | Action::Last)
            || matches!(action, Action::Preset(_)) && z == 0.;
        if !native_exists(MOVE) || driving && snap && !native_exists(SNAP) {
            return Err("missing placement native");
        }
        invoke(COLLISION, &[xy, fbits(z)])?;
        let floor = ground(target)?;
        let Some(floor) = floor else {
            if self.attempts >= 180 {
                return Err("ground timeout");
            }
            if !self.focused && self.attempts >= 3 && native_exists(CLEAR) && native_exists(FOCUS) {
                self.focused = true;
                invoke(FOCUS, &[xy, fbits(z), 0, 0])?;
            }
            self.attempts += 1;
            return Ok(false);
        };
        if snap {
            target[2] = floor + if driving { 1.5 } else { 1. };
        } else if target[2] < floor - 0.25 || target[2] > floor + 6. {
            return Err("unsafe elevation");
        }
        self.to = Some(target);
        invoke(MOVE, &[ent[0], ent[1], xy, fbits(target[2]), 0, 0, 1, 0])?;
        if driving && snap {
            invoke(SNAP, &[ent[0], ent[1], 0, 0, 0])?;
        }
        self.read = Some(coords(ent)?);
        if distance(self.read.unwrap(), target) > 2. {
            return Err("position unconfirmed");
        }
        Ok(true)
    }
}
pub(super) unsafe fn tick() {
    let mut job = JOB.lock().unwrap();
    let Some(action) = job.action else { return };
    let result = job.step(action);
    if result == Ok(false) {
        return;
    }
    if job.focused {
        let _ = invoke(CLEAR, &[]);
    }
    job.action = None;
    if result.is_ok() {
        if matches!(action, Action::Save) {
            return;
        } // UI logs once after persistence.
        job.previous = job.from;
    }
    let result_text = result.err().unwrap_or("ok");
    if matches!(action, Action::Preset(_)) {
        log(format!(
            "teleport {} result={result_text} from={:?} to={:?} path={} readback={:?}",
            describe(action),
            job.from,
            job.to,
            job.path,
            job.read
        ));
    } else {
        log(format!(
            "teleport action={action:?} from={:?} to={:?} path={} result={result_text} readback={:?}",
            job.from,
            job.to,
            job.path,
            job.read
        ));
    }
}

#[cfg(test)]
#[path = "tabs/teleport/mock.rs"]
mod mock;
