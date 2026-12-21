//! Clear Nearby Area row and the pure never-remove filter.
//!
//! Entity enumeration walks the two documented game pools (ped and vehicle)
//! because the nearby-array path is known to fault on this build. Each active
//! slot is converted to a script entity handle through the game's own tiny
//! converter `0x2a6520` (called by PLAYER_PED_ID / GET_PLAYERS_LAST_VEHICLE /
//! GET_PED_IN_VEHICLE_SEAT), whose first 16 file-image bytes are checked before
//! use. ViceHook invokes SET_ENTITY_AS_MISSION_ENTITY and DELETE_ENTITY.
//! The delete handler can clear its argument even on ownership failure.
//! Only DOES_ENTITY_EXIST on the original handle verifies removal.
//!
//! Static pool facts (build 1.0.2.1): globals `0xabb6918` (ped pool) and
//! `0xabbe8c8` (vehicle pool) hold a `0x38`-byte pool object; `+0x00` storage,
//! `+0x08` element size (`0x100`), `+0x0c` max count, `+0x10` active count,
//! `+0x28` per-slot flags array, `+0x30` index mask `0x1ffff`. A slot is active
//! when `(flags[index] & mask) == mask` and storage is non-null (the loop at
//! `0x31343e` checks `andn` against `pool+0x30` and reads the slot at
//! `storage + index * elem_size`).
use crate::log;
use std::time::{Duration, Instant};
use std::{
    collections::{HashMap, HashSet},
    ffi::c_void,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
};
use windows::{
    Win32::{
        Foundation::HMODULE,
        System::{LibraryLoader::GetProcAddress, Threading::GetCurrentProcess},
    },
    core::s,
};

pub(crate) type Entity = [u64; 2];
pub(crate) type Result<T> = std::result::Result<T, &'static str>;
type NativeFn0 = unsafe extern "C-unwind" fn(u64);
type NativeFn1 = unsafe extern "C-unwind" fn(u64);
type NativeCallFn = unsafe extern "C-unwind" fn() -> *const u64;
type NativeExistsFn = unsafe extern "C-unwind" fn(u64) -> u8;
type ConvertFn = unsafe extern "C-unwind" fn(*const c_void, *mut Entity, u32);

pub(crate) const RADII: [(&str, f32); 3] = [("25 m", 25.0), ("50 m", 50.0), ("100 m", 100.0)];
pub(crate) const RADIUS_CHOICES: [(&str, f32); 5] = [
    RADII[0],
    RADII[1],
    RADII[2],
    ("250 m", 250.),
    ("500 m", 500.),
];
pub(crate) const DEFAULT_RADIUS: usize = 1;

const RVA_CONVERT_ENTITY: usize = 0x002a6520;
// First 16 bytes of 0x2a6520 in the build 1.0.2.1 file image:
// push r14; push rsi; push rdi; push rbx; sub rsp,38h; vxorps xmm0,xmm0,xmm0; mov rsi,rdx
const PROLOGUE_CONVERT_ENTITY: [u8; 16] = [
    0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x38, 0xc5, 0xf8, 0x57, 0xc0, 0x48, 0x89, 0xd6,
];

const PED_POOL_RVA: usize = 0xabb6918;
const VEHICLE_POOL_RVA: usize = 0xabbe8c8;
const OFF_POOL_STORAGE: usize = 0x00;
const OFF_POOL_ELEM_SIZE: usize = 0x08;
const OFF_POOL_MAX_COUNT: usize = 0x0c;
const OFF_POOL_ACTIVE_COUNT: usize = 0x10;
const OFF_POOL_FLAGS: usize = 0x28;
const OFF_POOL_MASK: usize = 0x30;
const POOL_ELEM_SIZE_EXPECTED: usize = 0x100;
const POOL_INDEX_MASK_EXPECTED: u32 = 0x1ffff;
const POOL_MAX_COUNT_LIMIT: usize = 0x10000;

// ViceHook native IDs for PE 1794606036 (reference facts only).
pub(crate) const PLAYER: u64 = 0x6471F11FF69D8A77; // PLAYER_PED_ID()
pub(crate) const EXISTS: u64 = 0xD1F0E9882BD42914; // DOES_ENTITY_EXIST(entity)
pub(crate) const COORDS: u64 = 0x6C660BB25792A0F9; // GET_ENTITY_COORDS(entity, bool)
const POP_TYPE: u64 = 0x492847A4521D779D; // GET_ENTITY_POPULATION_TYPE(entity)
const MISSION_ENTITY: u64 = 0xB24B442EEC7E6F09; // IS_ENTITY_A_MISSION_ENTITY(entity)
pub(crate) const IS_PLAYER: u64 = 0x73934974EDACB3CB; // IS_PED_A_PLAYER(entity)
const VEHICLE_PED_USING: u64 = 0xE5D157829F6B52FE; // GET_VEHICLE_PED_IS_USING(entity, bool)
const PLAYERS_LAST_VEHICLE: u64 = 0xF4F4E615D069188D; // GET_PLAYERS_LAST_VEHICLE()
const MAX_PASSENGERS: u64 = 0xEA19D1F9563AA0E3; // GET_VEHICLE_MAX_NUMBER_OF_PASSENGERS(vehicle)
const PED_IN_SEAT: u64 = 0x8F49AC9944BF22DD; // GET_PED_IN_VEHICLE_SEAT(vehicle, int)
const SET_MISSION: u64 = 0xF7D1A79123E63D77; // 0x3c12f00(entity, bool, bool)
const DELETE_ENTITY: u64 = 0x42E65B68B32C7387; // 0x3c06ff0(&entity)
const DELETE_VEHICLE: u64 = 0x73B58F071DF56F62; // 0x4a80530 -> 0x4ab70f0
const DELETE_LIMIT: usize = 200;
// A live switch/clear tick must stay well below the engine's deferred-delete ring
// and frame budget. Never burst-delete a whole 500 m population in one tick.
const BATCH_MAX_ENTITIES: usize = 8;
const BATCH_TIME_BUDGET: Duration = Duration::from_millis(2);
const DEFERRED_TIMEOUT: Duration = Duration::from_secs(1);
const MAX_SWEEP_BATCHES: usize = 1024;
const NO_LONGER_NEEDED: u64 = 0xE9D4698BB68E2D07; // SET_ENTITY_AS_NO_LONGER_NEEDED(Any)
const REQUIRED_NATIVES: [u64; 14] = [
    PLAYER,
    EXISTS,
    COORDS,
    POP_TYPE,
    MISSION_ENTITY,
    IS_PLAYER,
    VEHICLE_PED_USING,
    PLAYERS_LAST_VEHICLE,
    MAX_PASSENGERS,
    PED_IN_SEAT,
    SET_MISSION,
    DELETE_ENTITY,
    DELETE_VEHICLE,
    NO_LONGER_NEEDED,
];

struct NativeApi {
    init: NativeFn0,
    push: NativeFn1,
    call: NativeCallFn,
    exists: NativeExistsFn,
}
static API: OnceLock<NativeApi> = OnceLock::new();
static BASE: AtomicUsize = AtomicUsize::new(0);
static SIZE: AtomicUsize = AtomicUsize::new(0);

#[link(name = "kernel32")]
unsafe extern "system" {
    fn ReadProcessMemory(
        process: *mut c_void,
        source: *const c_void,
        dest: *mut c_void,
        len: usize,
        read: *mut usize,
    ) -> i32;
}

pub(crate) fn read<const N: usize>(addr: usize) -> Option<[u8; N]> {
    if addr < 0x10000 || addr.checked_add(N).is_none() {
        return None;
    }
    let mut out = [0u8; N];
    let mut bytes = 0usize;
    (unsafe {
        ReadProcessMemory(
            GetCurrentProcess().0,
            addr as *const c_void,
            out.as_mut_ptr().cast(),
            N,
            &mut bytes,
        )
    } != 0
        && bytes == N)
        .then_some(out)
}

