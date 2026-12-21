//! Script-native ABI bridge and ViceHook spawn exports for Sandbox.
//! Uses only script natives (nativeInit/Push64/Call/Exists) and ViceHook's
//! documented spawnVehicle/spawnPed/spawnObject exports â€” zero game-code
//! patches, hooks, or executable memory reads.
//! Native hashes and calibration facts per ViceHook SDK / Kerosene (MIT).

use crate::spawn_placement::{self, NativeVector};
use crate::tabs::world::clear::{internal_population, is_ambient_population, read};
use std::sync::OnceLock;
use windows::{
    Win32::{Foundation::HMODULE, System::LibraryLoader::GetProcAddress},
    core::s,
};

pub(crate) type Entity = [u64; 2];
pub(crate) type Vec3 = [f32; 3];
pub(crate) type Result<T> = std::result::Result<T, &'static str>;

type NativeInitFn = unsafe extern "C-unwind" fn(u64);
type NativePushFn = unsafe extern "C-unwind" fn(u64);
type NativeCallFn = unsafe extern "C-unwind" fn() -> *const u64;
type NativeExistsFn = unsafe extern "C-unwind" fn(u64) -> u8;
type SpawnVehicleFn = unsafe extern "C-unwind" fn(u64, *const NativeVector, f32, *mut Entity) -> i32;
type SpawnPedFn = unsafe extern "C-unwind" fn(u64, *const NativeVector, f32, *mut Entity) -> i32;
type SpawnObjectFn = unsafe extern "C-unwind" fn(u64, *const NativeVector, *mut Entity) -> i32;

struct Api {
    init: NativeInitFn,
    push: NativePushFn,
    call: NativeCallFn,
    exists: NativeExistsFn,
    spawn_vehicle: Option<SpawnVehicleFn>,
    spawn_ped: Option<SpawnPedFn>,
    spawn_object: Option<SpawnObjectFn>,
}

static API: OnceLock<Api> = OnceLock::new();

pub(crate) fn init(vh: HMODULE) {
    unsafe {
        macro_rules! export {
            ($name:literal, $ty:ty) => {
                GetProcAddress(vh, s!($name)).map(|f| std::mem::transmute::<_, $ty>(f))
            };
        }
        let (Some(init), Some(push), Some(call), Some(exists)) = (
            export!("nativeInit", NativeInitFn),
            export!("nativePush64", NativePushFn),
            export!("nativeCall", NativeCallFn),
            export!("nativeExists", NativeExistsFn),
        ) else {
            crate::log("sandbox: init path=vicehook result=missing_native_exports");
            return;
        };
        let spawn_vehicle = export!("spawnVehicle", SpawnVehicleFn);
        let spawn_ped = export!("spawnPed", SpawnPedFn);
        let spawn_object = export!("spawnObject", SpawnObjectFn);
        if API
            .set(Api {
                init,
                push,
                call,
                exists,
                spawn_vehicle,
                spawn_ped,
                spawn_object,
            })
            .is_ok()
        {
            crate::log(format!(
                "sandbox: init path=vicehook vehicle_spawn={} ped_spawn={} object_spawn={} nearby_peds={} nearby_veh={}",
                spawn_vehicle.is_some(),
                spawn_ped.is_some(),
                spawn_object.is_some(),
                has(NAT_GET_PED_NEARBY_PEDS),
                has(NAT_GET_PED_NEARBY_VEHICLES),
            ));
        }
    }
}

// --- Native IDs (GTA VI 1.0.2.1 / ViceHook SDK) ---
pub(crate) const NAT_PLAYER_PED_ID: u64 = 0x6471_F11F_F69D_8A77;
pub(crate) const NAT_PLAYER_ID: u64 = 0x26A8_372B_B81C_7A4F;
pub(crate) const NAT_DOES_ENTITY_EXIST: u64 = 0xD1F0_E988_2BD4_2914;
pub(crate) const NAT_GET_ENTITY_COORDS: u64 = 0x6C66_0BB2_5792_A0F9;
pub(crate) const NAT_GET_ENTITY_SPEED: u64 = 0x5ACC_207E_0494_5AEF;
pub(crate) const NAT_GET_ENTITY_HEALTH: u64 = 0x158C_3F08_7DC9_7878;
pub(crate) const NAT_SET_ENTITY_HEALTH: u64 = 0x7420_54EA_53D8_9812;
pub(crate) const NAT_IS_ENTITY_A_PED: u64 = 0xD225_B15A_307E_896E;
pub(crate) const NAT_IS_ENTITY_A_VEHICLE: u64 = 0xA033_13B3_3C26_950B;
pub(crate) const NAT_IS_ENTITY_AN_OBJECT: u64 = 0x5C8A_0210_F5D8_5AB9;
pub(crate) const NAT_IS_ENTITY_A_MISSION_ENTITY: u64 = 0xB24B_442E_EC7E_6F09;
pub(crate) const NAT_GET_ENTITY_POPULATION_TYPE: u64 = 0x4928_47A4_521D_779D;
pub(crate) const NAT_IS_ENTITY_DEAD: u64 = 0x18AF_B445_82A4_E077;
pub(crate) const NAT_IS_ENTITY_IN_AIR: u64 = 0xB68D_FF49_7791_C813;
pub(crate) const NAT_IS_ENTITY_FROZEN: u64 = 0xA848_BFF0_F7C2_B682;
pub(crate) const NAT_DOES_ENTITY_HAVE_PHYSICS: u64 = 0x4D5F_4AE3_5AED_4C0E;
pub(crate) const NAT_GET_ENTITY_COLLISION_DISABLED: u64 = 0xF0BA_5625_55D0_522C;
pub(crate) const NAT_IS_ENTITY_VISIBLE: u64 = 0x805B_FB35_0036_9134;
pub(crate) const NAT_IS_ENTITY_TOUCHING_ENTITY: u64 = 0xB3C3_7BDC_65DC_FB59;
pub(crate) const NAT_HAS_ENTITY_BEEN_DAMAGED_BY_ENTITY: u64 = 0xEEBC_5379_8491_8413;
pub(crate) const NAT_CLEAR_ENTITY_LAST_DAMAGE_ENTITY: u64 = 0xB231_02F0_44E6_5382;
pub(crate) const NAT_GET_OFFSET_IN_WORLD_COORDS: u64 = 0x4F1E_D7B7_E766_0CD7;

