use super::*;
use super::density;
use super::filters;
use super::modes;
use super::weather_catalog::WEATHER_TYPES;
use crate::log;
use std::{
    collections::VecDeque,
    ffi::c_void,
    sync::OnceLock,
    time::{Duration, Instant},
};
use windows::{
    Win32::System::{LibraryLoader::*, Threading::GetCurrentProcess},
    core::{PCWSTR, s},
};
type Entity = [u64; 2];
type Result<T> = std::result::Result<T, &'static str>;
mod browser;
type SpawnFn = unsafe extern "C-unwind" fn(u64, *const crate::spawn_placement::NativeVector, f32, *mut Entity) -> i32;
type GiveFn = unsafe extern "C-unwind" fn(*const Entity, u32) -> i32;
struct Api {
    init: unsafe extern "C-unwind" fn(u64),
    push: unsafe extern "C-unwind" fn(u64),
    call: unsafe extern "C-unwind" fn() -> *const u64,
    exists: unsafe extern "C-unwind" fn(u64) -> u8,
    spawn: Option<SpawnFn>,
    object: Option<browser::ObjectFn>,
    give: Option<GiveFn>,
    base: usize,
    size: usize,
}
static API: OnceLock<Api> = OnceLock::new();
static LIVE: Mutex<Option<Runtime>> = Mutex::new(None);
fn api() -> &'static Api {
    API.get().unwrap()
}
pub(super) fn init(vh: HMODULE, base: usize, size: usize) {
    unsafe {
        macro_rules! export {
            ($name:literal,$ty:ty) => {
                GetProcAddress(vh, s!($name)).map(|f| std::mem::transmute::<_, $ty>(f))
            };
        }
        let (Some(init), Some(push), Some(call), Some(exists)) = (
            export!("nativeInit", unsafe extern "C-unwind" fn(u64)),
            export!("nativePush64", unsafe extern "C-unwind" fn(u64)),
            export!("nativeCall", unsafe extern "C-unwind" fn() -> *const u64),
            export!("nativeExists", unsafe extern "C-unwind" fn(u64) -> u8),
        ) else {
            log("world: native exports unavailable");
            return;
        };
        if API
            .set(Api {
                init,
                push,
                call,
                exists,
                object: export!("spawnObject", browser::ObjectFn),
                spawn: export!("spawnPed", SpawnFn),
                give: export!("giveWeapon", GiveFn),
                base,
                size,
            })
            .is_err()
        {
            return;
        }
        let mut module = HMODULE::default();
        let mut cleanup = false;
        if let Some(register) = export!(
            "unloadHandlerRegister",
            unsafe extern "C" fn(HMODULE, extern "C" fn())
        ) && GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            PCWSTR(unload as *const () as *const u16),
            &mut module,
        )
        .is_ok()
        {
            register(module, unload);
            cleanup = true;
        }
        log(format!(
            "world: ViceHook spawn={} equipment={} unload={cleanup}",
            api().spawn.is_some(),
            api().give.is_some()
        ));
    }
}
extern "C" fn unload() {
    crate::tabs::sandbox::stop();
    if let Ok(mut lock) = LIVE.try_lock()
        && let Some(rt) = lock.as_mut()
    {
        let _ = rt.reset();
        rt.browser.unload();
    }
    let _ = super::flood::restore("unload");
    density::uninstall();
    super::missions::unload();
}
fn has(h: u64) -> bool {
    unsafe { (api().exists)(h) != 0 }
}
fn all(ids: &[u64]) -> bool {
    ids.iter().copied().all(has)
}
fn call(h: u64, args: &[u64]) -> Result<Entity> {
    if !has(h) {
        return Err("missing native");
    }
    unsafe {
        (api().init)(h);
        for a in args {
            (api().push)(*a)
        }
        let p = (api().call)();
        if p.is_null() {
            return Err("null return slot");
        }
        Ok([p.read_unaligned(), p.add(1).read_unaligned()])
    }
}
fn yes(h: u64, args: &[u64]) -> Result<bool> {
    Ok(call(h, args)?[0] as u32 != 0)
}
fn get(h: u64) -> Result<u32> {
    Ok(call(h, &[])?[0] as u32)
}
fn float(x: f32) -> u64 {
    x.to_bits() as u64
}
fn scalar(x: u64) -> f32 {
    f32::from_bits(x as u32)
}
fn pack_xy(x: f32, y: f32) -> u64 {
    (x.to_bits() as u64) | ((y.to_bits() as u64) << 32)
}
fn pack_vec(p: [f32; 3]) -> (u64, u64) {
    (pack_xy(p[0], p[1]), float(p[2]))
}
fn guard_side(index: usize) -> f32 {
    if index % 2 == 0 {
        1.6 * (1.0 + (index / 2) as f32 * 0.5)
    } else {
        -1.6 * (1.0 + (index / 2) as f32 * 0.5)
    }
}
fn guard_offsets(index: usize) -> (f32, f32) {
    (guard_side(index), -2.2)
}
// Native IDs and cell counts checked against ViceHook SDK for PE 1794606036.
const HOURS: u64 = 0x3D4E6E6637D30DF7;
const MINUTES: u64 = 0x47DC2440B1E9DDCE;
const SET_TIME: u64 = 0x04D21127C5AD3A60;
const PAUSE: u64 = 0x6D40C881B2E5A6F3;
const LENGTH: u64 = 0x9AFE13AD1B3472ED;
const SET_LENGTH: u64 = 0xB7253097FB1124C7;
const WEATHER: u64 = 0x01F6A4A5A6E8B0E5;
const RELEASE: u64 = 0xECE1B51627A201A3;
const NEXT: u64 = 0x09D5557CAEFDE2C9;
const GRAVITY: u64 = 0x469B4D7149A5CD26;
const SCALE: u64 = 0xAF7AB7A9697D509F;
const TRAFFIC_DENSITY: u64 = 0x03D84ECC9F9C8B14;
const PEOPLE_DENSITY: u64 = 0x20E10293D13ADD21;
// _SET_AMBIENT_PED_DENSITY_MULTIPLIER_THIS_FRAME. The ped multiplier alone
// does not cover the ambient spawn path; both are reset by the game each frame.
const AMBIENT_DENSITY: u64 = 0x1DF591DA54F2AAC0;
// Readback addresses in build 1.0.2.1 (PE timestamp 1794606036).
// SET_VEHICLE_DENSITY writes both RANDOM and PARKED.
const RANDOM_DENSITY_RVA: usize = 0xa4a7d14;
const VEHICLE_EXTRA_DENSITY_RVA: usize = 0xa4a7d18;
const PARKED_DENSITY_RVA: usize = 0xa4a7d20;
const PED_DENSITY_RVA: usize = 0x6dd5880;
const PED_EXTRA_DENSITY_RVA: usize = 0x6dd5884;
const AMBIENT_DENSITY_RVA: usize = 0x6dd5888;
const PED_FACTOR_RVA: usize = 0x6dd5894;
const PLAYER: u64 = 0x6471F11FF69D8A77;
const EXISTS: u64 = 0xD1F0E9882BD42914;
const COORDS: u64 = 0x6C660BB25792A0F9;
const HEADING: u64 = 0x91D0AAF83DCF226A;
const VALID: u64 = 0xF848F103C6D37271;
const PERSON: u64 = 0x292E82253C0F6216;
const REQUEST: u64 = 0x9DB903CF05D701C5;
const LOADED: u64 = 0x622A2E49ED7C4747;
const FREE: u64 = 0xD742B065B5269106;
const CREATE: u64 = 0x84FAC91ED5FE7B56;
const VISIBLE: u64 = 0x37B27ED0E86B4B03;
const IS_VISIBLE: u64 = 0x805BFB3500369134;
const MISSION_ENTITY: u64 = 0xF7D1A79123E63D77;
const LET_GO: u64 = 0xC9AB631CDA6A22BD;
const WANDER: u64 = 0xD8B095E444631F88;
const GROUP: u64 = 0x4B18598A0E9D1ECC;
const GROUP_EXISTS: u64 = 0x060BF4418394F3DD;
const JOIN: u64 = 0x9A24CE4A60CB7F01;
const MEMBER: u64 = 0xCB98EE6E644FE1C7;
const LEAVE: u64 = 0x04EB943D128BFF80;
const INVINCIBLE: u64 = 0x3BD903475A3C78C9;
const VALID_WEAPON: u64 = 0xA30CCB4C6C838EE9;
#[cfg(test)]
const DUKE: u32 = 0x63701876;
const FRAME_COUNT: u64 = 0x030EFF3E882056A7;
// Guard combat/relationship natives (build 1.0.2.1; verified in the native table).
const ADD_REL_GROUP: u64 = 0xD6A6DBC9C781CF9A; // ADD_RELATIONSHIP_GROUP(hash, *id)
const REL_GROUP_GET: u64 = 0x9D26A0FB82422FB7; // GET_PED_RELATIONSHIP_GROUP_HASH
const REL_GROUP_SET: u64 = 0x7D62226D37F58B53; // SET_PED_RELATIONSHIP_GROUP_HASH
const REL_DEFAULT_SET: u64 = 0xAE786617524C0DF9; // SET_PED_RELATIONSHIP_GROUP_DEFAULT_HASH
const REL_DEFAULT_GET: u64 = 0xE84E1C71BD022F0F; // GET_PED_RELATIONSHIP_GROUP_DEFAULT_HASH
const REL_BETWEEN_SET: u64 = 0xC8A5C85240DA1476; // SET_RELATIONSHIP_BETWEEN_GROUPS(rel, group1, group2)
const IS_ENTITY_DEAD_NATIVE: u64 = 0x18AFB44582A4E077; // IS_ENTITY_DEAD(entity)
const REL_BETWEEN_PEDS: u64 = 0xF1508EDE145A52C5;
const USING_SCENARIO: u64 = 0x7F07AEBCA854B5CF;
const COMBAT_FLOAT_SET: u64 = 0xBE1267E300BE4B4E;
const COMBAT_FLOAT_GET: u64 = 0xFAF7F6F5AD20075E;
const LAST_MAN_FLEE_CHANCE: u64 = 8;
const COMBAT_ATTR_SET: u64 = 0xF86A1FE660886B8C; // SET_PED_COMBAT_ATTRIBUTE
const COMBAT_ATTR_GET: u64 = 0x91D61B1C33D4DFA6; // GET_PED_COMBAT_ATTRIBUTE
const FLEE_ATTRS_SET: u64 = 0x837128368F5D2EEC; // SET_PED_FLEE_ATTRIBUTES
const BLOCK_EVENTS: u64 = 0x9268240B607556B2; // SET_BLOCKING_OF_NON_TEMPORARY_EVENTS
const BLOCK_EVENTS_GET: u64 = 0x0FCD5772D974C514; // _GET_BLOCKING_OF_NON_TEMPORARY_EVENTS
const PED_CONFIG_SET: u64 = 0x40BE3B9CE6EC01B3; // SET_PED_CONFIG_FLAG
const PED_CONFIG_GET: u64 = 0x376D4AEC811ACEE7; // GET_PED_CONFIG_FLAG
const IS_PED_FLEEING: u64 = 0xC7E07B7D44331FF4;
const IS_PED_IN_COMBAT: u64 = 0x9959D871B7A60E03;
const CLEAR_PED_TASKS: u64 = 0xE9500D321E10C3ED;
const CLEAR_PED_TASKS_IMMEDIATELY: u64 = 0x834CDF67555CB075; // CLEAR_PED_TASKS_IMMEDIATELY(entity, bool, bool)
const TASK_FOLLOW_OFFSET: u64 = 0xCA847381CFB51BD1; // TASK_FOLLOW_TO_OFFSET_OF_ENTITY
const TASK_COMBAT_HATED: u64 = 0x5D642A687E7D4A9E; // TASK_COMBAT_HATED_TARGETS
// Direct guard target natives (1.0.2.1, checked in natives-1794606036.json and
// handlers). TASK_COMBAT_PED handler 0x44C4990 takes 8 cells: guard entity(2),
// target entity(2), uint flags, int cell5, int cell6, int cell7; it forwards
// to 0x44EA980 -> task constructor 0x44EAAB0. All four option cells are 0
// (same zero defaults the old TASK_COMBAT_HATED call used).
const TASK_COMBAT_PED_NATIVE: u64 = 0xF8453B7B0E991B7B;
// GET_CURRENT_TARGET_FOR_PED handler 0x3CD1250 -> 0x3CE2F30 scans the ped's
// combat target entries (type 0x6F175677) and returns the target entity.
const GET_CURRENT_TARGET: u64 = 0x6BFF5F4A3299015D;
const ENTITY_MODEL: u64 = 0x6DEF2C9A2589560C; // GET_ENTITY_MODEL(entity)
const IS_PED_A_PLAYER_NATIVE: u64 = 0x73934974EDACB3CB; // IS_PED_A_PLAYER(entity)
const IS_PED_ARMED: u64 = 0xF5C1568E3496F097;
const WANTED_GET: u64 = 0xF6740262543ACD06; // GET_PLAYER_WANTED_LEVEL
const ROAD_POP_DISABLE: u64 = 0x577DA37A39233D5C; // DISABLE_AMBIENT_ROAD_POPULATION
const ROAD_POP_ENABLE: u64 = 0x1ADD715E436F420B; // ENABLE_AMBIENT_ROAD_POPULATION
const PED_POOL_FREE: u64 = 0x356EA71DCEC88712; // _GET_NUM_FREE_SLOTS_IN_PED_POOL
const WEATHER_STATE: u64 = 0xCBD0EB0DF539864D; // GET_CURR_WEATHER_STATE(w1, w2, blend)
#[cfg(test)]
const THUNDER_HASH: u32 = 0xb677829f;
#[cfg(test)]
const THUNDERSTORM_HASH: u32 = 0x7c1c4a13;
// SET_WEATHER_TYPE(hash, transition, persist, force, float, flags, clear)
// in build 1.0.2.1: transition=1 + persist=1 calls the forced-index setter
// 0x2371E60 (current = next = forced = index), while persist=0 enters
// 0x2370C10 and is silently dropped when the target is not in the active
// cycle rows. flags bit 1 applies the weather table entry immediately;
// bit 0 is the persistent marker stored at +AB461AC.
const WEATHER_FORCE_FLAGS: u64 = 2;
const WEATHER_FORCE_PERSIST_FLAG: u64 = 1;
const WEATHER_CHECK_SECS: [u64; 2] = [2, 10];
const WEATHER_ERROR_LOG_GAP: Duration = Duration::from_secs(2);
// Weather extras (native hashes: ViceHook native table facts for 1.0.2.1).
const WEATHER_FROZEN: u64 = 0x247EEB5028B53208; // _SET_WEATHER_TYPE_FROZEN(bool)
const PREV: u64 = 0x4358CD16B414BD51; // GET_PREV_WEATHER_TYPE_HASH_NAME()
const CLEAR_OVERRIDE: u64 = 0x9001C33C7F5C670E; // CLEAR_OVERRIDE_WEATHER()
const SET_RAIN: u64 = 0xD97CF029E6C203FA; // SET_RAIN(float)
const SET_WIND: u64 = 0x23FB56602FF3D27D; // SET_WIND_SPEED(float)
const GET_WIND: u64 = 0xFBEEAF5B004818B1; // GET_WIND_SPEED()
const FORCE_LIGHTNING: u64 = 0xAEF05F7FC9624A4D; // FORCE_LIGHTNING_FLASH()
// _SET_TIMECYCLE_MODIFIER_BY_HASH(u32 hash): writes the resolved modifier index
// to the script slot immediately (SET_TRANSITION_TIMECYCLE_MODIFIER only sets
// the transition slot, so GET_TIMECYCLE_MODIFIER_INDEX lagged/stayed -1 and a
// later Off could not match its owned index to clear it).
const TC_BY_HASH: u64 = 0xDF6B189FEBC2F881; // _SET_TIMECYCLE_MODIFIER_BY_HASH(hash)
const TC_STRENGTH: u64 = 0x3AB3C0C80248B363; // SET_TIMECYCLE_MODIFIER_STRENGTH(float)
const TC_INDEX: u64 = 0x6C1D4C2C58FAC6BD; // GET_TIMECYCLE_MODIFIER_INDEX()
const TC_CLEAR: u64 = 0x29CB6E04F1C0B50D; // CLEAR_TIMECYCLE_MODIFIER()
const RAIN_MODULES: [(&str, &str); 4] = [
    ("Drizzle", "w_mod_precip_100_drizzle"),
    ("Light Rain", "w_mod_precip_40_rain"),
    ("Rain", "w_mod_precip_100_rain"),
    ("Heavy Rain", "w_mod_precip_100_heavyrain"),
];
const WIND_SPEEDS: [f32; 6] = [-1.0, 0.0, 3.0, 6.0, 9.0, 12.0];
// Snow levels: (weather id, hail module strength, snow level, wind override).
// Approach per Kerosene (MIT): GTA VI has no native snowfall, so the game's
// hail timecycle module (white flakes) sits on a rainy weather plus the snow
// level override that paints snow on cars/grass (guarded build check below).
const SNOW_LEVELS: [(&str, f32, f32, Option<f32>); 6] = [
    ("", 0.0, -0.01, None),
    ("AM_Drizzle", 0.6, 0.4, None),
    ("AM_Drizzle", 1.0, 0.6, None),
    ("AM_Rain", 1.0, 0.8, None),
    ("AM_HeavyRain", 1.0, 1.0, None),
    ("AM_HeavyRain", 1.0, 1.0, Some(12.0)),
];
const SNOW_READER_RVA: usize = 0x01f6d020;
const SNOW_LEVEL_RVA: usize = 0x0ab46408;
const SNOW_READER_BYTES: [u8; 12] = [
    0x48, 0x83, 0xec, 0x28, 0xc5, 0xfa, 0x10, 0x05, 0xdc, 0x93, 0xbd, 0x08,
];
// Weather wind source (build 1.0.2.1). The per-frame weather update 0x6E7310
// blends each CWeatherTypeData's WindMin (+0x08) / WindMax (+0x0C) into the
// speed global 0x9E70DA0 and WindDowndraft (+0x14) into 0x9E70DA8; the wind
// manager 0xB0CB60/0xB0D480 copies those into [0x9E44F08] (+0xB0 speed,
// +0x80 direction) that cloth/foliage and GET_WIND_SPEED read. SET_WIND_SPEED
// only sets a minimum floor (0xB0D58A max), so Calm=0 could never calm wind.
// The Wind row writes the three weather-data fields for every type (original
// bits kept for restore), writes the two live globals for an immediate
// readback, and only reasserts if the game changes them.
const WIND_TABLE_COUNT_RVA: usize = 0xab45e80;
const WIND_TABLE_PTR_RVA: usize = 0xab45eb8;
const WIND_ENTRY_SIZE: usize = 0x38;
const WIND_DATA_PTR_OFF: usize = 0x28;
const WIND_MIN_OFF: usize = 0x08;
const WIND_MAX_OFF: usize = 0x0c;
const WIND_DOWNDRAFT_OFF: usize = 0x14;
const WIND_SPEED_RVA: usize = 0x9e70da0;
const WIND_DOWNDRAFT_RVA: usize = 0x9e70da8;
const WIND_CHECK_DELAY: Duration = Duration::from_millis(900);
const WEATHER_SYNC_SECS: [u64; 4] = [1, 3, 10, 46];

// The game's companion relationship group (joaat("companion")); working
// companion/bodyguard configuration uses both current and default group, plus
// this config-flag profile and an explicit follow task instead of relying on
// group AI alone. Flag numbers are build 1.0.2.1 config indices.
pub(super) const GUARD_REL_GROUP: u32 = 0x880E50D5;
// 1.0.2.1 cop-side relationship groups. The first three are listed in
// common.rpf Relationships__GroupsData (hashes are joaat of the keys); SWAT
// and NOOSE are the remaining police-side hashes from the 0x10d7890 hash
// table and are registered with ADD_RELATIONSHIP_GROUP before use so the
// setter resolves them; an unused group is harmless.
pub(super) const GUARD_HOSTILE_GROUPS: [(&str, u32); 5] = [
    ("COP", 0xA49E591C),
    ("REL_PLAYER_COP", 0x7D0B139E),
    ("MILITARY", 0xAD7B8C13),
    ("SWAT", 0x98787966),
    ("NOOSE", 0x08DE2A8B),
];
const RELATIONSHIP_HATE: u64 = 5;
// A newly registered relationship group is constructed by 0x3c60cd0 with its
// 0x132-byte relationship row (group+0x14) zeroed; 0 is the companion enum
// value, so the default state to restore is 0 in both directions.
const RELATIONSHIP_DEFAULT: u64 = 0;
const GUARD_CONFIG_FLAGS: [(u32, bool); 11] = [
    (150, false),
    (280, true),
    (347, true),
    (19, false),
    (222, true),
    (443, true),
    (224, true),
    (193, true),
    (464, false),
    (183, false),
    (232, true),
];
const GUARD_FOLLOW_SPEED: f32 = 2.5;
const GUARD_FOLLOW_DISTANCE: f32 = 2.2;
const GUARD_COMBAT_RADIUS: f32 = 80.0;
// Guard persistence, combat profile, vehicles and direct weapon path
// (build 1.0.2.1 native ids / RVAs, verified in natives-1794606036.json and
// the executable prologues).
const KEEP_TASK: u64 = 0xF043FD1068E2C789; // SET_PED_KEEP_TASK(entity, bool)
const IS_MISSION_ENTITY: u64 = 0xB24B442EEC7E6F09; // IS_ENTITY_A_MISSION_ENTITY(entity)
const COMBAT_ABILITY_SET: u64 = 0xC94D0257389DD3F2; // SET_PED_COMBAT_ABILITY(entity, int)
const COMBAT_RANGE_SET: u64 = 0x4DC1B684C39F98B8; // SET_PED_COMBAT_RANGE(entity, int)
const COMBAT_MOVEMENT_SET: u64 = 0x65042FA8B2635EFF; // SET_PED_COMBAT_MOVEMENT(entity, int)
const GROUP_SEPARATION: u64 = 0x73011B1BBEFD387A; // SET_GROUP_SEPARATION_RANGE(group, float)
const HAS_WEAPON: u64 = 0x770BD74372134FD0; // HAS_PED_GOT_WEAPON(entity, uint, int, bool)
// Build 1794606036, 0x4A8B7F0 tests definition bit 2. The database's
// _IS_WEAPON_SILENT name is provisional. This is not a mixer readback.
const WEAPON_SILENT_HINT: u64 = 0xF5C837D4A7F62435;
const WEAPON_READY: u64 = 0x0D0D98B647F35D6B;
const CURRENT_WEAPON_ENTITY: u64 = 0x650F4A03C4C6F56C;
const SET_CURRENT_WEAPON: u64 = 0xAB6883F352096D4D; // SET_CURRENT_PED_WEAPON(entity, uint, bool, int, bool, bool, int)
const GET_CURRENT_WEAPON: u64 = 0x465FE2ABC5781BB4; // GET_CURRENT_PED_WEAPON(entity, any, int, bool)
const VEHICLE_PED_USING: u64 = 0xE5D157829F6B52FE; // GET_VEHICLE_PED_IS_USING(entity, bool)
const VEHICLE_MAX_PASSENGERS: u64 = 0xEA19D1F9563AA0E3; // GET_VEHICLE_MAX_NUMBER_OF_PASSENGERS(entity)
const VEHICLE_SEAT_FREE: u64 = 0x355B131B1FAD3E4E; // IS_VEHICLE_SEAT_FREE(entity, int)
const PED_INTO_VEHICLE: u64 = 0x61E3F9C208A4F29D; // SET_PED_INTO_VEHICLE(entity, entity, int)
// Build 1794606036, BehaviourFlags in the file image (see WORLD.md).
// Flag meanings and combat-task profile refresh approach per Kerosene (MIT).
// A corporate civilian model can panic independently of the flee bitfield.
const GUARD_COMBAT_PLAN: [(&str, u64, bool); 18] = [
    ("alwaysFight", 7, true),
    ("alwaysFlee", 8, false),
    ("canBeOverwhelmed", 15, false),
    ("disableAllRandomFlee", 36, true),
    ("disableFleeFromCombat", 43, true),
    ("fightArmedWhenUnarmed", 23, true),
    ("canArrest", 13, false),
    ("canCharge", 16, false),
    ("chaseOnFoot", 17, false),
    ("maintainDistance", 76, false),
    ("waitForArea", 78, false),
    ("useCover", 102, false),
    ("disablePinnedDown", 48, true),
    ("disableBuddyShotReaction", 50, true),
    ("fleeVehicleDamaged", 64, false),
    ("fleeInVehicle", 65, false),
    ("fleeAcrossInteriors", 145, false),
    ("intimidatedWhenDisarmed", 161, false),
];
// SET_PED_FLEE_ATTRIBUTES writes a bitfield at [combat component + 0x1580].
// In build 1.0.2.1, 0x3ecaf0 (flee decision) returns 0 when bits 0xa0 are set
// and 1 when bit 0 is set; 0x2023d30 reads bit 0x20 and 0x19e69e0 exits early
// when bit 0x80 is set. Clear the forced/unknown bits first, then enable the
// two block-flee bits. Bits: 0x20 and 0x80.
const FLEE_ATTRS_ALL: u64 = 0x7ff;
const GUARD_FLEE_BLOCK: u64 = 0xa0;
const GUARD_COMBAT_ABILITY: u64 = 2; // professional
const GUARD_COMBAT_RANGE: u64 = 2; // far
const GUARD_COMBAT_MOVEMENT: u64 = 0; // CM_Stationary
// Group separation range is the game's hard membership limit, not follow
// spacing: group update 0x6b56f0 reads [manager+0xffc] and removes members
// farther than this range from the leader, and SET_PED_AS_GROUP_MEMBER
// (0x4be21e0 -> 0x4151920) refuses to add a ped beyond it. The previous 6 m
// value dropped guards while they fought >6 m away and made rejoin fail.
// 250.0 is the engine group-task default stored at 0x615b910.
const GUARD_GROUP_SEPARATION: f32 = 250.0;
const GUARD_RETASK_DISTANCE: f32 = 6.0;
const GUARD_TARGET_RANGE: f32 = 60.0;
const GUARD_TARGET_KEEP_RANGE: f32 = 80.0;

// Direct game functions used by the Weapons tab to add a weapon and equip it.
// Every call site below checks the 16-byte prologue before calling.
const RVA_RESOLVE_ENTITY: usize = 0x0526e340;
const PROLOGUE_RESOLVE_ENTITY: [u8; 16] = [
    0x56, 0x48, 0x83, 0xec, 0x20, 0xe8, 0x86, 0x8f, 0x1c, 0xfb, 0x48, 0x85, 0xc0, 0x74, 0x1e, 0x48,
];
const RVA_PED_INVENTORY: usize = 0x050ab0d0;
const PROLOGUE_PED_INVENTORY: [u8; 16] = [
    0x48, 0x83, 0xec, 0x28, 0xe8, 0x17, 0x00, 0x00, 0x00, 0x48, 0x85, 0xc0, 0x74, 0x09, 0x48, 0x8b,
];
const RVA_ADD_WEAPON: usize = 0x02ee4c60;
const PROLOGUE_ADD_WEAPON: [u8; 16] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xec, 0xd8,
];
const RVA_ADD_WEAPON_AMMO: usize = 0x02ee4ff0;
const PROLOGUE_ADD_WEAPON_AMMO: [u8; 16] = [
    0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x38, 0x48, 0x89, 0xcb, 0x44, 0x89, 0xc1, 0x4c,
];
// Optional inventory count (best effort; the same manager getter the Weapons
// tab uses). Not part of the readiness gate.
const RVA_WEAPON_MANAGER: usize = 0x051cada0;
const PROLOGUE_WEAPON_MANAGER: [u8; 16] = [
    0x89, 0xc8, 0x25, 0x00, 0x00, 0x3e, 0x00, 0x3d, 0x00, 0x00, 0x06, 0x00, 0x75, 0x23, 0x81, 0xe1,
];
const OFF_MANAGER_SLOTS: usize = 0x1488;
const OFF_MANAGER_SLOT_COUNT: usize = 0x1490;
const GUARD_DISMISS_WANDER_SPEED: f32 = 10.0;
const REASON_GUARD_AMMO: u32 = 0x0665_32dd; // joaat("LoadOut")
const REASON_WEAPON_ADD: u32 = 0xe519_1663;
const SLOT_DEFAULT: u32 = 0xa121_2100;
const ENTITY_ID_OFFSET: usize = 0x9c;
const INVENTORY_WEAPONS_OFFSET: usize = 0x190;

fn guard_direct_weapons_ready() -> bool {
    static READY: OnceLock<bool> = OnceLock::new();
    let a = api();
    *READY.get_or_init(|| [
        (RVA_RESOLVE_ENTITY, &PROLOGUE_RESOLVE_ENTITY),
        (RVA_PED_INVENTORY, &PROLOGUE_PED_INVENTORY),
        (RVA_ADD_WEAPON, &PROLOGUE_ADD_WEAPON),
        (RVA_ADD_WEAPON_AMMO, &PROLOGUE_ADD_WEAPON_AMMO),
    ]
    .iter()
    .all(|(rva, want)| {
        rva.checked_add(16).is_some_and(|end| end <= a.size)
            && clear::file_matches(a.base, *rva, *want)
    }))
}
/// First free passenger seat. The game's seat argument is -1 for the driver
/// and 0..max_passengers-1 for passengers (IS_VEHICLE_SEAT_FREE adds one
/// before indexing the seat table in 0x5e8bb50).
fn guard_free_passenger_seat(max_passengers: u32, is_free: impl Fn(u32) -> bool) -> Option<u32> {
    (0..max_passengers.min(15)).find(|&seat| is_free(seat))
}
fn guard_should_retask(dist: f32) -> bool {
    dist > GUARD_RETASK_DISTANCE
}
#[derive(Clone, Copy, Debug, PartialEq)]
struct GuardTargetCandidate {
    ped: Entity,
    model: u32,
    group: u32,
    dist: f32,
    alive: bool,
    hostile: bool,
    engaging: bool,
}
impl GuardTargetCandidate {
    fn selectable(self, range: f32) -> bool {
        // Do not initiate combat with uninvolved military personnel.
        self.retained(range) && (self.engaging || self.group != joaat("military"))
    }
    fn retained(self, keep_range: f32) -> bool {
        self.alive && self.hostile && self.dist.is_finite() && self.dist <= keep_range
    }
}
fn is_hostile_group(hash: u32) -> bool {
    GUARD_HOSTILE_GROUPS.iter().any(|&(_, group)| group == hash)
}
/// Keeps the current cop target until it dies or leaves keep_range (80 m);
/// otherwise picks the nearest live hostile cop within range (60 m), preferring
/// those already engaging the player. Ties break on the entity handle.
fn pick_guard_target(
    current: Option<GuardTargetCandidate>,
    candidates: &[GuardTargetCandidate],
    range: f32,
    keep_range: f32,
) -> Option<GuardTargetCandidate> {
    if let Some(cur) = current
        && cur.retained(keep_range)
    {
        return Some(cur);
    }
    candidates
        .iter()
        .copied()
        .filter(|c| c.selectable(range))
        .min_by(|a, b| {
            b.engaging
                .cmp(&a.engaging)
                .then_with(|| a.dist.total_cmp(&b.dist))
                .then_with(|| a.ped.cmp(&b.ped))
        })
}
// One owner for movement and combat tasks. Neither a flee flag nor distance
// can evict a valid target. A failed acquisition gets one recovery transition,
// never a repeating clear/submit timer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum GuardOrder {
    Hold,
    Follow,
    Assist,
    Fight(Entity),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum CombatPhase {
    Waiting(Instant),
    Active,
    Stalled,
}