fn read_n(addr: usize, len: usize) -> Option<Vec<u8>> {
    if addr < 0x10000 || len == 0 || addr.checked_add(len).is_none() {
        return None;
    }
    let mut out = vec![0u8; len];
    let mut bytes = 0usize;
    (unsafe {
        ReadProcessMemory(
            GetCurrentProcess().0,
            addr as *const c_void,
            out.as_mut_ptr().cast(),
            len,
            &mut bytes,
        )
    } != 0
        && bytes == len)
        .then_some(out)
}

pub(crate) fn init(vh: HMODULE, base: usize, size: usize) {
    BASE.store(base, Ordering::Release);
    SIZE.store(size, Ordering::Release);
    unsafe {
        macro_rules! export {
            ($name:literal, $ty:ty) => {
                GetProcAddress(vh, s!($name)).map(|f| std::mem::transmute::<_, $ty>(f))
            };
        }
        let (Some(init), Some(push), Some(call), Some(exists)) = (
            export!("nativeInit", NativeFn0),
            export!("nativePush64", NativeFn1),
            export!("nativeCall", NativeCallFn),
            export!("nativeExists", NativeExistsFn),
        ) else {
            log("world clear: native exports unavailable");
            return;
        };
        let _ = API.set(NativeApi {
            init,
            push,
            call,
            exists,
        });
    }
}

fn api() -> Option<&'static NativeApi> {
    API.get()
}

pub(crate) fn has(hash: u64) -> bool {
    api().is_some_and(|a| unsafe { (a.exists)(hash) != 0 })
}

pub(crate) fn call(hash: u64, args: &[u64]) -> Result<Entity> {
    let Some(a) = api() else {
        return Err("native exports unavailable");
    };
    if !has(hash) {
        return Err("missing native");
    }
    unsafe {
        (a.init)(hash);
        for arg in args {
            (a.push)(*arg);
        }
        let p = (a.call)();
        if p.is_null() {
            return Err("null return slot");
        }
        Ok([p.read_unaligned(), p.add(1).read_unaligned()])
    }
}

pub(crate) fn yes(hash: u64, args: &[u64]) -> Result<bool> {
    Ok(call(hash, args)?[0] as u32 != 0)
}

fn scalar(x: u64) -> f32 {
    f32::from_bits(x as u32)
}

fn decode_coords(a: u64, b: u64) -> [f32; 3] {
    [scalar(a), scalar(a >> 32), scalar(b)]
}

pub(crate) fn coords_of(entity: Entity) -> Result<[f32; 3]> {
    let [a, b] = call(COORDS, &[entity[0], entity[1], 0])?;
    let pos = decode_coords(a, b);
    if pos.iter().any(|x| !x.is_finite() || x.abs() > 30000.) {
        return Err("invalid entity coords");
    }
    Ok(pos)
}

// PE 1794606036 .text starts at RVA 0x1000, raw offset 0x400.
// Check the on-disk image once. The loaded copy can be instrumented.
pub(super) fn file_matches(base: usize, rva: usize, expected: &[u8]) -> bool {
    use std::{
        io::{Read, Seek, SeekFrom},
        os::windows::ffi::OsStringExt,
    };
    use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
    let mut path = [0u16; 4096];
    let len = unsafe { GetModuleFileNameW(Some(HMODULE(base as _)), &mut path) } as usize;
    if len == 0 || len >= path.len() {
        return false;
    }
    let Ok(mut file) = std::fs::File::open(std::ffi::OsString::from_wide(&path[..len])) else {
        return false;
    };
    let mut buf = vec![0; expected.len()];
    file.seek(SeekFrom::Start((rva - 0xc00) as u64)).is_ok()
        && file.read_exact(&mut buf).is_ok()
        && buf == expected
}

const RESOLVE: usize = 0x350170;
fn converter_ready(base: usize, size: usize) -> bool {
    static CHECKED: OnceLock<bool> = OnceLock::new();
    base >= 0x10000
        && size >= RESOLVE + 16
        && *CHECKED.get_or_init(|| {
            file_matches(base, RVA_CONVERT_ENTITY, &PROLOGUE_CONVERT_ENTITY)
                && file_matches(
                    base,
                    RESOLVE,
                    &[
                        0x56, 0x48, 0x83, 0xec, 0x20, 0xe8, 0x56, 0x71, 0x0e, 0x00, 0x48, 0x85,
                        0xc0, 0x74, 0x1e, 0x48,
                    ],
                )
        })
}

pub(crate) fn available() -> bool {
    let Some(_) = api() else {
        return false;
    };
    let base = BASE.load(Ordering::Acquire);
    let size = SIZE.load(Ordering::Acquire);
    converter_ready(base, size) && REQUIRED_NATIVES.iter().all(|&hash| has(hash))
}

/// Read-only pool walker shared with the World ESP overlay: checks the native
/// exports and converter prologue, then returns converted handles for active
/// slots. Callers still verify each handle with DOES_ENTITY_EXIST/coords.
pub(crate) fn pool_ready() -> bool {
    api().is_some()
        && converter_ready(
            BASE.load(Ordering::Acquire),
            SIZE.load(Ordering::Acquire),
        )
}