pub(crate) const NAT_APPLY_FORCE_TO_ENTITY: u64 = 0xCCC0_F63B_0EA1_70A2;
pub(crate) const NAT_SET_ENTITY_VELOCITY: u64 = 0x9169_2E90_E366_4484;
pub(crate) const NAT_SET_ENTITY_HAS_GRAVITY: u64 = 0x5EF7_C058_F312_48D7;
pub(crate) const NAT_SET_VEHICLE_GRAVITY: u64 = 0x588A_DBCC_60B3_3179;
pub(crate) const NAT_FREEZE_ENTITY_POSITION: u64 = 0x294E_68AB_8261_0485;
pub(crate) const NAT_SET_ENTITY_DYNAMIC: u64 = 0x0993_1CBB_0403_BB8C;
pub(crate) const NAT_ACTIVATE_PHYSICS: u64 = 0x0F1D_F8CF_8EFC_EE52;
pub(crate) const NAT_REQUEST_COLLISION_AT_COORD: u64 = 0x9D5F_CC36_F5C8_DF0E;
pub(crate) const NAT_IS_ENTITY_WAITING_FOR_WORLD_COLLISION: u64 = 0x23CE_EE22_A1E3_3D17;
pub(crate) const NAT_SET_ENTITY_COORDS_NO_OFFSET: u64 = 0x53E2_5C7A_DC65_CCAE;
pub(crate) const NAT_SET_ENTITY_ROTATION: u64 = 0x0121_BBE1_6337_CEB2;
pub(crate) const NAT_SET_ENTITY_VISIBLE: u64 = 0x37B2_7ED0_E86B_4B03;
pub(crate) const NAT_SET_ENTITY_COLLISION: u64 = 0xF6BA_C473_0990_7DF6;
pub(crate) const NAT_SET_ENTITY_INVINCIBLE: u64 = 0x3BD9_0347_5A3C_78C9;
pub(crate) const NAT_SET_ENTITY_NO_COLLISION_ENTITY: u64 = 0x7DDC_3C72_1FC8_40F9;
pub(crate) const NAT_SET_ENTITY_AS_MISSION_ENTITY: u64 = 0xF7D1_A791_23E6_3D77;
pub(crate) const NAT_SET_ENTITY_AS_NO_LONGER_NEEDED: u64 = 0xE9D4_698B_B68E_2D07;
pub(crate) const NAT_DELETE_ENTITY: u64 = 0x42E6_5B68_B32C_7387;
pub(crate) const NAT_DELETE_VEHICLE: u64 = 0x73B5_8F07_1DF5_6F62;

pub(crate) const NAT_GET_PED_NEARBY_PEDS: u64 = 0x8173_B594_DC07_0A03;
pub(crate) const NAT_GET_PED_NEARBY_VEHICLES: u64 = 0x05DE_F27D_3007_9634;
pub(crate) const NAT_IS_PED_A_PLAYER: u64 = 0x7393_4974_EDAC_B3CB;
pub(crate) const NAT_IS_PED_IN_ANY_VEHICLE: u64 = 0xE2DA_35F4_6685_4298;
pub(crate) const NAT_GET_VEHICLE_PED_IS_USING: u64 = 0xE5D1_5782_9F6B_52FE;
pub(crate) const NAT_GET_VEHICLE_MAX_PASSENGERS: u64 = 0xEA19_D1F9_563A_A0E3;
pub(crate) const NAT_GET_PED_IN_VEHICLE_SEAT: u64 = 0x8F49_AC99_44BF_22DD;
pub(crate) const NAT_SET_PED_CAN_RAGDOLL: u64 = 0xA95A_B1D5_4ED7_C88F;
pub(crate) const NAT_IS_PED_RAGDOLL: u64 = 0xA7E3_A4AA_B81B_1688;
pub(crate) const NAT_IS_PED_FALLING: u64 = 0x0E3B_205C_046D_5EFD;
pub(crate) const NAT_IS_PED_JUMPING: u64 = 0xFF5F_4068_3125_43A6;
pub(crate) const NAT_IS_PED_SHOOTING: u64 = 0x32F8_0E5E_CB9E_97D7;
pub(crate) const NAT_IS_PED_IN_MELEE_COMBAT: u64 = 0xE152_AEA6_B1DF_64D3;
pub(crate) const NAT_GET_MELEE_TARGET_FOR_PED: u64 = 0xED68_02C6_E75C_1611;
pub(crate) const NAT_IS_PED_DEAD_OR_DYING: u64 = 0x7736_AFC7_CCE8_2124;
pub(crate) const NAT_IS_PED_IN_COMBAT: u64 = 0x9959_D871_B7A6_0E03;
pub(crate) const NAT_SET_BLOCKING_EVENTS: u64 = 0x9268_240B_6075_56B2;
pub(crate) const NAT_SET_PED_COMBAT_ATTRS: u64 = 0xF86A_1FE6_6088_6B8C;
pub(crate) const NAT_TASK_KNOCKED_OUT: u64 = 0xF5B6_A5D7_06FB_D80F;
pub(crate) const NAT_CLEAR_PED_TASKS: u64 = 0xE950_0D32_1E10_C3ED;
pub(crate) const NAT_CLEAR_PED_TASKS_IMMEDIATELY: u64 = 0x834C_DF67_555C_B075;
pub(crate) const NAT_TASK_COMBAT_PED: u64 = 0xF845_3B7B_0E99_1B7B;
pub(crate) const NAT_DEFAULT_UNARMED_WEAPON: u64 = 0x12D1_91DE_F700_EF66;
pub(crate) const NAT_SET_CURRENT_PED_WEAPON: u64 = 0xAB68_83F3_5209_6D4D;
pub(crate) const NAT_GET_WEAPON_ENTITY: u64 = 0x650F_4A03_C4C6_F56C;
pub(crate) const NAT_GET_PED_BONE_COORDS: u64 = 0xBF17_94B1_E83F_8039;

pub(crate) const NAT_IS_PLAYER_FREE_AIMING: u64 = 0xB41E_3162_6C90_6982;
pub(crate) const NAT_GET_FREE_AIM_ENTITY: u64 = 0xF47C_F152_597E_83EE;
pub(crate) const NAT_GET_TARGET_ENTITY: u64 = 0x6637_598F_5199_C222;
pub(crate) const NAT_GET_GAMEPLAY_CAM_COORD: u64 = 0xF467_A691_A6AC_DFDF;
pub(crate) const NAT_GET_GAMEPLAY_CAM_ROT: u64 = 0xA7D6_A859_FDAD_2D4A;
pub(crate) const NAT_SHAKE_GAMEPLAY_CAM: u64 = 0xAFAD_FAD6_264C_E4B9;
pub(crate) const NAT_START_SHAPE_TEST: u64 = 0x5CE1_AA79_C886_F927;
pub(crate) const NAT_GET_SHAPE_TEST_RESULT: u64 = 0xAEF7_04E2_1217_5383;

pub(crate) const NAT_EXPLODE_VEHICLE: u64 = 0x13A8_9628_8A23_1261;
pub(crate) const NAT_SET_VEHICLE_PARKED: u64 = 0xB38E_4584_7846_8B1A;
pub(crate) const NAT_GET_IS_VEHICLE_GROUNDED: u64 = 0x27E7_B33B_0CC9_215F;
pub(crate) const NAT_GET_IS_VEHICLE_PARKED: u64 = 0x3709_2468_DD86_0B52;
pub(crate) const NAT_GET_IS_VEHICLE_PARKED_AND_UNCLAIMED: u64 = 0x5588_4961_C95B_8932;
pub(crate) const NAT_IS_VEHICLE_READY_FOR_USE: u64 = 0x2A7D_C058_8CE5_8015;
pub(crate) const NAT_SET_VEHICLE_FIXED: u64 = 0x562E_51A9_867E_ED7D;
pub(crate) const NAT_SET_VEHICLE_ENGINE_HEALTH: u64 = 0x74B9_AB10_7423_A466;
pub(crate) const NAT_SET_VEHICLE_BODY_HEALTH: u64 = 0x0D73_985F_AA33_551B;
pub(crate) const NAT_SET_VEHICLE_PETROL_HEALTH: u64 = 0x1C41_36B3_954D_6E71;
pub(crate) const NAT_SET_VEHICLE_FORWARD_SPEED: u64 = 0x60ED_0918_0606_D50B;