#[derive(Clone, Copy, Debug)]
struct Orders {
    order: GuardOrder,
    phase: CombatPhase,
    panic: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Dispatch {
    Keep,
    Clear,
    Send,
    Recover,
}

fn guard_order(
    wanted: bool,
    target: Option<Entity>,
    distance: Option<f32>,
    defending: bool,
    in_combat: bool,
    following: bool,
) -> GuardOrder {
    if wanted && let Some(cop) = target {
        return GuardOrder::Fight(cop);
    }
    if !wanted && defending {
        return GuardOrder::Assist;
    }
    if in_combat {
        return GuardOrder::Hold;
    }
    // Return at 30 m in a chase, resume ordinary spacing once in formation.
    if distance.is_some_and(|d| {
        if wanted && !following {
            d > 30.
        } else {
            guard_should_retask(d)
        }
    }) {
        GuardOrder::Follow
    } else {
        GuardOrder::Hold
    }
}

impl Orders {
    fn new(order: GuardOrder) -> Self {
        Self {
            order,
            phase: CombatPhase::Stalled,
            panic: false,
        }
    }

    fn update(&mut self, next: GuardOrder, panic: bool, engaged: bool, now: Instant) -> Dispatch {
        let changed = self.order != next;
        let interrupted = panic && !self.panic;
        let leaving_fight = matches!(self.order, GuardOrder::Fight(_)) && changed;
        let replacing_follow =
            self.order == GuardOrder::Follow && matches!(next, GuardOrder::Fight(_));
        self.order = next;
        self.panic = panic;
        if next == GuardOrder::Hold {
            self.phase = CombatPhase::Stalled;
            return if interrupted || leaving_fight {
                Dispatch::Clear
            } else {
                Dispatch::Keep
            };
        }
        let fight = matches!(next, GuardOrder::Fight(_));
        if engaged && !panic {
            self.phase = CombatPhase::Active;
            return Dispatch::Keep;
        }
        if changed || (interrupted && !fight) {
            self.phase = CombatPhase::Waiting(now);
            return if panic || leaving_fight || replacing_follow {
                Dispatch::Recover
            } else {
                Dispatch::Send
            };
        }
        if fight {
            match self.phase {
                CombatPhase::Active => {
                    self.phase = CombatPhase::Waiting(now);
                    return if panic {
                        Dispatch::Recover
                    } else {
                        Dispatch::Send
                    };
                }
                CombatPhase::Waiting(start)
                    if now.duration_since(start) >= Duration::from_secs(3) =>
                {
                    self.phase = CombatPhase::Stalled;
                    return Dispatch::Recover;
                }
                _ => {}
            }
        }
        Dispatch::Keep
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct GuardStatus {
    wanted: u32,
    fleeing: bool,
    combat: bool,
    fighting_target: bool,
    member: bool,
    order: GuardOrder,
    aim: Option<Entity>,
    scenario: Option<bool>,
    mission: bool,
    cfg: bool,
    attrs: bool,
    profile: bool,
    blocked: bool,
    mask: bool,
}

fn guard_loss_reason(exists: bool, dead: bool) -> Option<&'static str> {
    if dead {
        Some("dead")
    } else if !exists {
        Some("despawned")
    } else {
        None
    }
}
fn guard_equip_readback_ok(has: bool, got_current: bool, current_hash: u32, hash: u32) -> bool {
    has && got_current && current_hash == hash
}
fn guard_report_armed(native_armed: bool, has_weapon: bool) -> bool {
    native_armed || has_weapon
}
fn guard_rejoin_succeeds(joined: bool, readback: bool) -> bool {
    joined && readback
}
fn guard_rejoin_line(
    ped: Entity,
    index: usize,
    before_flee: bool,
    after_member: bool,
    after_flee: bool,
    action: &str,
    ok: bool,
) -> String {
    format!(
        "world guard rejoin handle={:016x}:{:016x} index={index} before_member=false after_member={after_member} before_flee={before_flee} after_flee={after_flee} action={action} ok={ok}",
        ped[0], ped[1]
    )
}

unsafe extern "system" {
    fn ReadProcessMemory(
        process: *mut c_void,
        source: *const c_void,
        dest: *mut c_void,
        len: usize,
        read: *mut usize,
    ) -> i32;
    fn WriteProcessMemory(
        process: isize,
        address: usize,
        data: *const u8,
        size: usize,
        written: *mut usize,
    ) -> i32;
    fn VirtualProtect(
        address: *mut c_void,
        size: usize,
        new_protect: u32,
        old_protect: *mut u32,
    ) -> i32;
}
fn write_f32_addr(addr: usize, value: f32) -> Result<f32> {
    if addr < 65536 {
        return Err("write target unreadable");
    }
    let old = read::<4>(addr).ok_or("write target unreadable")?;
    let old = f32::from_le_bytes(old);
    let bytes = value.to_le_bytes();
    if old.to_bits() == value.to_bits() {
        return Ok(old);
    }
    let mut protect = 0u32;
    let ok = unsafe {
        VirtualProtect(addr as *mut c_void, 4, 0x04, &mut protect) != 0
    };
    if !ok {
        return Err("VirtualProtect failed");
    }
    let mut written = 0usize;
    let wrote = unsafe {
        WriteProcessMemory(
            GetCurrentProcess().0 as isize,
            addr,
            bytes.as_ptr(),
            4,
            &mut written,
        ) != 0
            && written == 4
    };
    let mut ignored = 0u32;
    unsafe {
        VirtualProtect(addr as *mut c_void, 4, protect, &mut ignored);
    }
    if !wrote {
        return Err("WriteProcessMemory failed");
    }
    if read::<4>(addr) != Some(bytes) {
        return Err("write readback mismatch");
    }
    Ok(old)
}
fn write_f32_rva(rva: usize, value: f32) -> Result<f32> {
    let a = api();
    let addr = a.base.checked_add(rva).ok_or("address overflow")?;
    if rva >= a.size || rva < 0x1000 {
        return Err("address outside image");
    }
    write_f32_addr(addr, value)
        .map_err(|e| if e == "write readback mismatch" { "snow level readback mismatch" } else { e })
}
fn tc_is_ours(current: i32, owned: i32) -> bool {
    current >= 0 && current == owned
}
fn tc_current_index() -> i32 {
    call(TC_INDEX, &[])
        .ok()
        .map(|r| r[0] as u32 as i32)
        .unwrap_or(-1)
}
fn bool_readback(hash: u64) -> Option<bool> {
    if !has(hash) {
        return None;
    }
    call(hash, &[]).ok().map(|r| r[0] as u32 != 0)
}
fn nightvision_readback() -> Option<bool> {
    bool_readback(filters::GET_NIGHTVISION)
}
fn thermal_readback() -> Option<bool> {
    bool_readback(filters::GET_THERMAL)
}
/// The blackout native writes `!disable` to the far-lights enabled byte
/// (0 = far/artificial lights disabled, 1 = enabled).
fn blackout_readback() -> Option<bool> {
    let a = api();
    if a.base < 65536 || filters::FAR_LIGHTS_RVA >= a.size {
        return None;
    }
    read::<1>(a.base + filters::FAR_LIGHTS_RVA).map(|b| b[0] == 0)
}
fn readback_bit(v: Option<bool>) -> &'static str {
    match v {
        Some(true) => "1",
        Some(false) => "0",
        None => "unknown",
    }
}
fn snow_level_ready() -> bool {
    static READY: OnceLock<bool> = OnceLock::new();
    *READY.get_or_init(|| {
        let a = api();
        if a.base < 65536 || a.size <= SNOW_LEVEL_RVA + 4 {
            return false;
        }
        // Verify the snow-level reader against the on-disk file image only,
        // never against live game memory; then require a readable override.
        clear::file_matches(a.base, SNOW_READER_RVA, &SNOW_READER_BYTES)
            && read::<4>(a.base + SNOW_LEVEL_RVA).is_some()
    })
}
fn read<const N: usize>(addr: usize) -> Option<[u8; N]> {
    let mut data = [0; N];
    let mut bytes = 0;
    if addr < 65536 || addr.checked_add(N).is_none() {
        return None;
    }
    (unsafe {
        ReadProcessMemory(
            GetCurrentProcess().0,
            addr as _,
            data.as_mut_ptr().cast(),
            N,
            &mut bytes,
        )
    } != 0
        && bytes == N)
        .then_some(data)
}
fn read_n(addr: usize, len: usize) -> Option<Vec<u8>> {
    let mut data = vec![0u8; len];
    let mut bytes = 0;
    if addr < 65536 || addr.checked_add(len).is_none() {
        return None;
    }
    (unsafe {
        ReadProcessMemory(
            GetCurrentProcess().0,
            addr as _,
            data.as_mut_ptr().cast(),
            len,
            &mut bytes,
        )
    } != 0
        && bytes == len)
        .then_some(data)
}
fn joaat(s: &str) -> u32 {
    let mut h = 0u32;
    for b in s.bytes() {
        h = h
            .wrapping_add(b.to_ascii_lowercase() as u32)
            .wrapping_mul(1025);
        h ^= h >> 6
    }
    h = h.wrapping_mul(9);
    (h ^ (h >> 11)).wrapping_mul(32769)
}
// Names from the game's read-only common.rpf data/timecycle weather.xml
// (CContentsOfWeatherXmlFile/WeatherTypeDatas, build 1.0.2.1). The runtime
// table stores joaat(Name) at the first dword of each 0x38-byte entry.
const WEATHER_NAMES: [(&str, &str); 25] = [
    ("HIGHPRESSURE", "High Pressure"),
    ("SUNNY", "Sunny"),
    ("misty", "Misty"),
    ("Fog", "Fog"),
    ("CLOUDS", "Clouds"),
    ("OVERCAST", "Overcast"),
    ("OVERCASTDARK", "Overcast Dark"),
    ("DRIZZLE", "Drizzle"),
    ("Rain", "Rain"),
    ("THUNDER", "Thunder"),
    ("THUNDERSTORM", "Thunderstorm"),
    ("HURRICANE", "Hurricane"),
    ("Shower", "Shower"),
    ("HAIL", "Hail"),
    ("SandStorm", "Sandstorm"),
    ("calibration", "Calibration"),
    ("CLOUDSCAPE_CLOUDLESS", "Cloudscape Cloudless"),
    ("CLOUDSCAPE_CLEAR", "Cloudscape Clear"),
    ("CLOUDSCAPE_SCATTERED_CLOUDS", "Cloudscape Scattered Clouds"),
    ("CLOUDSCAPE_THINLAYER", "Cloudscape Thin Layer"),
    ("CLOUDSCAPE_THICKLAYER", "Cloudscape Thick Layer"),
    ("CLOUDSCAPE_HURRICANE", "Cloudscape Hurricane"),
    ("CLOUDSCAPE_MIXED", "Cloudscape Mixed"),
    ("CLOUDSCAPE_MIXED_HEAVY", "Cloudscape Mixed Heavy"),
    ("CLOUDSCAPE_TROPICAL_STORM", "Cloudscape Tropical Storm"),
];
fn weather_label(hash: u32) -> Option<&'static str> {
    WEATHER_TYPES
        .iter()
        .find(|(name, _, _)| joaat(name) == hash)
        .map(|&(_, label, _)| label)
        .or_else(|| {
            WEATHER_NAMES
                .iter()
                .find(|(name, _)| joaat(name) == hash)
                .map(|&(_, label)| label)
        })
}
/// 0 main, 1 classic, 2 winter, 3 spring, 4 summer, 5 autumn, 6 mission.
pub(super) fn weather_group_of(hash: u32) -> usize {
    WEATHER_TYPES
        .iter()
        .find(|(name, _, _)| joaat(name) == hash)
        .map(|&(_, _, group)| group as usize)
        .unwrap_or(0)
}
fn weather_name(hash: u32) -> String {
    weather_label(hash)
        .map(str::to_string)
        .unwrap_or_else(|| format!("Weather 0x{hash:08X}"))
}
fn hex_hashes(hashes: &[u32]) -> String {
    if hashes.is_empty() {
        "none".into()
    } else {
        hashes
            .iter()
            .map(|h| format!("0x{h:08X}"))
            .collect::<Vec<_>>()
            .join(",")
    }
}
fn hex_hash_pairs(pairs: &[(u32, u32)]) -> String {
    if pairs.is_empty() {
        "none".into()
    } else {
        pairs
            .iter()
            .map(|&(from, to)| format!("0x{from:08X}({})->0x{to:08X}", weather_name(from)))
            .collect::<Vec<_>>()
            .join(",")
    }
}
fn hex_bytes(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn opt_count(v: Option<u32>) -> String {
    v.map(|x| x.to_string()).unwrap_or_else(|| "unread".into())
}
fn opt_usize(v: Option<usize>) -> String {
    v.map(|x| x.to_string()).unwrap_or_else(|| "unread".into())
}
fn opt_ptr(v: Option<usize>) -> String {
    v.map(|x| format!("0x{x:x}"))
        .unwrap_or_else(|| "unread".into())
}
#[derive(Clone, Debug, PartialEq, Eq)]
enum WeatherGate {
    Ready {
        count: u32,
        ptr: usize,
        matched: usize,
        total: usize,
        unmatched: Vec<u32>,
        unresolvable: Vec<(u32, u32)>,
    },
    MissingNative {
        hash: u64,
        count: Option<u32>,
        ptr: Option<usize>,
    },
    Persistence {
        reason: &'static str,
        count: Option<u32>,
        ptr: Option<usize>,
    },
    Table {
        count: u32,
        ptr: usize,
        reason: &'static str,
    },
}
impl WeatherGate {
    fn text(&self, signatures: &str) -> String {
        match self {
            WeatherGate::Ready {
                count,
                ptr,
                matched,
                total,
                unmatched,
                unresolvable,
            } => format!(
                "gate=ok table_count={count} table_ptr=0x{ptr:x} matched_names={matched}/{total} unresolvable={} unmatched={} {signatures}",
                hex_hash_pairs(unresolvable),
                hex_hashes(unmatched)
            ),
            WeatherGate::MissingNative { hash, count, ptr } => format!(
                "gate=missing_native hash=0x{hash:016x} table_count={} table_ptr={} {signatures}",
                opt_count(*count),
                opt_ptr(*ptr)
            ),
            WeatherGate::Persistence { reason, count, ptr } => format!(
                "gate=persistence reason={reason} table_count={} table_ptr={} {signatures}",
                opt_count(*count),
                opt_ptr(*ptr)
            ),
            WeatherGate::Table { count, ptr, reason } => format!(
                "gate=table table_count={count} table_ptr=0x{ptr:x} reason={reason} {signatures}"
            ),
        }
    }
}
// Diagnostic only: VODKA rewrites game code in memory after mapping, so these
// live bytes may differ from the image file while the data offsets stay valid.
const WEATHER_SIGNATURES: [(usize, &[u8]); 4] = [
    (0x3eb8510, &[0x8b, 0x0d, 0xb6, 0xdc, 0xc8, 0x06]),
    (0x2371ea7, &[0x89, 0x3d, 0x1f, 0x43, 0x7d, 0x08]),
    (0x1cd5238, &[0x8b, 0x15, 0x42, 0x0c, 0xe7, 0x08]),
    (0x1cd5248, &[0x4c, 0x8b, 0x0d, 0x69, 0x0c, 0xe7, 0x08]),
];
fn signature_status() -> String {
    let a = api();
    let mut bad = vec![];
    for &(rva, expected) in &WEATHER_SIGNATURES {
        let Some(seen) = a.base.checked_add(rva).and_then(|p| read_n(p, expected.len()))
        else {
            bad.push(format!("0x{rva:x}:unreadable"));
            continue;
        };
        if seen.as_slice() != expected {
            bad.push(format!(
                "0x{rva:x}:seen={}:expected={}",
                hex_bytes(&seen),
                hex_bytes(expected)
            ));
        }
    }
    if bad.is_empty() {
        "signatures=ok".into()
    } else {
        format!("signatures=mismatch[{}]", bad.join(";"))
    }
}
/// Mirrors engine lookup `0x1CD5210`: walks every `(from, to)` entry in
/// `WeatherTypeIndirectionList` (`+AB45ED4/+AB45ED8`) updating `hash` on match.
fn resolve_weather_hash(mut hash: u32, indirections: &[(u32, u32)]) -> u32 {
    for &(from, to) in indirections {
        if from == hash {
            hash = to;
        }
    }
    hash
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct WeatherListBuild {
    list: Vec<(u32, String)>,
    matched: usize,
    total: usize,
    unmatched: Vec<u32>,
    unresolvable: Vec<(u32, u32)>,
}
/// Builds the selectable weather list from the runtime `WeatherTypes` hashes
/// and `WeatherTypeIndirectionList`. Drops any entry whose resolved hash is
/// absent from `table_hashes` because `0x1CD5210` returns `-1` for it and
/// `SET_WEATHER_TYPE` (`0x3E950F0`) immediately no-ops (e.g. `HAIL -> AM_Hail`
/// in build 1.0.2.1).
fn build_weather_list(table_hashes: &[u32], indirections: &[(u32, u32)]) -> WeatherListBuild {
    let valid_hashes: Vec<u32> = table_hashes
        .iter()
        .copied()
        .filter(|&h| h != 0 && h != u32::MAX)
        .collect();
    let mut list = vec![];
    let mut matched = 0usize;
    let mut total = 0usize;
    let mut unmatched = vec![];
    let mut unresolvable = vec![];
    for &h in &valid_hashes {
        total += 1;
        let resolved = resolve_weather_hash(h, indirections);
        if !valid_hashes.contains(&resolved) {
            unresolvable.push((h, resolved));
            continue;
        }
        if let Some(label) = weather_label(h) {
            matched += 1;
            list.push((h, label.to_string()));
        } else {
            unmatched.push(h);
            list.push((h, weather_name(h)));
        }
    }
    // With real names found, hide the unnamed entries: a list of 100+ hex ids is unusable.
    if matched > 0 {
        list.retain(|(h, _)| weather_label(*h).is_some());
    }
    // Group order for the Weather Group selector; stable keeps table order
    // within one group.
    list.sort_by_key(|(h, _)| weather_group_of(*h));
    WeatherListBuild {
        list,
        matched,
        total,
        unmatched,
        unresolvable,
    }
}
// The lookup at +1CD5210 reads count at +AB45E80, pointer at +AB45EB8 and a
// 0x38 stride. Do not compare live code bytes here: VODKA patches game code
// after mapping. Data reads still use the statically decoded offsets.
fn weather_probe() -> (Vec<(u32, String)>, WeatherGate) {
    let a = api();
    let (count, ptr) = if a.size >= 0xab45ec0 {
        (
            a.base
                .checked_add(0xab45e80)
                .and_then(read::<4>)
                .map(u32::from_le_bytes),
            a.base
                .checked_add(0xab45eb8)
                .and_then(read::<8>)
                .map(usize::from_le_bytes),
        )
    } else {
        (None, None)
    };
    if let Some(hash) = [WEATHER, RELEASE, NEXT].into_iter().find(|&h| !has(h)) {
        return (
            vec![],
            WeatherGate::MissingNative { hash, count, ptr },
        );
    }
    if let Err(reason) = forced_weather() {
        return (
            vec![],
            WeatherGate::Persistence {
                reason,
                count,
                ptr,
            },
        );
    }
    let (Some(count), Some(ptr)) = (count, ptr) else {
        return (
            vec![],
            WeatherGate::Table {
                count: count.unwrap_or(0),
                ptr: ptr.unwrap_or(0),
                reason: "unreadable_header",
            },
        );
    };
    // Live build 1.0.2.1 reports 168 entries (more than weather.xml's 25 named types).
    if !(1..=512).contains(&count) {
        return (
            vec![],
            WeatherGate::Table {
                count,
                ptr,
                reason: "count_out_of_range",
            },
        );
    }
    if ptr < 65536 || ptr % 8 != 0 {
        return (
            vec![],
            WeatherGate::Table {
                count,
                ptr,
                reason: "bad_pointer",
            },
        );
    }
    let mut raw_hashes = Vec::with_capacity(count as usize);
    for i in 0..count as usize {
        let Some(addr) = ptr.checked_add(i * 56) else {
            return (
                vec![],
                WeatherGate::Table {
                    count,
                    ptr,
                    reason: "entry_overflow",
                },
            );
        };
        let Some(bytes) = read::<4>(addr) else {
            return (
                vec![],
                WeatherGate::Table {
                    count,
                    ptr,
                    reason: "entry_unreadable",
                },
            );
        };
        raw_hashes.push(u32::from_le_bytes(bytes));
    }
    let indirections = weather_indirections();
    let built = build_weather_list(&raw_hashes, &indirections);
    if built.list.is_empty() {
        return (
            vec![],
            WeatherGate::Table {
                count,
                ptr,
                reason: "no_entries",
            },
        );
    }
    (
        built.list,
        WeatherGate::Ready {
            count,
            ptr,
            matched: built.matched,
            total: built.total,
            unmatched: built.unmatched,
            unresolvable: built.unresolvable,
        },
    )
}
fn skies() -> Option<Vec<(u32, String)>> {
    let (list, gate) = weather_probe();
    if matches!(gate, WeatherGate::Ready { .. }) {
        Some(list)
    } else {
        None
    }
}
// The persistence setter and clear handler share this signed weather index.
// A different owner (including WeatherFix) wins. Never reassert on a tick.
fn forced_weather() -> Result<i32> {
    let a = api();
    if a.size < 0xab461d0 {
        return Err("unknown persistence layout");
    }
    Ok(i32::from_le_bytes(
        read(a.base + 0xab461cc).ok_or("weather index unavailable")?,
    ))
}
fn clock() -> Result<(usize, usize)> {
    let (h, m) = (get(HOURS)?, get(MINUTES)?);
    if h >= 24 || m >= 60 {
        return Err("invalid clock");
    }
    Ok((h as usize, m as usize))
}
fn player() -> Result<Entity> {
    let p = call(PLAYER, &[])?;
    if p == [0; 2] || !yes(EXISTS, &p)? {
        return Err("no player");
    }
    Ok(p)
}
fn decode_coords(a: u64, b: u64) -> [f32; 3] {
    [scalar(a), scalar(a >> 32), scalar(b)]
}
fn coords(entity: Entity) -> Result<[f32; 3]> {
    let [a, b] = call(COORDS, &[entity[0], entity[1], 0])?;
    let pos = decode_coords(a, b);
    if pos.iter().any(|x| !x.is_finite() || x.abs() > 30000.) {
        return Err("invalid coords");
    }
    Ok(pos)
}
fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    (dx * dx + dy * dy + dz * dz).sqrt()
}
fn read_pose(ped: Entity) -> (bool, Option<[f32; 3]>, Option<bool>) {
    let exists = yes(EXISTS, &ped).unwrap_or(false);
    if !exists {
        return (false, None, None);
    }
    let pos = coords(ped).ok();
    let visible = yes(IS_VISIBLE, &ped).ok();
    (exists, pos, visible)
}
fn present(ped: Entity) -> Result<()> {
    // The installed ViceHook 0.9.1 spawnPed export returns the hidden task
    // entity without calling SET_ENTITY_VISIBLE. Give the ped persistence and
    // show it from this script fiber, then verify both engine flags.
    call(MISSION_ENTITY, &[ped[0], ped[1], 1, 1])?;
    call(VISIBLE, &[ped[0], ped[1], 1])?;
    if !yes(IS_MISSION_ENTITY, &[ped[0], ped[1]])? {
        return Err("ped not a mission entity");
    }
    if !yes(IS_VISIBLE, &[ped[0], ped[1]])? {
        return Err("ped not visible");
    }
    Ok(())
}
fn mission_entity(ped: Entity) -> Result<bool> {
    yes(IS_MISSION_ENTITY, &[ped[0], ped[1]])
}
fn keep_task(ped: Entity, keep: bool) -> Result<()> {
    call(KEEP_TASK, &[ped[0], ped[1], keep as u64]).map(|_| ())
}
fn read_f32_rva(rva: usize) -> Option<f32> {
    let a = api();
    let addr = a.base.checked_add(rva)?;
    if addr < 65536 || rva >= a.size {
        return None;
    }
    read::<4>(addr).map(f32::from_le_bytes)
}
fn density_values(op: Op, value: f32) -> Result<()> {
    call(density(op), &[float(value)])?;
    if op == People && has(AMBIENT_DENSITY) {
        call(AMBIENT_DENSITY, &[float(value)])?;
    }
    Ok(())
}
fn density_readback(op: Op) -> String {
    let one = |rva: usize| {
        read_f32_rva(rva)
            .map(|v| format!("{v:.2}"))
            .unwrap_or_else(|| "none".into())
    };
    match op {
        Traffic => format!(
            "random={} vehicle={} parked={}",
            one(RANDOM_DENSITY_RVA),
            one(VEHICLE_EXTRA_DENSITY_RVA),
            one(PARKED_DENSITY_RVA)
        ),
        People => format!(
            "ped={} ambient={} extra={} factor={}",
            one(PED_DENSITY_RVA),
            one(AMBIENT_DENSITY_RVA),
            one(PED_EXTRA_DENSITY_RVA),
            one(PED_FACTOR_RVA)
        ),
        _ => "n/a".into(),
    }
}
fn weather_state() -> Result<(u32, u32, f32)> {
    // Out-params are passed to script natives as 64-bit cells; each output
    // gets a full 16-byte slot so an 8- or 16-byte store cannot spill into
    // neighbouring stack locals. Read the low 32 bits as u32 / f32 bits.
    let mut w1 = [0u64; 2];
    let mut w2 = [0u64; 2];
    let mut blend = [0u64; 2];
    call(
        WEATHER_STATE,
        &[
            std::ptr::addr_of_mut!(w1) as u64,
            std::ptr::addr_of_mut!(w2) as u64,
            std::ptr::addr_of_mut!(blend) as u64,
        ],
    )?;
    Ok((
        w1[0] as u32,
        w2[0] as u32,
        f32::from_bits(blend[0] as u32),
    ))
}
// WeatherTypeIndirectionList at +AB45ED4/+AB45ED8 maps a selected base hash
// to the concrete weather table hash the engine resolves it to.
fn weather_indirections() -> Vec<(u32, u32)> {
    let a = api();
    let count = a
        .base
        .checked_add(0xab45ed4)
        .and_then(read::<4>)
        .map(u32::from_le_bytes)
        .unwrap_or(0);
    let ptr = a
        .base
        .checked_add(0xab45ed8)
        .and_then(read::<8>)
        .map(usize::from_le_bytes)
        .unwrap_or(0);
    if count == 0 || count > 128 || ptr < 65536 {
        return vec![];
    }
    let mut pairs = Vec::with_capacity(count as usize);
    for i in 0..count as usize {
        let Some(entry) = ptr.checked_add(i * 8) else {
            break;
        };
        let Some(bytes) = read::<8>(entry) else {
            break;
        };
        let from = u32::from_le_bytes(bytes[..4].try_into().unwrap());
        let to = u32::from_le_bytes(bytes[4..].try_into().unwrap());
        pairs.push((from, to));
    }
    pairs
}
fn weather_alias(hash: u32) -> u32 {
    resolve_weather_hash(hash, &weather_indirections())
}
fn weather_force_args(hash: u32, persist: bool) -> [u64; 7] {
    [
        hash as u64,
        1,
        1,
        0,
        float(0.),
        WEATHER_FORCE_FLAGS | if persist { WEATHER_FORCE_PERSIST_FLAG } else { 0 },
        0,
    ]
}
fn weather_entry_hash(index: i32) -> Option<u32> {
    if index < 0 {
        return None;
    }
    let a = api();
    let count = a
        .base
        .checked_add(0xab45e80)
        .and_then(read::<4>)
        .map(u32::from_le_bytes)?;
    if index as u32 >= count {
        return None;
    }
    let ptr = a
        .base
        .checked_add(0xab45eb8)
        .and_then(read::<8>)
        .map(usize::from_le_bytes)?;
    if ptr < 65536 {
        return None;
    }
    let addr = ptr.checked_add(index as usize * 56)?;
    read::<4>(addr).map(u32::from_le_bytes)
}
fn choose_actual_weather_hash(current: u32, next: u32, released: Option<u32>) -> u32 {
    let valid = |h: u32| h != 0 && h != u32::MAX;
    if valid(current) && Some(current) != released {
        return current;
    }
    if valid(next) && next != current {
        return next;
    }
    if valid(current) { current } else { next }
}
fn sky_index_for_hash(
    skies: &[(u32, String)],
    hash: u32,
    resolve: impl Fn(u32) -> u32,
) -> Option<usize> {
    if hash == 0 || hash == u32::MAX {
        return None;
    }
    if let Some(i) = skies.iter().position(|(h, _)| *h == hash) {
        return Some(i);
    }
    let target = resolve(hash);
    skies.iter().position(|(h, _)| resolve(*h) == target)
}
fn apply_sky_hash(next: &mut State, hash: u32) -> bool {
    let Some(idx) = sky_index_for_hash(&next.skies, hash, weather_alias) else {
        return false;
    };
    let group = weather_group_of(next.skies[idx].0);
    let changed = next[Sky] != idx || next[WeatherGroup] != group;
    next[Sky] = idx;
    next[WeatherGroup] = group;
    changed
}
fn wind_probe_entries() -> Result<Vec<WindField>> {
    let a = api();
    let base = a.base;
    let count = read_u32_rva(base, WIND_TABLE_COUNT_RVA).ok_or("wind table unavailable")?;
    let ptr = base
        .checked_add(WIND_TABLE_PTR_RVA)
        .and_then(read::<8>)
        .map(usize::from_le_bytes)
        .ok_or("wind table pointer unreadable")?;
    if !(1..=512).contains(&count) || ptr < 65536 || ptr % 8 != 0 {
        return Err("wind table invalid");
    }
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for i in 0..count as usize {
        let Some(entry) = ptr.checked_add(i * WIND_ENTRY_SIZE) else {
            break;
        };
        let Some(data) = entry
            .checked_add(WIND_DATA_PTR_OFF)
            .and_then(read::<8>)
            .map(usize::from_le_bytes)
        else {
            continue;
        };
        if data < 65536 || !seen.insert(data) {
            continue;
        }
        let Some(min) = data.checked_add(WIND_MIN_OFF).and_then(read::<4>) else {
            continue;
        };
        let Some(max) = data.checked_add(WIND_MAX_OFF).and_then(read::<4>) else {
            continue;
        };
        let Some(down) = data.checked_add(WIND_DOWNDRAFT_OFF).and_then(read::<4>) else {
            continue;
        };
        let vals = [
            f32::from_le_bytes(min),
            f32::from_le_bytes(max),
            f32::from_le_bytes(down),
        ];
        if vals.iter().any(|v| !v.is_finite() || v.abs() > 1000.0) {
            continue;
        }
        out.push(WindField {
            addr: data,
            orig: [
                u32::from_le_bytes(min),
                u32::from_le_bytes(max),
                u32::from_le_bytes(down),
            ],
        });
    }
    if out.is_empty() {
        return Err("wind data unavailable");
    }
    Ok(out)
}
fn write_wind_fields(entries: &[WindField], target: f32) -> Result<()> {
    for e in entries {
        if let Err(e) = write_f32_addr(e.addr + WIND_MIN_OFF, target) {
            return Err(e);
        }
        if let Err(e) = write_f32_addr(e.addr + WIND_MAX_OFF, target) {
            return Err(e);
        }
        if let Err(e) = write_f32_addr(e.addr + WIND_DOWNDRAFT_OFF, 0.0) {
            return Err(e);
        }
    }
    Ok(())
}
fn restore_wind_fields(entries: &[WindField]) -> Result<()> {
    for e in entries {
        for (off, bits) in [
            (WIND_MIN_OFF, e.orig[0]),
            (WIND_MAX_OFF, e.orig[1]),
            (WIND_DOWNDRAFT_OFF, e.orig[2]),
        ] {
            write_f32_addr(e.addr + off, f32::from_bits(bits))?;
        }
    }
    Ok(())
}
// The active weather-cycle array starts at +AB45E80 + 0xA4 (one byte table
// index per entry, length at +AB45F20): 0x23721A0/0x23720A0 read it the same
// way. Returning one valid cycle hash lets the transition branch of
// SET_WEATHER_TYPE hit an active row and clear an off-cycle forced index.
fn weather_cycle_hash_for_release() -> Option<u32> {
    let a = api();
    let count = read_u32_rva(a.base, 0xab45f20)?;
    let table_count = read_u32_rva(a.base, 0xab45e80)?;
    if !(1..=512).contains(&count) || table_count == 0 {
        return None;
    }
    let start = 0xab45f24usize;
    let end = start.checked_add(count as usize)?;
    if end > a.size {
        return None;
    }
    let bytes = read_n(a.base.checked_add(start)?, count as usize)?;
    for index in bytes {
        let index = index as i32;
        if (index as u32) < table_count
            && let Some(hash) = weather_entry_hash(index)
            && hash != 0
            && hash != u32::MAX
        {
            return Some(hash);
        }
    }
    None
}
fn weather_check_match(expected: u32, current: u32, next: u32) -> (bool, bool, bool) {
    let current_match = current == expected;
    let next_match = next == expected;
    (current_match, next_match, current_match && next_match)
}
fn weather_check_text(
    at_secs: u64,
    selected: u32,
    expected: u32,
    current: u32,
    next: u32,
    blend: f32,
    matched: (bool, bool, bool),
    forced: Option<(i32, Option<u32>)>,
    state_ok: bool,
) -> String {
    let forced_text = match forced {
        Some((index, Some(hash))) => format!("forced_index={index} forced=0x{hash:08x}"),
        Some((index, None)) => format!("forced_index={index} forced=unread"),
        None => "forced_index=none forced=0x00000000".into(),
    };
    format!(
        "world weather check at={at_secs}s state={} selected=0x{selected:08x}({}) expected=0x{expected:08x}({}) current=0x{current:08x}({}) next=0x{next:08x}({}) blend={blend:.2} current_match={} next_match={} matched={} {forced_text}",
        if state_ok { "ok" } else { "err" },
        weather_name(selected),
        weather_name(expected),
        weather_name(current),
        weather_name(next),
        matched.0,
        matched.1,
        matched.2,
    )
}
fn read_u32_rva(base: usize, rva: usize) -> Option<u32> {
    read::<4>(base.checked_add(rva)?).map(u32::from_le_bytes)
}
fn ambient_budget_summary(base: usize) -> String {
    let Some(count) = read_u32_rva(base, 0x927fa4c) else {
        return "budget_managers=unread budget_desired=unread budget_active=unread".into();
    };
    let ptr = read::<8>(base.saturating_add(0x927fa50))
        .map(usize::from_le_bytes)
        .unwrap_or(0);
    if count > 512 || (count > 0 && ptr < 65536) {
        return format!("budget_managers={count} budget_desired=unread budget_active=unread");
    }
    let mut desired = 0i64;
    let mut active = 0usize;
    for i in 0..count as usize {
        let Some(entry_ptr) = ptr.checked_add(i * 8).and_then(read::<8>) else {
            continue;
        };
        let entry = usize::from_le_bytes(entry_ptr);
        if let Some(value) = entry
            .checked_add(0x154)
            .and_then(read::<4>)
            .map(i32::from_le_bytes)
        {
            desired = desired.saturating_add(value as i64);
            if value != 0 {
                active += 1;
            }
        }
    }
    format!("budget_managers={count} budget_desired={desired} budget_active={active}")
}
fn ambient_counts() -> String {
    let a = api();
    let base = a.base;
    let budget = ambient_budget_summary(base);
    let opt = |rva: usize| {
        read_u32_rva(base, rva)
            .map(|v| v.to_string())
            .unwrap_or_else(|| "unread".into())
    };
    let road_slots = base
        .checked_add(0xa951d10)
        .and_then(read::<2>)
        .map(u16::from_le_bytes)
        .map(|v| v.to_string())
        .unwrap_or_else(|| "unread".into());
    let ped_pool_free = if has(PED_POOL_FREE) {
        get(PED_POOL_FREE)
            .map(|v| v.to_string())
            .unwrap_or_else(|_| "unread".into())
    } else {
        "missing".into()
    };
    format!(
        "{budget} road_active={} parked_list={} road_group_list={} road_slots={road_slots} ped_pool_free={ped_pool_free}",
        opt(0xa951cbc),
        opt(0xa951ccc),
        opt(0xa951cfc)
    )
}
fn vec_text(v: Option<[f32; 3]>) -> String {
    match v {
        Some(p) => format!("({:.2},{:.2},{:.2})", p[0], p[1], p[2]),
        None => "none".into(),
    }
}
fn opt_f32(v: Option<f32>) -> String {
    match v {
        Some(x) => format!("{x:.2}"),
        None => "none".into(),
    }
}
fn opt_bool(v: Option<bool>) -> String {
    match v {
        Some(x) => x.to_string(),
        None => "none".into(),
    }
}
fn group(p: Entity) -> Result<Entity> {
    let g = call(GROUP, &p)?;
    if g == [0; 2] || !yes(GROUP_EXISTS, &g)? {
        return Err("no active player group");
    }
    Ok(g)
}
fn release(mut ped: Entity) -> Result<()> {
    call(LET_GO, &[std::ptr::addr_of_mut!(ped) as u64])?;
    Ok(())
}
/// Releases a recruited guard completely: drop keep-task, remove from the
/// group and mark the ped as no longer needed so it does not leak.
fn release_guard(ped: Entity) -> Result<()> {
    let _ = keep_task(ped, false);
    let left = call(LEAVE, &ped).is_ok();
    let cleared = clear_ped_tasks_immediately(ped).is_ok();
    let wandered = call(
        WANDER,
        &[ped[0], ped[1], float(GUARD_DISMISS_WANDER_SPEED), 0],
    )
    .is_ok();
    let released = release(ped).is_ok();
    if left && cleared && wandered && released {
        Ok(())
    } else {
        Err("guard release incomplete")
    }
}
fn pick_home_relation(default: u32, current: u32) -> u32 {
    if default != 0 { default } else { current }
}
fn guard_home_relation(ped: Entity) -> u32 {
    let default = call(REL_DEFAULT_GET, &[ped[0], ped[1]])
        .map(|v| v[0] as u32)
        .unwrap_or(0);
    let current = relation_group(ped).unwrap_or(0);
    pick_home_relation(default, current)
}
fn dismiss_guard(ped: Entity, home_rel: u32, index: usize, clear_invincible: bool) -> (bool, String) {
    let mut ok = true;
    let mut steps: Vec<String> = Vec::new();
    let keep = keep_task(ped, false).is_ok();
    ok &= keep;
    steps.push(format!("keepTask={}", if keep { "ok" } else { "err" }));
    if clear_invincible {
        let inv = call(INVINCIBLE, &[ped[0], ped[1], 0]).is_ok();
        ok &= inv;
        steps.push(format!("invincible=0={}", if inv { "ok" } else { "err" }));
    }
    let leave = call(LEAVE, &ped).is_ok();
    ok &= leave;
    steps.push(format!("leave={}", if leave { "ok" } else { "err" }));
    let cleared = clear_ped_tasks_immediately(ped).is_ok();
    ok &= cleared;
    steps.push(format!("clearTasks={}", if cleared { "ok" } else { "err" }));
    if home_rel != 0 {
        let set_current = call(
            REL_GROUP_SET,
            &[ped[0], ped[1], home_rel as u64],
        )
        .is_ok();
        let set_default = call(
            REL_DEFAULT_SET,
            &[ped[0], ped[1], home_rel as u64],
        )
        .is_ok();
        let after = relation_group(ped).unwrap_or(0);
        let rel_ok = set_current && set_default && after == home_rel;
        ok &= rel_ok;
        steps.push(format!(
            "rel=0x{home_rel:08x}->0x{after:08x}={}",
            if rel_ok { "ok" } else { "err" }
        ));
    } else {
        steps.push("rel=unchanged(no_home)".into());
    }
    // SET_ENTITY_AS_MISSION_ENTITY claims ownership even with both options
    // false. Release through LET_GO after assigning the ambient task.
    let wander = call(
        WANDER,
        &[ped[0], ped[1], float(GUARD_DISMISS_WANDER_SPEED), 0],
    )
    .is_ok();
    ok &= wander;
    steps.push(format!("wander={}", if wander { "ok" } else { "err" }));
    let released = release(ped).is_ok();
    ok &= released;
    let mission = if yes(EXISTS, &ped) == Ok(true) { mission_entity(ped).ok() } else { None };
    steps.push(format!("release={} mission_after={mission:?}", if released { "ok" } else { "err" }));
    (
        ok,
        format!(
            "handle={:016x}:{:016x} index={index} steps=[{}] ok={ok}",
            ped[0],
            ped[1],
            steps.join(" ")
        ),
    )
}
fn clear_ped_tasks_immediately(ped: Entity) -> Result<()> {
    call(
        CLEAR_PED_TASKS_IMMEDIATELY,
        &[ped[0], ped[1], 1, 0],
    )
    .map(|_| ())
}
struct Job {
    op: Op,
    model: u64,
    start: Instant,
    left: usize,
    done: usize,
    owner: Entity,
}
struct SpawnWatch {
    op: Op,
    ped: Entity,
    requested: [f32; 3],
    pos0: Option<[f32; 3]>,
    dist0: Option<f32>,
    exists0: bool,
    visible0: Option<bool>,
    start: Instant,
}
struct DensitySample {
    at: Instant,
    vehicle: u64,
    ped: u64,
    frame: u32,
}
#[derive(Clone, Copy)]
struct Guard {
    ped: Entity,
    orders: Orders,
    status: Option<GuardStatus>,
    home_rel: u32,
    warned_rel: bool,
    rejoin_warned: bool,
    board_attempt: Option<Entity>,
    pending_weapon: Option<PendingWeapon>,
    group: Entity,
    owner: Entity,
}
#[derive(Clone, Copy)]
struct PoolPed {
    ped: Entity,
    model: u32,
    group: u32,
    pos: Option<[f32; 3]>,
    hostile: bool,
    engaging: bool,
}
struct WeatherCheck {
    started: Instant,
    stage: usize,
    selected: u32,
    expected: u32,
}
#[derive(Clone, Copy)]
struct WindField {
    addr: usize,
    orig: [u32; 3],
}
struct WindHold {
    target: f32,
    entries: Vec<WindField>,
    reasserted: u32,
}
struct WeatherSync {
    started: Instant,
    stage: usize,
    released: Option<u32>,
}
struct TcModule {
    hash: u32,
    strength: f32,
    index: i32,
    check: Instant,
    reapplied: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WeatherPostApply {
    Confirmed {
        owned: i32,
        actual: u32,
    },
    NotHoldable {
        owned: Option<i32>,
        reason: &'static str,
        actual: Option<u32>,
    },
}
/// Evaluates the post-`SET_WEATHER_TYPE` readback. Always updates ownership to
/// the resulting forced index (if `>= 0`) so a non-confirmed/redirected weather
/// never self-locks subsequent switches behind `"external weather active"`.
fn evaluate_weather_apply(
    index_after: i32,
    expected: u32,
    actual: Option<u32>,
) -> WeatherPostApply {
    if index_after < 0 {
        return WeatherPostApply::NotHoldable {
            owned: None,
            reason: "forced weather not confirmed",
            actual: None,
        };
    }
    match actual {
        Some(h) if h == expected => WeatherPostApply::Confirmed {
            owned: index_after,
            actual: h,
        },
        Some(h) => WeatherPostApply::NotHoldable {
            owned: Some(index_after),
            reason: "forced weather mismatch",
            actual: Some(h),
        },
        None => WeatherPostApply::NotHoldable {
            owned: Some(index_after),
            reason: "forced weather unreadable",
            actual: None,
        },
    }
}
/// Rate-limits repeated identical weather errors so holding a key or hitting a
/// blocked weather cannot spam the log while every distinct error logs once.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct WeatherErrorLimiter {
    last_key: Option<(u8, u32, &'static str)>,
    last_logged: Option<Instant>,
    suppressed: u32,
}
impl WeatherErrorLimiter {
    fn record(
        &mut self,
        op: Op,
        hash: u32,
        reason: &'static str,
        now: Instant,
        gap: Duration,
    ) -> Option<u32> {
        let key = (op as u8, hash, reason);
        if self.last_key == Some(key)
            && self
                .last_logged
                .is_some_and(|t| now.saturating_duration_since(t) < gap)
        {
            self.suppressed = self.suppressed.saturating_add(1);
            return None;
        }
        let suppressed = if self.last_key == Some(key) {
            std::mem::take(&mut self.suppressed)
        } else {
            self.suppressed = 0;
            0
        };
        self.last_key = Some(key);
        self.last_logged = Some(now);
        Some(suppressed)
    }
    fn reset(&mut self) {
        self.last_key = None;
        self.last_logged = None;
        self.suppressed = 0;
    }
}
/// Drains any consecutive `Sky` commands from the front of `queue` into `next`
/// so rapid taps or key repeat apply the final target once instead of cycling
/// through stale intermediate weathers.
fn coalesce_sky_edits(
    next: &mut State,
    first_key: u32,
    queue: &mut VecDeque<(Op, Input)>,
) -> bool {
    if !next.edit(Sky, first_key) {
        return false;
    }
    while let Some(&(Sky, Input::User(k))) = queue.front() {
        queue.pop_front();
        let _ = next.edit(Sky, k);
    }
    true
}
/// Back to Normal Weather leaves the Keep switch off and the Effects choices
/// at their defaults (Rain/Wind = Weather Decides, Snow = Off).
fn reset_weather_rows(next: &mut State) {
    next[Persist] = 0;
    next[Rain] = 0;
    next[Wind] = 0;
    next[Snow] = 0;
}
fn clear_on_toggle(op: Op, input: Input, before: usize, after: usize) -> Option<clear::Filter> {
    if !matches!(input, Input::User(_)) || before == 0 || after != 0 {
        return None;
    }
    match op {
        Traffic => Some(clear::Filter::Vehicles),
        People => Some(clear::Filter::Foot),
        _ => None,
    }
}

struct Runtime {
    browser: browser::Session,
    sweeps: VecDeque<(Option<Op>, clear::Sweep)>,
    s: State,
    job: Option<Job>,
    guards: Vec<Guard>,
    watchers: Vec<SpawnWatch>,
    original_rate: Option<u32>,
    original_pause: Option<u8>,
    original_gravity: Option<u32>,
    original_clock: Option<(usize, usize)>,
    weather: Option<i32>,
    weather_releasing: bool,
    weather_check: Option<WeatherCheck>,
    weather_err_log: WeatherErrorLimiter,
    weather_logged: bool,
    weather_waits: u32,
    density_samples: VecDeque<DensitySample>,
    road_pop_disabled: bool,
    frames: u32,
    last_wanted: Option<u32>,
    next_guard_check: Instant,
    hostile_applied: bool,
    hostile_last_wanted: Option<u32>,
    guard_pool_failed: bool,
    cop_profiles: Vec<(u32, u32)>,
    freeze: modes::FreezeMode,
    riot: modes::RiotMode,
    reveal: modes::RevealMode,
    reveal_armed_until: Option<Instant>,
    tc: Option<TcModule>,
    filter_tc: Option<TcModule>,
    snow_before_sky: Option<usize>,
    snow_level_orig: Option<f32>,
    wind_hold: Option<WindHold>,
    wind_check_at: Option<Instant>,
    weather_sync: Option<WeatherSync>,
    weather_keep_check: Option<Instant>,
    weather_keep_hash: Option<u32>,
    /// Saved options still waiting for the game to be ready; true = failure logged.
    restores: Vec<(Op, bool)>,
    weather_keep_reapplied: u32,
}
fn density(op: Op) -> u64 {
    match op {
        Traffic => TRAFFIC_DENSITY,
        People => PEOPLE_DENSITY,
        _ => unreachable!(),
    }
}
pub(crate) fn sandbox_guards() -> Option<Vec<Entity>> {
    let live = LIVE.try_lock().ok()?;
    Some(guard_handles(&live.as_ref()?.guards))
}

/// Read-only snapshot of current guard ped handles for the Clear Nearby Area
/// protection filter. Called while the runtime lock is already held.
fn guard_handles(guards: &[Guard]) -> Vec<Entity> {
    guards.iter().map(|g| g.ped).collect()
}
impl Runtime {
    fn new() -> Self {
        let mut s = State::default();
        let spawn = api().spawn.is_some()
            && all(&[
                PLAYER, EXISTS, COORDS, HEADING, VALID, PERSON, REQUEST, LOADED, FREE, CREATE,
                VISIBLE, IS_VISIBLE, MISSION_ENTITY, LET_GO,
            ]);
        let recruit = spawn
            && all(&[
                GROUP,
                GROUP_EXISTS,
                JOIN,
                MEMBER,
                LEAVE,
                ADD_REL_GROUP,
                REL_GROUP_GET,
                REL_GROUP_SET,
                REL_DEFAULT_SET,
                REL_DEFAULT_GET,
                COMBAT_ATTR_SET,
                COMBAT_ATTR_GET,
                FLEE_ATTRS_SET,
                BLOCK_EVENTS,
                BLOCK_EVENTS_GET,
                PED_CONFIG_SET,
                PED_CONFIG_GET,
                REL_BETWEEN_SET,
                IS_ENTITY_DEAD_NATIVE,
                IS_PED_FLEEING,
                IS_PED_IN_COMBAT,
                CLEAR_PED_TASKS,
                CLEAR_PED_TASKS_IMMEDIATELY,
                TASK_FOLLOW_OFFSET,
                TASK_COMBAT_HATED,
                TASK_COMBAT_PED_NATIVE,
                GET_CURRENT_TARGET,
                ENTITY_MODEL,
                IS_PED_A_PLAYER_NATIVE,
                WANTED_GET,
                KEEP_TASK,
                IS_MISSION_ENTITY,
                COMBAT_ABILITY_SET,
                COMBAT_RANGE_SET,
                COMBAT_MOVEMENT_SET,
                GROUP_SEPARATION,
                VEHICLE_PED_USING,
                VEHICLE_MAX_PASSENGERS,
                VEHICLE_SEAT_FREE,
                PED_INTO_VEHICLE,
            ]);
        for &op in OPS {
            s.ready[op as usize] = match op {
                Hour | Minute | Morning | Noon | Evening | Night => {
                    all(&[HOURS, MINUTES, SET_TIME, LENGTH])
                }
                Freeze => {
                    all(&[PAUSE, LENGTH])
                        && api().size > 0x92e0031
                        && read(api().base + 0x29974e0) == Some([0x88, 0x15, 0x4b, 0x8b, 0x94, 6])
                }
                Rate => all(&[LENGTH, SET_LENGTH]),
                Sky | Persist | Clear | WeatherGroup => false,
                Rain => all(&[TC_BY_HASH, TC_STRENGTH, TC_INDEX, TC_CLEAR]),
                NightVision => has(filters::NIGHTVISION),
                ThermalVision => has(filters::THERMAL),
                Blackout => has(filters::BLACKOUT),
                ScreenFilter => all(&[TC_BY_HASH, TC_STRENGTH, TC_INDEX, TC_CLEAR]),
                Wind => has(SET_WIND),
                Snow | SnowDay => all(&[
                    TC_BY_HASH,
                    TC_STRENGTH,
                    TC_INDEX,
                    TC_CLEAR,
                    WEATHER,
                    RELEASE,
                    NEXT,
                    SET_WIND,
                ]),
                Lightning => has(FORCE_LIGHTNING),
                WeatherReset => all(&[WEATHER, RELEASE, NEXT]),
                FreezeTraffic => modes::freeze_available(),
                RiotMode => modes::riot_available(),
                RevealMap => modes::reveal_available(),
                Spawn | Model => spawn && has(WANDER),
                Recruit | GuardModel | Count | Dismiss => recruit,
                Immune => recruit && has(INVINCIBLE),
                Equipment => {
                    recruit
                        && guard_direct_weapons_ready()
                        && all(&[
                            VALID_WEAPON,
                            IS_PED_ARMED,
                            HAS_WEAPON,
                            SET_CURRENT_WEAPON,
                            GET_CURRENT_WEAPON,
                        ])
                }
                Traffic | People => {
                    has(density(op)) && (op != People || has(AMBIENT_DENSITY))
                }
                // SET_GRAVITY_LEVEL (0x469B4D7149A5CD26) only stores its argument
                // in a write-only field at RVA 0x98F8044 in build 1.0.2.1. No
                // instruction or data pointer in the image reads that field, so
                // none of the game's physics or population systems consume it.
                Gravity => false,
                Speed => has(SCALE),
                SeaLevel => super::flood::available(),
                ClearRadius | ClearArea => super::clear::available(),
                EspEnabled | EspShow | EspRange | EspHealthBar | EspLabels | EspColour => {
                    super::esp::available()
                }
                Reset => true,
            };
        }
        Self {
            s,
            job: None,
            guards: vec![],
            watchers: vec![],
            original_rate: None,
            original_pause: None,
            original_gravity: None,
            original_clock: None,
            weather: None,
            weather_releasing: false,
            weather_check: None,
            weather_err_log: WeatherErrorLimiter::default(),
            weather_logged: false,
            weather_waits: 0,
            browser: browser::Session::default(),
            sweeps: VecDeque::new(),
            density_samples: VecDeque::new(),
            road_pop_disabled: false,
            frames: 0,
            last_wanted: None,
            next_guard_check: Instant::now(),
            hostile_applied: false,
            hostile_last_wanted: None,
            guard_pool_failed: false,
            cop_profiles: Vec::new(),
            freeze: modes::FreezeMode::new(),
            riot: modes::RiotMode::new(),
            reveal: modes::RevealMode::new(),
            reveal_armed_until: None,
            tc: None,
            filter_tc: None,
            snow_before_sky: None,
            snow_level_orig: None,
            wind_hold: None,
            wind_check_at: None,
            weather_sync: None,
            weather_keep_check: None,
            weather_keep_hash: None,
            restores: Vec::new(),
            weather_keep_reapplied: 0,
        }
    }
    fn refresh(&mut self) {
        if let Ok((h, m)) = clock() {
            self.s[Hour] = h;
            self.s[Minute] = m;
        }
        if self.s.skies.is_empty() {
            let (list, gate) = weather_probe();
            if !list.is_empty() {
                self.s.skies = list;
                for op in [Sky, Persist, Clear, WeatherGroup] {
                    self.s.ready[op as usize] = true;
                }
                let members = self.s.sky_members();
                if !members.contains(&self.s[Sky]) {
                    if let Some(first) = members.first().copied() {
                        self.s[Sky] = first;
                    }
                }
            }
            if !self.weather_logged {
                if !self.s.skies.is_empty() {
                    self.weather_logged = true;
                    let signatures = signature_status();
                    log(format!("world weather init {}", gate.text(&signatures)));
                } else if matches!(
                    gate,
                    WeatherGate::MissingNative { .. } | WeatherGate::Persistence { .. }
                ) {
                    self.weather_logged = true;
                    let signatures = signature_status();
                    log(format!("world weather init {}", gate.text(&signatures)));
                } else if player().is_ok() && self.weather_waits >= 8 {
                    self.weather_logged = true;
                    let signatures = signature_status();
                    log(format!("world weather init {}", gate.text(&signatures)));
                } else {
                    self.weather_waits += 1;
                }
            }
        }
        // Missing/dead guards are logged and removed by remove_lost_guards()
        // every frame so a death is reported once as world guard lost.
        self.s.guards = self.guards.len();
    }
    fn density_rates(&self) -> (u64, u64, u32) {
        let (Some(first), Some(last)) = (
            self.density_samples.front(),
            self.density_samples.back(),
        ) else {
            return (0, 0, 0);
        };
        (
            last.vehicle.saturating_sub(first.vehicle),
            last.ped.saturating_sub(first.ped),
            last.frame.wrapping_sub(first.frame),
        )
    }
    fn sync_road_pop(&mut self, traffic: usize, people: usize) -> String {
        let want = traffic == 0 || people == 0;
        if want == self.road_pop_disabled {
            return format!("road_pop={}", if want { "disabled" } else { "enabled" });
        }
        if want {
            if !has(ROAD_POP_DISABLE) {
                return "road_pop=missing".into();
            }
            match call(ROAD_POP_DISABLE, &[0, 1]) {
                Ok(_) => {
                    self.road_pop_disabled = true;
                    "road_pop=disabled".into()
                }
                Err(e) => format!("road_pop=err({e})"),
            }
        } else {
            if has(ROAD_POP_ENABLE)
                && let Err(e) = call(ROAD_POP_ENABLE, &[])
            {
                return format!("road_pop=release_err({e})");
            }
            self.road_pop_disabled = false;
            "road_pop=enabled".into()
        }
    }
    fn tick_weather_check(&mut self) {
        loop {
            let Some(check) = self.weather_check.as_ref() else {
                return;
            };
            if check.stage >= WEATHER_CHECK_SECS.len() {
                self.weather_check = None;
                return;
            }
            let secs = WEATHER_CHECK_SECS[check.stage];
            if check.started.elapsed() < Duration::from_secs(secs) {
                return;
            }
            let selected = check.selected;
            let expected = check.expected;
            let next_stage = check.stage + 1;
            if next_stage >= WEATHER_CHECK_SECS.len() {
                self.weather_check = None;
            } else if let Some(check) = self.weather_check.as_mut() {
                check.stage = next_stage;
            }
            let state = weather_state();
            let state_ok = state.is_ok();
            let (w1, w2, blend) = state.unwrap_or((0, 0, 0.0));
            let matched = weather_check_match(expected, w1, w2);
            let forced = forced_weather()
                .ok()
                .filter(|&i| i >= 0)
                .map(|i| (i, weather_entry_hash(i)));
            log(weather_check_text(
                secs, selected, expected, w1, w2, blend, matched, forced, state_ok,
            ));
            if self.weather_check.is_none() {
                return;
            }
        }
    }
    fn dismiss(&mut self) -> Result<()> {
        let guards = std::mem::take(&mut self.guards);
        let clear_invincible = self.s[Immune] != 0;
        let mut ok = true;
        for (index, g) in guards.iter().enumerate() {
            if yes(EXISTS, &g.ped) == Ok(false) {
                log(format!(
                    "world guard dismiss handle={:016x}:{:016x} index={index} skipped=missing ok=true",
                    g.ped[0], g.ped[1]
                ));
                continue;
            }
            let (guard_ok, line) =
                dismiss_guard(g.ped, g.home_rel, index, clear_invincible);
            log(format!("world guard dismiss {line}"));
            ok &= guard_ok;
        }
        // Dismissed peds are always dropped from maintenance, even when one
        // release step reported an error.
        self.s.guards = 0;
        self.restore_hostility("dismiss");
        if ok { Ok(()) } else { Err("guard release incomplete") }
    }
    fn release_weather(&mut self) -> Result<String> {
        self.weather_check = None;
        self.weather_keep_hash = None;
        self.weather_keep_check = None;
        self.weather_keep_reapplied = 0;
        if has(WEATHER_FROZEN) {
            let _ = call(WEATHER_FROZEN, &[0]);
        }
        if has(CLEAR_OVERRIDE) {
            let _ = call(CLEAR_OVERRIDE, &[]);
        }
        let Some(index) = self.weather else {
            self.weather_releasing = false;
            return Ok("owned=none".into());
        };
        let before = forced_weather()?;
        if before != index {
            self.weather = None;
            self.weather_releasing = false;
            return Ok(format!(
                "owned={index} forced_before={before} cleared=true note=already_changed"
            ));
        }
        if self.weather_releasing {
            return Ok(format!(
                "owned={index} forced_before={before} cleared=false mode=transition_pending"
            ));
        }
        call(RELEASE, &[])?;
        let mut after = forced_weather()?;
        if after == index {
            // CLEAR_WEATHER_TYPE_PERSIST (0x3EB8510 -> 0x2370C10 with flag 1)
            // starts the game's own 45 s transition back to a cycle weather
            // when the forced index is not one of the active cycle rows.
            // Asking SET_WEATHER_TYPE to transition to an active cycle weather
            // lets 0x2370C10(active, 0) find a row and call 0x2370E70 at once,
            // which clears the forced index immediately when the row exists.
            if let Some(cycle_hash) = weather_cycle_hash_for_release() {
                let _ = call(
                    WEATHER,
                    &[cycle_hash as u64, 1, 0, 0, float(0.), 0, 0],
                );
                after = forced_weather()?;
            }
        }
        if after == index {
            self.weather_releasing = true;
            Ok(format!(
                "owned={index} forced_before={before} forced_after={after} cleared=false mode=transition_pending"
            ))
        } else {
            self.weather = None;
            self.weather_releasing = false;
            Ok(format!(
                "owned={index} forced_before={before} forced_after={after} cleared=true"
            ))
        }
    }
    fn set_weather_frozen(&self, on: bool) {
        if has(WEATHER_FROZEN) {
            let _ = call(WEATHER_FROZEN, &[on as u64]);
        }
    }
    fn tick_weather_keep(&mut self) {
        if self.s[Persist] == 0 {
            self.weather_keep_check = None;
            return;
        }
        let Some(hash) = self.weather_keep_hash else { return };
        let now = Instant::now();
        if self.weather_keep_check.is_some_and(|t| now < t) {
            return;
        }
        self.weather_keep_check = Some(now + Duration::from_millis(500));
        let expected = weather_alias(hash);
        let prev = call(PREV, &[]).ok().map(|r| r[0] as u32).unwrap_or(0);
        let next = call(NEXT, &[]).ok().map(|r| r[0] as u32).unwrap_or(0);
        if prev == expected && next == expected {
            return;
        }
        let applied = call(WEATHER, &weather_force_args(hash, true));
        self.set_weather_frozen(true);
        self.weather_keep_reapplied = self.weather_keep_reapplied.saturating_add(1);
        if self.weather_keep_reapplied <= 20 || self.weather_keep_reapplied % 100 == 0 {
            log(format!(
                "world weather keep: reapplied selected=0x{hash:08x} expected=0x{expected:08x} had_prev=0x{prev:08x} had_next=0x{next:08x} forced_index={:?} applied={} count={}",
                forced_weather().ok(),
                applied.is_ok(),
                self.weather_keep_reapplied
            ));
        }
    }
    fn tick_tc(&mut self, now: Instant) {
        // The screen filter has priority over the weather module while active;
        // it owns the single script timecycle modifier slot and is put back if
        // the game/another script overwrites it.
        if self.filter_tc.is_some() {
            let ftc = self.filter_tc.as_mut().unwrap();
            if now < ftc.check {
                return;
            }
            ftc.check = now + Duration::from_secs(2);
            let idx = call(TC_INDEX, &[])
                .ok()
                .map(|r| r[0] as u32 as i32)
                .unwrap_or(-1);
            if idx != ftc.index {
                let _ = call(TC_BY_HASH, &[ftc.hash as u64]);
                let _ = call(TC_STRENGTH, &[float(ftc.strength)]);
                ftc.index = call(TC_INDEX, &[])
                    .ok()
                    .map(|r| r[0] as u32 as i32)
                    .unwrap_or(idx);
                ftc.reapplied = ftc.reapplied.saturating_add(1);
                if ftc.reapplied <= 10 || ftc.reapplied % 100 == 0 {
                    let label = filters::label_for_hash(ftc.hash);
                    let line = format!(
                        "world: screen_filter={label} put back module=0x{:08x} (was index {idx}, now {})",
                        ftc.hash, ftc.index
                    );
                    log(line);
                }
            }
            return;
        }
        let Some(tc) = self.tc.as_mut() else { return };
        if now < tc.check {
            return;
        }
        tc.check = now + Duration::from_secs(2);
        let idx = call(TC_INDEX, &[])
            .ok()
            .map(|r| r[0] as u32 as i32)
            .unwrap_or(-1);
        if idx != tc.index {
            let _ = call(TC_BY_HASH, &[tc.hash as u64]);
            let _ = call(TC_STRENGTH, &[float(tc.strength)]);
            tc.index = call(TC_INDEX, &[])
                .ok()
                .map(|r| r[0] as u32 as i32)
                .unwrap_or(idx);
            tc.reapplied = tc.reapplied.saturating_add(1);
            if tc.reapplied <= 10 || tc.reapplied % 100 == 0 {
                log(format!(
                    "world weather: timecycle module 0x{:08x} put back (was index {idx}, now {})",
                    tc.hash, tc.index
                ));
            }
        }
    }
    fn reapply_screen_filter(&mut self) -> Result<()> {
        let Some(f) = self.filter_tc.as_ref() else {
            return Ok(());
        };
        let (hash, strength) = (f.hash, f.strength);
        call(TC_BY_HASH, &[hash as u64])?;
        call(TC_STRENGTH, &[float(strength)])?;
        let index = call(TC_INDEX, &[])
            .ok()
            .map(|r| r[0] as u32 as i32)
            .unwrap_or(-1);
        if let Some(f) = self.filter_tc.as_mut() {
            f.index = index;
            f.check = Instant::now() + Duration::from_secs(2);
        }
        log(format!(
            "world: screen_filter={} result=ok module=0x{hash:08x} index={index} reason=weather_module",
            filters::label_for_hash(hash)
        ));
        Ok(())
    }
    fn tc_set(&mut self, name: &str, strength: f32) -> Result<(u32, i32)> {
        let hash = crate::vehicle_tools::garage::owner::joaat(name);
        call(TC_BY_HASH, &[hash as u64])?;
        call(TC_STRENGTH, &[float(strength)])?;
        let index = call(TC_INDEX, &[])
            .ok()
            .map(|r| r[0] as u32 as i32)
            .unwrap_or(-1);
        self.tc = Some(TcModule {
            hash,
            strength,
            index,
            check: Instant::now() + Duration::from_secs(2),
            reapplied: 0,
        });
        // Screen Filter wins over the weather Rain/Snow module while active.
        if self.filter_tc.is_some() {
            self.reapply_screen_filter()?;
        }
        Ok((hash, index))
    }
    fn tc_clear(&mut self) -> String {
        let Some(tc) = self.tc.take() else {
            return "owned=none".into();
        };
        let current = call(TC_INDEX, &[])
            .ok()
            .map(|r| r[0] as u32 as i32)
            .unwrap_or(-1);
        if self.filter_tc.is_some() {
            return format!(
                "owned=0x{:08x} index={} current={current} cleared=false kept=screen_filter",
                tc.hash, tc.index
            );
        }
        let cleared = tc_is_ours(current, tc.index) && call(TC_CLEAR, &[]).is_ok();
        format!(
            "owned=0x{:08x} index={} current={current} cleared={cleared}",
            tc.hash, tc.index
        )
    }
    fn set_filter_switch(
        &mut self,
        op: Op,
        key: &'static str,
        want: bool,
        hash: u64,
        readback: fn() -> Option<bool>,
        reason: &'static str,
    ) -> Result<()> {
        if (self.s[op] != 0) == want {
            return Ok(());
        }
        call(hash, &[want as u64])?;
        self.s[op] = usize::from(want);
        let state = if want { "on" } else { "off" };
        log(format!(
            "world: filter {key}={state} result=ok reason={reason} readback={}",
            readback_bit(readback())
        ));
        Ok(())
    }
    fn apply_filter_switches(&mut self, next: &State, reason: &'static str) -> Result<()> {
        let (want_night, want_thermal) =
            filters::exclusive(next[NightVision] != 0, next[ThermalVision] != 0);
        let want_blackout = next[Blackout] != 0;
        // Turn the outgoing mode off first, then turn the wanted one on.
        if self.s[NightVision] != 0 && !want_night {
            self.set_filter_switch(
                NightVision,
                "night_vision",
                false,
                filters::NIGHTVISION,
                nightvision_readback,
                reason,
            )?;
        }
        if self.s[ThermalVision] != 0 && !want_thermal {
            self.set_filter_switch(
                ThermalVision,
                "thermal_vision",
                false,
                filters::THERMAL,
                thermal_readback,
                reason,
            )?;
        }
        if self.s[Blackout] != 0 && !want_blackout {
            self.set_filter_switch(
                Blackout,
                "blackout",
                false,
                filters::BLACKOUT,
                blackout_readback,
                reason,
            )?;
        }
        if self.s[NightVision] == 0 && want_night {
            self.set_filter_switch(
                NightVision,
                "night_vision",
                true,
                filters::NIGHTVISION,
                nightvision_readback,
                reason,
            )?;
        }
        if self.s[ThermalVision] == 0 && want_thermal {
            self.set_filter_switch(
                ThermalVision,
                "thermal_vision",
                true,
                filters::THERMAL,
                thermal_readback,
                reason,
            )?;
        }
        if self.s[Blackout] == 0 && want_blackout {
            self.set_filter_switch(
                Blackout,
                "blackout",
                true,
                filters::BLACKOUT,
                blackout_readback,
                reason,
            )?;
        }
        Ok(())
    }
    fn screen_filter_off(&mut self) -> String {
        let Some(ftc) = self.filter_tc.take() else {
            return "owned=none current=-1 cleared=false readback=-1".into();
        };
        let current = tc_current_index();
        let mut cleared = false;
        let mut restored_weather = false;
        let mut readback = current;
        if tc_is_ours(current, ftc.index) {
            if let Some(tc) = self.tc.as_ref() {
                let (hash, strength) = (tc.hash, tc.strength);
                let _ = call(TC_BY_HASH, &[hash as u64]);
                let _ = call(TC_STRENGTH, &[float(strength)]);
                let index = tc_current_index();
                readback = index;
                if let Some(tc) = self.tc.as_mut() {
                    tc.index = index;
                    tc.check = Instant::now() + Duration::from_secs(2);
                    tc.reapplied = 0;
                }
                restored_weather = index >= 0;
            } else {
                let call_ok = call(TC_CLEAR, &[]).is_ok();
                readback = tc_current_index();
                cleared = call_ok && readback < 0;
            }
        } else if let Some(tc) = self.tc.as_ref() {
            restored_weather = tc_is_ours(current, tc.index);
        }
        format!(
            "owned=0x{:08x} index={} current={current} cleared={cleared} readback={readback} restored_weather={restored_weather}",
            ftc.hash, ftc.index
        )
    }
    fn screen_filter_clear_for_reset(&mut self) -> String {
        let Some(ftc) = self.filter_tc.take() else {
            return "owned=none current=-1 cleared=false readback=-1".into();
        };
        let current = tc_current_index();
        let mut cleared = false;
        let mut readback = current;
        if tc_is_ours(current, ftc.index) {
            let call_ok = call(TC_CLEAR, &[]).is_ok();
            readback = tc_current_index();
            cleared = call_ok && readback < 0;
        }
        format!(
            "owned=0x{:08x} index={} current={current} cleared={cleared} readback={readback}",
            ftc.hash, ftc.index
        )
    }
    fn apply_screen_filter(&mut self, choice: usize) -> Result<()> {
        if choice >= filters::CHOICE_COUNT {
            return Err("unknown screen filter");
        }
        if choice == 0 {
            let detail = self.screen_filter_off();
            log(format!("world: screen_filter=Off result=ok {detail}"));
            return Ok(());
        }
        let def = filters::definition(choice).ok_or("unknown screen filter")?;
        let hash = filters::joaat(def.name);
        call(TC_BY_HASH, &[hash as u64])?;
        call(TC_STRENGTH, &[float(1.0)])?;
        let index = tc_current_index();
        if index < 0 {
            return Err("screen filter modifier not resolved");
        }
        self.filter_tc = Some(TcModule {
            hash,
            strength: 1.0,
            index,
            check: Instant::now() + Duration::from_secs(2),
            reapplied: 0,
        });
        log(format!(
            "world: screen_filter={} result=ok module={} hash=0x{hash:08x} index={index} over_weather={}",
            def.label,
            def.name,
            usize::from(self.tc.is_some())
        ));
        Ok(())
    }
    fn restore_filters(&mut self) -> Result<bool> {
        let mut any = false;
        if self.s[NightVision] != 0 || self.s[ThermalVision] != 0 || self.s[Blackout] != 0 {
            let mut target = self.s.clone();
            target[NightVision] = 0;
            target[ThermalVision] = 0;
            target[Blackout] = 0;
            self.apply_filter_switches(&target, "reset")?;
            any = true;
        }
        if self.filter_tc.is_some() || self.s[ScreenFilter] != 0 {
            let detail = self.screen_filter_clear_for_reset();
            log(format!("world: screen_filter=Off result=ok reason=reset {detail}"));
            any = true;
        }
        Ok(any)
    }
    fn wind_readback_value(&self) -> Option<f32> {
        if !has(GET_WIND) {
            return None;
        }
        call(GET_WIND, &[])
            .ok()
            .map(|r| f32::from_bits(r[0] as u32))
    }
    fn wind_readback(&self) -> String {
        self.wind_readback_value()
            .map(|v| format!("{v:.1}"))
            .unwrap_or_else(|| "unread".into())
    }
    fn wind_source_text(&self) -> String {
        read_f32_rva(WIND_SPEED_RVA)
            .map(|v| format!("{v:.1}"))
            .unwrap_or_else(|| "unread".into())
    }
    fn wind_downdraft_text(&self) -> String {
        read_f32_rva(WIND_DOWNDRAFT_RVA)
            .map(|v| format!("{v:.1}"))
            .unwrap_or_else(|| "unread".into())
    }
    fn set_wind_hold(&mut self, target: f32) -> Result<String> {
        let (entries, reused) = if let Some(hold) = self.wind_hold.as_ref() {
            let entries = hold.entries.clone();
            if let Err(e) = write_wind_fields(&entries, target) {
                let _ = write_wind_fields(&entries, hold.target);
                return Err(e);
            }
            (entries, true)
        } else {
            let entries = wind_probe_entries()?;
            if let Err(e) = write_wind_fields(&entries, target) {
                let _ = restore_wind_fields(&entries);
                return Err(e);
            }
            (entries, false)
        };
        if has(SET_WIND) {
            let _ = call(SET_WIND, &[float(-1.0)]);
        }
        if let Err(e) = write_f32_rva(WIND_SPEED_RVA, target) {
            if !reused {
                let _ = restore_wind_fields(&entries);
            }
            return Err(e);
        }
        if let Err(e) = write_f32_rva(WIND_DOWNDRAFT_RVA, 0.0) {
            if !reused {
                let _ = restore_wind_fields(&entries);
            }
            return Err(e);
        }
        let count = entries.len();
        if let Some(hold) = self.wind_hold.as_mut() {
            hold.target = target;
            hold.reasserted = 0;
        } else {
            self.wind_hold = Some(WindHold {
                target,
                entries,
                reasserted: 0,
            });
        }
        self.wind_check_at = Some(Instant::now() + WIND_CHECK_DELAY);
        Ok(format!("entries={count} reused={reused} path=weather_data"))
    }
    fn release_wind_hold(&mut self) -> Result<String> {
        self.wind_check_at = None;
        let Some(hold) = self.wind_hold.take() else {
            return Ok("hold=none".into());
        };
        restore_wind_fields(&hold.entries)?;
        if has(SET_WIND) {
            let _ = call(SET_WIND, &[float(-1.0)]);
        }
        Ok(format!(
            "hold=released entries={} target_was={:.1}",
            hold.entries.len(),
            hold.target
        ))
    }
    fn tick_wind_hold(&mut self, now: Instant) {
        let mut reasserted = false;
        if let Some(hold) = self.wind_hold.as_ref() {
            let source = read_f32_rva(WIND_SPEED_RVA);
            let down = read_f32_rva(WIND_DOWNDRAFT_RVA);
            let drifted = source.is_none_or(|v| (v - hold.target).abs() > 0.01)
                || down.is_none_or(|v| v.abs() > 0.01);
            if drifted {
                let _ = write_wind_fields(&hold.entries, hold.target);
                let _ = write_f32_rva(WIND_SPEED_RVA, hold.target);
                let _ = write_f32_rva(WIND_DOWNDRAFT_RVA, 0.0);
                reasserted = true;
            }
        }
        if reasserted && let Some(hold) = self.wind_hold.as_mut() {
            hold.reasserted = hold.reasserted.saturating_add(1);
            if hold.reasserted <= 20 || hold.reasserted % 100 == 0 {
                let source = read_f32_rva(WIND_SPEED_RVA)
                    .map(|v| format!("{v:.1}"))
                    .unwrap_or_else(|| "unread".into());
                let down = read_f32_rva(WIND_DOWNDRAFT_RVA)
                    .map(|v| format!("{v:.1}"))
                    .unwrap_or_else(|| "unread".into());
                log(format!(
                    "world weather wind hold: reasserted target={:.1} source={source} downdraft={down} entries={} count={}",
                    hold.target,
                    hold.entries.len(),
                    hold.reasserted
                ));
            }
        }
        if self.wind_check_at.is_some_and(|t| now >= t) {
            self.wind_check_at = None;
            let Some(hold) = self.wind_hold.as_ref() else {
                return;
            };
            let target = hold.target;
            let entries = hold.entries.len();
            let count = hold.reasserted;
            let source = read_f32_rva(WIND_SPEED_RVA);
            let down = read_f32_rva(WIND_DOWNDRAFT_RVA);
            let readback = self.wind_readback_value();
            let near = |v: Option<f32>, want: f32, tol: f32| {
                v.is_some_and(|x| (x - want).abs() <= tol)
            };
            let source_ok = near(source, target, 0.15);
            let down_ok = near(down, 0.0, 0.15);
            // GET_WIND adds the wind object's small gust vector (+0x180), so
            // allow a little headroom while still catching a stale/overridden
            // value from the previous weather or another wind producer.
            let readback_ok = near(readback, target, 0.5 + target.abs() * 0.08);
            let matched = source_ok && down_ok && readback_ok;
            log(format!(
                "world weather wind check target={target:.1} source={} downdraft={} readback={} source_ok={source_ok} readback_ok={readback_ok} entries={entries} reasserted={count} matched={matched}",
                source.map(|v| format!("{v:.1}")).unwrap_or_else(|| "unread".into()),
                down.map(|v| format!("{v:.1}")).unwrap_or_else(|| "unread".into()),
                readback.map(|v| format!("{v:.1}")).unwrap_or_else(|| "unread".into()),
            ));
        }
    }
    fn tick_weather_sync(&mut self, now: Instant) -> bool {
        let Some(sync) = self.weather_sync.as_ref() else {
            return false;
        };
        let secs = WEATHER_SYNC_SECS[sync.stage];
        if now.duration_since(sync.started) < Duration::from_secs(secs) {
            return false;
        }
        let released = sync.released;
        let stage = sync.stage + 1;
        if stage >= WEATHER_SYNC_SECS.len() {
            self.weather_sync = None;
        } else if let Some(sync) = self.weather_sync.as_mut() {
            sync.stage = stage;
        }
        let Ok((w1, w2, blend)) = weather_state() else {
            return false;
        };
        let actual = choose_actual_weather_hash(w1, w2, released);
        let before = (self.s[Sky], self.s[WeatherGroup]);
        apply_sky_hash(&mut self.s, actual);
        let changed = (self.s[Sky], self.s[WeatherGroup]) != before;
        if changed {
            log(format!(
                "world weather sync at={secs}s current=0x{w1:08x}({}) next=0x{w2:08x}({}) blend={blend:.2} sky={} category={} released={}",
                weather_name(w1),
                weather_name(w2),
                self.s.skies.get(self.s[Sky]).map(|(_, l)| l.as_str()).unwrap_or("-"),
                WEATHER_GROUPS[self.s[WeatherGroup] % WEATHER_GROUPS.len()],
                released.map(|h| format!("0x{h:08x}")).unwrap_or_else(|| "none".into())
            ));
        }
        changed
    }
    fn sync_sky_from_game(&self, next: &mut State, released: Option<u32>) -> String {
        match weather_state() {
            Ok((w1, w2, blend)) => {
                let actual = choose_actual_weather_hash(w1, w2, released);
                let changed = apply_sky_hash(next, actual);
                format!(
                    "state=current=0x{w1:08x}({}) next=0x{w2:08x}({}) blend={blend:.2} actual=0x{actual:08x}({}) sky={} category={} changed={changed}",
                    weather_name(w1),
                    weather_name(w2),
                    weather_name(actual),
                    next.skies.get(next[Sky]).map(|(_, l)| l.as_str()).unwrap_or("-"),
                    WEATHER_GROUPS[next[WeatherGroup] % WEATHER_GROUPS.len()],
                )
            }
            Err(e) => format!("state=err({e}) sync=false"),
        }
    }
    fn force_weather_hash(&mut self, hash: u32, persist: bool) -> Result<(i32, u32)> {
        let expected = weather_alias(hash);
        let forced = forced_weather()?;
        if forced >= 0 && self.weather != Some(forced) {
            return Err("external weather active");
        }
        call(WEATHER, &weather_force_args(hash, persist))?;
        self.set_weather_frozen(persist);
        let index = forced_weather()?;
        let actual = (index >= 0).then(|| weather_entry_hash(index)).flatten();
        match evaluate_weather_apply(index, expected, actual) {
            WeatherPostApply::Confirmed { owned, actual } => {
                self.weather = Some(owned);
                self.weather_releasing = false;
                self.weather_keep_hash = persist.then_some(hash);
                self.weather_keep_check = persist
                    .then(|| Instant::now() + Duration::from_millis(500));
                self.weather_keep_reapplied = 0;
                Ok((owned, actual))
            }
            WeatherPostApply::NotHoldable { owned, reason, .. } => {
                self.weather = owned;
                self.weather_releasing = false;
                if persist {
                    self.set_weather_frozen(false);
                    self.weather_keep_hash = None;
                    self.weather_keep_check = None;
                }
                Err(reason)
            }
        }
    }
    fn apply_rain(&mut self, choice: usize, next: &mut State) -> Result<String> {
        let mut extra = String::new();
        if self.s[Snow] != 0 || next[Snow] != 0 {
            match self.snow_exit(next, true) {
                Ok(detail) => extra = format!(" snow_off=[{detail}]"),
                Err(e) => extra = format!(" snow_off_err=[{e}]"),
            }
        }
        let detail = match choice {
            2..=5 => {
                let (label, name) = RAIN_MODULES[choice - 2];
                let (hash, index) = self.tc_set(name, 1.0)?;
                format!("module={name} hash=0x{hash:08x} index={index} label={label}")
            }
            _ => format!("tc=[{}]", self.tc_clear()),
        };
        next[Rain] = choice;
        Ok(format!("rain={} {detail}{extra}", RAIN_CHOICES[choice]))
    }
    fn set_snow_level_value(&mut self, value: f32) -> Result<()> {
        let old = write_f32_rva(SNOW_LEVEL_RVA, value)?;
        if self.snow_level_orig.is_none() {
            self.snow_level_orig = Some(old);
        }
        Ok(())
    }
    fn snow_exit(&mut self, next: &mut State, restore_weather: bool) -> Result<String> {
        let mut parts: Vec<String> = Vec::new();
        let tc = self.tc_clear();
        parts.push(format!("tc=[{tc}]"));
        if let Some(orig) = self.snow_level_orig.take() {
            if snow_level_ready() {
                match write_f32_rva(SNOW_LEVEL_RVA, orig) {
                    Ok(_) => parts.push(format!("snow_level_restored={orig:.2}")),
                    Err(e) => parts.push(format!("snow_level_restore_err={e}")),
                }
            } else {
                parts.push("snow_level_restore=unavailable".into());
            }
        }
        let before = self.snow_before_sky.take();
        if restore_weather {
            let persist = next[Persist] != 0;
            let detail = match before.and_then(|idx| next.skies.get(idx).map(|(h, _)| (idx, *h))) {
                Some((idx, hash)) => match self.force_weather_hash(hash, persist) {
                    Ok((index, actual)) => {
                        next[Sky] = idx;
                        next[WeatherGroup] = weather_group_of(hash);
                        format!("restored weather=0x{hash:08x} forced_index={index} actual=0x{actual:08x}")
                    }
                    Err(e) => format!("restore weather=0x{hash:08x} err({e})"),
                },
                None => match self.release_weather() {
                    Ok(d) => format!("released {d}"),
                    Err(e) => format!("release err({e})"),
                },
            };
            parts.push(detail);
        }
        if next[Wind] == 5 && self.s[Snow] == 5 {
            if call(SET_WIND, &[float(-1.0)]).is_ok() {
                next[Wind] = 0;
                parts.push("wind=decides".into());
            } else {
                parts.push("wind=reset_err".into());
            }
        }
        next[Snow] = 0;
        Ok(parts.join(" "))
    }
    fn apply_snow(&mut self, level: usize, next: &mut State) -> Result<String> {
        if level == 0 {
            return self.snow_exit(next, true).map(|detail| format!("snow=Off {detail}"));
        }
        let (weather_id, hail, snow_level, wind_override) =
            *SNOW_LEVELS.get(level).ok_or("bad snow level")?;
        if self.s[Snow] == 0 {
            self.snow_before_sky = self.weather.is_some().then_some(self.s[Sky]);
            self.snow_level_orig = None;
        }
        let hash = joaat(weather_id);
        let persist = next[Persist] != 0;
        self.weather_check = None;
        let weather_detail = match self.force_weather_hash(hash, persist) {
            Ok((index, actual)) => {
                if let Some(pos) = next.skies.iter().position(|(h, _)| *h == hash) {
                    next[Sky] = pos;
                }
                next[WeatherGroup] = weather_group_of(hash);
                format!("ok forced_index={index} actual=0x{actual:08x}")
            }
            Err(e) => format!("err({e})"),
        };
        let (tc_hash, tc_index) = self.tc_set("w_mod_misc_hail", hail)?;
        let snow_detail = if snow_level_ready() {
            match self.set_snow_level_value(snow_level) {
                Ok(()) => format!("{snow_level:.2}"),
                Err(e) => format!("err({e})"),
            }
        } else {
            "unavailable(build)".into()
        };
        let wind_detail = if let Some(speed) = wind_override {
            let applied = call(SET_WIND, &[float(speed)]).is_ok();
            next[Wind] = 5;
            format!("speed={speed:.0} applied={applied}")
        } else if next[Wind] == 5 && self.s[Snow] == 5 {
            if call(SET_WIND, &[float(-1.0)]).is_ok() {
                next[Wind] = 0;
                "reset_to_decides".into()
            } else {
                "reset_err".into()
            }
        } else {
            format!("decides readback={}", self.wind_readback())
        };
        next[Snow] = level;
        Ok(format!(
            "snow={} weather={} weather_result=[{weather_detail}] hail=0x{tc_hash:08x} tc_index={tc_index} strength={hail:.1} snow_level={snow_detail} wind=[{wind_detail}] readback={}",
            SNOW_CHOICES[level],
            weather_id,
            self.wind_readback()
        ))
    }
    fn sync_after_release(&mut self, next: &mut State, released: Option<u32>) -> String {
        self.weather_sync = Some(WeatherSync {
            started: Instant::now(),
            stage: 0,
            released,
        });
        self.sync_sky_from_game(next, released)
    }
    fn weather_back_to_normal(&mut self, next: &mut State) -> Result<String> {
        let mut parts: Vec<String> = Vec::new();
        let released = self.weather.and_then(weather_entry_hash);
        if self.s[Snow] != 0 || next[Snow] != 0 || self.snow_before_sky.is_some() || self.snow_level_orig.is_some() {
            match self.snow_exit(next, false) {
                Ok(d) => parts.push(format!("snow=[{d}]")),
                Err(e) => parts.push(format!("snow_err=[{e}]")),
            }
        }
        let tc = self.tc_clear();
        parts.push(format!("tc=[{tc}]"));
        match self.release_weather() {
            Ok(d) => parts.push(format!("weather=[{d}]")),
            Err(e) => parts.push(format!("weather_err=[{e}]")),
        }
        self.set_weather_frozen(false);
        if has(CLEAR_OVERRIDE) {
            let _ = call(CLEAR_OVERRIDE, &[]);
        }
        if has(SET_RAIN) {
            let _ = call(SET_RAIN, &[float(-1.0)]);
        }
        match self.release_wind_hold() {
            Ok(d) => parts.push(format!("wind=[{d}]")),
            Err(e) => parts.push(format!("wind_err=[{e}]")),
        }
        if has(SET_WIND) {
            let _ = call(SET_WIND, &[float(-1.0)]);
        }
        reset_weather_rows(next);
        self.weather_sync = None;
        let sync = self.sync_after_release(next, released);
        self.weather_keep_hash = None;
        self.weather_keep_check = None;
        self.weather_keep_reapplied = 0;
        self.wind_check_at = None;
        parts.push(format!(
            "rain=-1 wind=-1 wind_source={} wind_readback={} restored=weather+rain+wind+snow sync=[{sync}]",
            self.wind_source_text(),
            self.wind_readback()
        ));
        Ok(parts.join(" "))
    }
    fn reset(&mut self) -> Result<String> {
        self.restores.clear();
        let mut ok = self.browser.reset_pending();
        let mut restored: Vec<&'static str> = Vec::new();
        if let Some(job) = self.job.take() {
            if call(FREE, &[job.model]).is_err() {
                ok = false;
            }
            log(format!(
                "world {:?} spawnPed cancelled done={}",
                job.op, job.done
            ));
        }
        if self.dismiss().is_err() {
            ok = false;
        }
        match super::flood::restore("reset") {
            Ok(true) => restored.push("sea-level"),
            Ok(false) => {}
            Err(e) => {
                ok = false;
                log(format!("world Reset restore sea-level failed: {e}"));
            }
        }
        for op in [Freeze, Rate, Gravity, Speed] {
            let active = match op {
                Freeze => self.original_pause.is_some(),
                Rate => self.original_rate.is_some(),
                Gravity => self.original_gravity.is_some(),
                Speed => self.s[Speed] != 4,
                _ => false,
            };
            if active {
                let mut next = self.s.clone();
                next[op] = if op == Speed { 4 } else { 0 };
                match self.apply(op, next) {
                    Ok(_) => restored.push(match op {
                        Freeze => "freeze",
                        Rate => "clock-rate",
                        Gravity => "gravity",
                        _ => "game-speed",
                    }),
                    Err(e) => {
                        ok = false;
                        log(format!("world Reset restore {op:?} failed: {e}"));
                    }
                }
            }
        }
        if let Some((h, m)) = self.original_clock.take() {
            match call(SET_TIME, &[h as u64, m as u64, 0, 0]) {
                Ok(_) => restored.push("clock"),
                Err(e) => {
                    ok = false;
                    log(format!("world Reset restore clock failed: {e}"));
                }
            }
        }
        let freeze_active = self.freeze.active();
        if freeze_active {
            let line = self.freeze.release_all("reset");
            if line.contains("tracked=0") {
                log(line);
            } else {
                log(line);
                restored.push("freeze");
            }
        }
        if self.riot.active() {
            let line = self.riot.release_all("reset");
            log(line);
            restored.push("riot");
        }
        if self.reveal.active() {
            let sent = self.reveal.cancel();
            log(format!(
                "world reveal map: cancelled progress={sent} reason=reset"
            ));
            restored.push("reveal-map");
        }
        self.reveal_armed_until = None;
        let weather_extras_active = self.s[Snow] != 0
            || self.snow_before_sky.is_some()
            || self.snow_level_orig.is_some()
            || self.tc.is_some()
            || self.s[Rain] != 0
            || self.s[Wind] != 0
            || self.wind_hold.is_some();
        if weather_extras_active {
            let mut tmp = self.s.clone();
            match self.snow_exit(&mut tmp, false) {
                Ok(detail) => log(format!("world Reset restore weather extras: {detail}")),
                Err(e) => {
                    ok = false;
                    log(format!("world Reset restore weather extras failed: {e}"));
                }
            }
            let _ = self.tc_clear();
            if let Err(e) = self.release_wind_hold() {
                ok = false;
                log(format!("world Reset restore wind failed: {e}"));
            }
            if has(SET_RAIN) {
                let _ = call(SET_RAIN, &[float(-1.0)]);
            }
            if has(SET_WIND) {
                let _ = call(SET_WIND, &[float(-1.0)]);
            }
            restored.push("weather-extras");
        }
        if self.weather.is_some() {
            match self.release_weather() {
                Ok(_) => restored.push("weather"),
                Err(e) => {
                    ok = false;
                    log(format!("world Reset release weather failed: {e}"));
                }
            }
        }
        self.weather_sync = None;
        self.wind_check_at = None;
        self.weather_check = None;
        self.weather_keep_hash = None;
        self.weather_keep_check = None;
        self.weather_keep_reapplied = 0;
        match self.restore_filters() {
            Ok(true) => restored.push("filters"),
            Ok(false) => {}
            Err(e) => {
                ok = false;
                log(format!("world Reset restore filters failed: {e}"));
            }
        }
        self.filter_tc = None;
        let density_was_active = self.s.switches().contains(&0) || self.road_pop_disabled;
        if density_was_active {
            restored.push("density");
        }
        if self.road_pop_disabled {
            let _ = self.sync_road_pop(1, 1);
        }
        let (density_vr, density_pr, density_fr) = self.density_rates();
        let density_stats = density::stats();
        let clock_now = clock().ok();
        let guards = self.guards.len();
        self.s.reset_to_defaults(clock_now, guards);
        density::set_targets(self.s[Traffic], self.s[People]);
        self.original_pause = None;
        self.original_rate = None;
        self.original_gravity = None;
        // A reset cancels any in-progress Clear Nearby sweep so it cannot delete entities later.
        self.sweeps.clear();
        self.weather = None;
        self.weather_releasing = false;
        self.weather_check = None;
        self.weather_err_log.reset();
        self.weather_keep_hash = None;
        self.weather_keep_check = None;
        self.weather_keep_reapplied = 0;
        self.tc = None;
        self.filter_tc = None;
        self.snow_before_sky = None;
        self.snow_level_orig = None;
        self.wind_hold = None;
        self.wind_check_at = None;
        self.weather_sync = None;
        self.reveal_armed_until = None;
        self.freeze = modes::FreezeMode::new();
        self.riot = modes::RiotMode::new();
        self.reveal = modes::RevealMode::new();
        self.density_samples.clear();
        if !ok {
            return Err("partial reset");
        }
        let mut result = format!(
            "overrides released restored={}",
            if restored.is_empty() {
                "defaults".to_string()
            } else {
                restored.join("+")
            }
        );
        result.push_str(&format!(" spawner_tracked={}", self.browser.tracked()));
        if density_was_active {
            result.push_str(&format!(
                " density_hook targets=released applied_vehicle_last_sec={density_vr} applied_ped_last_sec={density_pr} rendered_last_sec={density_fr} hook_total_vehicle={} hook_total_ped={}",
                density_stats.vehicle_applied, density_stats.ped_applied
            ));
        }
        Ok(result)
    }

    fn apply(&mut self, op: Op, mut next: State) -> Result<String> {
        let i = next[op];
        let mut result = format!("value={i}");
        match op {
            Hour | Minute | Morning | Noon | Evening | Night | Freeze | Rate => {
                let length = get(LENGTH)?;
                if !(100..=600000).contains(&length) {
                    return Err("story clock not ready");
                }
                match op {
                    Freeze => {
                        let addr = api().base + 0x92e0031;
                        let [old @ 0..=1] = read(addr).ok_or("pause unavailable")? else {
                            return Err("bad pause");
                        };
                        let val = if i == 0 {
                            self.original_pause.unwrap_or(old)
                        } else {
                            1
                        };
                        call(PAUSE, &[val as u64, 0])?;
                        if i != 0 {
                            self.original_pause.get_or_insert(old);
                        }
                        if read(addr) != Some([val]) {
                            return Err("pause readback mismatch");
                        }
                        if i == 0 {
                            self.original_pause = None
                        }
                        result = format!("pause={val}");
                    }
                    Rate => {
                        let original = self.original_rate.unwrap_or(length);
                        let target = [
                            original,
                            original / 2,
                            original / 4,
                            original * 4,
                            original * 2,
                        ][i];
                        if !(100..=600000).contains(&target) {
                            return Err("minute outside bounds");
                        }
                        call(SET_LENGTH, &[target as u64])?;
                        self.original_rate = Some(original);
                        if get(LENGTH)? != target {
                            return Err("minute readback mismatch");
                        }
                        if i == 0 {
                            self.original_rate = None
                        }
                        result = format!("ms/min={target}");
                    }
                    _ => {
                        let (h, m) = clock()?;
                        self.original_clock.get_or_insert((h, m));
                        let (h, m) = match op {
                            Hour => (i, m),
                            Minute => (h, i),
                            Morning => (7, 0),
                            Noon => (12, 0),
                            Evening => (18, 0),
                            _ => (0, 0),
                        };
                        call(SET_TIME, &[h as u64, m as u64, 0, 0])?;
                        (next[Hour], next[Minute]) = clock()?;
                        result = format!(
                            "requested={h:02}:{m:02} actual={:02}:{:02}",
                            next[Hour], next[Minute]
                        );
                    }
                }
            }
            // Picking a weather or turning Keep Weather on applies it once
            // through the forced-index branch; turning Keep Weather off or
            // Release Weather hands control back to the game's weather cycle.
            // On a Sky selection whose apply cannot be confirmed or is refused,
            // advance self.s[Sky] anyway so the choice cursor never snaps back
            // or traps navigation behind a broken/non-holdable entry.
            Sky | Persist => {
                if op == Persist && next[Persist] == 0 {
                    let released = self.weather.and_then(weather_entry_hash);
                    let detail = self.release_weather()?;
                    self.weather_err_log.reset();
                    let sync = self.sync_after_release(&mut next, released);
                    result = format!("released persistence {detail} sync=[{sync}]");
                } else {
                    self.weather_sync = None;
                    let hash = next.skies.get(next[Sky]).ok_or("weather not selected")?.0;
                    let expected = weather_alias(hash);
                    let mut fail_weather = |reason: &'static str, detail: String| -> Result<String> {
                        if op == Sky {
                            self.s[Sky] = next[Sky];
                        }
                        if let Some(suppressed) = self.weather_err_log.record(
                            op,
                            hash,
                            reason,
                            Instant::now(),
                            WEATHER_ERROR_LOG_GAP,
                        ) {
                            let sup = if suppressed > 0 {
                                format!(" suppressed={suppressed}")
                            } else {
                                String::new()
                            };
                            log(format!(
                                "world {op:?} fiber/native Err({reason:?}) {detail}{sup}"
                            ));
                        }
                        Ok(String::new())
                    };
                    if !skies().is_some_and(|v| v.iter().any(|e| e.0 == hash)) {
                        return fail_weather(
                            "weather no longer supported",
                            format!(
                                "selected=0x{hash:08x}({}) expected=0x{expected:08x}",
                                weather_name(hash)
                            ),
                        );
                    }
                    let forced = forced_weather()?;
                    if forced >= 0 && self.weather != Some(forced) {
                        self.weather_check = None;
                        return fail_weather(
                            "external weather active",
                            format!(
                                "selected=0x{hash:08x}({}) expected=0x{expected:08x} external_forced_index={forced}",
                                weather_name(hash)
                            ),
                        );
                    }
                    let persist = next[Persist] != 0;
                    call(WEATHER, &weather_force_args(hash, persist))?;
                    if has(WEATHER_FROZEN) {
                        let _ = call(WEATHER_FROZEN, &[persist as u64]);
                    }
                    let index = forced_weather()?;
                    let actual = (index >= 0).then(|| weather_entry_hash(index)).flatten();
                    match evaluate_weather_apply(index, expected, actual) {
                        WeatherPostApply::Confirmed { owned, actual } => {
                            self.weather = Some(owned);
                            self.weather_releasing = false;
                            self.weather_keep_hash = persist.then_some(hash);
                            self.weather_keep_check = persist
                                .then(|| Instant::now() + Duration::from_millis(500));
                            self.weather_keep_reapplied = 0;
                            self.weather_err_log.reset();
                            let next_weather = get(NEXT)?;
                            self.weather_check = Some(WeatherCheck {
                                started: Instant::now(),
                                stage: 0,
                                selected: hash,
                                expected,
                            });
                            result = format!(
                                "weather={hash:08x} resolved={expected:08x} persist={} path=force flags=0x{:x} forced_index={owned} forced=0x{actual:08x} frozen={} next={next_weather:08x}",
                                next[Persist],
                                WEATHER_FORCE_FLAGS
                                    | if persist { WEATHER_FORCE_PERSIST_FLAG } else { 0 },
                                has(WEATHER_FROZEN) && persist
                            );
                        }
                        WeatherPostApply::NotHoldable {
                            owned,
                            reason,
                            actual,
                        } => {
                            self.weather = owned;
                            self.weather_releasing = false;
                            self.weather_check = None;
                            if persist {
                                if has(WEATHER_FROZEN) {
                                    let _ = call(WEATHER_FROZEN, &[0]);
                                }
                                self.weather_keep_hash = None;
                                self.weather_keep_check = None;
                            }
                            let actual_text = actual
                                .map(|h| format!("0x{h:08x}"))
                                .unwrap_or_else(|| "none".into());
                            return fail_weather(
                                reason,
                                format!(
                                    "selected=0x{hash:08x}({}) expected=0x{expected:08x} forced_before={forced} forced_after={index} actual={actual_text} holdable=false",
                                    weather_name(hash)
                                ),
                            );
                        }
                    }
                }
            }
            Clear => {
                let detail = self.release_weather()?;
                self.weather_err_log.reset();
                next[Persist] = 0;
                result = format!("released persistence {detail}");
            }
            Rain => {
                result = self.apply_rain(i, &mut next)?;
            }
            Wind => {
                let speed = *WIND_SPEEDS.get(i).ok_or("bad wind choice")?;
                if speed < 0.0 {
                    let detail = self.release_wind_hold()?;
                    if has(SET_WIND) {
                        let _ = call(SET_WIND, &[float(-1.0)]);
                    }
                    self.wind_check_at = None;
                    result = format!(
                        "wind={} {detail} source={} downdraft={} readback={}",
                        WIND_CHOICES[i],
                        self.wind_source_text(),
                        self.wind_downdraft_text(),
                        self.wind_readback()
                    );
                } else {
                    let detail = self.set_wind_hold(speed)?;
                    result = format!(
                        "wind={} target={speed:.1} {detail} source={} downdraft={} readback={}",
                        WIND_CHOICES[i],
                        self.wind_source_text(),
                        self.wind_downdraft_text(),
                        self.wind_readback()
                    );
                }
            }
            Snow => {
                result = self.apply_snow(i, &mut next)?;
            }
            SnowDay => {
                next[Snow] = 4;
                result = self.apply_snow(4, &mut next)?;
            }
            Lightning => {
                call(FORCE_LIGHTNING, &[])?;
                result = "flash=queued path=native".into();
            }
            WeatherReset => {
                result = self.weather_back_to_normal(&mut next)?;
            }
            NightVision | ThermalVision | Blackout => {
                self.apply_filter_switches(&next, "user")?;
                result.clear();
            }
            ScreenFilter => {
                self.apply_screen_filter(next[ScreenFilter])?;
                result.clear();
            }
            FreezeTraffic => {
                if i != 0 {
                    self.freeze.enable(Instant::now());
                    result = format!(
                        "enabled radius={:.0} cap={} budget_entities={} budget_ms={}",
                        modes::FREEZE_RADIUS,
                        modes::FREEZE_CAP,
                        modes::MAX_OPS_PER_TICK,
                        modes::TICK_BUDGET.as_millis()
                    );
                } else {
                    match self.freeze.disable() {
                        Some(line) => result = line,
                        None => result.clear(),
                    }
                }
            }
            RiotMode => {
                if i != 0 {
                    self.riot.enable(Instant::now());
                    result = format!(
                        "enabled radius={:.0} cap={} interval_s={} budget_entities={} budget_ms={}",
                        modes::RIOT_RADIUS,
                        modes::RIOT_CAP,
                        modes::RIOT_INTERVAL.as_secs(),
                        modes::MAX_OPS_PER_TICK,
                        modes::TICK_BUDGET.as_millis()
                    );
                } else {
                    let line = self.riot.stop();
                    result = line
                        .strip_prefix("world riot: ")
                        .unwrap_or(&line)
                        .to_string();
                }
            }
            RevealMap => {
                let now = Instant::now();
                if self.reveal.active() {
                    result = "already_revealing=true".into();
                } else if next.reveal_armed
                    && self.reveal_armed_until.is_some_and(|until| now <= until)
                {
                    self.reveal_armed_until = None;
                    next.reveal_armed = false;
                    result = match self.reveal.start() {
                        Some((nx, ny)) => format!(
                            "started points={} grid={nx}x{ny} step_m={:.0} budget_ms={} saved_in_game=true cannot_undo=true",
                            nx * ny,
                            modes::FOW_STEP,
                            modes::REVEAL_TICK_BUDGET.as_millis()
                        ),
                        None => "already_revealing=true".into(),
                    };
                } else {
                    self.reveal_armed_until = Some(now + Duration::from_secs(4));
                    next.reveal_armed = true;
                    result = "armed confirm_within_s=4 saved_in_game=true cannot_undo=true path=minimap_fow".into();
                }
            }
            Spawn | Recruit => {
                if self.job.is_some() {
                    return Err("spawn busy");
                }
                let owner = player()?;
                let left = if op == Recruit {
                    group(owner)?;
                    next[Count] + 1
                } else {
                    1
                };
                if op == Recruit && self.guards.len() + left > 4 {
                    return Err("four guard limit");
                }
                let model = crate::vehicle_preview::model_hash(
                    MODELS[model_index(next[if op == Spawn { Model } else { GuardModel }])].1,
                );
                if !yes(VALID, &[model])? || !yes(PERSON, &[model])? {
                    return Err("not a ped model");
                }
                call(REQUEST, &[model, 0])?;
                self.job = Some(Job {
                    op,
                    model,
                    start: Instant::now(),
                    left,
                    done: 0,
                    owner,
                });
                result.clear();
            }
            Dismiss => {
                if self.job.as_ref().is_some_and(|job| job.op == Recruit) {
                    self.finish("dismissed")
                }
                self.dismiss()?;
                next.guards = 0;
                result = "group released".into();
            }
            Equipment => {
                let mut queued = 0;
                for g in &mut self.guards {
                    g.pending_weapon = None;
                    if yes(EXISTS, &g.ped) != Ok(true) { continue; }
                    match equip_guard(g.ped, i) {
                        Ok(_) => {
                            g.pending_weapon = Some(PendingWeapon::new(i));
                            queued += 1;
                        }
                        Err(e) => log(format!("world guard equip handle={} result=err({e})", entity_text(Some(g.ped)))),
                    }
                }
                result = format!("weapon={} queued={queued}/{}", GUARD_WEAPONS[i], self.guards.len());
            }
            Immune => {
                for g in &self.guards {
                    let p = &g.ped;
                    if yes(EXISTS, p)? {
                        call(INVINCIBLE, &[p[0], p[1], i as u64])?;
                    }
                }
            }
            Gravity => {
                let addr = api().base + 0x98f8044;
                let old = u32::from_le_bytes(read(addr).ok_or("gravity inaccessible")?);
                if old > 3 {
                    return Err("unknown gravity");
                }
                let target = if i == 0 {
                    self.original_gravity.unwrap_or(0)
                } else {
                    i as u32
                };
                call(GRAVITY, &[target as u64])?;
                self.original_gravity.get_or_insert(old);
                if read(addr) != Some(target.to_le_bytes()) {
                    return Err("gravity readback mismatch");
                }
                if i == 0 {
                    self.original_gravity = None
                }
            }
            Speed => {
                call(SCALE, &[float(i as f32 / 4.)])?;
            }
            Traffic | People => {
                let released = i != 0;
                if !released {
                    if !density::installed() {
                        density::install(api().base, api().size)?;
                    }
                    density_values(op, 0.0)?;
                }
                density::set_targets(next[Traffic], next[People]);
                if !released {
                    density::apply_now(api().base);
                }
                let road = self.sync_road_pop(next[Traffic], next[People]);
                let (vr, pr, fr) = self.density_rates();
                let stats = density::stats();
                result = format!(
                    "switch={} native=0x{:016x} released={released} readback=[{}] hook={} applied_vehicle_last_sec={vr} applied_ped_last_sec={pr} rendered_last_sec={fr} hook_total_vehicle={} hook_total_ped={} {road} counts=[{}]",
                    if released { "On" } else { "Off" },
                    density(op),
                    density_readback(op),
                    if density::installed() { "installed" } else { "none" },
                    stats.vehicle_applied,
                    stats.ped_applied,
                    ambient_counts()
                );
            }
            SeaLevel => match super::flood::apply(i) {
                Ok(()) => result.clear(),
                Err(e) => return Err(e),
            },
            ClearArea => {
                let choice = next[ClearRadius];
                match super::clear::Sweep::for_area(choice) {
                    Some(sweep) => {
                        self.sweeps.push_front((None, sweep));
                        result = format!("queued choice={choice}");
                    }
                    None => return Err("bad clear radius"),
                }
            }
            Reset => return self.reset(),
            _ => {
                result = format!("selection={i}");
            }
        }
        self.s = next;
        Ok(result)
    }
    /// Applies saved options once the player exists. An option that is not ready
    /// yet stays queued and keeps its value, so closing the menu cannot save a default.
    fn apply_restores(&mut self) {
        if self.restores.is_empty() || self.job.is_some() || player().is_err() {
            return;
        }
        for (op, logged) in std::mem::take(&mut self.restores) {
            let mut next = self.s.clone();
            let hash = self.s.kept_weather;
            let result = if !next.ready[op as usize] {
                Err("not ready")
            } else if op == Persist && hash != 0 {
                if sky_index_for_hash(&next.skies, hash, weather_alias).is_none() {
                    Err("unknown weather")
                } else {
                    apply_sky_hash(&mut next, hash);
                    next[Persist] = 1;
                    // A refused weather is Ok("") and leaves Persist off.
                    self.apply(op, next).and_then(|text| {
                        if self.s[Persist] != 0 { Ok(text) } else { Err("weather refused") }
                    })
                }
            } else if op == Persist {
                next[Persist] = 0;
                if self.s[Persist] != 0 { self.apply(op, next) } else { Ok(String::new()) }
            } else {
                self.apply(op, next)
            };
            if result.is_err() {
                self.restores.push((op, true));
            }
            if result.is_ok() || !logged {
                log(format!("world {op:?} restore {result:?}"));
            }
        }
    }
    /// A user choice replaces whatever saved value is still waiting for that row.
    fn cancel_restores(&mut self, op: Op) {
        self.restores.retain(|&(waiting, _)| {
            waiting != op
                && !(waiting == Persist && matches!(op, Sky | Clear | WeatherReset))
                && !(matches!(waiting, Rain | Wind) && op == WeatherReset)
        });
    }
    fn frame(&mut self) {
        let mut publish = self.frames % 30 == 0;
        self.frames = self.frames.wrapping_add(1);
        if publish {
            self.refresh();
            self.apply_restores();
        }
        let cmd = {
            let mut q = QUEUE.lock().unwrap();
            let first = q.pop_front();
            if let Some((op, Input::User(_))) = first {
                self.cancel_restores(op);
            }
            if let Some((Sky, Input::User(key))) = first {
                let mut next = self.s.clone();
                let edited = coalesce_sky_edits(&mut next, key, &mut q);
                drop(q);
                let result = if !edited {
                    Err("unavailable")
                } else {
                    self.apply(Sky, next)
                };
                if !matches!(&result, Ok(s) if s.is_empty()) {
                    log(format!("world Sky fiber/native {result:?}"))
                }
                publish = true;
                None
            } else {
                first
            }
        };
        if let Some((op, Input::Restore(value))) = cmd
            && (matches!(op, Traffic | People) || SAVED_MORE.iter().any(|v| v.0 == op))
        {
            if self.s.stored(op) != value {
                self.s.set_stored(op, value);
                self.cancel_restores(op);
                self.restores.push((op, false));
            }
            publish = true;
        } else if let Some((op, Input::Restore(value))) = cmd
            && self.s[op] == value
        {
            publish = true;
        } else if let Some((op, input)) = cmd {
            let mut next = self.s.clone();
            let result = if self.job.is_some()
                && matches!(op, Recruit | Spawn | GuardModel | Count | Equipment | Model)
            {
                Err("spawn busy")
            } else {
                let edited = match input {
                    Input::User(key) => next.edit(op, key),
                    Input::Restore(value) => {
                        next[op] = value;
                        next.ready[op as usize]
                    }
                };
                if !edited {
                    Err("unavailable")
                } else {
                    let before = self.s[op];
                    let result = self.apply(op, next);
                    if result.is_ok()
                        && let Some(filter) = clear_on_toggle(op, input, before, self.s[op])
                    {
                        self.sweeps.push_front((Some(op), clear::Sweep::new(filter)));
                    }
                    result
                }
            };
            if !matches!(&result,Ok(s) if s.is_empty()) {
                let path = match op {
                    Model | GuardModel | Count | Equipment
                    | EspEnabled | EspShow | EspRange | EspHealthBar | EspLabels
                    | EspColour => "selection",
                    Spawn | Recruit => "spawnPed",
                    _ => "fiber/native",
                };
                if matches!(op, Traffic | People) {
                    let label = LABEL[op as usize];
                    log(format!("world {label} {path} {result:?}"))
                } else {
                    log(format!("world {op:?} {path} {result:?}"))
                }
            }
            publish = true;
        }
        // Start on the toggle frame. One shared hard budget (<= 8 entities and
        // 2 ms of deletion time) covers all sweeps in this fiber tick; unfinished
        // work resumes on later ticks and cancels on release, Reset or completion.
        if !self.sweeps.is_empty() {
            let guards = guard_handles(&self.guards);
            let mut budget = clear::TickBudget::per_tick();
            self.sweeps.retain_mut(|(op, sweep)| {
                let enabled = match *op {
                    Some(op) => self.s[op] != 0,
                    None => true,
                };
                if !enabled {
                    return sweep.step(&guards, false, &mut budget);
                }
                if !budget.ready() {
                    return true;
                }
                sweep.step(&guards, true, &mut budget)
            });
        }
        if self.s[Speed] != 4
            && !self.restores.iter().any(|v| v.0 == Speed)
            && call(SCALE, &[float(self.s[Speed] as f32 / 4.)]).is_err()
        {
            self.s[Speed] = 4;
            publish = true;
        }
        if density::installed() {
            let now = Instant::now();
            let stats = density::stats();
            let frame = get(FRAME_COUNT).unwrap_or(0);
            self.density_samples.push_back(DensitySample {
                at: now,
                vehicle: stats.vehicle_applied,
                ped: stats.ped_applied,
                frame,
            });
            while self
                .density_samples
                .front()
                .is_some_and(|s| now.duration_since(s.at) > Duration::from_secs(1))
            {
                self.density_samples.pop_front();
            }
        } else if !self.density_samples.is_empty() {
            self.density_samples.clear();
        }
        let now = Instant::now();
        if self.reveal_armed_until.is_some_and(|until| now >= until) {
            self.reveal_armed_until = None;
            if self.s.reveal_armed {
                self.s.reveal_armed = false;
                publish = true;
            }
        }
        if self.reveal.active()
            && let Some(line) = self.reveal.tick()
        {
            log(line);
        }
        let guards = guard_handles(&self.guards);
        let mut mode_budget = modes::TickBudget::per_tick();
        if let Some(line) = self.freeze.tick(
            self.s[FreezeTraffic] != 0,
            now,
            &guards,
            &mut mode_budget,
        ) {
            log(line);
        }
        let _ = self.riot.tick(
            self.s[RiotMode] != 0,
            now,
            &guards,
            &mut mode_budget,
        );
        self.tick_tc(now);
        self.tick_weather_keep();
        self.tick_wind_hold(now);
        if self.tick_weather_sync(now) {
            publish = true;
        }
        if !self.restores.iter().any(|v| v.0 == Persist) {
            self.s.kept_weather = match self.weather_keep_hash {
                Some(hash) if self.s[Persist] != 0 => hash,
                _ => 0,
            };
        }
        if publish {
            *UI.lock().unwrap() = Some(self.s.clone());
        }
        self.tick_weather_check();
        self.remove_lost_guards();
        self.sync_guard_hostility();
        self.maintain_guards();
        self.update_watches();
        super::esp::tick(api().base, api().size, self.s.esp_settings());
    }
    /// Dismissed guards no longer need hostile relationships.
    /// Returns false when a restore native call fails (calls are void).
    fn restore_hostility(&mut self, reason: &str) -> bool {
        if !self.hostile_applied {
            return true;
        }
        let ok = restore_guard_hostility();
        log(format!(
            "world guard rel restore reason={reason} guard_group=0x{GUARD_REL_GROUP:08x} targets={} rel={RELATIONSHIP_DEFAULT} ok={ok}",
            GUARD_HOSTILE_GROUPS
                .iter()
                .map(|(name, hash)| format!("{name}=0x{hash:08x}"))
                .collect::<Vec<_>>()
                .join(" ")
        ));
        self.hostile_applied = false;
        self.hostile_last_wanted = None;
        ok
    }
    fn sync_guard_hostility(&mut self) {
        if self.guards.is_empty() {
            if self.hostile_applied {
                self.restore_hostility("no_guards");
            }
            return;
        }
        let Ok(owner) = player() else { return };
        let Some(wanted) = player_wanted_level(owner) else { return };
        if wanted > 0 {
            if !self.hostile_applied {
                let (ok, detail) = apply_guard_hostility();
                log(format!(
                    "world guard rel apply wanted={wanted} {detail} rel={RELATIONSHIP_HATE} both_ways=true ok={ok}"
                ));
                self.hostile_applied = true;
                self.hostile_last_wanted = Some(wanted);
            } else if self.hostile_last_wanted != Some(wanted) {
                // Keep the pairs asserted when the wanted level changes while
                // already wanted (no log spam).
                let (ok, _) = apply_guard_hostility();
                if !ok {
                    log(format!(
                        "world guard rel reapply wanted={wanted} ok=false"
                    ));
                }
                self.hostile_last_wanted = Some(wanted);
            }
        } else if self.hostile_applied {
            self.restore_hostility("wanted0");
        }
    }
    fn remove_lost_guards(&mut self) {
        if self.guards.is_empty() {
            return;
        }
        let old = std::mem::take(&mut self.guards);
        let mut keep = Vec::with_capacity(old.len());
        let mut lines: Vec<String> = Vec::new();
        for (index, g) in old.into_iter().enumerate() {
            let exists = yes(EXISTS, &g.ped) == Ok(true);
            let dead = exists && yes(IS_ENTITY_DEAD_NATIVE, &g.ped) == Ok(true);
            if let Some(reason) = guard_loss_reason(exists, dead) {
                lines.push(format!(
                    "world guard lost handle={:016x}:{:016x} index={index} reason={reason}",
                    g.ped[0], g.ped[1]
                ));
            } else {
                keep.push(g);
            }
        }
        self.guards = keep;
        self.s.guards = self.guards.len();
        for line in lines {
            log(line);
        }
        if self.guards.is_empty() && self.hostile_applied {
            self.restore_hostility("no_guards");
        }
    }
    // Build at most one snapshot per maintenance pass, on first acquisition or loss.
    fn guard_candidates(&mut self, owner: Entity, lines: &mut Vec<String>) -> Vec<PoolPed> {
        let mut pool = Vec::new();
        let Some(handles) = self.s.ready[ClearArea as usize].then(guard_pool_handles).flatten() else {
            if !self.guard_pool_failed {
                lines.push("world guard pool available=false action=skip".into());
                self.guard_pool_failed = true;
            }
            return pool;
        };
        if self.guard_pool_failed {
            lines.push("world guard pool available=true action=resume".into());
            self.guard_pool_failed = false;
        }
        for ped in handles {
            if ped == owner || self.guards.iter().any(|g| g.ped == ped) {
                continue;
            }
            if yes(EXISTS, &ped) != Ok(true)
                || yes(IS_PED_A_PLAYER_NATIVE, &ped) != Ok(false)
                || yes(IS_ENTITY_DEAD_NATIVE, &ped) != Ok(false)
            {
                continue;
            }
            let group = relation_group(ped).unwrap_or(0);
            if !is_hostile_group(group) {
                continue;
            }
            let model = entity_model(ped).unwrap_or(0);
            let engaging = current_target_for_ped(ped) == Some(owner)
                || yes(IS_PED_IN_COMBAT, &[ped[0], ped[1], owner[0], owner[1]]) == Ok(true);
            if !self.cop_profiles.contains(&(model, group)) {
                self.cop_profiles.push((model, group));
                lines.push(format!(
                    "world guard ped group handle={:016x}:{:016x} model=0x{model:08x} group=0x{group:08x} hostile=true engaging={engaging}",
                    ped[0], ped[1]
                ));
            }
            pool.push(PoolPed {
                ped,
                model,
                group,
                pos: coords(ped).ok(),
                hostile: true,
                engaging,
            });
        }
        pool
    }
    fn maintain_guards(&mut self) {
        let now = Instant::now();
        if now < self.next_guard_check {
            return;
        }
        self.next_guard_check = now + Duration::from_secs(1);
        if self.guards.is_empty() {
            self.last_wanted = None;
            return;
        }
        let Ok(owner) = player() else { return };
        let owner_pos = coords(owner).ok();
        let owner_group = group(owner).ok();
        // A missing player group used to look like failed membership and
        // skipped JOIN entirely. Only reuse a still-live group for this owner.
        let guard_group = owner_group.or_else(|| {
            let g = self.guards.first()?;
            (g.owner == owner && yes(GROUP_EXISTS, &g.group) == Ok(true)).then_some(g.group)
        });
        // Keep the group range above the guard combat/keep radius even after
        // a reload or an older recruit applied the former 6 m value.
        if let Some(g) = guard_group {
            let _ = call(
                GROUP_SEPARATION,
                &[g[0], g[1], float(GUARD_GROUP_SEPARATION)],
            );
        }
        let wanted = player_wanted_level(owner);
        if wanted.is_none() {
            return;
        }
        let wanted_changed =
            wanted.is_some() && self.last_wanted.is_some() && self.last_wanted != wanted;
        let mut lines: Vec<String> = Vec::new();
        self.last_wanted = wanted;
        let wanted_value = wanted.unwrap_or(0);
        let wanted_active = wanted_value > 0;
        let player_in_combat = yes(IS_PED_IN_COMBAT, &[owner[0], owner[1], 0, 0]).unwrap_or(false);
        let wanted_ended = wanted_changed && !wanted_active;
        let combat_mode = !wanted_active && !wanted_ended && player_in_combat;
        let owner_vehicle = vehicle_using(owner);
        let mut pool = None;
        for index in 0..self.guards.len() {
            let mut guard = self.guards[index];
            let p = guard.ped;
            if yes(EXISTS, &p) != Ok(true) {
                continue;
            }
            let _ = keep_task(p, true);
            let mission = mission_entity(p) == Ok(true)
                || (call(MISSION_ENTITY, &[p[0], p[1], 1, 1]).is_ok()
                    && mission_entity(p) == Ok(true));
            verify_guard_weapon(&mut guard);
            if let Some(g) = owner_group {
                guard.group = g;
                guard.owner = owner;
            }
            let fleeing_before = yes(IS_PED_FLEEING, &p).unwrap_or(false);
            let member_before = guard_group
                .map(|g| yes(MEMBER, &[p[0], p[1], g[0], g[1], 0]).unwrap_or(false))
                .unwrap_or(false);
            let mut rejoined = false;
            let mut rejoin_log = false;
            if let Some(g) = guard_group
                && !member_before
            {
                let joined = call(JOIN, &[p[0], p[1], g[0], g[1]]).is_ok();
                let readback = yes(MEMBER, &[p[0], p[1], g[0], g[1], 0]).unwrap_or(false);
                if guard_rejoin_succeeds(joined, readback) {
                    rejoined = true;
                    rejoin_log = true;
                    guard.rejoin_warned = false;
                } else if !guard.rejoin_warned {
                    guard.rejoin_warned = true;
                    rejoin_log = true;
                }
            } else if guard_group.is_some() {
                guard.rejoin_warned = false;
            }
            if relation_group(p) != Ok(GUARD_REL_GROUP) {
                let rel = apply_guard_relationship(p);
                if rel.matched() {
                    guard.warned_rel = false;
                } else if !guard.warned_rel {
                    guard.warned_rel = true;
                    lines.push(format!(
                        "world guard repair failed handle={:016x}:{:016x} step=rel readback=0x{:08x} expected=0x{GUARD_REL_GROUP:08x}",
                        p[0], p[1], rel.after
                    ));
                }
            } else {
                guard.warned_rel = false;
                // Re-assert the default group quietly; its getter does not
                // necessarily mirror the component write immediately.
                let _ = call(REL_DEFAULT_SET, &[p[0], p[1], GUARD_REL_GROUP as u64]);
            }
            let cfg = repair_guard_flags(p).is_ok();
            let attrs = repair_combat_attrs(p).is_ok();
            let profile = repair_guard_combat_profile(p).is_ok();
            let blocked =
                yes(BLOCK_EVENTS_GET, &p) == Ok(true) || set_block_events_verified(p).is_ok();
            let mask = guard_flee_attrs(p).is_ok();
            let guard_vehicle = vehicle_using(p);
            if owner_vehicle != [0; 2] {
                if guard_vehicle == owner_vehicle {
                    guard.board_attempt = Some(owner_vehicle);
                } else if guard.board_attempt != Some(owner_vehicle) {
                    guard.board_attempt = Some(owner_vehicle);
                    let max = max_passengers(owner_vehicle);
                    let seat = guard_free_passenger_seat(max, |s| seat_free(owner_vehicle, s));
                    let (ok, detail) = match seat {
                        Some(seat) => match put_in_vehicle(p, owner_vehicle, seat) {
                            Ok(_) => (vehicle_using(p) == owner_vehicle, format!("seat={seat}")),
                            Err(e) => (false, format!("err={e}")),
                        },
                        None => (false, "no_free_seat".into()),
                    };
                    if ok {
                        guard.orders = Orders::new(GuardOrder::Hold);
                    }
                    lines.push(format!(
                        "world guard vehicle handle={:016x}:{:016x} index={index} wanted={wanted_value} vehicle={:016x}:{:016x} {detail} ok={ok}",
                        p[0], p[1], owner_vehicle[0], owner_vehicle[1]
                    ));
                }
            } else {
                guard.board_attempt = None;
            }
            let fleeing = yes(IS_PED_FLEEING, &p).unwrap_or(false);
            let scenario = yes(USING_SCENARIO, &[p[0], p[1], 0]).ok();
            let aim = wanted_active.then(|| current_target_for_ped(p)).flatten();
            let guard_pos = coords(p).ok();
            let owner_dist = owner_pos.zip(guard_pos).map(|(a, b)| distance(a, b));
            let current = match guard.orders.order {
                GuardOrder::Fight(t)
                    if wanted_active
                        && t != owner
                        && t != p
                        && yes(EXISTS, &t) == Ok(true)
                        && yes(IS_ENTITY_DEAD_NATIVE, &t) == Ok(false)
                        && yes(IS_PED_A_PLAYER_NATIVE, &t) == Ok(false) =>
                {
                    let group = relation_group(t).unwrap_or(0);
                    guard_pos
                        .zip(coords(t).ok())
                        .map(|(a, b)| GuardTargetCandidate {
                            ped: t,
                            model: entity_model(t).unwrap_or(0),
                            group,
                            dist: distance(a, b),
                            alive: true,
                            hostile: is_hostile_group(group),
                            engaging: true,
                        })
                        .filter(|c| c.retained(GUARD_TARGET_KEEP_RANGE))
                }
                _ => None,
            };
            let chosen = current.or_else(|| {
                if !wanted_active {
                    return None;
                }
                let pos = guard_pos?;
                let candidates: Vec<_> = pool
                    .get_or_insert_with(|| self.guard_candidates(owner, &mut lines))
                    .iter()
                    .filter_map(|c| {
                        Some(GuardTargetCandidate {
                            ped: c.ped,
                            model: c.model,
                            group: c.group,
                            dist: distance(pos, c.pos?),
                            alive: true,
                            hostile: c.hostile,
                            engaging: c.engaging,
                        })
                    })
                    .collect();
                pick_guard_target(
                    None,
                    &candidates,
                    GUARD_TARGET_RANGE,
                    GUARD_TARGET_KEEP_RANGE,
                )
            });
            let target = chosen.map(|c| c.ped);
            let fighting_target = target
                .is_some_and(|t| yes(IS_PED_IN_COMBAT, &[p[0], p[1], t[0], t[1]]) == Ok(true));
            let combat = fighting_target || yes(IS_PED_IN_COMBAT, &[p[0], p[1], 0, 0]) == Ok(true);
            let order = guard_order(
                wanted_active,
                target,
                owner_dist,
                combat_mode,
                combat && !wanted_ended && !fleeing,
                guard.orders.order == GuardOrder::Follow,
            );
            let engaged = match order {
                GuardOrder::Fight(_) => fighting_target,
                GuardOrder::Assist => combat,
                _ => false,
            };
            let dispatch =
                guard
                    .orders
                    .update(order, fleeing || scenario == Some(true), engaged, now);
            let cleared = matches!(dispatch, Dispatch::Clear | Dispatch::Recover)
                .then(|| clear_guard_flee(p));
            let mut recovery_action = if cleared.is_some() { "clear" } else { "keep" };
            let mut sent = None;
            let mut reasserted = None;
            if matches!(dispatch, Dispatch::Send | Dispatch::Recover) {
                sent = Some(match order {
                    GuardOrder::Fight(t) => {
                        recovery_action = "combat_ped";
                        if guard_relations(p, t)
                            .iter()
                            .flatten()
                            .any(|&v| v != RELATIONSHIP_HATE as u32)
                        {
                            let _ = apply_guard_hostility();
                        }
                        let submitted = task_combat_ped(p, t).is_ok();
                        // Reapply after task initialization (approach per Kerosene (MIT)).
                        reasserted = Some(
                            repair_guard_combat_profile(p).is_ok()
                                & repair_combat_attrs(p).is_ok()
                                & guard_flee_attrs(p).is_ok()
                                & set_block_events_verified(p).is_ok(),
                        );
                        submitted
                    }
                    GuardOrder::Follow => {
                        recovery_action = "follow";
                        task_follow_offset(p, owner, index).is_ok()
                    }
                    GuardOrder::Assist => {
                        recovery_action = "combat_hated";
                        owner_pos.is_some_and(|pos| task_combat_hated(p, pos).is_ok())
                    }
                    GuardOrder::Hold => false,
                });
                let _ = keep_task(p, true);
            }
            let member = member_before || rejoined;
            let status = GuardStatus {
                wanted: wanted_value,
                fleeing,
                combat,
                fighting_target,
                member,
                order,
                aim,
                scenario,
                mission,
                cfg,
                attrs,
                profile,
                blocked,
                mask,
            };
            if guard.status != Some(status) || dispatch != Dispatch::Keep {
                guard.status = Some(status);
                let armed = guard_report_armed(
                    yes(IS_PED_ARMED, &[p[0], p[1], 1]).unwrap_or(false),
                    (0..GUARD_WEAPONS.len())
                        .filter_map(guard_weapon)
                        .any(|h| guard_has(p, h)),
                );
                let pair = target.map(|t| guard_relations(p, t));
                let phase = match guard.orders.phase {
                    CombatPhase::Active => "engaged",
                    CombatPhase::Waiting(_) => "pending",
                    CombatPhase::Stalled if target.is_some() => "unconfirmed",
                    CombatPhase::Stalled => "idle",
                };
                lines.push(format!(
                    "world guard state index={index} wanted={wanted_value} cop={} model=0x{:08x} group=0x{:08x} dist={:.1} owner_dist={:.1} flee={fleeing} combat={combat} fighting_target={fighting_target} aim={} member={member} armed={armed} rel=0x{:08x} pair={pair:?} scenario={scenario:?} mission={mission} attrs_ok={} cfg_ok={} profile={profile} lastMan={:?} block={blocked} mask={mask} task={recovery_action} cleared={cleared:?} sent={sent:?} reasserted={reasserted:?} phase={phase}",
                    entity_text(target), chosen.map_or(0, |c| c.model), chosen.map_or(0, |c| c.group),
                    chosen.map_or(-1., |c| c.dist), owner_dist.unwrap_or(-1.), entity_text(aim),
                    relation_group(p).unwrap_or(0), combat_attrs_match(p), config_flags_match(p), last_man_chance(p).ok()
                ));
            }
            if rejoin_log {
                let after_member = guard_group
                    .map(|g| yes(MEMBER, &[p[0], p[1], g[0], g[1], 0]).unwrap_or(false))
                    .unwrap_or(false);
                let after_flee = yes(IS_PED_FLEEING, &p).unwrap_or(false);
                lines.push(guard_rejoin_line(
                    p,
                    index,
                    fleeing_before,
                    after_member,
                    after_flee,
                    recovery_action,
                    rejoined,
                ));
            }
            self.guards[index] = guard;
        }
        for line in lines {
            log(line);
        }
    }
    fn update_watches(&mut self) {
        if self.watchers.is_empty() {
            return;
        }
        let now = Instant::now();
        let player_pos = player().ok().and_then(|p| coords(p).ok());
        let mut keep = Vec::new();
        for w in self.watchers.drain(..) {
            if now.duration_since(w.start) < Duration::from_secs(1) {
                keep.push(w);
                continue;
            }
            let (exists, pos, visible) = read_pose(w.ped);
            let dist = match (pos, player_pos) {
                (Some(a), Some(b)) => format!("{:.2}", distance(a, b)),
                _ => "none".into(),
            };
            log(format!(
                "world {:?} spawn check handle={:016x}:{:016x} requested={} pos0={} dist0={} exists0={} visible0={} exists@1s={} visible@1s={} pos@1s={} dist@1s={}",
                w.op,
                w.ped[0],
                w.ped[1],
                vec_text(Some(w.requested)),
                vec_text(w.pos0),
                opt_f32(w.dist0),
                w.exists0,
                opt_bool(w.visible0),
                exists,
                opt_bool(visible),
                vec_text(pos),
                dist
            ));
        }
        self.watchers = keep;
    }
    fn finish(&mut self, why: &str) {
        if let Some(job) = self.job.take() {
            let released = call(FREE, &[job.model]).is_ok();
            log(format!(
                "world {:?} ViceHook/spawnPed model={:016x} created={} remaining={} model_released={released} {why}",
                job.op, job.model, job.done, job.left
            ));
            self.s.guards = self.guards.len();
            *UI.lock().unwrap() = Some(self.s.clone());
        }
    }
}
fn prepare(job: &Job, slot: usize) -> Result<([f32; 3], f32)> {
    let p = player()?;
    if p != job.owner {
        return Err("player changed");
    }
    let side = [0., 1.5, -1.5, 3.][slot.min(3)];
    let place = spawn_placement(p, side)?;
    Ok((place.pos, place.heading))
}

fn spawn_placement(owner: Entity, side: f32) -> Result<crate::spawn_placement::Placement> {
    crate::spawn_placement::query(owner, coords(owner)?, 3., side, 0., |hash, args| {
        call(hash, args).ok()
    }).ok_or("invalid spawn transform")
}
fn record<T>(report: &mut String, name: &str, result: Result<T>) -> Result<T> {
    if !report.is_empty() {
        report.push(' ');
    }
    match &result {
        Ok(_) => {
            report.push_str(name);
            report.push_str("=ok");
        }
        Err(e) => {
            report.push_str(name);
            report.push_str("=err(");
            report.push_str(e);
            report.push(')');
        }
    }
    result
}
fn record_flag(report: &mut String, name: &str, result: Result<bool>) -> Result<bool> {
    if !report.is_empty() {
        report.push(' ');
    }
    match &result {
        Ok(v) => {
            report.push_str(name);
            report.push('=');
            report.push_str(if *v { "true" } else { "false" });
        }
        Err(e) => {
            report.push_str(name);
            report.push_str("=err(");
            report.push_str(e);
            report.push(')');
        }
    }
    result
}
fn set_combat_attr_verified(
    ped: Entity,
    index: u64,
    enabled: bool,
    name: &str,
    report: &mut String,
) -> Result<()> {
    if !report.is_empty() {
        report.push(' ');
    }
    if let Err(e) = call(
        COMBAT_ATTR_SET,
        &[ped[0], ped[1], index, enabled as u64],
    ) {
        report.push_str(&format!("{name}({index})=err({e})"));
        return Err(e);
    }
    match yes(COMBAT_ATTR_GET, &[ped[0], ped[1], index]) {
        Ok(got) if got == enabled => {
            report.push_str(&format!(
                "{name}({index})={}:ok",
                if enabled { 1 } else { 0 }
            ));
            Ok(())
        }
        Ok(got) => {
            report.push_str(&format!("{name}({index})=readback:{got}:err"));
            Err("combat attribute readback mismatch")
        }
        Err(e) => {
            report.push_str(&format!("{name}({index})=verify_err({e})"));
            Err(e)
        }
    }
}
fn relation_group(ped: Entity) -> Result<u32> {
    Ok(call(REL_GROUP_GET, &[ped[0], ped[1]])?[0] as u32)
}
fn entity_model(ped: Entity) -> Result<u32> {
    Ok(call(ENTITY_MODEL, &[ped[0], ped[1]])?[0] as u32)
}
fn current_target_for_ped(ped: Entity) -> Option<Entity> {
    let target = call(GET_CURRENT_TARGET, &[ped[0], ped[1]]).ok()?;
    (target != [0; 2]).then_some(target)
}
fn entity_text(ped: Option<Entity>) -> String {
    match ped {
        Some(p) if p != [0; 2] => format!("0x{:016x}:{:016x}", p[0], p[1]),
        _ => "none".into(),
    }
}
// Same 1.0.2.1 ped pool and entity conversion as Clear Area. The caller
// checks its cached availability (including converter support). Only called
// from the script fiber. No script array allocation or retained slot pointers.
fn guard_pool_handles() -> Option<Vec<Entity>> {
    const POOL: usize = 0xabb6918;
    const CONVERT: usize = 0x2a6520;
    type Convert = unsafe extern "C-unwind" fn(*const c_void, *mut Entity, u32);
    let a = api();
    if a.size < POOL + 8 || a.base < 65536 {
        return None;
    }
    let pool = usize::from_le_bytes(read(a.base.checked_add(POOL)?)?);
    let header = read::<0x38>(pool)?;
    let word = |i| u32::from_le_bytes(header[i..i + 4].try_into().unwrap()) as usize;
    let storage = usize::from_le_bytes(header[..8].try_into().ok()?);
    let flags = usize::from_le_bytes(header[0x28..0x30].try_into().ok()?);
    let count = word(12);
    if storage < 65536 || word(8) != 0x100 || !(1..=65536).contains(&count)
        || word(16) > count || word(0x30) != 0x1ffff
    {
        return None;
    }
    let bits = read_n(flags, count * 4)?;
    let convert: Convert = unsafe { std::mem::transmute(a.base.checked_add(CONVERT)?) };
    let mut handles = Vec::new();
    for (index, bytes) in bits.chunks_exact(4).enumerate() {
        if u32::from_le_bytes(bytes.try_into().ok()?) & 0x1ffff != 0x1ffff {
            continue;
        }
        let slot = storage.checked_add(index * 0x100)?;
        read::<0x100>(slot)?;
        let mut ped = [0; 2];
        unsafe { convert(slot as *const c_void, &mut ped, 2) };
        if ped != [0; 2] {
            handles.push(ped);
        }
        if handles.len() == 512 {
            break;
        }
    }
    Some(handles)
}
fn task_combat_ped(ped: Entity, target: Entity) -> Result<()> {
    call(
        TASK_COMBAT_PED_NATIVE,
        &[
            ped[0], ped[1], target[0], target[1], 0, 0, 0, 0,
        ],
    )
    .map(|_| ())
}
struct GuardRel {
    before: u32,
    after: u32,
    set_error: Option<&'static str>,
}
impl GuardRel {
    fn matched(&self) -> bool {
        self.set_error.is_none() && self.after == GUARD_REL_GROUP
    }
}
fn ensure_relationship_group(hash: u32) -> Result<u32> {
    if !has(ADD_REL_GROUP) {
        return Err("ADD_RELATIONSHIP_GROUP unavailable");
    }
    // Out-params are 64-bit script cells; use a full u64 slot and read the
    // low 32 bits of the inserted relationship group id.
    let mut id: u64 = 0;
    let added = yes(
        ADD_REL_GROUP,
        &[hash as u64, std::ptr::addr_of_mut!(id) as u64],
    )?;
    if !added {
        return Err("ADD_RELATIONSHIP_GROUP refused");
    }
    Ok(id as u32)
}
fn ensure_guard_relationship_group() -> Result<u32> {
    ensure_relationship_group(GUARD_REL_GROUP)
}
fn set_relationship_between_groups(rel: u64, source: u32, target: u32) -> Result<()> {
    call(
        REL_BETWEEN_SET,
        &[rel, source as u64, target as u64],
    )
    .map(|_| ())
}
/// Sets guard group <-> every cop-side group to hate in both directions.
/// Returns (all_ok, log token). Source row is the first group argument in
/// 0x5e8ec60 -> 0x133e150 -> 0x12d1f00, so both orders are written.
fn apply_guard_hostility() -> (bool, String) {
    let guard = match ensure_guard_relationship_group() {
        Ok(id) => id,
        Err(e) => return (false, format!("guard_reg=err({e})")),
    };
    let mut ok = true;
    let mut parts: Vec<String> = Vec::new();
    for (name, hash) in GUARD_HOSTILE_GROUPS {
        match ensure_relationship_group(hash) {
            Ok(id) => {
                let out = set_relationship_between_groups(
                    RELATIONSHIP_HATE,
                    GUARD_REL_GROUP,
                    hash,
                );
                let back = set_relationship_between_groups(
                    RELATIONSHIP_HATE,
                    hash,
                    GUARD_REL_GROUP,
                );
                let good = out.is_ok() && back.is_ok();
                ok &= good;
                parts.push(format!(
                    "{name}=0x{hash:08x}:id=0x{id:04x}:{}",
                    if good { "hate/5:both" } else { "err" }
                ));
            }
            Err(e) => {
                ok = false;
                parts.push(format!("{name}=0x{hash:08x}:reg_err({e})"));
            }
        }
    }
    (ok, format!("guard_group=0x{GUARD_REL_GROUP:08x} guard_id=0x{guard:04x} targets=[{}]", parts.join(" ")))
}
/// Restores the zero (companion) default of every pair written by
/// apply_guard_hostility. The guard group row was all zero at registration
/// (0x3c60cd0) and existing rows had zero at the new target id.
fn restore_guard_hostility() -> bool {
    let mut ok = true;
    for (_, hash) in GUARD_HOSTILE_GROUPS {
        ok &= set_relationship_between_groups(
            RELATIONSHIP_DEFAULT,
            GUARD_REL_GROUP,
            hash,
        )
        .is_ok();
        ok &= set_relationship_between_groups(
            RELATIONSHIP_DEFAULT,
            hash,
            GUARD_REL_GROUP,
        )
        .is_ok();
    }
    ok
}
fn apply_guard_relationship(ped: Entity) -> GuardRel {
    let before = relation_group(ped).unwrap_or(0);
    let mut set_error = None;
    if let Err(e) = ensure_guard_relationship_group() {
        set_error = Some(e);
    }
    if set_error.is_none()
        && let Err(e) = call(
            REL_GROUP_SET,
            &[ped[0], ped[1], GUARD_REL_GROUP as u64],
        )
    {
        set_error = Some(e);
    }
    if let Err(e) = call(
        REL_DEFAULT_SET,
        &[ped[0], ped[1], GUARD_REL_GROUP as u64],
    ) && set_error.is_none()
    {
        set_error = Some(e);
    }
    let after = relation_group(ped).unwrap_or(0);
    GuardRel {
        before,
        after,
        set_error,
    }
}
/// Clears every flee attribute bit.
fn clear_flee_attrs(ped: Entity) -> Result<()> {
    call(FLEE_ATTRS_SET, &[ped[0], ped[1], FLEE_ATTRS_ALL, 0])
        .map(|_| ())
}
/// Enables the two block-flee bits (0x20 and 0x80) read by 0x3ecaf0.
fn block_flee_attrs(ped: Entity) -> Result<()> {
    call(FLEE_ATTRS_SET, &[ped[0], ped[1], GUARD_FLEE_BLOCK, 1])
        .map(|_| ())
}
fn clear_guard_flee(ped: Entity) -> bool {
    let cleared = clear_ped_tasks_immediately(ped).is_ok();
    let attrs = guard_flee_attrs(ped).is_ok();
    let blocked = set_block_events_verified(ped).is_ok();
    cleared && attrs && blocked && yes(IS_PED_FLEEING, &ped) == Ok(false)
}

fn guard_flee_attrs(ped: Entity) -> Result<()> {
    clear_flee_attrs(ped)?;
    block_flee_attrs(ped)
}
fn set_guard_combat_profile(ped: Entity, report: Option<&mut String>) -> Result<()> {
    let mut report = report;
    let mut token = |name: &str, result: Result<()>| -> Result<()> {
        if let Some(r) = report.as_deref_mut() {
            record(r, name, result)
        } else {
            result
        }
    };
    token(
        "ability=2",
        call(
            COMBAT_ABILITY_SET,
            &[ped[0], ped[1], GUARD_COMBAT_ABILITY],
        )
        .map(|_| ()),
    )?;
    token(
        "range=2",
        call(COMBAT_RANGE_SET, &[ped[0], ped[1], GUARD_COMBAT_RANGE]).map(|_| ()),
    )?;
    token(
        "movement=0",
        call(
            COMBAT_MOVEMENT_SET,
            &[ped[0], ped[1], GUARD_COMBAT_MOVEMENT],
        )
        .map(|_| ()),
    )?;
    Ok(())
}
// Task creation can reload model-specific settings. Verify the last-survivor
// probability as a float, independently of the behaviour flag numbered 8.
fn last_man_chance(ped: Entity) -> Result<f32> {
    let v = scalar(call(COMBAT_FLOAT_GET, &[ped[0], ped[1], LAST_MAN_FLEE_CHANCE])?[0]);
    v.is_finite().then_some(v).ok_or("invalid last-man chance")
}

fn prevent_last_man_flee(ped: Entity) -> Result<()> {
    if last_man_chance(ped)? != 0. {
        call(
            COMBAT_FLOAT_SET,
            &[ped[0], ped[1], LAST_MAN_FLEE_CHANCE, float(0.)],
        )?;
        if last_man_chance(ped)? != 0. {
            return Err("last-man flee readback mismatch");
        }
    }
    Ok(())
}

fn repair_guard_combat_profile(ped: Entity) -> Result<()> {
    set_guard_combat_profile(ped, None)?;
    prevent_last_man_flee(ped)
}

fn guard_relations(ped: Entity, cop: Entity) -> [Option<u32>; 2] {
    [(ped, cop), (cop, ped)].map(|(a, b)| {
        call(REL_BETWEEN_PEDS, &[a[0], a[1], b[0], b[1]])
            .ok()
            .map(|r| r[0] as u32)
    })
}

fn set_block_events_verified(ped: Entity) -> Result<()> {
    call(BLOCK_EVENTS, &[ped[0], ped[1], 1])?;
    if !yes(BLOCK_EVENTS_GET, &[ped[0], ped[1]])? {
        return Err("block events readback mismatch");
    }
    Ok(())
}
fn configure_guard_flags(ped: Entity) -> Result<()> {
    for (flag, on) in GUARD_CONFIG_FLAGS {
        call(PED_CONFIG_SET, &[ped[0], ped[1], flag as u64, on as u64])?;
        if yes(PED_CONFIG_GET, &[ped[0], ped[1], flag as u64])? != on {
            return Err("config flag readback mismatch");
        }
    }
    Ok(())
}
fn config_flags_match(ped: Entity) -> bool {
    GUARD_CONFIG_FLAGS.iter().all(|&(flag, on)| {
        yes(PED_CONFIG_GET, &[ped[0], ped[1], flag as u64]) == Ok(on)
    })
}
fn repair_guard_flags(ped: Entity) -> Result<usize> {
    let mut fixed = 0;
    for (flag, on) in GUARD_CONFIG_FLAGS {
        if yes(PED_CONFIG_GET, &[ped[0], ped[1], flag as u64])? != on {
            call(PED_CONFIG_SET, &[ped[0], ped[1], flag as u64, on as u64])?;
            if yes(PED_CONFIG_GET, &[ped[0], ped[1], flag as u64])? != on {
                return Err("config flag readback mismatch");
            }
            fixed += 1;
        }
    }
    Ok(fixed)
}
fn combat_attrs_match(ped: Entity) -> bool {
    GUARD_COMBAT_PLAN.iter().all(|&(_, index, enabled)| {
        yes(COMBAT_ATTR_GET, &[ped[0], ped[1], index]) == Ok(enabled)
    })
}
fn repair_combat_attrs(ped: Entity) -> Result<usize> {
    let mut fixed = 0;
    for &(_, index, enabled) in &GUARD_COMBAT_PLAN {
        if yes(COMBAT_ATTR_GET, &[ped[0], ped[1], index]) != Ok(enabled) {
            call(
                COMBAT_ATTR_SET,
                &[ped[0], ped[1], index, enabled as u64],
            )?;
            if yes(COMBAT_ATTR_GET, &[ped[0], ped[1], index])? != enabled {
                return Err("combat attribute readback mismatch");
            }
            fixed += 1;
        }
    }
    Ok(fixed)
}
fn task_follow_offset(ped: Entity, leader: Entity, slot: usize) -> Result<()> {
    let (side, back) = guard_offsets(slot);
    call(
        TASK_FOLLOW_OFFSET,
        &[
            ped[0],
            ped[1],
            leader[0],
            leader[1],
            pack_xy(side, back),
            float(0.0),
            float(GUARD_FOLLOW_SPEED),
            u64::MAX,
            float(GUARD_FOLLOW_DISTANCE),
            0,
            0,
            1,
            0,
            0,
        ],
    )
    .map(|_| ())
}
fn task_combat_hated(ped: Entity, center: [f32; 3]) -> Result<()> {
    let (xy, z) = pack_vec(center);
    call(
        TASK_COMBAT_HATED,
        &[
            ped[0],
            ped[1],
            xy,
            z,
            float(GUARD_COMBAT_RADIUS),
            0,
            0,
            0,
            0,
            float(0.0),
        ],
    )
    .map(|_| ())
}
fn vehicle_using(entity: Entity) -> Entity {
    call(VEHICLE_PED_USING, &[entity[0], entity[1], 0])
        .map(|v| if v == [0; 2] { [0; 2] } else { v })
        .unwrap_or([0; 2])
}
fn max_passengers(vehicle: Entity) -> u32 {
    call(VEHICLE_MAX_PASSENGERS, &[vehicle[0], vehicle[1]])
        .map(|v| (v[0] as u32).min(15))
        .unwrap_or(0)
}
fn seat_free(vehicle: Entity, seat: u32) -> bool {
    yes(VEHICLE_SEAT_FREE, &[vehicle[0], vehicle[1], seat as u64]) == Ok(true)
}
fn put_in_vehicle(ped: Entity, vehicle: Entity, seat: u32) -> Result<()> {
    call(
        PED_INTO_VEHICLE,
        &[
            ped[0],
            ped[1],
            vehicle[0],
            vehicle[1],
            seat as u64,
        ],
    )
    .map(|_| ())
}
fn player_wanted_level(owner: Entity) -> Option<u32> {
    call(WANTED_GET, &[owner[0], owner[1]])
        .ok()
        .map(|v| v[0] as u32)
}
unsafe fn guard_inventory(ped: Entity) -> Result<(usize, usize, u32)> {
    let a = api();
    if !guard_direct_weapons_ready() {
        return Err("weapon function prologue mismatch");
    }
    let resolve: unsafe extern "C-unwind" fn(*const Entity) -> *mut c_void =
        unsafe { std::mem::transmute(a.base + RVA_RESOLVE_ENTITY) };
    let ped_ref = ped;
    let ped_ptr = unsafe { resolve(&ped_ref as *const Entity) } as usize;
    if ped_ptr < 65536 {
        return Err("guard entity unresolved");
    }
    let id = unsafe { std::ptr::read_unaligned((ped_ptr + ENTITY_ID_OFFSET) as *const u32) };
    if id == 0 || (id & 0x1ffff) == 0x1ffff {
        return Err("guard ped id invalid");
    }
    let inv_fn: unsafe extern "C-unwind" fn(u32) -> usize =
        unsafe { std::mem::transmute(a.base + RVA_PED_INVENTORY) };
    let inventory = unsafe { inv_fn(id) };
    if inventory < 65536 {
        return Err("guard inventory unavailable");
    }
    Ok((ped_ptr, inventory, id))
}
unsafe fn guard_inventory_id(inventory: usize) -> u32 {
    let a = api();
    let Some(vtable) = read::<8>(inventory).map(usize::from_le_bytes) else {
        return 0;
    };
    if vtable < 65536 {
        return 0;
    }
    let Some(id_fn) = read::<8>(vtable + 8).map(usize::from_le_bytes) else {
        return 0;
    };
    if id_fn <= a.base || id_fn >= a.base + a.size {
        return 0;
    }
    let f: unsafe extern "C-unwind" fn(usize) -> u32 = unsafe { std::mem::transmute(id_fn) };
    unsafe { f(inventory) }
}
fn guard_weapon_count(ped_id: u32) -> Option<usize> {
    let a = api();
    if !clear::file_matches(a.base, RVA_WEAPON_MANAGER, &PROLOGUE_WEAPON_MANAGER)
    {
        return None;
    }
    let manager_fn: unsafe extern "C-unwind" fn(u32) -> usize =
        unsafe { std::mem::transmute(a.base + RVA_WEAPON_MANAGER) };
    let manager = unsafe { manager_fn(ped_id) };
    if manager < 65536 {
        return None;
    }
    let count = read::<2>(manager + OFF_MANAGER_SLOT_COUNT)
        .map(u16::from_le_bytes)
        .map(|v| (v as usize).min(32))?;
    let array = read::<8>(manager + OFF_MANAGER_SLOTS).map(usize::from_le_bytes)?;
    if array < 65536 && count > 0 {
        return None;
    }
    let mut n = 0usize;
    for i in 0..count {
        let slot = read::<8>(array + i * 8).map(usize::from_le_bytes).unwrap_or(0);
        if slot >= 65536 {
            n += 1;
        }
    }
    Some(n)
}
fn guard_has(ped: Entity, hash: u32) -> bool {
    yes(HAS_WEAPON, &[ped[0], ped[1], hash as u64, 0, 0]) == Ok(true)
}

#[derive(Clone, Copy)]
struct PendingWeapon {
    choice: usize,
    checks: u8,
    submitted: Option<bool>,
}

impl PendingWeapon {
    fn new(choice: usize) -> Self {
        Self { choice, checks: 0, submitted: None }
    }

    fn draw(&mut self, ped: Entity, owned: Option<u32>, submit: impl FnOnce(&[u64]) -> bool) {
        if let Some(hash) = owned && self.submitted.is_none() {
            // SET_CURRENT_PED_WEAPON resolves the inventory entry first. Cell
            // 5 = 0 routes the GUID through 0x532B80 instead of the fast slot
            // write at 0x1A41F10. Do this once even if AI auto-selected it.
            self.submitted = Some(submit(&[ped[0], ped[1], hash as u64, 1, 0, 0, 1, 0]));
            self.checks = 0;
        }
    }
}

fn verify_guard_weapon(guard: &mut Guard) {
    let Some(mut pending) = guard.pending_weapon else { return };
    let choice = pending.choice;
    let ped = guard.ped;
    let hash = guard_weapon(choice);
    let owned = hash.filter(|&h| guard_has(ped, h));
    let has = owned.is_some();
    pending.draw(ped, owned, |args| call(SET_CURRENT_WEAPON, args).is_ok());
    let mut current = [0u64; 2];
    let got = yes(GET_CURRENT_WEAPON,
        &[ped[0], ped[1], std::ptr::addr_of_mut!(current) as u64, 0, 0]) == Ok(true);
    let current = current[0] as u32;
    let ok = match hash {
        Some(h) => guard_equip_readback_ok(has, got, current, h),
        None => yes(IS_PED_ARMED, &[ped[0], ped[1], 1]) == Ok(false)
            && (0..GUARD_WEAPONS.len()).filter_map(guard_weapon).all(|h|
                yes(HAS_WEAPON, &[ped[0], ped[1], h as u64, 0, 0]) == Ok(false)),
    };
    pending.checks += 1;
    if !ok && pending.checks < 4 {
        guard.pending_weapon = Some(pending);
        return;
    }
    guard.pending_weapon = None;
    let ready = yes(WEAPON_READY, &ped).ok();
    let object = call(CURRENT_WEAPON_ENTITY, &[ped[0], ped[1], 0])
        .ok()
        .and_then(|entity| yes(EXISTS, &entity).ok());
    log(format!(
        "world guard equip check handle={} weapon={} path=inventory_then_draw submitted={:?} has={has} got_current={got} current=0x{current:08x} object={object:?} ready={ready:?} result={}",
        entity_text(Some(ped)), GUARD_WEAPONS[choice], pending.submitted,
        if ok { "ok" } else { "mismatch" }
    ));
}

fn equip_guard(ped: Entity, choice: usize) -> Result<(u32, &'static str)> {
    let Some(hash) = guard_weapon(choice) else {
        if GUARD_WEAPONS[choice] != "Unarmed" { return Err("unknown weapon"); }
        // Weapons tab's two weapon categories, scoped to this spawned guard.
        let (_, inventory, _) = unsafe { guard_inventory(ped) }?;
        const REMOVE: usize = 0x2ed7180;
        if REMOVE + 16 > api().size || !clear::file_matches(api().base, REMOVE, &[
            0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x58, 0x48, 0x89, 0xd6, 0x44,
        ]) || read::<8>(inventory).map(usize::from_le_bytes)
            .and_then(|v| v.checked_add(8)).and_then(read::<8>).is_none()
            || read::<4>(inventory + 0xd8).is_none()
            || read::<8>(inventory + 0x10).map(usize::from_le_bytes).and_then(read::<4>).is_none()
        {
            return Err("guard removal unavailable");
        }
        let remove: unsafe extern "C-unwind" fn(usize, *mut u32, u32, u32) =
            unsafe { std::mem::transmute(api().base + REMOVE) };
        let mut done = [0u32; 2];
        for (i, category) in [0x4dd307d3, 0x26a8a803].into_iter().enumerate() {
            unsafe { remove(inventory, &mut done[i], category, REASON_GUARD_AMMO) };
        }
        log(format!("world guard equip handle={} weapon=Unarmed path=remove_categories done={done:?} result=pending", entity_text(Some(ped))));
        return Ok((0, "remove_categories"));
    };
    if yes(VALID_WEAPON, &[hash as u64]) != Ok(true) {
        return Err("invalid weapon");
    }
    let (_, inventory, ped_id) = unsafe { guard_inventory(ped) }?;
    let a = api();
    let add_addr = a.base + RVA_ADD_WEAPON;
    let add_ammo_addr = a.base + RVA_ADD_WEAPON_AMMO;
    let add_fn: unsafe extern "C-unwind" fn(usize, *mut u32, *const u8, *mut u8) =
        unsafe { std::mem::transmute(add_addr) };
    let add_ammo: unsafe extern "C-unwind" fn(usize, *mut u32, u32, i64, u32) =
        unsafe { std::mem::transmute(add_ammo_addr) };
    let inventory_id = unsafe { guard_inventory_id(inventory) };
    let inv_before = guard_weapon_count(ped_id);
    // Returning to a previously selected weapon only needs ammo and equip.
    let reused = guard_has(ped, hash);
    let mut added = reused;
    let mut add_done = 0u32;
    let mut add_try = 0usize;
    for (try_index, (hash_at, target, bypass)) in [
        (0x64usize, inventory_id, 0u8),
        (0x64, 0, 0),
        (0x64, inventory_id, 1),
        (0x64, 0, 1),
        (0x60, inventory_id, 0),
    ]
    .into_iter()
    .enumerate()
    {
        if reused { break; }
        let mut desc = [0u8; 0x90];
        let mut callback = [0u8; 0x110];
        desc[0x28..0x2C].copy_from_slice(&1u32.to_le_bytes());
        desc[0x2C..0x30].copy_from_slice(&1u32.to_le_bytes());
        desc[hash_at..hash_at + 4].copy_from_slice(&hash.to_le_bytes());
        desc[0x6C..0x70].copy_from_slice(&target.to_le_bytes());
        desc[0x70..0x74].copy_from_slice(&REASON_WEAPON_ADD.to_le_bytes());
        desc[0x78..0x7C].copy_from_slice(&SLOT_DEFAULT.to_le_bytes());
        desc[0x7C..0x80].copy_from_slice(&2u32.to_le_bytes());
        desc[0x81] = bypass;
        let mut done = 0u32;
        unsafe {
            add_fn(
                inventory.wrapping_add(INVENTORY_WEAPONS_OFFSET),
                &mut done,
                desc.as_ptr(),
                callback.as_mut_ptr(),
            );
        }
        add_done = done;
        if done != 0 {
            added = true;
            add_try = try_index;
            break;
        }
    }
    if !added {
        log(format!(
            "world guard equip handle={:016x}:{:016x} id=0x{ped_id:x} inv=0x{inventory:x} add_done=0x{add_done:x} add_try={add_try} inv_before={} inv_after={} ammo_done=0x0 equip=skipped set_current=skipped has=false armed_native=false got_current=false current=0x00000000 result=err(AddWeapon refused)",
            ped[0],
            ped[1],
            opt_usize(inv_before),
            opt_usize(inv_before)
        ));
        return Err("AddWeapon refused");
    }
    let mut ammo_done = 0u32;
    unsafe {
        add_ammo(
            inventory.wrapping_add(INVENTORY_WEAPONS_OFFSET),
            &mut ammo_done,
            hash,
            999,
            REASON_GUARD_AMMO,
        );
    }
    let silent_hint = yes(WEAPON_SILENT_HINT, &[hash as u64]).ok();
    let has = guard_has(ped, hash);
    let inv_after = guard_weapon_count(ped_id);
    log(format!(
        "world guard equip handle={:016x}:{:016x} id=0x{ped_id:x} inv=0x{inventory:x} add_done=0x{add_done:x} add_try={add_try} inv_before={} inv_after={} weapon=0x{hash:08x} reused={reused} ammo_done=0x{ammo_done:x} path=inventory_then_draw has={has} silent_hint={silent_hint:?} result=pending",
        ped[0], ped[1], opt_usize(inv_before), opt_usize(inv_after)
    ));
    Ok((hash, "AddWeapon+AddWeaponAmmo+deferred_SetCurrentPedWeapon"))
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GuardKeep {
    Keep,
    Release,
}
fn guard_disposition(present: bool, joined: bool) -> GuardKeep {
    if present && joined {
        GuardKeep::Keep
    } else {
        GuardKeep::Release
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct GuardProgress {
    keep: bool,
    warnings: usize,
}
impl GuardProgress {
    fn result(self) -> &'static str {
        if !self.keep {
            "err"
        } else if self.warnings > 0 {
            "warn"
        } else {
            "ok"
        }
    }
    fn next_left(left: usize) -> usize {
        left.saturating_sub(1)
    }
    fn done(self) -> usize {
        usize::from(self.keep)
    }
}
struct GuardSetup {
    report: String,
    keep: bool,
    equip: bool,
    warnings: Vec<String>,
    error: Option<&'static str>,
    progress: GuardProgress,
}
impl GuardSetup {
    fn status_text(&self) -> String {
        match self.progress.result() {
            "err" => format!("err({})", self.error.unwrap_or("setup failed")),
            "warn" => format!("warn({})", self.warnings.join("; ")),
            _ => "ok".into(),
        }
    }
}
fn guard_token(report: &mut String, token: &str) {
    if !report.is_empty() {
        report.push(' ');
    }
    report.push_str(token);
}
fn configure_failed(
    report: &str,
    warnings: Vec<String>,
    error: &'static str,
) -> GuardSetup {
    GuardSetup {
        report: report.to_string(),
        keep: false,
        equip: false,
        warnings,
        error: Some(error),
        progress: GuardProgress {
            keep: false,
            warnings: 0,
        },
    }
}
fn configure(rt: &mut Runtime, ped: Entity, report: &mut String) -> GuardSetup {
    let owner = match rt.job.as_ref() {
        Some(job) => job.owner,
        None => return configure_failed(report, Vec::new(), "no active job"),
    };
    if player() != Ok(owner) || yes(EXISTS, &ped) != Ok(true) {
        guard_token(report, "entity=not_ready");
        return configure_failed(report, Vec::new(), "entity not ready");
    }
    if let Err(e) = record(report, "present", present(ped)) {
        return configure_failed(report, Vec::new(), e);
    }
    guard_token(report, "mission=ok");
    let g = match record(report, "group", group(owner)) {
        Ok(g) => g,
        Err(e) => return configure_failed(report, Vec::new(), e),
    };
    let _ = record(
        report,
        "join",
        call(JOIN, &[ped[0], ped[1], g[0], g[1]]).map(|_| ()),
    );
    let member = match record_flag(
        report,
        "member",
        yes(MEMBER, &[ped[0], ped[1], g[0], g[1], 0]),
    ) {
        Ok(v) => v,
        Err(e) => return configure_failed(report, Vec::new(), e),
    };
    let keep = guard_disposition(true, member) == GuardKeep::Keep;
    if !keep {
        return configure_failed(report, Vec::new(), "group refused");
    }
    let mut warnings: Vec<String> = Vec::new();
    let sep_token = format!("groupSep={:.1}", GUARD_GROUP_SEPARATION);
    match record(
        report,
        &sep_token,
        call(
            GROUP_SEPARATION,
            &[g[0], g[1], float(GUARD_GROUP_SEPARATION)],
        )
        .map(|_| ()),
    ) {
        Ok(_) => {}
        Err(e) => warnings.push(format!("groupSep={e}")),
    }
    let home_rel = guard_home_relation(ped);
    let rel = apply_guard_relationship(ped);
    if rel.matched() {
        guard_token(
            report,
            &format!(
                "rel=0x{GUARD_REL_GROUP:08x}=ok(readback=0x{:08x})",
                rel.after
            ),
        );
    } else {
        let why = rel
            .set_error
            .unwrap_or("relationship group readback mismatch");
        guard_token(
            report,
            &format!(
                "rel=0x{GUARD_REL_GROUP:08x}=warn(readback=0x{:08x})",
                rel.after
            ),
        );
        warnings.push(format!(
            "rel mismatch before=0x{:08x} readback=0x{:08x} expected=0x{GUARD_REL_GROUP:08x} step={why}",
            rel.before, rel.after
        ));
    }
    match record(report, "cfg", configure_guard_flags(ped)) {
        Ok(_) => {}
        Err(e) => warnings.push(format!("cfg={e}")),
    }
    if let Err(e) = set_guard_combat_profile(ped, Some(report)) {
        warnings.push(format!("combat={e}"));
    }
    if let Err(e) = record(report, "lastManFlee=0", prevent_last_man_flee(ped)) {
        warnings.push(format!("lastManFlee={e}"));
    }
    for (name, index, enabled) in GUARD_COMBAT_PLAN {
        if let Err(e) = set_combat_attr_verified(ped, index, enabled, name, report) {
            warnings.push(format!("{name}={e}"));
        }
    }
    match record(report, "fleeMask=0x7ff", clear_flee_attrs(ped)) {
        Ok(_) => {}
        Err(e) => warnings.push(format!("fleeMask={e}")),
    }
    match record(report, "fleeBlock=0xa0", block_flee_attrs(ped)) {
        Ok(_) => {}
        Err(e) => warnings.push(format!("fleeBlock={e}")),
    }
    match record(report, "keepTask=1", keep_task(ped, true)) {
        Ok(_) => {}
        Err(e) => warnings.push(format!("keepTask={e}")),
    }
    match record(
        report,
        "blockEvents=1",
        set_block_events_verified(ped),
    ) {
        Ok(_) => {}
        Err(e) => warnings.push(format!("blockEvents={e}")),
    }
    let slot = rt.guards.len();
    // Discard the model's initial ambient task once, before the first order.
    let _ = record(report, "clearAmbient", clear_ped_tasks_immediately(ped));
    let follow_ok = if player_wanted_level(owner) != Some(0) {
        guard_token(report, "follow=deferred(wanted)");
        false
    } else {
        match record(report, "follow", task_follow_offset(ped, owner, slot)) {
            Ok(_) => true,
            Err(e) => {
                warnings.push(format!("follow={e}"));
                false
            }
        }
    };
    let immune = rt.s[Immune] != 0;
    let equip = rt.s.ready[Equipment as usize];
    if immune {
        match record(
            report,
            "immune=1",
            call(INVINCIBLE, &[ped[0], ped[1], 1]).map(|_| ()),
        ) {
            Ok(_) => {}
            Err(e) => warnings.push(format!("immune={e}")),
        }
    } else {
        guard_token(report, "immune=0");
    }
    let warned_rel = !rel.matched();
    rt.guards.push(Guard {
        ped,
        orders: Orders::new(if follow_ok { GuardOrder::Follow } else { GuardOrder::Hold }),
        status: None,
        home_rel,
        warned_rel,
        rejoin_warned: false,
        board_attempt: None,
        pending_weapon: None,
        group: g,
        owner,
    });
    let progress = GuardProgress {
        keep: true,
        warnings: warnings.len(),
    };
    GuardSetup {
        report: report.clone(),
        keep: true,
        equip,
        warnings,
        error: None,
        progress,
    }
}
pub(super) fn fiber_started() -> bool {
    match LIVE.try_lock() {
        Ok(guard) => guard.is_some(),
        Err(_) => true,
    }
}
pub(super) fn tick() {
    if API.get().is_none() {
        return;
    }
    let mut lock = LIVE.lock().unwrap();
    let rt = lock.get_or_insert_with(Runtime::new);
    rt.frame();
    if rt.job.is_none() { rt.browser.step(); }
    let Some(job) = rt.job.as_ref() else { return };
    if job.start.elapsed().as_secs() >= 12 {
        return rt.finish("timeout");
    }
    match yes(LOADED, &[job.model]) {
        Ok(false) => return,
        Err(e) => return rt.finish(e),
        _ => {}
    }
    let (op, model, owner) = match rt.job.as_ref() {
        Some(job) => (job.op, job.model, job.owner),
        None => return,
    };
    let (pos, h) = match prepare(rt.job.as_ref().unwrap(), rt.guards.len()) {
        Ok(v) => v,
        Err(e) => return rt.finish(e),
    };
    let Some(spawn) = api().spawn else {
        return rt.finish("no export");
    };
    let mut ped = [0; 2];
    // ViceHook can yield inside both exports. Never hold a mutex across a yield.
    drop(lock);
    let ok = unsafe { spawn(model, &pos.into(), h, &mut ped) } != 0;
    let mut lock = LIVE.lock().unwrap();
    let rt = lock.as_mut().unwrap();
    if !ok || ped == [0; 2] {
        let remaining = {
            let job = rt.job.as_mut().unwrap();
            let left = GuardProgress::next_left(job.left);
            job.left = left;
            left
        };
        log(format!(
            "world {op:?} guard setup handle=0000000000000000:0000000000000000 report=[] equip=not-requested result=err(spawn refused) remaining={remaining}"
        ));
        if remaining == 0 {
            rt.finish("spawn refused");
        }
        return;
    }
    if op == Spawn {
        let mut report = String::new();
        let mut error = None;
        if let Err(e) = record(&mut report, "present", present(ped)) {
            error = Some(e);
        }
        if error.is_none()
            && let Err(e) = record(
                &mut report,
                "wander",
                call(WANDER, &[ped[0], ped[1], float(10.), 0]).map(|_| ()),
            )
        {
            error = Some(e);
        }
        if let Err(e) = release(ped) {
            if error.is_none() {
                error = Some(e);
            }
        }
        if let Some(e) = error {
            log(format!(
                "world Spawn spawn handle={:016x}:{:016x} report=[{report}] result=err({e})",
                ped[0], ped[1]
            ));
            rt.finish("spawn setup failed");
            return;
        }
        let (exists0, pos0, visible0) = read_pose(ped);
        let dist0 = match (pos0, coords(owner).ok()) {
            (Some(a), Some(b)) => Some(distance(a, b)),
            _ => None,
        };
        rt.watchers.push(SpawnWatch {
            op,
            ped,
            requested: pos,
            pos0,
            dist0,
            exists0,
            visible0,
            start: Instant::now(),
        });
        let left = {
            let job = rt.job.as_mut().unwrap();
            job.done += 1;
            job.left = GuardProgress::next_left(job.left);
            job.left
        };
        if left == 0 {
            rt.finish("ok");
        }
        return;
    }
    let mut report = String::new();
    let setup = {
        let rt = lock.as_mut().unwrap();
        configure(rt, ped, &mut report)
    };
    let keep = setup.keep;
    let mut equip_result: Result<(u32, &'static str)> = Ok((0, ""));
    if keep && setup.equip {
        let choice = lock.as_ref().unwrap().s[Equipment];
        drop(lock);
        equip_result = equip_guard(ped, choice);
        lock = LIVE.lock().unwrap();
    }
    let rt = lock.as_mut().unwrap();
    if keep && setup.equip && equip_result.is_ok() {
        let choice = rt.s[Equipment];
        if let Some(g) = rt.guards.iter_mut().find(|g| g.ped == ped) {
            g.pending_weapon = Some(PendingWeapon::new(choice));
        }
    }
    let equip_text = if !keep {
        "skipped".to_string()
    } else if !setup.equip {
        "not-requested".to_string()
    } else {
        match &equip_result {
            Ok((hash, path)) => format!("queued(weapon=0x{hash:08x} path={path})"),
            Err(e) => format!("err({e})"),
        }
    };
    let mut status = setup.status_text();
    if keep
        && setup.equip
        && let Err(e) = &equip_result
    {
        status = if status == "ok" {
            format!("warn(equip err({e}))")
        } else {
            format!("{status};equip err({e})")
        };
    }
    log(format!(
        "world Recruit guard setup handle={:016x}:{:016x} report=[{}] equip={equip_text} result={status}",
        ped[0], ped[1], setup.report
    ));
    if !keep {
        let _ = release_guard(ped);
    }
    let progress = GuardProgress {
        keep,
        warnings: setup.warnings.len(),
    };
    let left = {
        let job = rt.job.as_mut().unwrap();
        job.done += progress.done();
        job.left = GuardProgress::next_left(job.left);
        job.left
    };
    if left == 0 {
        let created = rt.job.as_ref().map(|j| j.done).unwrap_or(0);
        rt.finish(if created > 0 {
            "ok"
        } else {
            "no guard created"
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn model_keys_match_vicerpf_zkit_entries() {
        for ((_, name), key) in MODELS.iter().zip([
            0x37e46824de0001a9,
            0x05fe32fb3876d61d,
            0x6b13b6b43f959856,
            0xfbf1dae41545b75d,
        ]) {
            assert_eq!(crate::vehicle_preview::model_hash(name), key);
        }
    }
    #[test]
    fn weather_lookup_normalizes_case() {
        assert_eq!(joaat("RAIN"), 0x54a69840);
        assert_eq!(joaat("Rain"), joaat("rain"));
    }
    #[test]
    fn weather_names_match_game_data_and_unknown_hashes_fall_back() {
        assert_eq!(weather_name(joaat("HIGHPRESSURE")), "High Pressure");
        assert_eq!(weather_name(joaat("Rain")), "Rain");
        assert_eq!(weather_name(joaat("DRIZZLE")), "Drizzle");
        assert_eq!(
            weather_name(joaat("CLOUDSCAPE_MIXED_HEAVY")),
            "Cloudscape Mixed Heavy"
        );
        assert_eq!(weather_label(0x1234ABCD), None);
        assert_eq!(weather_name(0x1234ABCD), "Weather 0x1234ABCD");
    }
    #[test]
    fn weather_gate_text_names_failed_gate_and_fallback_hashes() {
        let sig = "signatures=mismatch[0x3eb8510:seen=9090:expected=8b0d]";
        let missing = WeatherGate::MissingNative {
            hash: NEXT,
            count: Some(25),
            ptr: Some(0x100000),
        }
        .text(sig);
        assert!(missing.contains("gate=missing_native hash=0x09d5557caefde2c9"));
        assert!(missing.contains("table_count=25 table_ptr=0x100000"));
        assert!(missing.contains("seen=9090"));
        let table = WeatherGate::Table {
            count: 0,
            ptr: 0,
            reason: "count_out_of_range",
        }
        .text("signatures=ok");
        assert!(table.contains("gate=table table_count=0 table_ptr=0x0 reason=count_out_of_range"));
        let ready = WeatherGate::Ready {
            count: 2,
            ptr: 0x10000,
            matched: 1,
            total: 2,
            unmatched: vec![0xDEADBEEF],
            unresolvable: vec![(joaat("HAIL"), joaat("AM_Hail"))],
        }
        .text("signatures=ok");
        assert!(ready.contains("gate=ok table_count=2 table_ptr=0x10000 matched_names=1/2"));
        assert!(ready.contains("unresolvable=0x75A9E268(Hail)->0x796AD3D7"));
        assert!(ready.contains("unmatched=0xDEADBEEF"));
    }
    #[test]
    fn coords_cells_decode_xy_and_z() {
        let x = 12.5f32;
        let y = -7.25f32;
        let z = 43.75f32;
        let a = x.to_bits() as u64 | ((y.to_bits() as u64) << 32);
        let b = z.to_bits() as u64;
        assert_eq!(decode_coords(a, b), [x, y, z]);
    }
    #[test]
    fn distance_is_euclidean() {
        assert!((distance([0., 0., 0.], [3., 4., 0.]) - 5.).abs() < 1e-5);
        assert!((distance([1., 2., 3.], [1., 2., 3.])).abs() < 1e-5);
    }
    #[test]
    fn guard_combat_plan_always_fights_and_disables_flee() {
        let flag = |name: &str| {
            GUARD_COMBAT_PLAN
                .iter()
                .find_map(|&(n, index, enabled)| (n == name).then_some((index, enabled)))
        };
        assert_eq!(flag("useCover"), Some((102, false)));
        assert_eq!(LAST_MAN_FLEE_CHANCE, 8);
        assert_eq!(flag("alwaysFight"), Some((7, true)));
        assert_eq!(flag("fightArmedWhenUnarmed"), Some((23, true)));
        assert_eq!(flag("disableFleeFromCombat"), Some((43, true)));
        assert_eq!(flag("alwaysFlee"), Some((8, false)));
        assert_eq!(flag("canBeOverwhelmed"), Some((15, false)));
        assert_eq!(flag("disableAllRandomFlee"), Some((36, true)));
        assert_eq!(FLEE_ATTRS_ALL, 0x7ff);
        assert_eq!(GUARD_FLEE_BLOCK, 0xa0);
        let mut seen = std::collections::HashSet::new();
        assert!(GUARD_COMBAT_PLAN.iter().all(|&(_, i, _)| seen.insert(i)));
    }
    #[test]
    fn guard_profile_uses_companion_group_and_unique_valid_flags() {
        assert_eq!(GUARD_REL_GROUP, joaat("companion"));
        assert_eq!(GUARD_CONFIG_FLAGS.len(), 11);
        let mut seen = std::collections::HashSet::new();
        for &(flag, _) in &GUARD_CONFIG_FLAGS {
            assert!(flag <= 0x45b, "config flag {flag} above native range");
            assert!(seen.insert(flag), "duplicate config flag {flag}");
        }
        assert_eq!(joaat("LO_MISSION_DEFAULT_PISTOL"), 0x8DB35C42);
        assert_eq!(joaat("LoadOut"), 0x066532DD);
    }
    #[test]
    fn guard_flee_attributes_block_bits_and_keep_force_clear() {
        // Bit 0 forces flee in 0x3ecaf0; bits 0x20 and 0x80 block it.
        assert_eq!(FLEE_ATTRS_ALL, 0x7ff);
        assert_eq!(GUARD_FLEE_BLOCK & !FLEE_ATTRS_ALL, 0);
        assert_eq!(GUARD_FLEE_BLOCK, (1 << 5) | (1 << 7));
        assert_eq!(GUARD_FLEE_BLOCK & 1, 0);
        assert_eq!(GUARD_FLEE_BLOCK & 0xa0, 0xa0);
    }
    #[test]
    fn guard_combat_profile_uses_vi_values() {
        assert_eq!(GUARD_COMBAT_ABILITY, 2);
        assert_eq!(GUARD_COMBAT_RANGE, 2);
        assert_eq!(GUARD_COMBAT_MOVEMENT, 0);
        assert_eq!(GUARD_GROUP_SEPARATION, 250.0);
        assert_eq!(GUARD_RETASK_DISTANCE, 6.0);
        assert!(!guard_should_retask(6.0));
        assert!(guard_should_retask(6.01));
        assert!(!guard_should_retask(2.2));
        assert!(guard_should_retask(10.0));
    }
    #[test]
    fn guard_free_seat_skips_occupied_and_never_drives() {
        // Only passenger seat inputs 0..max-1 are offered; driver's -1 is
        // never selected.
        assert_eq!(guard_free_passenger_seat(3, |s| s == 0), Some(0));
        assert_eq!(guard_free_passenger_seat(3, |s| s == 1), Some(1));
        assert_eq!(guard_free_passenger_seat(3, |_| false), None);
        assert_eq!(guard_free_passenger_seat(0, |_| true), None);
        assert_eq!(guard_free_passenger_seat(99, |s| s == 14), Some(14));
        assert_eq!(guard_free_passenger_seat(99, |_| true), Some(0));
    }
    #[test]
    fn guard_direct_weapon_prologues_and_hash() {
        assert_eq!(DUKE, 0x63701876);
        for p in [
            &PROLOGUE_RESOLVE_ENTITY,
            &PROLOGUE_PED_INVENTORY,
            &PROLOGUE_ADD_WEAPON,
            &PROLOGUE_ADD_WEAPON_AMMO,
        ] {
            assert_eq!(p.len(), 16);
        }
        assert_eq!(INVENTORY_WEAPONS_OFFSET, 0x190);
        assert_eq!(ENTITY_ID_OFFSET, 0x9c);
    }
    #[test]
    fn guard_follow_offsets_alternate_sides_and_pack_cells() {
        let (s0, b0) = guard_offsets(0);
        let (s1, b1) = guard_offsets(1);
        let (s2, _) = guard_offsets(2);
        assert!(s0 > 0. && s1 < 0.);
        assert_eq!(b0, -2.2);
        assert_eq!(b1, -2.2);
        assert!(s2.abs() > s0.abs());
        let pos = [12.5, -7.25, 43.75];
        let (xy, z) = pack_vec(pos);
        assert_eq!(decode_coords(xy, z), pos);
        let (xy_off, z_off) = (pack_xy(s0, b0), float(0.0));
        let sx = f32::from_bits(xy_off as u32);
        let sy = f32::from_bits((xy_off >> 32) as u32);
        assert_eq!((sx, sy, scalar(z_off)), (s0, b0, 0.0));
    }
    #[test]
    fn recruit_loop_continues_after_one_failed_guard() {
        let failed = GuardProgress {
            keep: guard_disposition(true, false) == GuardKeep::Keep,
            warnings: 0,
        };
        assert_eq!(failed.result(), "err");
        assert_eq!(failed.done(), 0);
        let left = GuardProgress::next_left(2);
        assert_eq!(left, 1);
        let next = GuardProgress {
            keep: guard_disposition(true, true) == GuardKeep::Keep,
            warnings: 0,
        };
        assert_eq!(next.result(), "ok");
        assert_eq!(next.done(), 1);
        assert_eq!(GuardProgress::next_left(left), 0);
    }
    #[test]
    fn relationship_mismatch_keeps_joined_guard_as_warning() {
        assert_eq!(guard_disposition(true, true), GuardKeep::Keep);
        assert_eq!(guard_disposition(true, false), GuardKeep::Release);
        let mismatch = GuardProgress {
            keep: guard_disposition(true, true) == GuardKeep::Keep,
            warnings: 1,
        };
        assert_eq!(mismatch.result(), "warn");
        assert_eq!(mismatch.done(), 1);
        assert_eq!(mismatch.keep, true);
    }
    #[test]
    fn guard_draw_waits_for_inventory_and_submits_once() {
        let mut pending = PendingWeapon::new(2);
        let ped = [0x1234, 0x5678];
        pending.draw(ped, None, |_| panic!("no inventory item yet"));
        assert_eq!(pending.submitted, None);
        pending.checks = 3;
        let rifle = guard_weapon(2);
        pending.draw(ped, rifle, |args| {
            assert_eq!(args, &[0x1234, 0x5678, 0xA13BCF8E, 1, 0, 0, 1, 0]);
            true
        });
        assert_eq!(pending.submitted, Some(true));
        assert_eq!(pending.checks, 0);
        pending.draw(ped, rifle, |_| panic!("duplicate draw"));
    }
    #[test]
    fn guard_draw_skips_unarmed_and_does_not_spam_on_failure() {
        let mut pending = PendingWeapon::new(5);
        pending.draw([1, 2], guard_weapon(5), |_| panic!("unarmed"));
        assert_eq!(pending.submitted, None);
        let mut armed = PendingWeapon::new(0);
        armed.draw([1, 2], guard_weapon(0), |_| false);
        assert_eq!(armed.submitted, Some(false));
        armed.draw([1, 2], guard_weapon(0), |_| panic!("duplicate draw"));
    }
    #[test]
    fn guard_equip_readback_gates_on_inventory_and_current_weapon_not_native_armed() {
        // IS_PED_ARMED(ped, 1) is false for a spawned guard holding the Duke;
        // the gate must use HAS_PED_GOT_WEAPON + GET_CURRENT_PED_WEAPON.
        assert!(guard_equip_readback_ok(true, true, DUKE, DUKE));
        assert!(!guard_equip_readback_ok(false, true, DUKE, DUKE));
        assert!(!guard_equip_readback_ok(true, false, DUKE, DUKE));
        assert!(!guard_equip_readback_ok(true, true, 0, DUKE));
        assert!(!guard_equip_readback_ok(true, true, DUKE + 1, DUKE));
        assert!(guard_report_armed(false, true));
        assert!(guard_report_armed(true, false));
        assert!(!guard_report_armed(false, false));
    }
    #[test]
    fn wanted_guard_prefers_cop_even_while_separated_and_panicking() {
        let now = Instant::now();
        let cop = [4, 2];
        let mut orders = Orders::new(GuardOrder::Follow);
        for tick in 0..20 {
            let order = guard_order(true, Some(cop), Some(43.7), false, false, false);
            assert_eq!(order, GuardOrder::Fight(cop));
            let dispatch =
                orders.update(order, tick % 2 == 0, false, now + Duration::from_secs(tick));
            assert_eq!(
                dispatch,
                if tick == 0 || tick == 3 {
                    Dispatch::Recover
                } else {
                    Dispatch::Keep
                }
            );
        }
    }
    #[test]
    fn guard_home_relation_prefers_default_then_current() {
        assert_eq!(pick_home_relation(0x12345678, 0x880e50d5), 0x12345678);
        assert_eq!(pick_home_relation(0, 0x12345678), 0x12345678);
        assert_eq!(pick_home_relation(0, 0), 0);
        assert_eq!(CLEAR_PED_TASKS_IMMEDIATELY, 0x834cdf67555cb075);
    }
    #[test]
    fn guard_hostile_groups_match_v1021_police_relationship_hashes() {
        assert_eq!(RELATIONSHIP_HATE, 5);
        assert_eq!(RELATIONSHIP_DEFAULT, 0);
        assert_eq!(GUARD_REL_GROUP, joaat("companion"));
        let expected = [
            ("COP", joaat("COP")),
            ("REL_PLAYER_COP", joaat("REL_PLAYER_COP")),
            ("MILITARY", joaat("MILITARY")),
            ("SWAT", joaat("SWAT")),
            ("NOOSE", joaat("NOOSE")),
        ];
        assert_eq!(GUARD_HOSTILE_GROUPS, expected);
        for (i, &(name, hash)) in GUARD_HOSTILE_GROUPS.iter().enumerate() {
            assert_ne!(hash, 0);
            assert_ne!(hash, GUARD_REL_GROUP);
            assert_eq!(hash, joaat(name));
            for &(other_name, other_hash) in &GUARD_HOSTILE_GROUPS[i + 1..] {
                assert_ne!(hash, other_hash, "{name} duplicates {other_name}");
            }
        }
    }
    #[test]
    fn guard_orders_only_recover_interrupted_combat_once() {
        let now = Instant::now();
        let fight = GuardOrder::Fight([1, 2]);
        let mut orders = Orders::new(GuardOrder::Hold);
        assert_eq!(orders.update(fight, false, false, now), Dispatch::Send);
        assert_eq!(orders.update(fight, false, true, now), Dispatch::Keep);
        assert_eq!(orders.update(fight, true, true, now), Dispatch::Recover);
        assert_eq!(orders.update(fight, true, true, now), Dispatch::Keep);
        assert_eq!(
            orders.update(GuardOrder::Fight([3, 4]), false, false, now),
            Dispatch::Recover
        );
        assert_eq!(
            orders.update(GuardOrder::Hold, false, false, now),
            Dispatch::Clear
        );
        assert_eq!(
            orders.update(GuardOrder::Hold, false, false, now),
            Dispatch::Keep
        );
    }
    #[test]
    fn guard_does_not_target_uninvolved_military() {
        let mut soldier = target_candidate(5, 6., true, true, false);
        soldier.group = GUARD_HOSTILE_GROUPS[2].1;
        assert!(!soldier.selectable(60.));
        soldier.engaging = true;
        assert!(soldier.selectable(60.));
    }
    #[test]
    fn guard_follows_only_when_separated_without_a_target() {
        let mut orders = Orders::new(GuardOrder::Hold);
        let now = Instant::now();
        for (dist, expected) in [
            (30., Dispatch::Keep),
            (31., Dispatch::Send),
            (29., Dispatch::Keep),
            (32., Dispatch::Keep),
            (5., Dispatch::Keep),
        ] {
            let order = guard_order(
                true,
                None,
                Some(dist),
                false,
                false,
                orders.order == GuardOrder::Follow,
            );
            assert_eq!(orders.update(order, false, false, now), expected);
        }
        assert_eq!(orders.order, GuardOrder::Hold);
        assert_eq!(
            guard_order(true, None, Some(99.), false, true, false),
            GuardOrder::Hold
        );
        assert_eq!(
            guard_order(false, Some([1, 2]), Some(8.), false, false, false),
            GuardOrder::Follow
        );
        assert_eq!(
            guard_order(false, None, Some(8.), true, false, false),
            GuardOrder::Assist
        );
    }
    #[test]
    fn guard_loss_reason_prefers_dead_then_despawned() {
        assert_eq!(guard_loss_reason(true, true), Some("dead"));
        assert_eq!(guard_loss_reason(false, false), Some("despawned"));
        assert_eq!(guard_loss_reason(false, true), Some("dead"));
        assert_eq!(guard_loss_reason(true, false), None);
    }
    fn target_candidate(
        lo: u64,
        dist: f32,
        alive: bool,
        hostile: bool,
        engaging: bool,
    ) -> GuardTargetCandidate {
        GuardTargetCandidate {
            ped: [lo, 0x100],
            model: 0x11223344,
            group: GUARD_HOSTILE_GROUPS[0].1,
            dist,
            alive,
            hostile,
            engaging,
        }
    }
    #[test]
    fn pick_guard_target_selects_nearest_live_hostile_engaging_cop() {
        let cands = vec![
            target_candidate(2, 2.0, false, true, true), // dead nearest
            target_candidate(3, 3.0, true, false, true), // friendly/other group
            target_candidate(4, 4.0, true, true, false), // not fighting/chasing player
            target_candidate(8, 8.0, true, true, true),  // nearest valid
            target_candidate(12, 12.0, true, true, true),
            target_candidate(70, 70.0, true, true, true), // beyond 60 m
        ];
        let picked = pick_guard_target(None, &cands, 60.0, 80.0).unwrap();
        assert_eq!(picked.ped, [8, 0x100]);
        assert_eq!(picked.dist, 8.0);
        // Tie on distance breaks on the entity handle deterministically.
        let tie = vec![
            target_candidate(20, 5.0, true, true, true),
            target_candidate(10, 5.0, true, true, true),
        ];
        assert_eq!(
            pick_guard_target(None, &tie, 60.0, 80.0).unwrap().ped,
            [10, 0x100]
        );
        // The 60 m range is inclusive; anything beyond is filtered.
        let edge = vec![target_candidate(30, 60.0, true, true, true)];
        assert_eq!(
            pick_guard_target(None, &edge, 60.0, 80.0).unwrap().ped,
            [30, 0x100]
        );
        let over = vec![target_candidate(31, 60.01, true, true, true)];
        assert!(pick_guard_target(None, &over, 60.0, 80.0).is_none());
        assert_eq!(
            pick_guard_target(None, &cands[..3], 60., 80.).unwrap().ped,
            [4, 0x100]
        );
        for only in [
            target_candidate(40, 5.0, false, true, true),
            target_candidate(41, 5.0, true, false, true),
            target_candidate(43, 61.0, true, true, true),
        ] {
            assert!(pick_guard_target(None, &[only], 60.0, 80.0).is_none());
        }
        assert!(pick_guard_target(None, &[], 60.0, 80.0).is_none());
    }
    #[test]
    fn pick_guard_target_keeps_current_until_dead_or_over_80m() {
        let current = target_candidate(7, 70.0, true, true, true);
        let closer = target_candidate(10, 5.0, true, true, true);
        // Current target is kept even when a nearer cop appears (70 <= 80).
        let picked = pick_guard_target(Some(current), &[closer], 60.0, 80.0).unwrap();
        assert_eq!(picked.ped, [7, 0x100]);
        // Exactly 80 m is still kept; 80.01 m drops it and selects the nearer one.
        let at_keep = target_candidate(7, 80.0, true, true, true);
        assert_eq!(
            pick_guard_target(Some(at_keep), &[closer], 60.0, 80.0)
                .unwrap()
                .ped,
            [7, 0x100]
        );
        let over_keep = target_candidate(7, 80.01, true, true, true);
        assert_eq!(
            pick_guard_target(Some(over_keep), &[closer], 60.0, 80.0)
                .unwrap()
                .ped,
            [10, 0x100]
        );
        // Dead or no-longer-hostile current target is replaced.
        let dead = target_candidate(7, 10.0, false, true, true);
        assert_eq!(
            pick_guard_target(Some(dead), &[closer], 60.0, 80.0)
                .unwrap()
                .ped,
            [10, 0x100]
        );
        let friendly = target_candidate(7, 10.0, true, false, true);
        assert_eq!(
            pick_guard_target(Some(friendly), &[closer], 60.0, 80.0)
                .unwrap()
                .ped,
            [10, 0x100]
        );
        // Without a replacement, losing the target yields None.
        assert!(pick_guard_target(Some(over_keep), &[], 60.0, 80.0).is_none());
        assert!(pick_guard_target(Some(dead), &[], 60.0, 80.0).is_none());
    }
    #[test]
    fn guard_target_uses_hostile_cop_groups_and_verified_native_ids() {
        assert_eq!(GUARD_TARGET_RANGE, 60.0);
        assert_eq!(GUARD_TARGET_KEEP_RANGE, 80.0);
        assert!(is_hostile_group(joaat("COP")));
        assert!(is_hostile_group(joaat("REL_PLAYER_COP")));
        assert!(is_hostile_group(joaat("MILITARY")));
        assert!(is_hostile_group(0x98787966));
        assert!(is_hostile_group(0x08DE2A8B));
        assert!(!is_hostile_group(joaat("CIV")));
        assert!(!is_hostile_group(joaat("PLAYER")));
        assert!(!is_hostile_group(GUARD_REL_GROUP));
        assert_eq!(TASK_COMBAT_PED_NATIVE, 0xF8453B7B0E991B7B);
        assert_eq!(GET_CURRENT_TARGET, 0x6BFF5F4A3299015D);
        assert_eq!(ENTITY_MODEL, 0x6DEF2C9A2589560C);
        assert_eq!(IS_PED_A_PLAYER_NATIVE, 0x73934974EDACB3CB);
    }
    #[test]
    fn guard_group_separation_covers_combat_keep_range_and_engine_default() {
        assert_eq!(GUARD_GROUP_SEPARATION, 250.0);
        assert!(GUARD_GROUP_SEPARATION > GUARD_COMBAT_RADIUS);
        assert!(GUARD_GROUP_SEPARATION > GUARD_TARGET_KEEP_RANGE);
        assert!(GUARD_GROUP_SEPARATION > GUARD_RETASK_DISTANCE);
        assert_eq!(GUARD_RETASK_DISTANCE, 6.0);
    }
    #[test]
    fn guard_rejoin_requires_verified_membership_readback() {
        assert!(guard_rejoin_succeeds(true, true));
        assert!(!guard_rejoin_succeeds(true, false));
        assert!(!guard_rejoin_succeeds(false, true));
        assert!(!guard_rejoin_succeeds(false, false));
    }
    #[test]
    fn guard_rejoin_line_reports_before_and_after_member_and_flee() {
        let ped = [0xf54cdeb40ca1c5b9, 0x000200ba6b22e0cb];
        let line = guard_rejoin_line(ped, 0, true, true, false, "follow", true);
        assert!(line.starts_with("world guard rejoin handle=f54cdeb40ca1c5b9:000200ba6b22e0cb index=0 "), "{line}");
        assert!(line.contains("before_member=false after_member=true"), "{line}");
        assert!(line.contains("before_flee=true after_flee=false"), "{line}");
        assert!(line.contains("action=follow ok=true"), "{line}");
        let failed = guard_rejoin_line(ped, 1, false, false, false, "none", false);
        assert!(failed.contains("before_member=false after_member=false"), "{failed}");
        assert!(failed.contains("action=none ok=false"), "{failed}");
    }
    #[test]
    fn thunder_hashes_match_weather_names() {
        assert_eq!(THUNDER_HASH, joaat("THUNDER"));
        assert_eq!(THUNDERSTORM_HASH, joaat("THUNDERSTORM"));
        assert_eq!(weather_name(THUNDER_HASH), "Thunder");
        assert_eq!(weather_name(THUNDERSTORM_HASH), "Thunderstorm");
    }
    #[test]
    fn weather_catalog_covers_all_game_types_and_classifies_groups() {
        assert_eq!(WEATHER_TYPES.len(), 168);
        let groups = |name: &str| weather_group_of(joaat(name));
        assert_eq!(groups("AM_Sunny"), 0);
        assert_eq!(groups("SUNNY"), 1);
        assert_eq!(groups("AM_Sunny_W"), 2);
        assert_eq!(groups("AM_Rain_Sp"), 3);
        assert_eq!(groups("AM_Clear_Su"), 4);
        assert_eq!(groups("AM_Fog_Au"), 5);
        assert_eq!(groups("AM_MISSION_Kidnap"), 6);
        assert_eq!(weather_label(joaat("AM_HeavyRain_Su")), Some("Heavy Rain"));
        assert_eq!(weather_label(joaat("SUNNY")), Some("Sunny"));
        assert_eq!(weather_group_of(0), 0);
        for (name, label, group) in WEATHER_TYPES {
            assert_eq!(weather_label(joaat(name)), Some(label), "{name}");
            assert_eq!(weather_group_of(joaat(name)), group as usize, "{name}");
        }
    }
    #[test]
    fn weather_extra_tables_and_owned_timecycle_are_bounded() {
        assert_eq!(RAIN_MODULES.len() + 2, RAIN_CHOICES.len());
        assert_eq!(WIND_SPEEDS.len(), WIND_CHOICES.len());
        assert_eq!(SNOW_LEVELS.len(), SNOW_CHOICES.len());
        assert_eq!(RAIN_MODULES[0].0, "Drizzle");
        assert_eq!(RAIN_MODULES[3].0, "Heavy Rain");
        assert_eq!(WIND_SPEEDS[0], -1.0);
        assert_eq!(WIND_SPEEDS[5], 12.0);
        assert_eq!(SNOW_LEVELS[0].1, 0.0);
        assert!(SNOW_LEVELS[5].3 == Some(12.0));
        assert_eq!(SNOW_READER_BYTES.len(), 12);
        assert!(tc_is_ours(4, 4));
        assert!(!tc_is_ours(5, 4));
        assert!(!tc_is_ours(-1, -1));
        assert_eq!(WEATHER_FROZEN, 0x247EEB5028B53208);
        assert_eq!(PREV, 0x4358CD16B414BD51);
        assert_eq!(SET_WIND, 0x23FB56602FF3D27D);
        assert_eq!(TC_BY_HASH, 0xDF6B189FEBC2F881);
        // Weather wind-data override layout used instead of the floor-only
        // SET_WIND_SPEED call.
        assert_eq!((WIND_MIN_OFF, WIND_MAX_OFF, WIND_DOWNDRAFT_OFF), (8, 12, 20));
        assert_eq!(WIND_SPEED_RVA, 0x9e70da0);
        assert_eq!(WIND_DOWNDRAFT_RVA, 0x9e70da8);
        assert_eq!(WEATHER_SYNC_SECS, [1, 3, 10, 46]);
    }
    #[test]
    fn back_to_normal_resets_keep_and_all_effects_choices() {
        let mut s = State::default();
        s[Persist] = 1;
        s[Rain] = 4;
        s[Wind] = 3;
        s[Snow] = 5;
        s[WeatherGroup] = 2;
        s[Sky] = 7;
        reset_weather_rows(&mut s);
        assert_eq!((s[Persist], s[Rain], s[Wind], s[Snow]), (0, 0, 0, 0));
        assert_eq!(RAIN_CHOICES[s[Rain]], "Weather Decides");
        assert_eq!(WIND_CHOICES[s[Wind]], "Weather Decides");
        assert_eq!(SNOW_CHOICES[s[Snow]], "Off");
        assert_eq!((s[WeatherGroup], s[Sky]), (2, 7));
    }
    #[test]
    fn back_to_normal_sync_uses_real_game_weather_and_matching_category() {
        let sunny_main = joaat("AM_Sunny");
        let sunny_classic = joaat("SUNNY");
        let rain = joaat("AM_Rain");
        let skies = vec![
            (sunny_main, "Sunny".into()),
            (sunny_classic, "Sunny".into()),
            (rain, "Rain".into()),
        ];
        // If the game still reports the released forced weather as current,
        // follow its next/cycle weather instead of leaving the old choice.
        assert_eq!(
            choose_actual_weather_hash(rain, sunny_main, Some(rain)),
            sunny_main
        );
        assert_eq!(choose_actual_weather_hash(rain, sunny_main, None), rain);
        assert_eq!(choose_actual_weather_hash(0, sunny_main, None), sunny_main);
        assert_eq!(choose_actual_weather_hash(u32::MAX, 0, None), 0);
        let alias = |h: u32| if h == sunny_classic { sunny_main } else { h };
        // Exact concrete hash wins over its classic alias, so Category follows
        // the entry the game actually reports (Main, not Classic).
        assert_eq!(sky_index_for_hash(&skies, sunny_main, alias), Some(0));
        assert_eq!(sky_index_for_hash(&skies, rain, alias), Some(2));
        let classic_only = vec![(sunny_classic, "Sunny".into())];
        assert_eq!(sky_index_for_hash(&classic_only, sunny_main, alias), Some(0));
        assert_eq!(sky_index_for_hash(&skies, 0xDEADBEEF, |h| h), None);
        assert_eq!(sky_index_for_hash(&skies, 0, |h| h), None);
    }
    #[test]
    fn weather_force_args_use_forced_index_branch_and_apply_flags() {
        let sunny = joaat("SUNNY");
        let off = weather_force_args(sunny, false);
        assert_eq!(off[0], sunny as u64);
        assert_eq!(&off[1..4], &[1, 1, 0]);
        assert_eq!(f32::from_bits(off[4] as u32), 0.0);
        assert_eq!(off[5], WEATHER_FORCE_FLAGS);
        assert_eq!(off[6], 0);
        let on = weather_force_args(sunny, true);
        assert_eq!(on[5], WEATHER_FORCE_FLAGS | WEATHER_FORCE_PERSIST_FLAG);
        assert_eq!(WEATHER_FORCE_FLAGS & WEATHER_FORCE_PERSIST_FLAG, 0);
        assert_eq!(WEATHER_FORCE_FLAGS & 2, 2);
    }
    #[test]
    fn weather_check_requires_current_and_next_at_two_and_ten_seconds() {
        assert_eq!(WEATHER_CHECK_SECS, [2, 10]);
        let target = joaat("SUNNY");
        let other = joaat("RAIN");
        assert_eq!(
            weather_check_match(target, target, target),
            (true, true, true)
        );
        assert_eq!(
            weather_check_match(target, target, other),
            (true, false, false)
        );
        assert_eq!(
            weather_check_match(target, other, target),
            (false, true, false)
        );
        assert_eq!(
            weather_check_match(target, other, other),
            (false, false, false)
        );
    }
    #[test]
    fn weather_check_text_states_current_next_and_forced_readback() {
        let sunny = 0x614a1f91;
        let resolved = 0x57f53c65;
        let text = weather_check_text(
            2,
            sunny,
            resolved,
            resolved,
            resolved,
            0.0,
            weather_check_match(resolved, resolved, resolved),
            Some((46, Some(resolved))),
            true,
        );
        assert!(text.starts_with("world weather check at=2s state=ok "), "{text}");
        assert!(text.contains("selected=0x614a1f91(Sunny)"), "{text}");
        assert!(text.contains("expected=0x57f53c65"), "{text}");
        assert!(text.contains("current=0x57f53c65"), "{text}");
        assert!(text.contains("next=0x57f53c65"), "{text}");
        assert!(text.contains("current_match=true next_match=true matched=true"), "{text}");
        assert!(text.contains("forced_index=46 forced=0x57f53c65"), "{text}");
        let mismatch = weather_check_text(
            10,
            sunny,
            resolved,
            resolved,
            0x54a69840,
            0.25,
            weather_check_match(resolved, resolved, 0x54a69840),
            None,
            true,
        );
        assert!(mismatch.starts_with("world weather check at=10s "), "{mismatch}");
        assert!(
            mismatch.contains("current_match=true next_match=false matched=false"),
            "{mismatch}"
        );
        assert!(mismatch.contains("forced_index=none"), "{mismatch}");
    }
    #[test]
    fn resolve_weather_hash_mirrors_engine_indirection_loop() {
        let hail = joaat("HAIL");
        let am_hail = joaat("AM_Hail");
        let shower = joaat("Shower");
        let am_shower = joaat("AM_Shower");
        let sandstorm = joaat("SandStorm");
        assert_eq!(hail, 0x75a9e268);
        assert_eq!(am_hail, 0x796ad3d7);
        assert_eq!(shower, 0xe72679d5);
        assert_eq!(am_shower, 0x45fe30ac);
        let indir = [(shower, am_shower), (hail, am_hail), (am_hail, 0x12345678)];
        // Engine loop at 0x1CD5210 updates hash in place and continues scanning.
        assert_eq!(resolve_weather_hash(hail, &indir), 0x12345678);
        assert_eq!(resolve_weather_hash(shower, &indir), am_shower);
        assert_eq!(resolve_weather_hash(sandstorm, &indir), sandstorm);
    }
    #[test]
    fn build_weather_list_filters_dangling_hail_indirection_and_keeps_resolvable_types() {
        let table = [
            joaat("HURRICANE"),
            joaat("Shower"),
            joaat("HAIL"),
            joaat("SandStorm"),
            joaat("calibration"),
            joaat("AM_Hurricane"),
            joaat("AM_Shower"),
            // AM_Hail intentionally absent, matching build 1.0.2.1 common.rpf weather.xml.
        ];
        let indir = [
            (joaat("HURRICANE"), joaat("AM_Hurricane")),
            (joaat("Shower"), joaat("AM_Shower")),
            (joaat("HAIL"), joaat("AM_Hail")),
        ];
        let built = build_weather_list(&table, &indir);
        let labels: Vec<&str> = built.list.iter().map(|(_, s)| s.as_str()).collect();
        assert_eq!(
            labels,
            vec!["Hurricane", "Shower", "Hurricane", "Shower", "Sandstorm", "Calibration"]
        );
        assert_eq!(built.unresolvable, vec![(joaat("HAIL"), joaat("AM_Hail"))]);
        assert_eq!(built.matched, 6);
        assert_eq!(built.total, table.len());

        // Stepping RIGHT from Shower now lands directly on Sandstorm instead of trapping on Hail.
        let mut s = State::default();
        s.ready[Sky as usize] = true;
        s.skies = built.list;
        s[WeatherGroup] = 1; // classic group holds Sandstorm and the classic Shower
        s[Sky] = s
            .sky_members()
            .into_iter()
            .find(|&i| s.skies[i].1 == "Shower")
            .unwrap();
        assert!(s.edit(Sky, RIGHT));
        assert_eq!(s.skies[s[Sky]].1, "Sandstorm");
        assert!(s.edit(Sky, LEFT));
        assert_eq!(s.skies[s[Sky]].1, "Shower");
    }
    #[test]
    fn evaluate_weather_apply_syncs_ownership_so_mismatch_never_self_locks() {
        let expected = joaat("AM_Shower");
        let other = joaat("AM_Hurricane");
        assert_eq!(
            evaluate_weather_apply(37, expected, Some(expected)),
            WeatherPostApply::Confirmed {
                owned: 37,
                actual: expected,
            }
        );
        // If the engine rejects/clears the forced index, ownership clears too (no self-lock).
        assert_eq!(
            evaluate_weather_apply(-1, expected, None),
            WeatherPostApply::NotHoldable {
                owned: None,
                reason: "forced weather not confirmed",
                actual: None,
            }
        );
        // If the engine holds a different index after our own call, ownership stays synced
        // to that index so the next weather switch is not rejected as "external weather active".
        assert_eq!(
            evaluate_weather_apply(45, expected, Some(other)),
            WeatherPostApply::NotHoldable {
                owned: Some(45),
                reason: "forced weather mismatch",
                actual: Some(other),
            }
        );
        assert_eq!(
            evaluate_weather_apply(45, expected, None),
            WeatherPostApply::NotHoldable {
                owned: Some(45),
                reason: "forced weather unreadable",
                actual: None,
            }
        );
    }
    #[test]
    fn weather_error_limiter_rate_limits_identical_errors_and_resets_on_change() {
        let mut lim = WeatherErrorLimiter::default();
        let t0 = Instant::now();
        let hail = joaat("HAIL");
        let shower = joaat("Shower");
        let gap = WEATHER_ERROR_LOG_GAP;

        // First error logs immediately.
        assert_eq!(lim.record(Sky, hail, "forced weather mismatch", t0, gap), Some(0));
        // Repeated identical errors within the gap are suppressed (no per-tick spam).
        assert_eq!(
            lim.record(Sky, hail, "forced weather mismatch", t0 + Duration::from_millis(50), gap),
            None
        );
        assert_eq!(
            lim.record(Sky, hail, "forced weather mismatch", t0 + Duration::from_millis(1999), gap),
            None
        );
        // Once the gap elapses, one line logs with the suppressed count.
        assert_eq!(
            lim.record(Sky, hail, "forced weather mismatch", t0 + gap, gap),
            Some(2)
        );
        // A different error reason or different weather logs immediately.
        assert_eq!(
            lim.record(Sky, hail, "forced weather not confirmed", t0 + gap, gap),
            Some(0)
        );
        assert_eq!(
            lim.record(Sky, shower, "forced weather not confirmed", t0 + gap, gap),
            Some(0)
        );
        // Reset (on success) lets the same error log immediately if it happens again later.
        lim.reset();
        assert_eq!(
            lim.record(Sky, shower, "forced weather not confirmed", t0 + gap, gap),
            Some(0)
        );
    }
    #[test]
    fn only_user_off_transitions_start_a_clear() {
        for (op, filter) in [(Traffic, clear::Filter::Vehicles), (People, clear::Filter::Foot)] {
            for key in [LEFT, RIGHT, ENTER] {
                assert_eq!(clear_on_toggle(op, Input::User(key), 1, 0), Some(filter));
                assert_eq!(clear_on_toggle(op, Input::User(key), 0, 1), None);
                assert_eq!(clear_on_toggle(op, Input::User(key), 0, 0), None);
            }
            assert_eq!(clear_on_toggle(op, Input::Restore(0), 1, 0), None);
        }
        assert_eq!(clear_on_toggle(Reset, Input::User(ENTER), 1, 0), None);
    }

    #[test]
    fn coalesce_sky_edits_applies_final_selection_once_without_touching_other_ops() {
        let mut s = State::default();
        s.ready[Sky as usize] = true;
        s.skies = vec![
            (joaat("AM_Sunny"), "Sunny".into()),
            (joaat("AM_Rain"), "Rain".into()),
            (joaat("AM_Shower"), "Shower".into()),
            (joaat("AM_HeavyRain"), "Heavy Rain".into()),
        ];
        s[Sky] = 0;
        let mut q = VecDeque::from([
            (Sky, Input::User(RIGHT)),
            (Sky, Input::User(RIGHT)),
            (Persist, Input::User(ENTER)),
            (Sky, Input::User(LEFT)),
        ]);
        // Three right presses reach Sandstorm and stop before Persist.
        assert!(coalesce_sky_edits(&mut s, RIGHT, &mut q));
        assert_eq!(s[Sky], 3);
        assert_eq!(q, VecDeque::from([(Persist, Input::User(ENTER)), (Sky, Input::User(LEFT))]));

        // Unavailable Sky fails closed without draining the queue.
        let mut unavail = State::default();
        let mut q2 = VecDeque::from([(Sky, Input::User(RIGHT)), (Persist, Input::User(ENTER))]);
        assert!(!coalesce_sky_edits(&mut unavail, RIGHT, &mut q2));
        assert_eq!(q2.len(), 2);
    }
}