pub(crate) fn pool_handles(kind: Kind) -> Result<Vec<Entity>> {
    let rva = match kind {
        Kind::Ped => PED_POOL_RVA,
        Kind::Vehicle => VEHICLE_POOL_RVA,
    };
    let pool = read_pool(rva)?;
    let active = active_slot_indices(&pool)?;
    let mut out = Vec::with_capacity(active.len());
    for index in active {
        let Some(slot) = index
            .checked_mul(pool.elem_size)
            .and_then(|off| pool.storage.checked_add(off))
        else {
            return Err("pool slot address overflow");
        };
        if let Some(entity) = convert_entity(slot) {
            out.push(entity);
        }
    }
    Ok(out)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct EntityId(pub u64, pub u64);

impl EntityId {
    pub(crate) fn from_entity(entity: Entity) -> Self {
        Self(entity[0], entity[1])
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Ped,
    Vehicle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OccupantClass {
    Ambient,
    Guard,
    Player,
    Mission,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Occupant {
    pub id: EntityId,
    pub class: OccupantClass,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Descriptor {
    pub id: EntityId,
    pub kind: Kind,
    pub pos: [f32; 3],
    pub pop_type: u32,
    pub is_player: bool,
    pub is_guard: bool,
    pub is_mission: bool,
    pub protected_vehicle: bool,
    pub in_vehicle: Option<EntityId>,
    pub occupants: Vec<Occupant>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Selection {
    pub peds: Vec<EntityId>,
    pub vehicles: Vec<EntityId>,
    pub skipped_mission: usize,
    pub skipped_guard: usize,
}

pub(crate) fn is_ambient_population(pop_type: u32) -> bool {
    // Internal population types used by the ownership handler at 0x1852bb0.
    // Types 6 (permanent) and 7 (mission)
    // and unknown/tool/replay types stay untouched.
    matches!(pop_type, 2..=5)
}

pub(crate) fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    (dx * dx + dy * dy + dz * dz).sqrt()
}

/// Pure selection over entity descriptors. A descriptor is ambient only when
/// it is not the player/guard/mission-flagged, has an ambient population type,
/// and (for vehicles) is not the player's current/last vehicle and has only
/// ambient occupants which are themselves selected for ped removal. Peds inside
/// a vehicle which is not selected are also skipped.
pub(crate) fn select_removals(
    origin: [f32; 3],
    radius: f32,
    descriptors: &[Descriptor],
) -> Selection {
    if !radius.is_finite() || radius <= 0.0 {
        return Selection::default();
    }
    let in_radius: Vec<&Descriptor> = descriptors
        .iter()
        .filter(|d| {
            let dist = distance(origin, d.pos);
            dist.is_finite() && dist <= radius
        })
        .collect();
    let mut ped_desc: HashMap<EntityId, &Descriptor> = HashMap::new();
    let mut veh_desc: HashMap<EntityId, &Descriptor> = HashMap::new();
    for &d in &in_radius {
        match d.kind {
            Kind::Ped => {
                ped_desc.entry(d.id).or_insert(d);
            }
            Kind::Vehicle => {
                veh_desc.entry(d.id).or_insert(d);
            }
        }
    }
    let mut ped_ok: HashSet<EntityId> = HashSet::new();
    let mut veh_ok: HashSet<EntityId> = HashSet::new();
    for &d in &in_radius {
        let ambient =
            !d.is_player && !d.is_guard && !d.is_mission && is_ambient_population(d.pop_type);
        match d.kind {
            Kind::Ped => {
                if ambient {
                    ped_ok.insert(d.id);
                }
            }
            Kind::Vehicle => {
                if !d.protected_vehicle
                    && !d.is_mission
                    && is_ambient_population(d.pop_type)
                    && d.occupants
                        .iter()
                        .all(|o| o.class == OccupantClass::Ambient)
                {
                    veh_ok.insert(d.id);
                }
            }
        }
    }
    loop {
        let ped_next: HashSet<EntityId> = ped_ok
            .iter()
            .copied()
            .filter(|id| {
                let Some(d) = ped_desc.get(id) else {
                    return false;
                };
                match d.in_vehicle {
                    None => true,
                    Some(vehicle) => veh_ok.contains(&vehicle),
                }
            })
            .collect();
        let veh_next: HashSet<EntityId> = veh_ok
            .iter()
            .copied()
            .filter(|id| {
                let Some(d) = veh_desc.get(id) else {
                    return false;
                };
                d.occupants
                    .iter()
                    .all(|o| o.class == OccupantClass::Ambient && ped_next.contains(&o.id))
            })
            .collect();
        if ped_next == ped_ok && veh_next == veh_ok {
            break;
        }
        ped_ok = ped_next;
        veh_ok = veh_next;
    }
    let peds = in_radius
        .iter()
        .filter(|d| d.kind == Kind::Ped && ped_ok.contains(&d.id))
        .map(|d| d.id)
        .collect();
    let vehicles = in_radius
        .iter()
        .filter(|d| d.kind == Kind::Vehicle && veh_ok.contains(&d.id))
        .map(|d| d.id)
        .collect();
    let mut skipped_mission = 0usize;
    let mut skipped_guard = 0usize;
    for &d in &in_radius {
        if d.kind == Kind::Ped && d.is_guard && !d.is_player {
            skipped_guard += 1;
        }
        if d.is_mission || !is_ambient_population(d.pop_type) {
            if d.kind == Kind::Ped && (d.is_player || d.is_guard) {
                continue;
            }
            if d.kind == Kind::Vehicle && d.protected_vehicle {
                continue;
            }
            skipped_mission += 1;
        }
    }
    Selection {
        peds,
        vehicles,
        skipped_mission,
        skipped_guard,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Filter {
    Vehicles,
    Foot,
    All,
}

impl Selection {
    // Use both seat and ped reports, just like apply_removals. A seat can
    // still report an occupant when the ped reports no current vehicle.
    pub(crate) fn restrict(&mut self, filter: Filter, descriptors: &[Descriptor]) {
        if filter == Filter::All {
            return;
        }
        let vehicles: HashSet<_> = self.vehicles.iter().copied().collect();
        let mut riding = HashMap::new();
        let mut record = |ped, car| {
            // Conflicting vehicle reports must block both groups.
            riding.entry(ped).and_modify(|owner| {
                if *owner != Some(car) {
                    *owner = None;
                }
            }).or_insert(Some(car));
        };
        for d in descriptors {
            if let Some(car) = d.in_vehicle {
                record(d.id, car);
            }
            for occupant in &d.occupants {
                record(occupant.id, d.id);
            }
        }
        self.peds.retain(|id| match (filter, riding.get(id)) {
            (Filter::Foot, None) => true,
            (Filter::Vehicles, Some(Some(car))) => vehicles.contains(car),
            _ => false,
        });
        if filter == Filter::Foot {
            self.vehicles.clear();
        }
    }
}

struct Pool {
    storage: usize,
    elem_size: usize,
    max_count: usize,
    active_count: usize,
    flags: usize,
    mask: u32,
}

fn read_pool(rva: usize) -> Result<Pool> {
    let base = BASE.load(Ordering::Acquire);
    let size = SIZE.load(Ordering::Acquire);
    if base < 0x10000 || rva.checked_add(8).is_none_or(|end| end > size) {
        return Err("pool global outside image");
    }
    let pool = read::<8>(base + rva)
        .map(usize::from_le_bytes)
        .ok_or("pool pointer unreadable")?;
    if pool < 0x10000 || pool % 8 != 0 {
        return Err("bad pool pointer");
    }
    let storage = read::<8>(pool + OFF_POOL_STORAGE)
        .map(usize::from_le_bytes)
        .ok_or("pool storage unreadable")?;
    let elem_size = read::<4>(pool + OFF_POOL_ELEM_SIZE)
        .map(u32::from_le_bytes)
        .ok_or("pool elem_size unreadable")? as usize;
    let max_count = read::<4>(pool + OFF_POOL_MAX_COUNT)
        .map(u32::from_le_bytes)
        .ok_or("pool max_count unreadable")? as usize;
    let active_count = read::<4>(pool + OFF_POOL_ACTIVE_COUNT)
        .map(u32::from_le_bytes)
        .ok_or("pool active_count unreadable")? as usize;
    let flags = read::<8>(pool + OFF_POOL_FLAGS)
        .map(usize::from_le_bytes)
        .ok_or("pool flags unreadable")?;
    let mask = read::<4>(pool + OFF_POOL_MASK)
        .map(u32::from_le_bytes)
        .ok_or("pool mask unreadable")?;
    if storage < 0x10000
        || flags < 0x10000
        || elem_size != POOL_ELEM_SIZE_EXPECTED
        || max_count == 0
        || max_count > POOL_MAX_COUNT_LIMIT
        || active_count > max_count
        || mask != POOL_INDEX_MASK_EXPECTED
    {
        return Err("unexpected pool layout");
    }
    Ok(Pool {
        storage,
        elem_size,
        max_count,
        active_count,
        flags,
        mask,
    })
}

fn active_slot_indices(pool: &Pool) -> Result<Vec<usize>> {
    let len = pool
        .max_count
        .checked_mul(4)
        .ok_or("pool flags size overflow")?;
    let bytes = read_n(pool.flags, len).ok_or("pool flags unreadable")?;
    let mut indices = Vec::with_capacity(pool.active_count.min(pool.max_count));
    for (index, word) in bytes.chunks_exact(4).enumerate() {
        let word = u32::from_le_bytes([word[0], word[1], word[2], word[3]]);
        if (word & pool.mask) == pool.mask {
            indices.push(index);
        }
    }
    Ok(indices)
}

/// Script fiber only. Reuse the pool walker's file-checked resolver for
/// readback. Never retain the result across native calls or frames.
pub(crate) fn vehicle_gravity_state(entity: Entity) -> Option<(bool, bool)> {
    let base = BASE.load(Ordering::Acquire);
    let size = SIZE.load(Ordering::Acquire);
    if size < 0xabbe008 || !converter_ready(base, size) || entity[0] == 0 {
        return None;
    }
    let resolve: unsafe extern "C-unwind" fn(*const Entity) -> usize =
        unsafe { std::mem::transmute(base + RESOLVE) };
    let car = unsafe { resolve(&entity) };
    if car == 0 {
        return None;
    }
    let ptr = |at| usize::from_le_bytes(read(at).unwrap_or_default());
    // SET_ENTITY_HAS_GRAVITY, RVA 0x3c277dc, stores the inverted bit.
    let body = ptr(car.checked_add(0x38)?);
    let enabled = read::<1>(body.checked_add(0x18)?)?[0] & 0x40 == 0;
    // SET_VEHICLE_GRAVITY uses lookup 0x4db7a10 then stores the model's
    // gravity acceleration at component +0x448 (RVA 0x11d95c8).
    let id = u32::from_le_bytes(read(car.checked_add(0x9c)?)?);
    if id & 0x3e0000 != 0x40000 {
        return None;
    }
    let width = u32::from_le_bytes(read(base + 0xabbdfe4)?) as usize;
    let table = ptr(base + 0xabbdff0);
    let pool = ptr(base + 0xabbe000);
    if width == 0 || table == 0 || pool == 0 {
        return None;
    }
    let index = (id as usize & 0x1ffff).checked_mul(width)?.checked_add(1)?;
    let slot = u16::from_le_bytes(read(table.checked_add(index.checked_mul(2)?)?)?);
    let start = ptr(pool.checked_add(0x10)?);
    let stride = ptr(pool.checked_add(0x18)?);
    if slot == u16::MAX || start == 0 || stride < 0x44c {
        return None;
    }
    let component = start.checked_add(stride.checked_mul(slot as usize)?)?;
    if ptr(component.checked_add(8)?) & !15 != car {
        return None;
    }
    let gravity = f32::from_le_bytes(read(component.checked_add(0x448)?)?);
    gravity.is_finite().then_some((enabled, gravity != 0.0))
}

fn convert_entity(slot: usize) -> Option<Entity> {
    let base = BASE.load(Ordering::Acquire);
    let size = SIZE.load(Ordering::Acquire);
    if !converter_ready(base, size) {
        return None;
    }
    let convert: ConvertFn = unsafe { std::mem::transmute(base + RVA_CONVERT_ENTITY) };
    let mut out: Entity = [0; 2];
    unsafe {
        convert(slot as *const c_void, &mut out, 2);
    }
    if out[0] == 0 {
        return None;
    }
    // Same resolver as GET_ENTITY_COORDS and DELETE_ENTITY. Never act on
    // a handle that aliases another slot.
    let resolve: unsafe extern "C-unwind" fn(*const Entity) -> usize =
        unsafe { std::mem::transmute(base + RESOLVE) };
    (unsafe { resolve(&out) } == slot).then_some(out)
}

fn player() -> Result<Entity> {
    let player = call(PLAYER, &[])?;
    if player == [0; 2] || !yes(EXISTS, &player)? {
        return Err("no player");
    }
    Ok(player)
}

fn pop_type(entity: Entity) -> Result<u32> {
    Ok(internal_population(call(POP_TYPE, &entity)?[0] as u32))
}

// 0x3c2fd10 extracts the nibble but then tail-calls 0x3c2fd60.
// Table at 0x6536c64 maps internal 1..=8 to [1,3,4,5,6,7,8,9].
pub(crate) fn internal_population(native: u32) -> u32 {
    match native {
        1 => 1,
        3..=9 => native - 1,
        _ => 0,
    }
}

fn classify_occupant(
    occupant: Entity,
    player_id: EntityId,
    guards: &HashSet<EntityId>,
) -> Result<OccupantClass> {
    let id = EntityId::from_entity(occupant);
    if !yes(EXISTS, &occupant)? {
        return Ok(OccupantClass::Unknown);
    }
    if guards.contains(&id) {
        return Ok(OccupantClass::Guard);
    }
    if id == player_id || yes(IS_PLAYER, &occupant)? {
        return Ok(OccupantClass::Player);
    }
    if yes(MISSION_ENTITY, &[occupant[0], occupant[1]])? {
        return Ok(OccupantClass::Mission);
    }
    if is_ambient_population(pop_type(occupant)?) {
        Ok(OccupantClass::Ambient)
    } else {
        Ok(OccupantClass::Unknown)
    }
}

fn vehicle_occupants(
    vehicle: Entity,
    player_id: EntityId,
    guards: &HashSet<EntityId>,
) -> Result<Vec<Occupant>> {
    let max = call(MAX_PASSENGERS, &[vehicle[0], vehicle[1]])?[0] as i32;
    let max = max.clamp(0, 15);
    let mut out = Vec::new();
    for seat in -1..=max - 1 {
        let result = call(PED_IN_SEAT, &[vehicle[0], vehicle[1], (seat as i64) as u64])?;
        if result == [0; 2] {
            continue;
        }
        let id = EntityId::from_entity(result);
        let class = classify_occupant(result, player_id, guards)?;
        out.push(Occupant { id, class });
    }
    Ok(out)
}

#[derive(Default)]
struct CollectCtx {
    origin: [f32; 3],
    radius: f32,
    player_id: EntityId,
    guards: HashSet<EntityId>,
    protected_vehicles: HashSet<EntityId>,
    check_all_seats: bool,
}

#[derive(Default)]
struct PoolAudit {
    invalid: usize,
    flags: HashMap<EntityId, usize>,
}

fn collect_pool(
    rva: usize,
    kind: Kind,
    ctx: &CollectCtx,
    audit: &mut PoolAudit,
) -> Result<Vec<Descriptor>> {
    let pool = read_pool(rva)?;
    let active = active_slot_indices(&pool)?;
    let mut out = Vec::new();
    for index in active {
        let Some(slot) = index
            .checked_mul(pool.elem_size)
            .and_then(|off| pool.storage.checked_add(off))
        else {
            return Err("pool slot address overflow");
        };
        let Some(entity) = convert_entity(slot) else {
            audit.invalid += 1;
            continue;
        };
        if !yes(EXISTS, &entity)? {
            audit.invalid += 1;
            continue;
        }
        let Ok(pos) = coords_of(entity) else {
            continue;
        };
        let dist = distance(ctx.origin, pos);
        if !dist.is_finite() || dist > ctx.radius {
            continue;
        }
        let id = EntityId::from_entity(entity);
        audit.flags.insert(id, pool.flags + index * 4);
        let is_guard = ctx.guards.contains(&id);
        let is_mission = yes(MISSION_ENTITY, &[entity[0], entity[1]])?;
        let pop = pop_type(entity)?;
        let descriptor = match kind {
            Kind::Ped => {
                let is_player = id == ctx.player_id || yes(IS_PLAYER, &entity)?;
                let vehicle = call(VEHICLE_PED_USING, &[entity[0], entity[1], 0])?;
                let in_vehicle = (vehicle != [0; 2]).then(|| EntityId::from_entity(vehicle));
                Descriptor {
                    id,
                    kind,
                    pos,
                    pop_type: pop,
                    is_player,
                    is_guard,
                    is_mission,
                    protected_vehicle: false,
                    in_vehicle,
                    occupants: Vec::new(),
                }
            }
            Kind::Vehicle => {
                let protected_vehicle = ctx.protected_vehicles.contains(&id);
                // Switch clears must also exclude seat-only occupants of kept vehicles.
                let occupants = if !ctx.check_all_seats
                    && (protected_vehicle || is_mission || !is_ambient_population(pop))
                {
                    Vec::new()
                } else {
                    vehicle_occupants(entity, ctx.player_id, &ctx.guards)?
                };
                Descriptor {
                    id,
                    kind,
                    pos,
                    pop_type: pop,
                    is_player: false,
                    is_guard: false,
                    is_mission,
                    protected_vehicle,
                    in_vehicle: None,
                    occupants,
                }
            }
        };
        out.push(descriptor);
    }
    Ok(out)
}

fn release(entity: Entity) {
    let mut survivor = entity;
    let _ = call(NO_LONGER_NEEDED, &[std::ptr::addr_of_mut!(survivor) as u64]);
}

#[derive(Clone, Copy)]
struct VehicleSample {
    handle: Entity,
    pop: u32,
    occupants: usize,
    mission: bool,
    claimed: Option<bool>,
}

impl VehicleSample {
    fn failure(self, step: &str) -> String {
        format!(
            "vehicle_sample=pop:{} occupants={} mission={} claimed={:?} step={step}",
            self.pop, self.occupants, self.mission, self.claimed
        )
    }
}

// Both DELETE_ENTITY's vehicle branch and DELETE_VEHICLE call 0x1d291e0.
// It verifies script ownership and queues a pool reference at 0x9ea7e0.
// Keep ownership until a later fiber tick confirms removal or times out.
struct Batch {
    start: Instant,
    pending: Vec<VehicleSample>,
    sample: Option<String>,
    summary: Option<Summary>,
}
static BATCHES: Mutex<Vec<Batch>> = Mutex::new(Vec::new());

fn request_delete(entity: Entity, vehicle: Option<&mut VehicleSample>) -> Result<bool> {
    let [a, b] = entity;
    if !yes(EXISTS, &entity)? {
        return Err("missing_before");
    }
    if yes(MISSION_ENTITY, &entity)? {
        return Err("already_mission");
    }
    call(SET_MISSION, &[a, b, 1, 1]).map_err(|_| "set_mission")?;
    let claimed = yes(MISSION_ENTITY, &entity)?;
    let is_vehicle = vehicle.is_some();
    if let Some(v) = vehicle {
        v.claimed = Some(claimed);
    }
    if !claimed {
        release(entity);
        return Err("claim_unconfirmed");
    }
    let hash = if is_vehicle {
        DELETE_VEHICLE
    } else {
        DELETE_ENTITY
    };
    let mut local = entity;
    if call(hash, &[std::ptr::addr_of_mut!(local) as u64]).is_err() {
        release(entity);
        return Err("delete_dispatch");
    }
    match yes(EXISTS, &entity) {
        Ok(false) => Ok(true),
        Ok(true) if hash == DELETE_VEHICLE => Ok(false),
        result => {
            release(entity);
            Err(if result.is_ok() {
                "ped_survived"
            } else {
                "readback"
            })
        }
    }
}

pub(crate) fn tick() {
    // Never hold BATCHES across game natives. Due batches are resolved in
    // bounded chunks (<= 8 pending vehicle readbacks per tick) and logged once.
    let due = {
        let Ok(mut batches) = BATCHES.lock() else {
            return;
        };
        let now = Instant::now();
        let (due, keep): (Vec<_>, Vec<_>) = batches
            .drain(..)
            .partition(|b| now.saturating_duration_since(b.start) >= DEFERRED_TIMEOUT);
        *batches = keep;
        due
    };
    let mut still_pending = Vec::new();
    let mut readback_left = BATCH_MAX_ENTITIES;
    for mut batch in due {
        let take = batch.pending.len().min(readback_left);
        if take == 0 {
            still_pending.push(batch);
            continue;
        }
        readback_left -= take;
        let chunk: Vec<_> = batch.pending.drain(..take).collect();
        let mut removed = 0;
        let mut sample = batch.sample.clone();
        for v in &chunk {
            let step = match yes(EXISTS, &v.handle) {
                Ok(false) => {
                    removed += 1;
                    continue;
                }
                Ok(true) => {
                    if v.claimed == Some(true) && yes(MISSION_ENTITY, &v.handle) == Ok(true) {
                        release(v.handle);
                    }
                    if v.claimed == Some(false) {
                        "claim_unconfirmed"
                    } else {
                        "exists_after_1s"
                    }
                }
                Err(_) => "readback_after_1s",
            };
            sample.get_or_insert_with(|| v.failure(step));
        }
        if !batch.pending.is_empty() {
            if let Some(summary) = &mut batch.summary {
                summary.deleted += removed;
            }
            batch.sample = sample;
            still_pending.push(batch);
            continue;
        }
        if let Some(summary) = &mut batch.summary {
            summary.deleted += removed;
            summary.log(sample.as_deref());
        } else {
            log(format!(
                "world clear vehicles: path=deferred pending={} deleted={} failed={} {}",
                chunk.len(),
                removed,
                chunk.len() - removed,
                sample.as_deref().unwrap_or("vehicle_sample=none")
            ));
        }
    }
    if !still_pending.is_empty() {
        if let Ok(mut batches) = BATCHES.lock() {
            batches.extend(still_pending);
        }
    }
}

#[derive(Default)]
pub(crate) struct Counts {
    pub peds: usize,
    pub vehicles: usize,
    pub deleted: usize,
    blocked: Option<(EntityId, usize)>,
    attempted: Vec<EntityId>,
    budget_stop: bool,
}

/// Reserve room for each vehicle and its entire group before touching any
/// occupants. A failed occupant blocks the vehicle even if its seat was missed.
pub(crate) fn apply_removals(
    selection: &Selection,
    descriptors: &[Descriptor],
    limit: usize,
    mut delete: impl FnMut(EntityId) -> bool,
) -> Counts {
    let mut counts = Counts::default();
    let mut remaining: HashSet<_> = selection.peds.iter().copied().collect();
    let mut groups: HashMap<EntityId, HashSet<EntityId>> = HashMap::new();
    let mut riding = HashSet::new();
    for d in descriptors {
        if let Some(vehicle) = d.in_vehicle {
            groups.entry(vehicle).or_default().insert(d.id);
            riding.insert(d.id);
        }
        for o in &d.occupants {
            groups.entry(d.id).or_default().insert(o.id);
            riding.insert(o.id);
        }
    }
    for &vehicle in &selection.vehicles {
        let occupants = groups.remove(&vehicle).unwrap_or_default();
        if counts.peds + counts.vehicles + occupants.len() >= limit
            || !occupants.is_subset(&remaining)
        {
            continue;
        }
        counts.attempted.push(vehicle);
        counts.attempted.extend(&occupants);
        counts.vehicles += 1;
        counts.peds += occupants.len();
        let mut empty = true;
        let group_size = occupants.len();
        for id in occupants {
            remaining.remove(&id);
            let gone = delete(id);
            counts.deleted += usize::from(gone);
            empty &= gone;
        }
        if !empty {
            counts.blocked.get_or_insert((vehicle, group_size));
        } else if delete(vehicle) {
            counts.deleted += 1;
        }
    }
    for &ped in &selection.peds {
        if counts.peds + counts.vehicles >= limit {
            break;
        }
        if !riding.contains(&ped) && remaining.remove(&ped) {
            counts.attempted.push(ped);
            counts.peds += 1;
            counts.deleted += usize::from(delete(ped));
        }
    }
    counts
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct TickBudget {
    entities: usize,
    max_entities: usize,
    deadline: Option<Instant>,
}

impl TickBudget {
    /// Shared hard bound for one script-fiber tick across all pending sweeps.
    pub(crate) fn per_tick() -> Self {
        Self {
            entities: BATCH_MAX_ENTITIES,
            max_entities: BATCH_MAX_ENTITIES,
            deadline: None,
        }
    }

    /// False once this tick's entity cap or already-armed time budget is spent.
    pub(crate) fn ready(&self) -> bool {
        self.entities > 0
            && self
                .deadline
                .is_none_or(|deadline| Instant::now() < deadline)
    }

    fn begin_delete(&mut self) -> bool {
        if self.entities == 0 {
            return false;
        }
        let deadline = *self.deadline.get_or_insert_with(|| Instant::now() + BATCH_TIME_BUDGET);
        Instant::now() < deadline
    }

    fn expired(&self) -> bool {
        self.deadline
            .is_some_and(|deadline| Instant::now() >= deadline)
    }

    fn remaining(&self) -> usize {
        self.entities
    }

    fn max_entities(&self) -> usize {
        self.max_entities
    }

    fn spend(&mut self, entities: usize) {
        self.entities = self.entities.saturating_sub(entities);
    }

    #[cfg(test)]
    fn for_test(entities: usize, deadline: Instant) -> Self {
        Self {
            entities,
            max_entities: entities,
            deadline: Some(deadline),
        }
    }
}

/// Budgeted removal used by live sweeps: at most [`TickBudget::max_entities`]
/// entities and a hard wall-clock deadline per tick. A vehicle group is only
/// started when its whole group fits in the remaining entity budget.
fn apply_budgeted(
    selection: &Selection,
    descriptors: &[Descriptor],
    budget: &mut TickBudget,
    mut delete: impl FnMut(EntityId) -> bool,
) -> Counts {
    let mut counts = Counts::default();
    if selection.peds.is_empty() && selection.vehicles.is_empty() {
        return counts;
    }
    if !budget.begin_delete() {
        counts.budget_stop = true;
        return counts;
    }
    let mut remaining: HashSet<_> = selection.peds.iter().copied().collect();
    let mut groups: HashMap<EntityId, HashSet<EntityId>> = HashMap::new();
    let mut riding = HashSet::new();
    for d in descriptors {
        if let Some(vehicle) = d.in_vehicle {
            groups.entry(vehicle).or_default().insert(d.id);
            riding.insert(d.id);
        }
        for o in &d.occupants {
            groups.entry(d.id).or_default().insert(o.id);
            riding.insert(o.id);
        }
    }
    let max_group = budget.max_entities();
    for &vehicle in &selection.vehicles {
        let occupants = groups.remove(&vehicle).unwrap_or_default();
        if !occupants.is_subset(&remaining) {
            continue;
        }
        let group_size = occupants.len();
        let group_total = group_size + 1;
        if group_total > max_group {
            // A group larger than one whole tick can never fit. Release nothing,
            // mark it handled so the sweep terminates, and report it as failed.
            counts.attempted.push(vehicle);
            counts.attempted.extend(&occupants);
            counts.vehicles += 1;
            counts.peds += group_size;
            counts.blocked.get_or_insert((vehicle, group_size));
            continue;
        }
        if budget.expired() {
            counts.budget_stop = true;
            break;
        }
        if budget.remaining() < group_total {
            counts.budget_stop = true;
            continue;
        }
        budget.spend(group_total);
        counts.attempted.push(vehicle);
        counts.attempted.extend(&occupants);
        counts.vehicles += 1;
        counts.peds += group_size;
        let mut empty = true;
        for id in occupants {
            remaining.remove(&id);
            let gone = delete(id);
            counts.deleted += usize::from(gone);
            empty &= gone;
        }
        if !empty {
            counts.blocked.get_or_insert((vehicle, group_size));
        } else if delete(vehicle) {
            counts.deleted += 1;
        }
    }
    if !budget.expired() {
        for &ped in &selection.peds {
            if riding.contains(&ped) || !remaining.contains(&ped) {
                continue;
            }
            if budget.remaining() == 0 || budget.expired() {
                counts.budget_stop = true;
                break;
            }
            remaining.remove(&ped);
            budget.spend(1);
            counts.attempted.push(ped);
            counts.peds += 1;
            counts.deleted += usize::from(delete(ped));
        }
    } else if selection.peds.iter().any(|ped| !riding.contains(ped) && remaining.contains(ped)) {
        counts.budget_stop = true;
    }
    counts
}

fn collect(
    radius: f32,
    guard_entities: &[Entity],
    center: Option<[f32; 3]>,
    filter: Option<Filter>,
) -> Result<([f32; 3], Vec<Descriptor>, PoolAudit)> {
    if !available() {
        return Err("clear area unavailable");
    }
    let player_entity = player()?;
    let origin = match center {
        Some(pos) => pos,
        None => coords_of(player_entity)?,
    };
    let player_id = EntityId::from_entity(player_entity);
    let guards: HashSet<EntityId> = guard_entities
        .iter()
        .copied()
        .map(EntityId::from_entity)
        .collect();
    let mut protected_vehicles = HashSet::new();
    let current = call(VEHICLE_PED_USING, &[player_entity[0], player_entity[1], 0])?;
    if current != [0; 2] {
        protected_vehicles.insert(EntityId::from_entity(current));
    }
    let last = call(PLAYERS_LAST_VEHICLE, &[])?;
    if last != [0; 2] {
        protected_vehicles.insert(EntityId::from_entity(last));
    }
    let ctx = CollectCtx {
        origin,
        radius,
        player_id,
        guards,
        protected_vehicles,
        check_all_seats: filter.is_some(),
    };
    let mut audit = PoolAudit::default();
    let mut descriptors = collect_pool(PED_POOL_RVA, Kind::Ped, &ctx, &mut audit)?;
    descriptors.extend(collect_pool(
        VEHICLE_POOL_RVA,
        Kind::Vehicle,
        &ctx,
        &mut audit,
    )?);
    Ok((origin, descriptors, audit))
}

fn execute(
    selection: &Selection,
    descriptors: &[Descriptor],
    budget: &mut TickBudget,
) -> (Counts, Batch, Vec<EntityId>) {
    let vehicles: HashMap<_, _> = descriptors
        .iter()
        .filter(|d| d.kind == Kind::Vehicle)
        .map(|d| {
            (
                d.id,
                VehicleSample {
                    handle: [d.id.0, d.id.1],
                    pop: d.pop_type,
                    occupants: d.occupants.len(),
                    mission: d.is_mission,
                    claimed: None,
                },
            )
        })
        .collect();
    let mut gone = Vec::new();
    let mut pending = Vec::new();
    let mut sample = None;
    let counts = apply_budgeted(selection, descriptors, budget, |id| {
        let mut vehicle = vehicles.get(&id).copied();
        match request_delete([id.0, id.1], vehicle.as_mut()) {
            Ok(true) => {
                gone.push(id);
                true
            }
            Ok(false) => {
                if let Some(v) = vehicle {
                    pending.push(v);
                }
                false
            }
            Err(step) => {
                if let Some(v) = vehicle {
                    sample.get_or_insert_with(|| v.failure(step));
                }
                false
            }
        }
    });
    if let Some((id, n)) = counts.blocked
        && let Some(v) = vehicles.get(&id)
    {
        sample.get_or_insert_with(|| VehicleSample { occupants: n, ..*v }.failure("occupant"));
    }
    let batch = Batch { start: Instant::now(), pending, sample, summary: None };
    (counts, batch, gone)
}

const SWITCH_RADIUS: f32 = 500.0;

#[derive(Clone)]
struct Summary {
    label: &'static str,
    radius: f32,
    vehicles: usize,
    peds: usize,
    deleted: usize,
    skipped_mission: usize,
    skipped_guard: usize,
    batches: usize,
    started: Instant,
    result: &'static str,
}

impl Summary {
    fn new(label: &'static str, radius: f32) -> Self {
        Self {
            label,
            radius,
            vehicles: 0,
            peds: 0,
            deleted: 0,
            skipped_mission: 0,
            skipped_guard: 0,
            batches: 0,
            started: Instant::now(),
            result: "pending",
        }
    }

    fn skipped(&self) -> usize {
        self.skipped_mission + self.skipped_guard
    }

    fn log_start(&self, selected_vehicles: usize, selected_peds: usize) {
        log(format!(
            "world {} clear start: radius={:.0} vehicles={selected_vehicles} peds={selected_peds} skipped={} skipped_mission={} skipped_guard={} budget_entities={BATCH_MAX_ENTITIES} budget_ms={} max_batches={MAX_SWEEP_BATCHES} path=pool",
            self.label, self.radius, self.skipped(), self.skipped_mission, self.skipped_guard,
            BATCH_TIME_BUDGET.as_millis()
        ));
    }

    fn log(&self, sample: Option<&str>) {
        let failed = self
            .vehicles
            .saturating_add(self.peds)
            .saturating_sub(self.deleted);
        log(format!(
            "world {} clear: radius={:.0} vehicles={} peds={} deleted={} skipped={} failed={} skipped_mission={} skipped_guard={} batches={} ms={} path=pool result={} {}",
            self.label, self.radius, self.vehicles, self.peds, self.deleted,
            self.skipped(), failed, self.skipped_mission, self.skipped_guard,
            self.batches, self.started.elapsed().as_millis(), self.result,
            sample.unwrap_or("")
        ));
    }
}

// Snapshot only the IDs, never pool pointers. Rebuild all protection and
// occupancy information on the fiber before each subsequent deletion batch.
pub(super) struct Sweep {
    filter: Filter,
    radius: f32,
    center: Option<[f32; 3]>,
    remaining: HashSet<EntityId>,
    summary: Summary,
    pending: Vec<VehicleSample>,
    sample: Option<String>,
    announced: bool,
}

impl Sweep {
    pub(super) fn new(filter: Filter) -> Self {
        Self::with_radius(filter, SWITCH_RADIUS)
    }

    pub(super) fn for_area(radius_choice: usize) -> Option<Self> {
        let &(_, radius) = RADIUS_CHOICES.get(radius_choice)?;
        Some(Self::with_radius(Filter::All, radius))
    }

    fn with_radius(filter: Filter, radius: f32) -> Self {
        let label = match filter {
            Filter::Vehicles => "Traffic",
            Filter::Foot => "Population",
            Filter::All => "ClearArea",
        };
        Self {
            filter,
            radius,
            center: None,
            remaining: HashSet::new(),
            summary: Summary::new(label, radius),
            pending: Vec::new(),
            sample: None,
            announced: false,
        }
    }

    fn select(&mut self, origin: [f32; 3], descriptors: &[Descriptor]) -> Selection {
        let mut selection = select_removals(origin, self.radius, descriptors);
        if self.center.is_some() {
            selection.peds.retain(|id| self.remaining.contains(id));
            selection.vehicles.retain(|id| self.remaining.contains(id));
        } else {
            self.center = Some(origin);
            self.summary.skipped_guard = selection.skipped_guard;
            self.summary.skipped_mission = selection.skipped_mission;
        }
        selection.restrict(self.filter, descriptors);
        self.remaining = selection.peds.iter().chain(&selection.vehicles).copied().collect();
        selection
    }

    fn record(&mut self, counts: Counts) -> bool {
        if counts.attempted.is_empty()
            && counts.vehicles + counts.peds == 0
            && counts.budget_stop
        {
            return true;
        }
        self.summary.batches += 1;
        self.summary.vehicles += counts.vehicles;
        self.summary.peds += counts.peds;
        self.summary.deleted += counts.deleted;
        for id in counts.attempted {
            self.remaining.remove(&id);
        }
        self.summary.result = if self.remaining.is_empty() {
            "complete"
        } else if counts.vehicles + counts.peds == 0 && !counts.budget_stop {
            "protected_group"
        } else if self.summary.batches >= MAX_SWEEP_BATCHES {
            "batch_limit"
        } else {
            return true;
        };
        false
    }

    // True requests another batch on a later tick.
    pub(super) fn step(
        &mut self,
        guards: &[Entity],
        enabled: bool,
        budget: &mut TickBudget,
    ) -> bool {
        if enabled {
            self.summary.result = "cancelled";
        } else {
            if !budget.ready() {
                return true;
            }
            match collect(self.radius, guards, self.center, Some(self.filter)) {
                Ok((origin, descriptors, _)) => {
                    let selection = self.select(origin, &descriptors);
                    if !self.announced {
                        self.announced = true;
                        self.summary.log_start(selection.vehicles.len(), selection.peds.len());
                    }
                    let (counts, batch, _) = execute(&selection, &descriptors, budget);
                    self.pending.extend(batch.pending);
                    if self.sample.is_none() {
                        self.sample = batch.sample;
                    }
                    if self.record(counts) {
                        return true;
                    }
                }
                Err(e) => self.summary.result = e,
            }
        }
        // Defer the single finish line until the final vehicle readback.
        if self.pending.is_empty() {
            self.summary.log(self.sample.as_deref());
        } else {
            BATCHES.lock().unwrap().push(Batch {
                start: Instant::now(),
                pending: std::mem::take(&mut self.pending),
                sample: self.sample.take(),
                summary: Some(self.summary.clone()),
            });
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn walker(n: u64) -> Descriptor {
        Descriptor {
            id: EntityId(n, 0), kind: Kind::Ped, pos: [500., 0., 0.],
            pop_type: 5, is_player: false, is_guard: false, is_mission: false,
            protected_vehicle: false, in_vehicle: None, occupants: vec![],
        }
    }

    #[test]
    fn foot_clear_excludes_both_seat_only_and_ped_only_riders() {
        let car = Descriptor {
            kind: Kind::Vehicle,
            protected_vehicle: true,
            occupants: vec![Occupant { id: EntityId(2, 0), class: OccupantClass::Ambient }],
            ..walker(1)
        };
        let passenger = Descriptor { in_vehicle: Some(car.id), ..walker(3) };
        let descriptors = [car, walker(2), passenger, walker(4)];
        let mut sweep = Sweep::new(Filter::Foot);
        let selected = sweep.select([0.; 3], &descriptors);
        assert!(selected.vehicles.is_empty());
        assert_eq!(selected.peds, [EntityId(4, 0)]);
        let mut traffic = Sweep::new(Filter::Vehicles);
        let selected = traffic.select([0.; 3], &descriptors);
        assert!(selected.peds.is_empty() && selected.vehicles.is_empty());
    }

    #[test]
    fn later_batches_recheck_protection_and_ignore_new_arrivals_and_prior_attempts() {
        let mut descriptors: Vec<_> = (1..=203).map(walker).collect();
        let mut sweep = Sweep::new(Filter::Foot);
        let first = sweep.select([0.; 3], &descriptors);
        let counts = apply_removals(&first, &descriptors, DELETE_LIMIT, |_| false);
        assert!(sweep.record(counts));
        descriptors[200].is_guard = true;
        descriptors[201].pos[0] = 501.;
        descriptors.push(walker(204));
        let next = sweep.select([0.; 3], &descriptors);
        assert_eq!(next.peds, [EntityId(203, 0)]);
        let counts = apply_removals(&next, &descriptors, DELETE_LIMIT, |_| true);
        assert!(!sweep.record(counts));
        assert_eq!(sweep.summary.batches, 2);
        assert_eq!((sweep.summary.peds, sweep.summary.deleted), (201, 1));
    }

    #[test]
    fn traffic_clear_budgeted_batches_count_each_vehicle_group_once_and_finish() {
        let mut sweep = Sweep::new(Filter::Vehicles);
        let mut descriptors = vec![walker(1)];
        for i in 1..=1001 {
            let car = Descriptor { kind: Kind::Vehicle, ..walker(2 * i) };
            descriptors.push(Descriptor { in_vehicle: Some(car.id), ..walker(2 * i + 1) });
            descriptors.push(car);
        }
        let mut batches = 0;
        loop {
            let selection = sweep.select([0.; 3], &descriptors);
            let mut budget = TickBudget::per_tick();
            let counts = apply_budgeted(&selection, &descriptors, &mut budget, |id| {
                assert_ne!(id, EntityId(1, 0));
                true
            });
            assert!(
                counts.vehicles + counts.peds <= BATCH_MAX_ENTITIES,
                "batch exceeded entity budget: {} + {}",
                counts.vehicles,
                counts.peds
            );
            batches += 1;
            if !sweep.record(counts) {
                break;
            }
            assert!(batches < MAX_SWEEP_BATCHES, "sweep did not finish");
        }
        assert_eq!(sweep.summary.result, "complete");
        assert_eq!((sweep.summary.vehicles, sweep.summary.peds), (1001, 1001));
        assert_eq!(sweep.summary.deleted, 2002);
        assert!(sweep.summary.batches <= batches);
        assert!(sweep.summary.batches >= 251, "expected small batches, got {}", sweep.summary.batches);
    }

    #[test]
    fn budget_caps_entities_and_stops_before_an_expired_deadline() {
        let descriptors: Vec<_> = (1..=10).map(walker).collect();
        let selection = select_removals([0.; 3], 500., &descriptors);
        let mut budget = TickBudget::per_tick();
        let mut calls = vec![];
        let counts = apply_budgeted(&selection, &descriptors, &mut budget, |id| {
            calls.push(id);
            true
        });
        assert_eq!(calls.len(), BATCH_MAX_ENTITIES);
        assert_eq!((counts.peds, counts.deleted), (BATCH_MAX_ENTITIES, BATCH_MAX_ENTITIES));
        assert!(counts.budget_stop);
        assert!(budget.remaining() == 0);

        let expired = Instant::now()
            .checked_sub(Duration::from_millis(1))
            .expect("monotonic clock");
        let mut budget = TickBudget::for_test(BATCH_MAX_ENTITIES, expired);
        let mut calls = vec![];
        let counts = apply_budgeted(&selection, &descriptors, &mut budget, |id| {
            calls.push(id);
            true
        });
        assert!(calls.is_empty());
        assert_eq!(counts.deleted, 0);
        assert!(counts.budget_stop);
    }

    #[test]
    fn budget_never_starts_a_vehicle_group_it_cannot_finish_in_the_tick() {
        let car = EntityId(100, 0);
        let occupants = [EntityId(101, 0), EntityId(102, 0)];
        let mut descriptors = vec![Descriptor {
            kind: Kind::Vehicle,
            occupants: occupants
                .iter()
                .map(|&id| Occupant { id, class: OccupantClass::Ambient })
                .collect(),
            ..walker(car.0)
        }];
        for &id in &occupants {
            descriptors.push(Descriptor { in_vehicle: Some(car), ..walker(id.0) });
        }
        for n in 1..=6 {
            descriptors.push(walker(200 + n));
        }
        let selection = select_removals([0.; 3], 500., &descriptors);
        let mut budget = TickBudget::for_test(8, Instant::now() + Duration::from_secs(60));
        let mut calls = vec![];
        let counts = apply_budgeted(&selection, &descriptors, &mut budget, |id| {
            calls.push(id);
            true
        });
        // Group (3) is reserved first, then 5 foot peds fill the remaining budget.
        assert_eq!(calls.len(), 8);
        let first: HashSet<_> = calls[..2].iter().copied().collect();
        assert_eq!(first, occupants.into_iter().collect::<HashSet<_>>());
        assert_eq!(calls[2], car);
        assert_eq!(counts.vehicles, 1);
        assert_eq!(counts.peds, 7);
        assert_eq!(counts.deleted, 8);

        // A group larger than the whole tick is never touched and terminates.
        let big = EntityId(300, 0);
        let big_occupants: Vec<_> = (0..8).map(|i| Occupant {
            id: EntityId(301 + i, 0),
            class: OccupantClass::Ambient,
        }).collect();
        let mut descriptors = vec![Descriptor {
            kind: Kind::Vehicle,
            occupants: big_occupants,
            ..walker(big.0)
        }];
        for i in 0..8 {
            descriptors.push(Descriptor { in_vehicle: Some(big), ..walker(301 + i) });
        }
        let selection = select_removals([0.; 3], 500., &descriptors);
        let mut sweep = Sweep::new(Filter::Vehicles);
        let selection = sweep.select([0.; 3], &descriptors);
        assert!(!selection.vehicles.is_empty());
        let mut budget = TickBudget::for_test(8, Instant::now() + Duration::from_secs(60));
        let mut calls = vec![];
        let counts = apply_budgeted(&selection, &descriptors, &mut budget, |id| {
            calls.push(id);
            false
        });
        assert!(calls.is_empty(), "oversized group must not be partially deleted");
        assert_eq!(counts.vehicles, 1);
        assert_eq!(counts.peds, 8);
        assert!(!sweep.record(counts));
    }

    #[test]
    fn never_remove_filter_excludes_protected_and_non_ambient_entities() {
        let ped = |id, pop_type, flags: (bool, bool, bool)| Descriptor {
            id: EntityId(id, 0),
            kind: Kind::Ped,
            pos: [1., 0., 0.],
            pop_type,
            is_player: flags.0,
            is_guard: flags.1,
            is_mission: flags.2,
            protected_vehicle: false,
            in_vehicle: None,
            occupants: vec![],
        };
        let car = |id, protected, mission, occupants| Descriptor {
            id: EntityId(id, 0),
            kind: Kind::Vehicle,
            pos: [1., 0., 0.],
            pop_type: 2,
            is_player: false,
            is_guard: false,
            is_mission: mission,
            protected_vehicle: protected,
            in_vehicle: None,
            occupants,
        };
        let ambient = |id| Occupant { id: EntityId(id, 0), class: OccupantClass::Ambient };
        let player = |id| Occupant { id: EntityId(id, 0), class: OccupantClass::Player };
        let mission = |id| Occupant { id: EntityId(id, 0), class: OccupantClass::Mission };
        let desc = vec![
            ped(1, 5, (true, false, false)),   // player
            ped(2, 5, (false, true, false)),   // guard
            ped(3, 6, (false, false, true)),   // mission flag + permanent pop
            ped(4, 7, (false, false, false)),   // mission population
            ped(5, 1, (false, false, false)),   // non-ambient population
            car(6, true, false, vec![ambient(61)]), // player vehicle
            car(7, false, false, vec![player(71)]), // vehicle with player
            car(8, false, false, vec![mission(81)]), // vehicle with mission ped
            car(9, false, true, vec![]),        // mission vehicle
            car(10, false, false, vec![ambient(101)]), // clearable vehicle
            Descriptor { in_vehicle: Some(EntityId(10, 0)), ..ped(101, 5, (false, false, false)) },
            Descriptor { in_vehicle: Some(EntityId(6, 0)), ..ped(61, 5, (false, false, false)) },
            Descriptor { in_vehicle: Some(EntityId(10, 0)), ..ped(102, 5, (false, false, false)) },
            ped(201, 5, (false, false, false)), // ambient walker
            Descriptor { pos: [501., 0., 0.], ..ped(202, 5, (false, false, false)) }, // out of range
            car(11, false, false, vec![]),      // empty ambient vehicle
        ];
        let sel = select_removals([0.; 3], 500., &desc);
        assert_eq!(sel.vehicles, vec![EntityId(10, 0), EntityId(11, 0)]);
        assert_eq!(sel.peds, vec![EntityId(101, 0), EntityId(102, 0), EntityId(201, 0)]);
        for forbidden in [1, 2, 3, 4, 5, 6, 7, 8, 9, 61, 71, 81, 202] {
            assert!(!sel.peds.contains(&EntityId(forbidden, 0)));
            assert!(!sel.vehicles.contains(&EntityId(forbidden, 0)));
        }
        // Filter::All leaves both groups intact for the manual Clear Nearby Area sweep.
        let mut all = Selection { peds: sel.peds.clone(), vehicles: sel.vehicles.clone(), ..Default::default() };
        all.restrict(Filter::All, &desc);
        assert_eq!(all.vehicles, sel.vehicles);
        assert_eq!(all.peds, sel.peds);
    }
}