pub(crate) const NAT_ADD_EXPLOSION: u64 = 0x6256_DACF_8290_A709;
pub(crate) const NAT_START_SCRIPT_FIRE: u64 = 0xFBAF_C777_947C_9E81;
pub(crate) const NAT_STOP_FIRE_IN_RANGE: u64 = 0x42BD_E8F7_24C7_0DB8;
pub(crate) const NAT_START_ENTITY_FIRE: u64 = 0x5BB2_97DD_3B23_8BE7;
pub(crate) const NAT_STOP_ENTITY_FIRE: u64 = 0x3BF3_E167_7C6F_8AE2;
pub(crate) const NAT_IS_ENTITY_ON_FIRE: u64 = 0x31DA_83C1_E428_3C8E;

pub(crate) const NAT_REQUEST_PTFX_ASSET: u64 = 0x43F2_B170_0D4D_CAC4;
pub(crate) const NAT_HAS_PTFX_ASSET_LOADED: u64 = 0x6EC7_0A29_9A44_8D0D;
pub(crate) const NAT_USE_PTFX_ASSET: u64 = 0x3DCB_22ED_5EF2_4F80;
pub(crate) const NAT_START_PTFX_LOOPED_AT_COORD: u64 = 0x98DF_1D7A_C33C_D18C;
pub(crate) const NAT_START_PTFX_LOOPED_ON_ENTITY: u64 = 0x5841_BD56_08DD_AE5F;
pub(crate) const NAT_STOP_PTFX_LOOPED: u64 = 0xF774_ECC4_DD68_F0C5;
pub(crate) const NAT_REMOVE_PTFX: u64 = 0x8636_76D6_BA6A_670A;
pub(crate) const NAT_DOES_PTFX_LOOPED_EXIST: u64 = 0x9E17_70D5_622A_500A;
pub(crate) const NAT_SET_PTFX_LOOPED_OFFSETS: u64 = 0x36B0_17C4_2C5B_56A0;
pub(crate) const NAT_DRAW_LIGHT_WITH_RANGE: u64 = 0xF206_D80B_2D26_1FB3;

pub(crate) const NAT_IS_MODEL_VALID: u64 = 0xF848_F103_C6D3_7271;
pub(crate) const NAT_IS_MODEL_A_VEHICLE: u64 = 0xD218_24F5_CAB0_9D98;
pub(crate) const NAT_IS_MODEL_A_PED: u64 = 0x292E_8225_3C0F_6216;
pub(crate) const NAT_IS_MODEL_AN_OBJECT: u64 = 0xF305_9961_D8B1_1E46;
pub(crate) const NAT_REQUEST_MODEL: u64 = 0x9DB9_03CF_05D7_01C5;
pub(crate) const NAT_HAS_MODEL_LOADED: u64 = 0x622A_2E49_ED7C_4747;
pub(crate) const NAT_RELEASE_MODEL: u64 = 0xD742_B065_B526_9106;

pub(crate) const PTFX_CORE: u32 = joaat("core");

pub(crate) const fn joaat(s: &str) -> u32 {
    let bytes = s.as_bytes();
    let mut h: u32 = 0;
    let mut i = 0;
    while i < bytes.len() {
        let mut b = bytes[i];
        if b >= b'A' && b <= b'Z' {
            b += 32;
        }
        h = h.wrapping_add(b as u32);
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
        i += 1;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}

#[inline]
pub(crate) fn bits(v: f32) -> u64 {
    v.to_bits() as u64
}

#[inline]
pub(crate) fn pack_xy(x: f32, y: f32) -> u64 {
    (x.to_bits() as u64) | ((y.to_bits() as u64) << 32)
}

#[inline]
pub(crate) fn unpack_vec3([a, b]: Entity) -> Vec3 {
    [
        f32::from_bits(a as u32),
        f32::from_bits((a >> 32) as u32),
        f32::from_bits(b as u32),
    ]
}

#[inline]
pub(crate) fn finite3(v: Vec3) -> bool {
    v.iter().all(|x| x.is_finite() && x.abs() < 35_000.0)
}

#[inline]
pub(crate) fn dist3(a: Vec3, b: Vec3) -> f32 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    (dx * dx + dy * dy + dz * dz).sqrt()
}

pub(crate) fn ready() -> bool {
    API.get().is_some()
}

pub(crate) fn has(hash: u64) -> bool {
    API.get().is_some_and(|a| unsafe { (a.exists)(hash) != 0 })
}

pub(crate) fn call(hash: u64, args: &[u64]) -> Result<Entity> {
    let Some(a) = API.get() else {
        return Err("native exports unavailable");
    };
    if unsafe { (a.exists)(hash) == 0 } {
        return Err("missing native");
    }
    unsafe {
        (a.init)(hash);
        for &arg in args {
            (a.push)(arg);
        }
        let p = (a.call)();
        if p.is_null() {
            return Err("null return slot");
        }
        Ok([p.read_unaligned(), p.add(1).read_unaligned()])
    }
}

pub(crate) fn yes(hash: u64, args: &[u64]) -> Result<bool> {
    Ok((call(hash, args)?[0] & 0xFF) != 0)
}

pub(crate) fn player_ped() -> Result<Entity> {
    let p = call(NAT_PLAYER_PED_ID, &[])?;
    if p == [0, 0] || !yes(NAT_DOES_ENTITY_EXIST, &p)? {
        return Err("no player");
    }
    Ok(p)
}

pub(crate) fn exists(e: Entity) -> bool {
    e != [0, 0] && yes(NAT_DOES_ENTITY_EXIST, &e).unwrap_or(false)
}

pub(crate) fn coords(e: Entity) -> Result<Vec3> {
    let v = unpack_vec3(call(NAT_GET_ENTITY_COORDS, &[e[0], e[1], 0])?);
    if !finite3(v) {
        return Err("invalid coords");
    }
    Ok(v)
}

pub(crate) fn speed(e: Entity) -> f32 {
    call(NAT_GET_ENTITY_SPEED, &e)
        .map(|r| f32::from_bits(r[0] as u32))
        .ok()
        .filter(|v| v.is_finite())
        .unwrap_or(0.0)
}

pub(crate) fn health(e: Entity) -> i32 {
    call(NAT_GET_ENTITY_HEALTH, &e)
        .map(|r| r[0] as i32)
        .unwrap_or(0)
}

pub(crate) fn set_health(e: Entity, hp: i32) {
    let _ = call(
        NAT_SET_ENTITY_HEALTH,
        &[e[0], e[1], hp as u32 as u64, 0, 0, 0, 0],
    );
}

pub(crate) fn is_ped(e: Entity) -> bool {
    yes(NAT_IS_ENTITY_A_PED, &e).unwrap_or(false)
}

pub(crate) fn is_vehicle(e: Entity) -> bool {
    yes(NAT_IS_ENTITY_A_VEHICLE, &e).unwrap_or(false)
}

pub(crate) fn is_object(e: Entity) -> bool {
    yes(NAT_IS_ENTITY_AN_OBJECT, &e).unwrap_or(false)
}

pub(crate) fn is_mission(e: Entity) -> bool {
    yes(NAT_IS_ENTITY_A_MISSION_ENTITY, &e).unwrap_or(false)
}

pub(crate) fn is_ambient(e: Entity) -> bool {
    call(NAT_GET_ENTITY_POPULATION_TYPE, &e)
        .map(|r| {
            let pop = internal_population(r[0] as u32);
            // Allow street/parked/patrol/scenario/ambient entities (1..=5);
            // exclude permanent story cast (6), mission (7), and replay/unknown.
            pop == 1 || is_ambient_population(pop)
        })
        .unwrap_or(false)
}

pub(crate) fn is_dead(e: Entity) -> bool {
    yes(NAT_IS_ENTITY_DEAD, &e).unwrap_or(false)
}

pub(crate) fn is_in_air(e: Entity) -> bool {
    yes(NAT_IS_ENTITY_IN_AIR, &e).unwrap_or(false)
}

pub(crate) fn is_frozen(e: Entity) -> bool {
    yes(NAT_IS_ENTITY_FROZEN, &e).unwrap_or(false)
}

pub(crate) fn has_physics(e: Entity) -> bool {
    yes(NAT_DOES_ENTITY_HAVE_PHYSICS, &e).unwrap_or(false)
}

pub(crate) fn collision_disabled(e: Entity) -> bool {
    yes(NAT_GET_ENTITY_COLLISION_DISABLED, &e).unwrap_or(false)
}

pub(crate) fn is_visible(e: Entity) -> bool {
    yes(NAT_IS_ENTITY_VISIBLE, &e).unwrap_or(false)
}

pub(crate) fn is_vehicle_parked(e: Entity) -> bool {
    yes(NAT_GET_IS_VEHICLE_PARKED, &e).unwrap_or(false)
}

pub(crate) fn is_vehicle_parked_unclaimed(e: Entity) -> bool {
    yes(NAT_GET_IS_VEHICLE_PARKED_AND_UNCLAIMED, &e).unwrap_or(false)
}

pub(crate) fn is_vehicle_grounded(e: Entity) -> bool {
    yes(NAT_GET_IS_VEHICLE_GROUNDED, &e).unwrap_or(false)
}

pub(crate) fn is_vehicle_ready_for_use(e: Entity) -> bool {
    yes(NAT_IS_VEHICLE_READY_FOR_USE, &e).unwrap_or(false)
}

pub(crate) fn is_ped_player(e: Entity) -> bool {
    yes(NAT_IS_PED_A_PLAYER, &e).unwrap_or(false)
}

pub(crate) fn current_vehicle(ped: Entity) -> Option<Entity> {
    let v = call(NAT_GET_VEHICLE_PED_IS_USING, &[ped[0], ped[1], 0]).ok()?;
    (v != [0, 0] && exists(v)).then_some(v)
}

pub(crate) fn is_in_any_vehicle(ped: Entity) -> bool {
    yes(NAT_IS_PED_IN_ANY_VEHICLE, &[ped[0], ped[1], 0, 0, 0]).unwrap_or(false)
}

pub(crate) fn vehicle_has_protected_occupant(
    v: Entity,
    me: Entity,
    guards: &[Entity],
) -> bool {
    let max = call(NAT_GET_VEHICLE_MAX_PASSENGERS, &v)
        .map(|r| (r[0] as i32).clamp(0, 12))
        .unwrap_or(0);
    for seat in -1..max {
        if let Ok(occ) = call(NAT_GET_PED_IN_VEHICLE_SEAT, &[v[0], v[1], (seat as i64) as u64])
            && occ != [0, 0]
            && exists(occ)
        {
            if occ == me || is_ped_player(occ) || guards.contains(&occ) || is_mission(occ) {
                return true;
            }
        }
    }
    false
}

const NAT_GET_FRAME_COUNT: u64 = 0x030E_FF3E_8820_56A7;
const NAT_GET_FRAME_TIME: u64 = 0xEB31_C3C7_A18D_FDD6;
const NAT_GET_ENTITY_SPEED_VECTOR: u64 = 0x95BE_623A_0D24_F67E;
const NAT_IS_VEHICLE_ON_ALL_WHEELS: u64 = 0xD69A_B11F_F2A2_EE6A;

pub(crate) fn low_gravity_available() -> bool {
    [
        NAT_GET_FRAME_COUNT,
        NAT_GET_FRAME_TIME,
        NAT_GET_ENTITY_SPEED_VECTOR,
        NAT_SET_ENTITY_VELOCITY,
        NAT_IS_VEHICLE_ON_ALL_WHEELS,
        NAT_IS_ENTITY_IN_AIR,
    ].into_iter().all(has)
}

pub(crate) fn simulation_frame() -> Option<(u32, f32)> {
    let frame = call(NAT_GET_FRAME_COUNT, &[]).ok()?[0] as u32;
    let dt = f32::from_bits(call(NAT_GET_FRAME_TIME, &[]).ok()?[0] as u32);
    (dt.is_finite() && dt > 0.0).then_some((frame, dt.min(0.1)))
}

pub(crate) fn airborne_vehicle(e: Entity) -> bool {
    yes(NAT_IS_VEHICLE_ON_ALL_WHEELS, &e) == Ok(false) && is_in_air(e)
}

pub(crate) fn world_velocity(e: Entity) -> Option<Vec3> {
    // False returns the world vector before the local-axis transform at
    // RVA 0x2084b5b. Reject values that set_velocity would clamp.
    let v = unpack_vec3(call(NAT_GET_ENTITY_SPEED_VECTOR, &[e[0], e[1], 0]).ok()?);
    v.iter().all(|x| x.is_finite() && x.abs() <= 180.0).then_some(v)
}

/// Pure script-native impulse scaled by entity mass (force type 1).
pub(crate) fn apply_impulse(e: Entity, f: Vec3) {
    let fx = f[0].clamp(-160.0, 160.0);
    let fy = f[1].clamp(-160.0, 160.0);
    let fz = f[2].clamp(-160.0, 160.0);
    let _ = call(
        NAT_APPLY_FORCE_TO_ENTITY,
        &[
            e[0],
            e[1],
            1,
            pack_xy(fx, fy),
            bits(fz),
            0,
            0,
            0,
            0,
            1,
            1,
            0,
            1,
        ],
    );
}

pub(crate) fn set_velocity(e: Entity, v: Vec3) {
    let vx = v[0].clamp(-180.0, 180.0);
    let vy = v[1].clamp(-180.0, 180.0);
    let vz = v[2].clamp(-180.0, 180.0);
    let _ = call(NAT_SET_ENTITY_VELOCITY, &[e[0], e[1], pack_xy(vx, vy), bits(vz)]);
}

pub(crate) fn set_gravity(e: Entity, on: bool) {
    let _ = call(NAT_SET_ENTITY_HAS_GRAVITY, &[e[0], e[1], u64::from(on)]);
}

pub(crate) fn set_frozen(e: Entity, on: bool) {
    let _ = call(NAT_FREEZE_ENTITY_POSITION, &[e[0], e[1], u64::from(on)]);
}

// Physics wake / collision-wait native facts verified against VISE (MIT) 1.0.2.1 list.
pub(crate) fn set_vehicle_gravity(e: Entity, on: bool) {
    let _ = call(NAT_SET_VEHICLE_GRAVITY, &[e[0], e[1], u64::from(on)]);
}

pub(crate) fn set_collision(e: Entity, on: bool, keep_physics: bool, p3: bool) {
    let _ = call(
        NAT_SET_ENTITY_COLLISION,
        &[
            e[0],
            e[1],
            u64::from(on),
            u64::from(keep_physics),
            u64::from(p3),
        ],
    );
}

pub(crate) fn request_collision_at(p: Vec3) {
    let _ = call(NAT_REQUEST_COLLISION_AT_COORD, &[pack_xy(p[0], p[1]), bits(p[2])]);
}

pub(crate) fn is_waiting_for_world_collision(e: Entity) -> bool {
    yes(NAT_IS_ENTITY_WAITING_FOR_WORLD_COLLISION, &e).unwrap_or(false)
}

pub(crate) fn set_visible(e: Entity) {
    let _ = call(NAT_SET_ENTITY_VISIBLE, &[e[0], e[1], 1]);
}

pub(crate) fn wake_physics(e: Entity) {
    set_frozen(e, false);
    let _ = call(NAT_SET_ENTITY_DYNAMIC, &[e[0], e[1], 1]);
    set_gravity(e, true);
    let _ = call(NAT_ACTIVATE_PHYSICS, &e);
}

/// Rain only. The parked getter and the false setter both resolve the
/// same component (file RVAs 0x4ab183f and 0x5e53abc).
pub(crate) fn unpark_drop(e: Entity) {
    let _ = call(NAT_SET_VEHICLE_PARKED, &[e[0], e[1], 0]);
}

/// Unstick a spawned vehicle: re-enable collision, unfreeze/dynamic, restore
/// vehicle gravity and activate physics (approach per VISE unwake/restore and
/// Kerosene (MIT) fallTick, own implementation).
pub(crate) fn wake_vehicle_physics(e: Entity) {
    set_collision(e, true, true, false);
    set_frozen(e, false);
    let _ = call(NAT_SET_ENTITY_DYNAMIC, &[e[0], e[1], 1]);
    set_vehicle_gravity(e, true);
    let _ = call(NAT_ACTIVATE_PHYSICS, &e);
    set_visible(e);
}

/// Shared post-spawn setup for vehicles, peds and objects: enable collision,
/// wake dynamic physics + gravity, then the caller applies velocity last.
pub(crate) fn prepare_spawn_physics(e: Entity, is_vehicle: bool) {
    if is_vehicle {
        wake_vehicle_physics(e);
    } else {
        set_collision(e, true, true, false);
        wake_physics(e);
    }
}

pub(crate) fn set_coords_no_offset(e: Entity, p: Vec3) {
    let _ = call(
        NAT_SET_ENTITY_COORDS_NO_OFFSET,
        &[e[0], e[1], pack_xy(p[0], p[1]), bits(p[2]), 0, 0, 0, bits(-1.0)],
    );
}

pub(crate) fn set_rotation(e: Entity, rot: Vec3) {
    let _ = call(
        NAT_SET_ENTITY_ROTATION,
        &[e[0], e[1], pack_xy(rot[0], rot[1]), bits(rot[2]), 2, 1],
    );
}

pub(crate) fn set_invincible(e: Entity, on: bool) {
    let _ = call(NAT_SET_ENTITY_INVINCIBLE, &[e[0], e[1], u64::from(on)]);
}

pub(crate) fn set_no_collision(a: Entity, b: Entity, keep_disabled: bool) {
    let _ = call(
        NAT_SET_ENTITY_NO_COLLISION_ENTITY,
        &[a[0], a[1], b[0], b[1], u64::from(keep_disabled)],
    );
}

pub(crate) fn set_can_ragdoll(ped: Entity, on: bool) {
    let _ = call(NAT_SET_PED_CAN_RAGDOLL, &[ped[0], ped[1], u64::from(on)]);
}

pub(crate) fn is_ragdoll(ped: Entity) -> bool {
    yes(NAT_IS_PED_RAGDOLL, &ped).unwrap_or(false)
}

pub(crate) fn is_falling(ped: Entity) -> bool {
    yes(NAT_IS_PED_FALLING, &ped).unwrap_or(false)
}

pub(crate) fn is_jumping(ped: Entity) -> bool {
    yes(NAT_IS_PED_JUMPING, &ped).unwrap_or(false)
}

pub(crate) fn is_shooting(ped: Entity) -> bool {
    yes(NAT_IS_PED_SHOOTING, &ped).unwrap_or(false)
}

pub(crate) fn is_melee(ped: Entity) -> bool {
    yes(NAT_IS_PED_IN_MELEE_COMBAT, &ped).unwrap_or(false)
}

pub(crate) fn melee_target(ped: Entity) -> Option<Entity> {
    let t = call(NAT_GET_MELEE_TARGET_FOR_PED, &ped).ok()?;
    (t != [0, 0] && exists(t)).then_some(t)
}

pub(crate) fn is_dead_or_dying(ped: Entity) -> bool {
    yes(NAT_IS_PED_DEAD_OR_DYING, &[ped[0], ped[1], 1]).unwrap_or(false)
}

pub(crate) fn damaged_by(victim: Entity, attacker: Entity) -> bool {
    yes(
        NAT_HAS_ENTITY_BEEN_DAMAGED_BY_ENTITY,
        &[victim[0], victim[1], attacker[0], attacker[1], 1, 0],
    )
    .unwrap_or(false)
}

pub(crate) fn clear_last_damage(e: Entity) {
    let _ = call(NAT_CLEAR_ENTITY_LAST_DAMAGE_ENTITY, &e);
}

pub(crate) fn offset_world(e: Entity, off: Vec3) -> Result<Vec3> {
    let v = unpack_vec3(call(
        NAT_GET_OFFSET_IN_WORLD_COORDS,
        &[e[0], e[1], pack_xy(off[0], off[1]), bits(off[2])],
    )?);
    if !finite3(v) {
        return Err("invalid offset");
    }
    Ok(v)
}

pub(crate) fn shake_cam(amp: f32) {
    let _ = call(NAT_SHAKE_GAMEPLAY_CAM, &[joaat("JOLT_SHAKE") as u64, bits(amp)]);
}

/// Converts GTA VI gameplay camera Euler rotation in radians (`[pitch, roll, yaw]`,
/// order 2) to a unit forward direction vector (`yaw 0 = +Y`, `+PI/2 = -X`).
pub(crate) fn cam_dir_from_rad(rot_rad: Vec3) -> Vec3 {
    let (p, h) = (rot_rad[0], rot_rad[2]);
    [-h.sin() * p.cos(), h.cos() * p.cos(), p.sin()]
}

/// Converts a unit direction vector into GTA VI entity Euler rotation in radians
/// (`[pitch_rad, 0.0, yaw_rad]`, order 2) for `SET_ENTITY_ROTATION` and `spawnVehicle`
/// heading (both use radians on build 1.0.2.1).
pub(crate) fn dir_to_rot_rad(dir: Vec3) -> Vec3 {
    let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
    if len < 1e-5 {
        return [0.0, 0.0, 0.0];
    }
    let (dx, dy, dz) = (dir[0] / len, dir[1] / len, (dir[2] / len).clamp(-1.0, 1.0));
    let pitch = dz.asin();
    let yaw = (-dx).atan2(dy);
    [pitch, 0.0, yaw]
}

/// Converts a radians Euler vector to degrees for human-readable logging.
pub(crate) fn rot_rad_to_deg(rot_rad: Vec3) -> Vec3 {
    rot_rad.map(f32::to_degrees)
}

/// Returns `(cam_pos, cam_rot_rad, cam_forward_dir)`.
/// On GTA VI 1.0.2.1 both `GET_GAMEPLAY_CAM_ROT` and `SET_ENTITY_ROTATION` use radians.
pub(crate) fn cam_pose() -> Result<(Vec3, Vec3, Vec3)> {
    let from = unpack_vec3(call(NAT_GET_GAMEPLAY_CAM_COORD, &[])?);
    let rot_rad = unpack_vec3(call(NAT_GET_GAMEPLAY_CAM_ROT, &[2])?);
    if !finite3(from) || !rot_rad.iter().all(|v| v.is_finite()) {
        return Err("invalid camera");
    }
    let dir = cam_dir_from_rad(rot_rad);
    Ok((from, rot_rad, dir))
}

/// Best-effort weapon muzzle / right-hand world position for gun-origin launches.
/// Returns `Some((pos, "muzzle" | "hand"))` if valid and close to the player ped.
pub(crate) fn weapon_muzzle_pos(me: Entity, player_origin: Vec3) -> Option<(Vec3, &'static str)> {
    if let Ok(weap) = call(NAT_GET_WEAPON_ENTITY, &[me[0], me[1], 0])
        && weap != [0, 0]
        && exists(weap)
        && let Ok(pos) = coords(weap)
        && dist3(pos, player_origin) <= 3.5
    {
        return Some((pos, "muzzle"));
    }
    // Right-hand bone fallback (SKEL_R_Hand = 0xDEAD / 57005); verify proximity to player.
    if let Ok(raw) = call(NAT_GET_PED_BONE_COORDS, &[me[0], me[1], 0xDEAD, 0, 0]) {
        let pos = unpack_vec3(raw);
        if finite3(pos) && dist3(pos, player_origin) <= 2.5 {
            return Some((pos, "hand"));
        }
    }
    None
}

pub(crate) fn aimed_entity() -> Option<Entity> {
    let pid = call(NAT_PLAYER_ID, &[]).ok()?[0];
    if pid >= 255 {
        return None;
    }
    #[repr(align(16))]
    struct Out(Entity);
    // Check free-aim reticle first, then controller lock-on target.
    for hash in [NAT_GET_FREE_AIM_ENTITY, NAT_GET_TARGET_ENTITY] {
        let mut out = Out([0, 0]);
        if yes(hash, &[pid, out.0.as_mut_ptr() as u64]).unwrap_or(false)
            && out.0 != [0, 0]
            && exists(out.0)
        {
            return Some(out.0);
        }
    }
    None
}

pub(crate) fn is_free_aiming() -> bool {
    call(NAT_PLAYER_ID, &[])
        .ok()
        .filter(|r| r[0] < 255)
        .is_some_and(|r| yes(NAT_IS_PLAYER_FREE_AIMING, &[r[0]]).unwrap_or(false))
}

pub(crate) fn los_probe(
    from: Vec3,
    to: Vec3,
    flags: i32,
    ignore: Entity,
) -> Option<(Vec3, Option<Entity>)> {
    let handle = call(
        NAT_START_SHAPE_TEST,
        &[
            pack_xy(from[0], from[1]),
            bits(from[2]),
            pack_xy(to[0], to[1]),
            bits(to[2]),
            flags as u32 as u64,
            ignore[0],
            ignore[1],
            7,
        ],
    )
    .ok()?;
    #[repr(align(16))]
    struct AlignedU64([u64; 4]);
    #[repr(align(16))]
    struct AlignedVec([f32; 4]);
    let mut hit = AlignedU64([0u64; 4]);
    let mut end = AlignedVec([0.0; 4]);
    let mut normal = AlignedVec([0.0; 4]);
    let mut ent = AlignedU64([0u64; 4]);
    let st = call(
        NAT_GET_SHAPE_TEST_RESULT,
        &[
            handle[0],
            hit.0.as_mut_ptr() as u64,
            end.0.as_mut_ptr() as u64,
            normal.0.as_mut_ptr() as u64,
            ent.0.as_mut_ptr() as u64,
            0,
        ],
    )
    .ok()?[0] as u32;
    if st != 2 || (hit.0[0] & 0xFF) == 0 {
        return None;
    }
    let pos = [end.0[0], end.0[1], end.0[2]];
    if !finite3(pos) {
        return None;
    }
    let hit_ent = [ent.0[0], ent.0[1]];
    let hit_ent = (hit_ent != [0, 0] && exists(hit_ent)).then_some(hit_ent);
    Some((pos, hit_ent))
}

pub(crate) fn camera_hit(range: f32, ignore: Entity) -> Option<(Vec3, Option<Entity>)> {
    let (from, _, dir) = cam_pose().ok()?;
    let to = [
        from[0] + dir[0] * range,
        from[1] + dir[1] * range,
        from[2] + dir[2] * range,
    ];
    los_probe(from, to, -1, ignore)
}

pub(crate) fn ground_z(at: Vec3, fallback: f32) -> f32 {
    let mut gz = f32::NAN;
    let mut normal = NativeVector::from([0.0, 0.0, 0.0]);
    let ok = yes(
        spawn_placement::GROUND,
        &[
            pack_xy(at[0], at[1]),
            bits(at[2] + 5.0),
            std::ptr::addr_of_mut!(gz) as u64,
            std::ptr::addr_of_mut!(normal) as u64,
        ],
    )
    .unwrap_or(false);
    if ok && gz.is_finite() && (gz - fallback).abs() < 60.0 {
        gz
    } else {
        fallback
    }
}

pub(crate) fn front_placement(me: Entity, origin: Vec3, dist: f32, lift: f32) -> Option<spawn_placement::Placement> {
    spawn_placement::query(me, origin, dist, 0.0, lift, |h, args| call(h, args).ok())
}

/// Pure parser for GTA VI's managed script entity array header/elements.
/// Layout (build 1.0.2.1, approach per Kerosene MIT):
/// q[0]=type, q[1]=reserved, q[2]=count (offset +0x10), q[3]=capacity,
/// q[4]=element type, q[5 + i*2..7 + i*2]=16-byte Entity handle (offset +0x28 + i*16).
pub(crate) fn parse_managed_array(
    arr: usize,
    max: usize,
    read_u64: impl Fn(usize) -> Option<u64>,
) -> Vec<Entity> {
    let mut out = Vec::new();
    if arr < 0x10000 || arr % 8 != 0 {
        return out;
    }
    let Some(count_raw) = read_u64(arr + 0x10) else {
        return out;
    };
    if count_raw > 512 {
        return out;
    }
    let count = (count_raw as usize).min(max);
    out.reserve(count);
    for i in 0..count {
        let base = arr + 0x28 + i * 16;
        let (Some(a), Some(b)) = (read_u64(base), read_u64(base + 8)) else {
            break;
        };
        let pair = [a, b];
        if pair != [0, 0] && !out.contains(&pair) {
            out.push(pair);
        }
    }
    out
}

fn read_managed_entities(arr_ptr: u64, max: usize) -> Vec<Entity> {
    parse_managed_array(arr_ptr as usize, max, |addr| {
        read::<8>(addr).map(u64::from_le_bytes)
    })
}

pub(crate) fn nearby_peds(me: Entity, max: usize) -> Vec<Entity> {
    #[repr(align(16))]
    struct ManagedBuf([u64; 8]);
    let mut buf = ManagedBuf([0; 8]);
    if call(
        NAT_GET_PED_NEARBY_PEDS,
        &[me[0], me[1], buf.0.as_mut_ptr() as u64, 0xFFFF_FFFF],
    )
    .is_ok()
    {
        read_managed_entities(buf.0[0], max)
    } else {
        Vec::new()
    }
}

pub(crate) fn nearby_vehicles(me: Entity, max: usize) -> Vec<Entity> {
    #[repr(align(16))]
    struct ManagedBuf([u64; 8]);
    let mut buf = ManagedBuf([0; 8]);
    if call(
        NAT_GET_PED_NEARBY_VEHICLES,
        &[me[0], me[1], buf.0.as_mut_ptr() as u64],
    )
    .is_ok()
    {
        read_managed_entities(buf.0[0], max)
    } else {
        Vec::new()
    }
}

// --- Fire, explosions, vehicles ---
pub(crate) fn add_explosion(at: Vec3, kind: i32, scale: f32, audible: bool, invisible: bool, shake: f32) {
    let _ = call(
        NAT_ADD_EXPLOSION,
        &[
            pack_xy(at[0], at[1]),
            bits(at[2]),
            kind as u32 as u64,
            bits(scale),
            u64::from(audible),
            u64::from(invisible),
            bits(shake),
        ],
    );
}

pub(crate) fn explode_vehicle(v: Entity) {
    let _ = call(NAT_EXPLODE_VEHICLE, &[v[0], v[1], 1, 0, 0, 0]);
}

pub(crate) fn repair_vehicle(v: Entity) {
    let _ = call(NAT_SET_VEHICLE_FIXED, &v);
    let _ = call(NAT_SET_VEHICLE_ENGINE_HEALTH, &[v[0], v[1], bits(1000.0)]);
    let _ = call(NAT_SET_VEHICLE_BODY_HEALTH, &[v[0], v[1], bits(1000.0)]);
    let _ = call(NAT_SET_VEHICLE_PETROL_HEALTH, &[v[0], v[1], bits(1000.0)]);
}

pub(crate) fn set_vehicle_forward_speed(v: Entity, spd: f32) {
    let _ = call(NAT_SET_VEHICLE_FORWARD_SPEED, &[v[0], v[1], bits(spd), 0]);
}

pub(crate) fn start_script_fire(at: Vec3) {
    let _ = call(
        NAT_START_SCRIPT_FIRE,
        &[pack_xy(at[0], at[1]), bits(at[2]), bits(25.0), 0, bits(1.0), 0],
    );
}

pub(crate) fn stop_fire_in_range(at: Vec3, radius: f32) {
    let _ = call(
        NAT_STOP_FIRE_IN_RANGE,
        &[pack_xy(at[0], at[1]), bits(at[2]), bits(radius)],
    );
}

pub(crate) fn start_entity_fire(e: Entity) {
    let _ = call(NAT_START_ENTITY_FIRE, &[e[0], e[1], bits(0.0), 0, 0]);
}

pub(crate) fn stop_entity_fire(e: Entity) {
    let _ = call(NAT_STOP_ENTITY_FIRE, &[e[0], e[1], 1, 1]);
}

pub(crate) fn is_on_fire(e: Entity) -> bool {
    yes(NAT_IS_ENTITY_ON_FIRE, &e).unwrap_or(false)
}

// --- Particle effects (`core` asset) & light ---
pub(crate) fn ptfx_ready() -> bool {
    if yes(NAT_HAS_PTFX_ASSET_LOADED, &[PTFX_CORE as u64]).unwrap_or(false) {
        return true;
    }
    let _ = call(NAT_REQUEST_PTFX_ASSET, &[PTFX_CORE as u64]);
    false
}

pub(crate) fn ptfx_start_at(fx: u32, at: Vec3, scale: f32) -> i32 {
    if !ptfx_ready() {
        return 0;
    }
    let _ = call(NAT_USE_PTFX_ASSET, &[PTFX_CORE as u64]);
    call(
        NAT_START_PTFX_LOOPED_AT_COORD,
        &[
            fx as u64,
            pack_xy(at[0], at[1]),
            bits(at[2]),
            0,
            0,
            bits(scale),
            0,
            0,
            0,
            0,
            0,
        ],
    )
    .map(|r| r[0] as i32)
    .unwrap_or(0)
}

pub(crate) fn ptfx_start_on_entity(fx: u32, e: Entity, off: Vec3, scale: f32) -> i32 {
    if !ptfx_ready() {
        return 0;
    }
    let _ = call(NAT_USE_PTFX_ASSET, &[PTFX_CORE as u64]);
    call(
        NAT_START_PTFX_LOOPED_ON_ENTITY,
        &[
            fx as u64,
            e[0],
            e[1],
            pack_xy(off[0], off[1]),
            bits(off[2]),
            0,
            0,
            bits(scale),
            0,
            0,
            0,
            0,
            0,
        ],
    )
    .map(|r| r[0] as i32)
    .unwrap_or(0)
}

pub(crate) fn ptfx_move(handle: i32, at: Vec3) {
    if handle <= 0 {
        return;
    }
    let _ = call(
        NAT_SET_PTFX_LOOPED_OFFSETS,
        &[handle as u32 as u64, pack_xy(at[0], at[1]), bits(at[2]), 0, 0],
    );
}

pub(crate) fn ptfx_exists(handle: i32) -> bool {
    handle > 0 && yes(NAT_DOES_PTFX_LOOPED_EXIST, &[handle as u32 as u64]).unwrap_or(false)
}

pub(crate) fn ptfx_release(handle: &mut i32) {
    if *handle > 0 {
        let _ = call(NAT_STOP_PTFX_LOOPED, &[*handle as u32 as u64, 0]);
        *handle = 0;
    }
}

pub(crate) fn ptfx_stop(handle: &mut i32) {
    if *handle > 0 {
        let h = *handle as u32 as u64;
        let _ = call(NAT_STOP_PTFX_LOOPED, &[h, 0]);
        let _ = call(NAT_REMOVE_PTFX, &[h, 0]);
        *handle = 0;
    }
}

pub(crate) fn draw_light(at: Vec3, r: i32, g: i32, b: i32, range: f32, intensity: f32) {
    let _ = call(
        NAT_DRAW_LIGHT_WITH_RANGE,
        &[
            pack_xy(at[0], at[1]),
            bits(at[2]),
            r as u64,
            g as u64,
            b as u64,
            bits(range),
            bits(intensity),
        ],
    );
}

// --- Model streaming, spawning, safe deletion of Sandbox-owned entities ---
pub(crate) fn model_valid_vehicle(key: u64) -> bool {
    yes(NAT_IS_MODEL_VALID, &[key]).unwrap_or(false)
        && yes(NAT_IS_MODEL_A_VEHICLE, &[key]).unwrap_or(false)
}

pub(crate) fn model_valid_ped(key: u64) -> bool {
    yes(NAT_IS_MODEL_VALID, &[key]).unwrap_or(false)
        && yes(NAT_IS_MODEL_A_PED, &[key]).unwrap_or(false)
}

pub(crate) fn model_valid_object(key: u64) -> bool {
    yes(NAT_IS_MODEL_VALID, &[key]).unwrap_or(false)
        && yes(NAT_IS_MODEL_AN_OBJECT, &[key]).unwrap_or(false)
}

pub(crate) fn request_model(key: u64) {
    let _ = call(NAT_REQUEST_MODEL, &[key, 0]);
}

pub(crate) fn model_loaded(key: u64) -> bool {
    yes(NAT_HAS_MODEL_LOADED, &[key]).unwrap_or(false)
}

pub(crate) fn release_model(key: u64) {
    let _ = call(NAT_RELEASE_MODEL, &[key]);
}

pub(crate) fn spawn_vehicle(key: u64, pos: Vec3, heading: f32) -> Result<Entity> {
    let spawn = API
        .get()
        .and_then(|a| a.spawn_vehicle)
        .ok_or("spawnVehicle unavailable")?;
    let nv = NativeVector::from(pos);
    let mut ent: Entity = [0, 0];
    let ok = unsafe { spawn(key, &nv, heading, &mut ent) };
    if ok == 0 || ent == [0, 0] || !exists(ent) {
        return Err("spawnVehicle failed");
    }
    crate::vehicle_tools::garage::queue_tracker_removal(ent, key, "sandbox");
    Ok(ent)
}

pub(crate) fn spawn_ped(key: u64, pos: Vec3, heading: f32) -> Result<Entity> {
    let spawn = API
        .get()
        .and_then(|a| a.spawn_ped)
        .ok_or("spawnPed unavailable")?;
    let nv = NativeVector::from(pos);
    let mut ent: Entity = [0, 0];
    let ok = unsafe { spawn(key, &nv, heading, &mut ent) };
    if ok == 0 || ent == [0, 0] || !exists(ent) {
        return Err("spawnPed failed");
    }
    Ok(ent)
}

pub(crate) fn spawn_object(key: u64, pos: Vec3) -> Result<Entity> {
    let spawn = API
        .get()
        .and_then(|a| a.spawn_object)
        .ok_or("spawnObject unavailable")?;
    let nv = NativeVector::from(pos);
    let mut ent: Entity = [0, 0];
    let ok = unsafe { spawn(key, &nv, &mut ent) };
    if ok == 0 || ent == [0, 0] || !exists(ent) {
        return Err("spawnObject failed");
    }
    Ok(ent)
}

/// Deletes an entity that Sandbox itself spawned. Verifies DOES_ENTITY_EXIST
/// before and after. Returns `Ok(true)` if confirmed gone, `Ok(false)` if
/// already gone or vehicle deletion is deferred to the next game frame.
pub(crate) fn delete_owned(e: Entity, vehicle: bool) -> Result<bool> {
    if e == [0, 0] || !exists(e) {
        return Ok(false);
    }
    if !is_mission(e) {
        let _ = call(NAT_SET_ENTITY_AS_MISSION_ENTITY, &[e[0], e[1], 1, 1]);
    }
    let mut arg = e;
    let hash = if vehicle { NAT_DELETE_VEHICLE } else { NAT_DELETE_ENTITY };
    call(hash, &[std::ptr::addr_of_mut!(arg) as u64])?;
    if !exists(e) {
        return Ok(true);
    }
    // Vehicles use a deferred delete queue in GTA VI; retry next tick if still alive.
    if vehicle {
        Ok(false)
    } else {
        let mut rel = e;
        let _ = call(NAT_SET_ENTITY_AS_NO_LONGER_NEEDED, &[std::ptr::addr_of_mut!(rel) as u64]);
        Err("delete unconfirmed")
    }
}

pub(crate) fn clear_tasks(ped: Entity, immediately: bool) {
    let h = if immediately {
        NAT_CLEAR_PED_TASKS_IMMEDIATELY
    } else {
        NAT_CLEAR_PED_TASKS
    };
    let _ = call(h, &[ped[0], ped[1], 0, 0]);
}

pub(crate) fn knock_out_ped(ped: Entity) {
    let _ = call(NAT_TASK_KNOCKED_OUT, &[ped[0], ped[1], 0, 0]);
}

pub(crate) fn equip_unarmed(ped: Entity) {
    if let Ok(r) = call(NAT_DEFAULT_UNARMED_WEAPON, &ped)
        && r[0] as u32 != 0
    {
        let _ = call(
            NAT_SET_CURRENT_PED_WEAPON,
            &[ped[0], ped[1], r[0] as u32 as u64, 1, 0, 0, 0, 0],
        );
    }
}

pub(crate) fn set_zombie_combat(ped: Entity, on: bool) {
    let _ = call(NAT_SET_BLOCKING_EVENTS, &[ped[0], ped[1], u64::from(on)]);
    if on {
        let _ = call(NAT_SET_PED_COMBAT_ATTRS, &[ped[0], ped[1], 46, 1]);
        let _ = call(NAT_SET_PED_COMBAT_ATTRS, &[ped[0], ped[1], 5, 1]);
    } else {
        clear_tasks(ped, false);
    }
}

pub(crate) fn task_combat(ped: Entity, target: Entity) {
    if !yes(NAT_IS_PED_IN_COMBAT, &[ped[0], ped[1], target[0], target[1]]).unwrap_or(false) {
        let _ = call(
            NAT_TASK_COMBAT_PED,
            &[ped[0], ped[1], target[0], target[1], 0, 0, 0, 0],
        );
    }
}
