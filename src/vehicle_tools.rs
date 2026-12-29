//! Vehicle tools service: script-native actions and held toggles for the
//! vehicle the player is in. All game calls run on the ViceHook script fiber
//! inside [`tick`]; the menu only queues requests and updates desired toggles.
#![allow(dead_code)]

use crate::log;
use garage::owner::Routine;
#[path="vehicle_components.rs"] mod components;
#[path="vehicle_garage.rs"] pub mod garage;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::LibraryLoader::GetProcAddress;
use windows::core::s;

// Script native hashes (GTA VI build 1.0.2.1, natives-1794606036.json).
const NAT_PLAYER_PED_ID: u64 = 0x6471_F11F_F69D_8A77;
const NAT_DOES_ENTITY_EXIST: u64 = 0xD1F0_E988_2BD4_2914;
const NAT_IS_PED_IN_ANY_VEHICLE: u64 = 0xE2DA_35F4_6685_4298;
const NAT_GET_VEHICLE_PED_IS_USING: u64 = 0xE5D1_5782_9F6B_52FE;
const NAT_GET_ENTITY_COORDS: u64 = 0x6C66_0BB2_5792_A0F9;
const NAT_GET_ENTITY_HEADING: u64 = 0x91D0_AAF8_3DCF_226A;
const NAT_SET_ENTITY_HEADING: u64 = 0xBA3B_9AE4_30D4_63F9;
const NAT_SET_ENTITY_COORDS: u64 = 0xF9F5_FD94_F97B_C258;
const NAT_GET_OFFSET_FROM_ENTITY_IN_WORLD_COORDS: u64 = 0x4F1E_D7B7_E766_0CD7;
const NAT_GET_PLAYERS_LAST_VEHICLE: u64 = 0xF4F4_E615_D069_188D;

const NAT_SET_VEHICLE_FIXED: u64 = 0x562E_51A9_867E_ED7D;
const NAT_SET_VEHICLE_TYRE_FIXED: u64 = 0xE96D_F8FD_94B9_3678;
const NAT_GET_ENTITY_CAN_BE_DAMAGED: u64 = 0x0D0F_FA02_8A20_618C;
const NAT_SET_ENTITY_CAN_BE_DAMAGED: u64 = 0x46F1_79E0_F2F9_2ADD;
const NAT_GET_VEHICLE_TYRES_CAN_BURST: u64 = 0x04A1_1805_2839_F2CC;
const NAT_SET_VEHICLE_TYRES_CAN_BURST: u64 = 0xCAEF_901A_142F_5B16;
const NAT_SET_VEHICLE_ENGINE_HEALTH: u64 = 0x74B9_AB10_7423_A466;
const NAT_SET_VEHICLE_BODY_HEALTH: u64 = 0x0D73_985F_AA33_551B;
const NAT_SET_VEHICLE_PETROL_TANK_HEALTH: u64 = 0x1C41_36B3_954D_6E71;
const NAT_GET_VEHICLE_ENGINE_HEALTH: u64 = 0xBC4D_DF7E_6F24_0053;
const NAT_GET_VEHICLE_BODY_HEALTH: u64 = 0x81CC_3E91_BDEE_C47A;
const NAT_GET_VEHICLE_PETROL_TANK_HEALTH: u64 = 0x92AF_6741_E1A5_64CA;
const NAT_SET_VEHICLE_ON_GROUND_PROPERLY: u64 = 0xFE1F_80AD_8D9C_CCDA;
const NAT_SET_VEHICLE_DIRT_LEVEL: u64 = 0x116E_A2F5_8A73_CB9F;
const NAT_SET_VEHICLE_ENGINE_ON: u64 = 0x3465_D187_49B3_05EB;
const NAT_SET_VEHICLE_FORWARD_SPEED: u64 = 0x60ED_0918_0606_D50B;
const NAT_SET_VEHICLE_LIGHTS: u64 = 0x6AD3_5182_9D60_F5F1;
const NAT_SET_VEHICLE_DOOR_OPEN: u64 = 0x5B98_DBED_AAF3_1C6D;
const NAT_SET_VEHICLE_DOORS_SHUT: u64 = 0xA4EE_0DA5_5B00_329B;
const NAT_SET_VEHICLE_INDICATOR_LIGHTS: u64 = 0x1561_A233_A564_614A;
const NAT_SET_VEHICLE_DOORS_LOCKED: u64 = 0xF8A2_AA26_6908_7595;
const NAT_GET_VEHICLE_DOOR_LOCK_STATUS: u64 = 0xB0DB_962C_3798_02EB;
const NAT_SET_VEHICLE_STRONG: u64 = 0x3607_7FC2_54CE_AAEA;
const NAT_SET_VEHICLE_CAN_BE_VISIBLY_DAMAGED: u64 = 0x17EE_ABE3_B407_ECE5;
const NAT_SET_VEHICLE_HAS_UNBREAKABLE_LIGHTS: u64 = 0xFD75_FA0D_36FC_7AA1;
const NAT_SET_DISABLE_VEHICLE_ENGINE_FIRES: u64 = 0xD4F9_46A1_2EB9_11A0;
// Optional: name only corroborated; the toggle works without it.
const NAT_SET_VEHICLE_ENGINE_CAN_DEGRADE: u64 = 0x58E3_D977_B71B_3EC8;
// Optional: Invincible Engine keeps the engine from stalling and restarts it after a hit.
const NAT_SET_VEHICLE_CAN_ENGINE_MISSFIRE: u64 = 0xBC58_A442_E1F8_4703;
const NAT_GET_IS_VEHICLE_ENGINE_RUNNING: u64 = 0xD336_13CF_E552_CF8A;
const NAT_IS_PED_SITTING_IN_ANY_VEHICLE: u64 = 0x1246_0107_7D95_5A79;
const NAT_IS_VEHICLE_DRIVEABLE: u64 = 0xF09D_8C86_4792_D64E;
const NAT_SET_DISABLE_VEHICLE_PETROL_TANK_FIRES: u64 = 0xE64F_B500_48F6_7954;
const NAT_SET_VEHICLE_KEEP_ENGINE_ON_WHEN_ABANDONED: u64 = 0x17C5_DC7C_EAB6_4580;
const NAT_SET_VEHICLE_GRAVITY: u64 = 0x588A_DBCC_60B3_3179;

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
static CAP_MASK: AtomicU32 = AtomicU32::new(0);

const CAP_BASE: u32 = 1 << 0;
const CAP_REPAIR: u32 = 1 << 1;
const CAP_FLIP: u32 = 1 << 2;
const CAP_WASH: u32 = 1 << 3;
const CAP_STOP: u32 = 1 << 4;
const CAP_ENGINE: u32 = 1 << 5;
const CAP_LIGHTS: u32 = 1 << 6;
const CAP_DOORS: u32 = 1 << 7;
const CAP_INDICATORS: u32 = 1 << 8;
const CAP_LOCK: u32 = 1 << 9;
const CAP_NO_DAMAGE: u32 = 1 << 10;
const CAP_KEEP_ENGINE: u32 = 1 << 11;
const CAP_GRAVITY: u32 = 1 << 12;
const CAP_BRING_LAST: u32 = 1 << 13;
const CAP_HEALTH_READ: u32 = 1 << 14;
const CAP_LOCK_READ: u32 = 1 << 15;
const CAP_COORD_READ: u32 = 1 << 16;
const CAP_INV_ENGINE: u32 = 1 << 17;
const CAP_ENGINE_DEGRADE: u32 = 1 << 18;
const CAP_ENGINE_MISFIRE: u32 = 1 << 19;
const CAP_ENGINE_RESTART: u32 = 1 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Repair,
    FlipUpright,
    Wash,
    StopDead,
    Engine(bool),
    Lights(u8),
    Doors(u8),
    Indicators(u8),
    Lock(bool),
    BringLastVehicle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Toggle {
    NoVehicleDamage = 0,
    AutoRepair = 1,
    KeepClean = 2,
    KeepEngineRunning = 3,
    NoVehicleGravity = 4,
    InvincibleEngine = 5,
}
pub const TOGGLE_COUNT: usize = 6;
const ALL_TOGGLES: [Toggle; TOGGLE_COUNT] = [
    Toggle::NoVehicleDamage,
    Toggle::AutoRepair,
    Toggle::KeepClean,
    Toggle::KeepEngineRunning,
    Toggle::NoVehicleGravity,
    Toggle::InvincibleEngine,
];

impl Action {
    fn name(self) -> &'static str {
        match self {
            Action::Repair => "repair",
            Action::FlipUpright => "flip_upright",
            Action::Wash => "wash",
            Action::StopDead => "stop_dead",
            Action::Engine(_) => "engine",
            Action::Lights(_) => "lights",
            Action::Doors(_) => "doors",
            Action::Indicators(_) => "indicators",
            Action::Lock(_) => "lock",
            Action::BringLastVehicle => "bring_last_vehicle",
        }
    }

    fn cap_mask(self) -> u32 {
        match self {
            Action::Repair => CAP_BASE | CAP_REPAIR,
            Action::FlipUpright => CAP_BASE | CAP_FLIP,
            Action::Wash => CAP_BASE | CAP_WASH,
            Action::StopDead => CAP_BASE | CAP_STOP,
            Action::Engine(_) => CAP_BASE | CAP_ENGINE,
            Action::Lights(_) => CAP_BASE | CAP_LIGHTS,
            Action::Doors(_) => CAP_BASE | CAP_DOORS,
            Action::Indicators(_) => CAP_BASE | CAP_INDICATORS,
            Action::Lock(_) => CAP_BASE | CAP_LOCK,
            Action::BringLastVehicle => CAP_BASE | CAP_BRING_LAST,
        }
    }
}

impl Toggle {
    fn name(self) -> &'static str {
        match self {
            Toggle::NoVehicleDamage => "no_vehicle_damage",
            Toggle::AutoRepair => "auto_repair",
            Toggle::KeepClean => "keep_clean",
            Toggle::KeepEngineRunning => "keep_engine_running",
            Toggle::NoVehicleGravity => "no_vehicle_gravity",
            Toggle::InvincibleEngine => "invincible_engine",
        }
    }

    fn cap_mask(self) -> u32 {
        match self {
            Toggle::NoVehicleDamage => CAP_BASE | CAP_NO_DAMAGE,
            Toggle::AutoRepair => CAP_BASE | CAP_REPAIR,
            Toggle::KeepClean => CAP_BASE | CAP_WASH,
            Toggle::KeepEngineRunning => CAP_BASE | CAP_KEEP_ENGINE,
            Toggle::NoVehicleGravity => CAP_BASE | CAP_GRAVITY,
            Toggle::InvincibleEngine => CAP_BASE | CAP_INV_ENGINE,
        }
    }
}

/// True when this build has every native the option needs. Before init the
/// option is shown as available; after init a missing native marks it unavailable.
fn caps_ok(mask: u32) -> bool {
    if !INIT_DONE.load(Ordering::Acquire) {
        return true;
    }
    if !SERVICE_OK.load(Ordering::Acquire) {
        return false;
    }
    CAP_MASK.load(Ordering::Acquire) & mask == mask
}

fn action_supported(a: Action) -> bool {
    SERVICE_OK.load(Ordering::Acquire)
        && CAP_MASK.load(Ordering::Acquire) & a.cap_mask() == a.cap_mask()
}

fn toggle_supported(t: Toggle) -> bool {
    SERVICE_OK.load(Ordering::Acquire)
        && CAP_MASK.load(Ordering::Acquire) & t.cap_mask() == t.cap_mask()
}

pub fn action_available(a: Action) -> bool {
    caps_ok(a.cap_mask())
}

pub fn toggle_available(t: Toggle) -> bool {
    caps_ok(t.cap_mask())
}

// Lock-free UI-thread -> fiber request/destination state.
static QUEUE: Mutex<Vec<Action>> = Mutex::new(Vec::new());
static DESIRED_TOGGLES: AtomicU32 = AtomicU32::new(0);

/// Queues one vehicle action for the next script-fiber tick.
pub fn request(a: Action) {
    if !SERVICE_OK.load(Ordering::Acquire) && INIT_DONE.load(Ordering::Acquire) {
        log(format!(
            "vehicle_tools: action={} result=unavailable (vehicle tools disabled)",
            a.name()
        ));
        return;
    }
    QUEUE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(a);
}

/// Marks the desired state of a held toggle. The script fiber applies/logs it.
pub fn set_toggle(t: Toggle, on: bool) {
    let bit = 1u32 << (t as usize);
    if on {
        DESIRED_TOGGLES.fetch_or(bit, Ordering::AcqRel);
    } else {
        DESIRED_TOGGLES.fetch_and(!bit, Ordering::AcqRel);
    }
}

/// Drops queued one-shot vehicle actions so reset cannot apply older requests afterward.
pub fn cancel_pending_actions() {
    QUEUE.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

/// Initializes ViceHook native exports and probes every native this service uses.
/// Safe to call from the UI thread inside `sound::init`.
pub unsafe fn init(vh: HMODULE) {
    if INIT_DONE.swap(true, Ordering::AcqRel) {
        return;
    }

    let init_fn = GetProcAddress(vh, s!("nativeInit")).map(|f| f as usize).unwrap_or(0);
    let push_fn = GetProcAddress(vh, s!("nativePush64")).map(|f| f as usize).unwrap_or(0);
    let call_fn = GetProcAddress(vh, s!("nativeCall")).map(|f| f as usize).unwrap_or(0);
    let exists_fn = GetProcAddress(vh, s!("nativeExists")).map(|f| f as usize).unwrap_or(0);
    if init_fn == 0 || push_fn == 0 || call_fn == 0 || exists_fn == 0 {
        log("vehicle_tools: disabled (ViceHook missing nativeInit/nativePush64/nativeCall/nativeExists)");
        return;
    }
    NAT_INIT.store(init_fn, Ordering::Release);
    NAT_PUSH.store(push_fn, Ordering::Release);
    NAT_CALL.store(call_fn, Ordering::Release);
    NAT_EXISTS.store(exists_fn, Ordering::Release);

    let mut mask = 0u32;
    let mut add = |cap: u32, natives: &[u64]| {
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
        ],
    );
    add(
        CAP_REPAIR,
        &[
            NAT_SET_VEHICLE_ENGINE_HEALTH,
            NAT_SET_VEHICLE_BODY_HEALTH,
            NAT_SET_VEHICLE_PETROL_TANK_HEALTH,
        ],
    );
    add(CAP_FLIP, &[NAT_SET_VEHICLE_ON_GROUND_PROPERLY]);
    add(CAP_WASH, &[NAT_SET_VEHICLE_DIRT_LEVEL]);
    add(CAP_STOP, &[NAT_SET_VEHICLE_FORWARD_SPEED]);
    add(CAP_ENGINE, &[NAT_SET_VEHICLE_ENGINE_ON]);
    add(CAP_LIGHTS, &[NAT_SET_VEHICLE_LIGHTS]);
    add(
        CAP_DOORS,
        &[NAT_SET_VEHICLE_DOOR_OPEN, NAT_SET_VEHICLE_DOORS_SHUT],
    );
    add(CAP_INDICATORS, &[NAT_SET_VEHICLE_INDICATOR_LIGHTS]);
    add(CAP_LOCK, &[NAT_SET_VEHICLE_DOORS_LOCKED]);
    add(
        CAP_NO_DAMAGE,
        &[
            NAT_SET_VEHICLE_STRONG,
            NAT_SET_VEHICLE_CAN_BE_VISIBLY_DAMAGED,
            NAT_SET_VEHICLE_HAS_UNBREAKABLE_LIGHTS,
            NAT_SET_DISABLE_VEHICLE_ENGINE_FIRES,
            NAT_SET_DISABLE_VEHICLE_PETROL_TANK_FIRES,
        ],
    );
    add(
        CAP_KEEP_ENGINE,
        &[NAT_SET_VEHICLE_KEEP_ENGINE_ON_WHEN_ABANDONED],
    );
    add(CAP_GRAVITY, &[NAT_SET_VEHICLE_GRAVITY]);
    add(
        CAP_BRING_LAST,
        &[
            NAT_GET_PLAYERS_LAST_VEHICLE,
            NAT_GET_OFFSET_FROM_ENTITY_IN_WORLD_COORDS,
            NAT_SET_ENTITY_COORDS,
            NAT_GET_ENTITY_HEADING,
            NAT_SET_ENTITY_HEADING,
            NAT_SET_VEHICLE_ON_GROUND_PROPERLY,
        ],
    );
    add(
        CAP_HEALTH_READ,
        &[
            NAT_GET_VEHICLE_ENGINE_HEALTH,
            NAT_GET_VEHICLE_BODY_HEALTH,
            NAT_GET_VEHICLE_PETROL_TANK_HEALTH,
        ],
    );
    add(CAP_LOCK_READ, &[NAT_GET_VEHICLE_DOOR_LOCK_STATUS]);
    add(CAP_COORD_READ, &[NAT_GET_ENTITY_COORDS]);
    add(
        CAP_INV_ENGINE,
        &[
            NAT_SET_VEHICLE_ENGINE_HEALTH,
            NAT_GET_VEHICLE_ENGINE_HEALTH,
            NAT_SET_DISABLE_VEHICLE_ENGINE_FIRES,
        ],
    );
    add(CAP_ENGINE_DEGRADE, &[NAT_SET_VEHICLE_ENGINE_CAN_DEGRADE]);
    add(CAP_ENGINE_MISFIRE, &[NAT_SET_VEHICLE_CAN_ENGINE_MISSFIRE]);
    add(
        CAP_ENGINE_RESTART,
        &[
            NAT_SET_VEHICLE_ENGINE_ON,
            NAT_GET_IS_VEHICLE_ENGINE_RUNNING,
            NAT_IS_PED_SITTING_IN_ANY_VEHICLE,
        ],
    );

    CAP_MASK.store(mask, Ordering::Release);
    garage::init();
    SERVICE_OK.store(true, Ordering::Release);
    log(format!(
        "vehicle_tools: ready (base={} repair={} flip={} wash={} stop={} engine={} lights={} doors={} indicators={} lock={} no_damage={} keep_engine={} gravity={} bring_last={} health_read={} invincible_engine={} engine_can_degrade={} engine_misfire={} engine_restart={})",
        mask & CAP_BASE != 0,
        mask & CAP_REPAIR != 0,
        mask & CAP_FLIP != 0,
        mask & CAP_WASH != 0,
        mask & CAP_STOP != 0,
        mask & CAP_ENGINE != 0,
        mask & CAP_LIGHTS != 0,
        mask & CAP_DOORS != 0,
        mask & CAP_INDICATORS != 0,
        mask & CAP_LOCK != 0,
        mask & CAP_NO_DAMAGE != 0,
        mask & CAP_KEEP_ENGINE != 0,
        mask & CAP_GRAVITY != 0,
        mask & CAP_BRING_LAST != 0,
        mask & CAP_HEALTH_READ != 0,
        mask & CAP_INV_ENGINE != 0,
        mask & CAP_ENGINE_DEGRADE != 0,
        mask & CAP_ENGINE_MISFIRE != 0,
        mask & CAP_ENGINE_RESTART != 0,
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

// --- Saved Vehicles service bridge ---
pub(crate) unsafe fn raw_call(hash: u64, args: &[u64]) -> Option<[u64; 2]> {
    call_native(hash, args)
}

pub(crate) unsafe fn raw_native_exists(hash: u64) -> bool {
    native_exists(hash)
}

pub(crate) fn saved_service_ready() -> bool {
    SERVICE_OK.load(Ordering::Acquire)
}

pub(crate) unsafe fn saved_current_vehicle() -> Option<[u64; 2]> {
    current_vehicle()
}

pub(crate) unsafe fn saved_entity_exists(v: [u64; 2]) -> bool {
    entity_exists(v)
}

pub(crate) unsafe fn saved_slot_list(v: [u64; 2]) -> Result<Vec<u32>, String> {
    components::slot_list(v)
}

pub(crate) unsafe fn saved_slot_read(v: [u64; 2], slot: u32) -> Option<u32> {
    components::slot_read(v, slot)
}

pub(crate) unsafe fn saved_mutate_slot(
    v: [u64; 2],
    slot: u32,
    item: Option<u32>,
) -> Result<Option<u32>, String> {
    components::mutate_slot(v, slot, item)
}

pub(crate) unsafe fn saved_dirt_readback(v: [u64; 2]) -> Result<f32, String> {
    components::dirt_readback(v)
}

pub(crate) unsafe fn saved_kit(v: [u64; 2]) -> Option<u32> {
    components::kit(v)
}

pub(crate) unsafe fn saved_recipe(v: [u64; 2]) -> Option<u32> {
    components::recipe(v)
}

pub(crate) fn saved_create_routine() -> Option<(usize, [u8; 64])> {
    components::create_routine()
}

pub(crate) fn saved_recipe_fits(recipe: u32, model: u64) -> Result<(), String> {
    components::preset_record(recipe, model).map(|_| ())
}

pub(crate) unsafe fn saved_fitted_parts(v: [u64; 2]) -> Result<Vec<(usize, u32)>, String> {
    components::fitted_parts(v)
}

pub(crate) unsafe fn saved_preset_parts(preset: u32, model: u64) -> Result<Vec<u32>, String> {
    components::preset_parts(preset, model)
}

pub(crate) unsafe fn saved_add_parts_by_hash(
    v: [u64; 2],
    hashes: &[u32],
) -> (usize, usize) {
    components::add_parts_by_hash(v, hashes)
}

pub(crate) unsafe fn saved_add_part_hash(v: [u64; 2], hash: u32) -> bool {
    components::add_part_hash(v, hash)
}

pub(crate) unsafe fn saved_is_mod_installed(v: [u64; 2], hash: u32) -> Option<bool> {
    components::is_mod_installed(v, hash)
}

pub(crate) unsafe fn saved_mod_item_slot(hash: u32) -> Option<u32> {
    components::mod_item_slot(hash)
}

pub(crate) unsafe fn saved_remove_part_hash(v: [u64; 2], hash: u32) -> bool {
    components::remove_part_hash(v, hash)
}

pub(crate) unsafe fn saved_possible_presets(v: [u64; 2]) -> Vec<u32> {
    components::possible_presets(v)
}

pub(crate) unsafe fn saved_visual_rebuild(v: [u64; 2]) -> Result<String, String> {
    components::visual_rebuild(v)
}

pub(crate) unsafe fn saved_visual_remove(v: [u64; 2], def: usize) -> Result<(), String> {
    components::visual_remove(v, def)
}

pub(crate) unsafe fn saved_read_extra_mask(v: [u64; 2]) -> Result<u32, String> {
    components::read_extra_mask(v)
}

pub(crate) unsafe fn saved_set_extra_bit(
    v: [u64; 2],
    bit: u32,
    on: bool,
) -> Result<(), String> {
    components::set_extra_bit(v, bit, on)
}

pub(crate) unsafe fn saved_extras_available_mask(v: [u64; 2]) -> Result<u32, String> {
    components::extras_available_mask(v)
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
    if ent[0] == 0 && ent[1] == 0 {
        return false;
    }
    call_native(NAT_DOES_ENTITY_EXIST, &[ent[0], ent[1]]).is_some_and(|r| r[0] != 0)
}

unsafe fn current_vehicle() -> Option<[u64; 2]> {
    let ped = call_native(NAT_PLAYER_PED_ID, &[])?;
    if ped[0] == 0 && ped[1] == 0 {
        return None;
    }
    let in_any = call_native(
        NAT_IS_PED_IN_ANY_VEHICLE,
        &[ped[0], ped[1], 0, 0, 0],
    )?;
    if in_any[0] == 0 {
        return None;
    }
    let veh = call_native(
        NAT_GET_VEHICLE_PED_IS_USING,
        &[ped[0], ped[1], 0],
    )?;
    if veh[0] == 0 && veh[1] == 0 {
        return None;
    }
    entity_exists(veh).then_some(veh)
}

fn fmt_f(v: Option<f32>) -> String {
    v.filter(|x| x.is_finite())
        .map(|x| format!("{x:.3}"))
        .unwrap_or_else(|| "n/a".into())
}

unsafe fn get_health(hash: u64, veh: [u64; 2]) -> Option<f32> {
    if CAP_MASK.load(Ordering::Acquire) & CAP_HEALTH_READ == 0 {
        return None;
    }
    call_native(hash, &[veh[0], veh[1]]).map(|r| f32::from_bits(r[0] as u32))
}

unsafe fn call1(hash: u64, veh: [u64; 2], a: u64) -> bool {
    call_native(hash, &[veh[0], veh[1], a]).is_some()
}

unsafe fn set_health(veh: [u64; 2], fraction: f32) -> usize {
    let bits = fbits(fraction);
    let mut ok = 0;
    if call1(NAT_SET_VEHICLE_ENGINE_HEALTH, veh, bits) {
        ok += 1;
    }
    if call1(NAT_SET_VEHICLE_BODY_HEALTH, veh, bits) {
        ok += 1;
    }
    if call1(NAT_SET_VEHICLE_PETROL_TANK_HEALTH, veh, bits) {
        ok += 1;
    }
    ok
}

unsafe fn health_triplet(veh: [u64; 2]) -> (Option<f32>, Option<f32>, Option<f32>) {
    (
        get_health(NAT_GET_VEHICLE_ENGINE_HEALTH, veh),
        get_health(NAT_GET_VEHICLE_BODY_HEALTH, veh),
        get_health(NAT_GET_VEHICLE_PETROL_TANK_HEALTH, veh),
    )
}

fn read<const N: usize>(address: usize) -> Option<[u8; N]> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn ReadProcessMemory(
            process: *mut core::ffi::c_void, address: *const core::ffi::c_void,
            out: *mut core::ffi::c_void, size: usize, read: *mut usize,
        ) -> i32;
    }
    if address < 0x10000 {
        return None;
    }
    let mut value = [0u8; N];
    let mut read = 0;
    let ok = unsafe {
        ReadProcessMemory(
            windows::Win32::System::Threading::GetCurrentProcess().0,
            address as _, value.as_mut_ptr().cast(), N, &mut read,
        )
    };
    (ok != 0 && read == N).then_some(value)
}

fn word(address: usize) -> Option<usize> {
    read(address).map(usize::from_le_bytes)
}

// The 1.0.2.1 SET_VEHICLE_FIXED handler calls the same vehicle repair as the
// health cheat (RVA 1D1B1C0), without healing the player. Its tail (5B65960)
// dereferences three manager pointers without null checks. Fail closed during
// transitions and on unknown builds, even if nativeExists reports the hash.
fn repair_ready() -> bool {
    let base = crate::sound::game_base();
    if base == 0 || word(base + 0x5B6597B) != Some(0x4803E445FE0D8B48) {
        return false;
    }
    let Some(table) = word(base + 0x99A9F80)
        .and_then(|root| word(root.wrapping_add(0x440))) else { return false };
    [0x110, 0x118, 0x120].into_iter().all(|off| {
        word(table.wrapping_add(off))
            .and_then(|ptr| word(ptr.wrapping_add(0x190))).is_some()
    })
}

#[derive(Clone, Copy, Debug)]
struct Repair {
    health: usize,
    fixed: &'static str,
    tyres: usize,
}

// This build has no separate named window or deformation fix. The full
// vehicle repair handles the body, glass and lamps. Tyres use wheel indices.
unsafe fn repair(veh: [u64; 2]) -> Repair {
    let fixed = if !native_exists(NAT_SET_VEHICLE_FIXED) {
        "missing"
    } else if !repair_ready() {
        "guarded"
    } else if call_native(NAT_SET_VEHICLE_FIXED, &veh).is_some() {
        "called"
    } else {
        "failed"
    };
    let mut tyres = 0;
    if native_exists(NAT_SET_VEHICLE_TYRE_FIXED) {
        for wheel in 0..6 {
            tyres += usize::from(call1(NAT_SET_VEHICLE_TYRE_FIXED, veh, wheel));
        }
    }
    let health = if caps_ok(CAP_REPAIR) { set_health(veh, 1.) } else { 0 };
    Repair { health, fixed, tyres }
}

impl std::fmt::Display for Repair {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SET_VEHICLE_FIXED={} SET_VEHICLE_TYRE_FIXED={}/6 health={}/3",
            self.fixed, self.tyres, self.health)
    }
}

#[derive(Clone, Copy, Default)]
struct Protection {
    damage: Option<bool>,
    burst: Option<bool>,
}

unsafe fn flag(veh: [u64; 2], getter: u64, setter: u64) -> Option<bool> {
    if !native_exists(getter) || !native_exists(setter) {
        return None;
    }
    call_native(getter, &veh).map(|r| r[0] as u8 != 0)
}

unsafe fn protection(veh: [u64; 2]) -> Protection {
    Protection {
        damage: flag(veh, NAT_GET_ENTITY_CAN_BE_DAMAGED, NAT_SET_ENTITY_CAN_BE_DAMAGED),
        burst: flag(veh, NAT_GET_VEHICLE_TYRES_CAN_BURST, NAT_SET_VEHICLE_TYRES_CAN_BURST),
    }
}

/// `keep_fires`: Invincible Engine still holds the shared engine-fire flag.
unsafe fn protect(veh: [u64; 2], saved: Protection, on: bool, keep_fires: bool, log_change: bool) -> String {
    let mut called = 0;
    for (hash, value) in [
        (NAT_SET_VEHICLE_STRONG, on),
        (NAT_SET_VEHICLE_CAN_BE_VISIBLY_DAMAGED, !on),
        (NAT_SET_VEHICLE_HAS_UNBREAKABLE_LIGHTS, on),
        (NAT_SET_DISABLE_VEHICLE_ENGINE_FIRES, on || keep_fires),
        (NAT_SET_DISABLE_VEHICLE_PETROL_TANK_FIRES, on),
    ] {
        called += usize::from(call1(hash, veh, value as u64));
    }
    let entity = saved.damage.map(|old| call1(NAT_SET_ENTITY_CAN_BE_DAMAGED, veh, (!on && old) as u64));
    let tyres = saved.burst.map(|old| call1(NAT_SET_VEHICLE_TYRES_CAN_BURST, veh, (!on && old) as u64));
    if !log_change {
        return String::new();
    }
    let actual = protection(veh);
    format!("path=native:vehicle_flags={called}/5 SET_ENTITY_CAN_BE_DAMAGED={entity:?} SET_VEHICLE_TYRES_CAN_BURST={tyres:?} readback damage={:?} burst={:?}", actual.damage, actual.burst)
}

unsafe fn apply_toggle(t: Toggle, veh: [u64; 2], first: bool, saved: Protection) -> String {
    match t {
        Toggle::NoVehicleDamage => protect(veh, saved, true, false, first),
        Toggle::AutoRepair => "path=native:held_repair".into(),
        Toggle::KeepClean => {
            let ok = call1(NAT_SET_VEHICLE_DIRT_LEVEL, veh, fbits(0.0));
            format!("path=native:SET_VEHICLE_DIRT_LEVEL called={}/1 level=0.000", u8::from(ok))
        }
        Toggle::KeepEngineRunning => {
            let ok = call1(NAT_SET_VEHICLE_KEEP_ENGINE_ON_WHEN_ABANDONED, veh, 1);
            format!(
                "path=native:SET_VEHICLE_KEEP_ENGINE_ON_WHEN_ABANDONED called={}/1",
                u8::from(ok)
            )
        }
        Toggle::NoVehicleGravity => {
            let ok = call1(NAT_SET_VEHICLE_GRAVITY, veh, 0);
            format!("path=native:SET_VEHICLE_GRAVITY called={}/1 gravity=off", u8::from(ok))
        }
        Toggle::InvincibleEngine => hold_engine(veh, first),
    }
}

/// True when the engine must be topped up. Only ever raises health (1.0 is full).
fn engine_needs_refill(health: Option<f32>) -> bool {
    health.is_some_and(|h| h.is_finite() && h < 1.0)
}

unsafe fn engine_health(veh: [u64; 2]) -> Option<f32> {
    call_native(NAT_GET_VEHICLE_ENGINE_HEALTH, &veh).map(|r| f32::from_bits(r[0] as u32))
}

/// Invincible Engine: no body/deformation/glass natives, only engine health,
/// the engine-fire flag and the optional degrade and misfire flags. Per tick it reads the
/// health and writes only when below full; `first` also sets the flags.
unsafe fn hold_engine(veh: [u64; 2], first: bool) -> String {
    let before = engine_health(veh);
    let mut natives = String::new();
    if first {
        let fires = call1(NAT_SET_DISABLE_VEHICLE_ENGINE_FIRES, veh, 1);
        natives = format!("SET_DISABLE_VEHICLE_ENGINE_FIRES={}", u8::from(fires));
        if CAP_MASK.load(Ordering::Acquire) & CAP_ENGINE_DEGRADE != 0 {
            let ok = call1(NAT_SET_VEHICLE_ENGINE_CAN_DEGRADE, veh, 0);
            natives.push_str(&format!(" SET_VEHICLE_ENGINE_CAN_DEGRADE={}", u8::from(ok)));
        } else {
            natives.push_str(" SET_VEHICLE_ENGINE_CAN_DEGRADE=missing");
        }
        if CAP_MASK.load(Ordering::Acquire) & CAP_ENGINE_MISFIRE != 0 {
            let ok = call1(NAT_SET_VEHICLE_CAN_ENGINE_MISSFIRE, veh, 0);
            natives.push_str(&format!(" SET_VEHICLE_CAN_ENGINE_MISSFIRE={}", u8::from(ok)));
        }
    }
    if !engine_needs_refill(before) {
        return if first { format!("path=native:{natives} engine={}->{}", fmt_f(before), fmt_f(before)) } else { String::new() };
    }
    let ok = call1(NAT_SET_VEHICLE_ENGINE_HEALTH, veh, fbits(1.0));
    let after = engine_health(veh);
    format!("path=native:{natives} SET_VEHICLE_ENGINE_HEALTH={} engine={}->{}", u8::from(ok), fmt_f(before), fmt_f(after))
}

const HIT_WINDOW: std::time::Duration = std::time::Duration::from_secs(5);
const RESTART_EVERY: std::time::Duration = std::time::Duration::from_millis(500);
const RESTART_TRIES: u32 = 20;

/// Invincible Engine: remembers whether a hit is what stopped the engine.
#[derive(Clone, Copy)]
struct EngineWatch {
    vehicle: Option<[u64; 2]>,
    ran: bool,
    last_hit: Option<std::time::Instant>,
    /// Restart in progress: attempts so far and the time of the last one.
    restart: Option<(u32, Option<std::time::Instant>)>,
}

impl EngineWatch {
    const fn new() -> Self {
        Self { vehicle: None, ran: false, last_hit: None, restart: None }
    }
}

const POWERTRAIN: Routine = Routine { name: "powertrain", rva: 0x505_72a0, fingerprint: 0x99ac_e782_2704_dce8 };
const RESET_ENGINES: Routine = Routine { name: "reset_engines", rva: 0x5b5_1320, fingerprint: 0x2f53_04dd_64dc_4a0b };
type ResetEngines = unsafe extern "C" fn(usize);

/// The vehicle's powertrain component and the game routine that resets its engines.
#[cfg(not(test))]
unsafe fn powertrain(veh: [u64; 2]) -> Option<(usize, ResetEngines)> {
    let routine = |r: Routine| r.check_with(crate::sound::game_base(), read::<64>).ok();
    let find: unsafe extern "C" fn(u32) -> usize = core::mem::transmute(routine(POWERTRAIN)?);
    let reset: ResetEngines = core::mem::transmute(routine(RESET_ENGINES)?);
    let at = find(components::entity_id(veh)?);
    (at != 0).then_some((at, reset))
}
#[cfg(test)]
use tests::powertrain;

/// (failed, all) engines of a powertrain: count at +0xEC, array at +0xF0, failed byte at +0xED of each.
fn failed_engines(powertrain: usize) -> Option<(usize, usize)> {
    let all = word(powertrain + 0xec)? as u32 as usize;
    let list = word(powertrain + 0xf0)?;
    if !(1..=8).contains(&all) {
        return None;
    }
    let mut failed = 0;
    for i in 0..all {
        failed += usize::from(read::<1>(list.checked_add(i * 0x120 + 0xed)?)? != [0]);
    }
    Some((failed, all))
}

/// At zero health the game marks the engine as failed. That mark refuses every
/// start and outlives a refill. The game's own reset clears it and writes only
/// engine state, so the body stays damaged. Returns whether it was called.
unsafe fn clear_engine_failure(veh: [u64; 2]) -> (bool, String) {
    // False for wrecked, submerged or overturned cars, which the game would not start anyway.
    let driveable = native_exists(NAT_IS_VEHICLE_DRIVEABLE)
        && call_native(NAT_IS_VEHICLE_DRIVEABLE, &[veh[0], veh[1], 0, 0]).is_some_and(|r| r[0] as u8 != 0);
    let Some((at, reset)) = powertrain(veh) else {
        return (false, format!("engines_failed=unknown driveable={driveable}"));
    };
    let before = failed_engines(at);
    let clear = driveable && before.is_some_and(|(failed, _)| failed != 0);
    if clear {
        reset(at);
    }
    (clear, format!("engines_failed(failed, all)={before:?}->{:?} driveable={driveable} reset={clear}", failed_engines(at)))
}

/// A hard hit makes the game shut the engine down at once, and full health does
/// not start it again. Runs before the refill, so it still sees the lowered
/// health; the restart follows on the next tick, when health is full again.
unsafe fn revive_engine(w: &mut EngineWatch, veh: [u64; 2]) {
    if CAP_MASK.load(Ordering::Acquire) & CAP_ENGINE_RESTART == 0 {
        return;
    }
    let Some(running) = call_native(NAT_GET_IS_VEHICLE_ENGINE_RUNNING, &veh).map(|r| r[0] as u8 != 0) else {
        return;
    };
    let health = engine_health(veh);
    let hit = engine_needs_refill(health);
    if w.vehicle != Some(veh) {
        // A car that is already damaged and dead counts as stopped by a hit.
        *w = EngineWatch { vehicle: Some(veh), ran: hit, ..EngineWatch::new() };
    }
    if hit {
        w.last_hit = Some(std::time::Instant::now());
    }
    let tag = format!("vehicle=0x{:x}:0x{:x}", veh[0], veh[1]);
    if running {
        if let Some((tries, _)) = w.restart.take() {
            log(format!("vehicle_tools: toggle=invincible_engine {tag} engine running again after {tries} restart attempt(s)"));
        }
        w.ran = true;
        return;
    }
    let sitting = call_native(NAT_PLAYER_PED_ID, &[])
        .and_then(|ped| call_native(NAT_IS_PED_SITTING_IN_ANY_VEHICLE, &ped))
        .is_some_and(|r| r[0] as u8 != 0);
    if !sitting {
        w.ran = false;
        w.restart = None;
        return;
    }
    let Some((tries, last)) = w.restart else {
        if w.ran {
            w.ran = false;
            let by_hit = w.last_hit.is_some_and(|t| t.elapsed() < HIT_WINDOW);
            w.restart = by_hit.then_some((0, None));
            log(format!(
                "vehicle_tools: toggle=invincible_engine {tag} engine stopped after_hit={by_hit} engine={} body={}",
                fmt_f(health), fmt_f(get_health(NAT_GET_VEHICLE_BODY_HEALTH, veh))
            ));
        }
        return;
    };
    if last.is_some_and(|t| t.elapsed() < RESTART_EVERY) {
        return;
    }
    if tries == RESTART_TRIES {
        w.restart = None;
        log(format!("vehicle_tools: toggle=invincible_engine {tag} restart failed after {tries} attempts engine={}", fmt_f(health)));
        return;
    }
    let (cleared, state) = clear_engine_failure(veh);
    if cleared || tries == 0 {
        log(format!("vehicle_tools: toggle=invincible_engine {tag} restart attempt={} {state} engine={}", tries + 1, fmt_f(health)));
    }
    call_native(NAT_SET_VEHICLE_ENGINE_ON, &[veh[0], veh[1], 1, 1, 0]);
    w.restart = Some((tries + 1, Some(std::time::Instant::now())));
}

/// True while the other toggle that shares the engine-fire flag still holds it on `veh`.
fn fires_kept(other: Option<(Option<[u64; 2]>, bool)>, veh: [u64; 2]) -> bool {
    other.is_some_and(|(applied, desired)| desired && applied == Some(veh))
}

unsafe fn restore_toggle(t: Toggle, veh: [u64; 2], saved: Protection, keep_fires: bool) -> String {
    match t {
        Toggle::NoVehicleDamage => protect(veh, saved, false, keep_fires, true),
        Toggle::AutoRepair | Toggle::KeepClean => "nothing to restore".into(),
        Toggle::KeepEngineRunning => {
            let ok = call1(NAT_SET_VEHICLE_KEEP_ENGINE_ON_WHEN_ABANDONED, veh, 0);
            format!("called={}/1", u8::from(ok))
        }
        Toggle::NoVehicleGravity => {
            let ok = call1(NAT_SET_VEHICLE_GRAVITY, veh, 1);
            format!("called={}/1 gravity=on", u8::from(ok))
        }
        Toggle::InvincibleEngine => {
            // Health is left as it is; only the special flags go away.
            let fires = if keep_fires { None } else { Some(call1(NAT_SET_DISABLE_VEHICLE_ENGINE_FIRES, veh, 0)) };
            let degrade = (CAP_MASK.load(Ordering::Acquire) & CAP_ENGINE_DEGRADE != 0)
                .then(|| call1(NAT_SET_VEHICLE_ENGINE_CAN_DEGRADE, veh, 1));
            let misfire = (CAP_MASK.load(Ordering::Acquire) & CAP_ENGINE_MISFIRE != 0)
                .then(|| call1(NAT_SET_VEHICLE_CAN_ENGINE_MISSFIRE, veh, 1));
            format!(
                "SET_DISABLE_VEHICLE_ENGINE_FIRES={fires:?} (kept by No Vehicle Damage={keep_fires}) SET_VEHICLE_ENGINE_CAN_DEGRADE={degrade:?} SET_VEHICLE_CAN_ENGINE_MISSFIRE={misfire:?} engine={}",
                fmt_f(engine_health(veh))
            )
        }
    }
}

unsafe fn run_action(a: Action) {
    if !action_supported(a) {
        log(format!(
            "vehicle_tools: action={} result=unavailable (missing native or service disabled)",
            a.name()
        ));
        return;
    }
    if matches!(a, Action::BringLastVehicle) {
        bring_last_vehicle();
        return;
    }
    let Some(veh) = current_vehicle() else {
        log(format!(
            "vehicle_tools: action={} result=not in a vehicle",
            a.name()
        ));
        return;
    };
    let tag = format!("vehicle=0x{:x}:0x{:x}", veh[0], veh[1]);
    match a {
        Action::Repair => {
            let (e0, b0, t0) = health_triplet(veh);
            let result = repair(veh);
            let (e1, b1, t1) = health_triplet(veh);
            log(format!(
                "vehicle_tools: action=repair {tag} path=native:SET_VEHICLE_ENGINE_HEALTH+SET_VEHICLE_BODY_HEALTH+SET_VEHICLE_PETROL_TANK_HEALTH {result} readback engine={}->{} body={}->{} tank={}->{}",
                fmt_f(e0),
                fmt_f(e1),
                fmt_f(b0),
                fmt_f(b1),
                fmt_f(t0),
                fmt_f(t1)
            ));
        }
        Action::FlipUpright => {
            let r = call_native(
                NAT_SET_VEHICLE_ON_GROUND_PROPERLY,
                &[veh[0], veh[1], 0, 0, 0],
            );
            let ok = r.is_some_and(|v| v[0] != 0);
            log(format!(
                "vehicle_tools: action=flip_upright {tag} path=native:SET_VEHICLE_ON_GROUND_PROPERLY result={ok}"
            ));
        }
        Action::Wash => {
            let ok = call1(NAT_SET_VEHICLE_DIRT_LEVEL, veh, fbits(0.0));
            log(format!(
                "vehicle_tools: action=wash {tag} path=native:SET_VEHICLE_DIRT_LEVEL called={} level=0.000 (no getter native)",
                u8::from(ok)
            ));
        }
        Action::StopDead => {
            let ok = call_native(
                NAT_SET_VEHICLE_FORWARD_SPEED,
                &[veh[0], veh[1], fbits(0.0), 0],
            )
            .is_some();
            log(format!(
                "vehicle_tools: action=stop_dead {tag} path=native:SET_VEHICLE_FORWARD_SPEED called={} speed=0.000",
                u8::from(ok)
            ));
        }
        Action::Engine(on) => {
            if !on {
                // Switched off on purpose: Invincible Engine must not restart it.
                let watch = &mut *core::ptr::addr_of_mut!(FIBER_STATE.engine);
                *watch = EngineWatch { vehicle: watch.vehicle, ..EngineWatch::new() };
            }
            let ok = call_native(
                NAT_SET_VEHICLE_ENGINE_ON,
                &[veh[0], veh[1], u64::from(on), 1, u64::from(!on)],
            )
            .is_some();
            log(format!(
                "vehicle_tools: action=engine {tag} state={} path=native:SET_VEHICLE_ENGINE_ON called={}",
                if on { "on" } else { "off" },
                u8::from(ok)
            ));
        }
        Action::Lights(mode) => {
            let mode = mode.min(3);
            let ok = call1(NAT_SET_VEHICLE_LIGHTS, veh, u64::from(mode));
            log(format!(
                "vehicle_tools: action=lights {tag} mode={mode} path=native:SET_VEHICLE_LIGHTS called={}",
                u8::from(ok)
            ));
        }
        Action::Doors(choice) => match choice.min(5) {
            1 => {
                let ok = call1(NAT_SET_VEHICLE_DOORS_SHUT, veh, 1);
                log(format!(
                    "vehicle_tools: action=doors {tag} choice=close_all path=native:SET_VEHICLE_DOORS_SHUT called={}",
                    u8::from(ok)
                ));
            }
            c => {
                let door = [usize::MAX, usize::MAX, 0, 1, 4, 5][c as usize];
                let mut ok = 0;
                for d in 0..6u64 {
                    if door == usize::MAX || d as usize == door {
                        if call_native(
                            NAT_SET_VEHICLE_DOOR_OPEN,
                            &[veh[0], veh[1], d, 0, 1],
                        )
                        .is_some()
                        {
                            ok += 1;
                        }
                    }
                }
                let total = if door == usize::MAX { 6 } else { 1 };
                log(format!(
                    "vehicle_tools: action=doors {tag} choice={c} path=native:SET_VEHICLE_DOOR_OPEN called={ok}/{total}"
                ));
            }
        },
        Action::Indicators(choice) => {
            let c = choice.min(3);
            let left = c == 1 || c == 3;
            let right = c == 2 || c == 3;
            let a = call_native(
                NAT_SET_VEHICLE_INDICATOR_LIGHTS,
                &[veh[0], veh[1], 1, u64::from(left)],
            )
            .is_some();
            let b = call_native(
                NAT_SET_VEHICLE_INDICATOR_LIGHTS,
                &[veh[0], veh[1], 0, u64::from(right)],
            )
            .is_some();
            log(format!(
                "vehicle_tools: action=indicators {tag} mode={c} path=native:SET_VEHICLE_INDICATOR_LIGHTS called={}/2 left={left} right={right}",
                u8::from(a) + u8::from(b)
            ));
        }
        Action::Lock(locked) => {
            let mode = if locked { 2u64 } else { 1u64 };
            let ok = call1(NAT_SET_VEHICLE_DOORS_LOCKED, veh, mode);
            let readback = if CAP_MASK.load(Ordering::Acquire) & CAP_LOCK_READ != 0 {
                call_native(NAT_GET_VEHICLE_DOOR_LOCK_STATUS, &[veh[0], veh[1]])
                    .map(|r| r[0] as u32)
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "n/a".into())
            } else {
                "n/a".into()
            };
            log(format!(
                "vehicle_tools: action=lock {tag} state={} mode={mode} path=native:SET_VEHICLE_DOORS_LOCKED called={} readback={readback}",
                if locked { "locked" } else { "unlocked" },
                u8::from(ok)
            ));
        }
        Action::BringLastVehicle => unreachable!(),
    }
}

unsafe fn bring_last_vehicle() {
    let ped = match call_native(NAT_PLAYER_PED_ID, &[]) {
        Some(p) if p[0] != 0 || p[1] != 0 => p,
        _ => {
            log("vehicle_tools: action=bring_last_vehicle result=no player ped");
            return;
        }
    };
    let last = match call_native(NAT_GET_PLAYERS_LAST_VEHICLE, &[]) {
        Some(v) if v[0] != 0 || v[1] != 0 => v,
        _ => {
            log("vehicle_tools: action=bring_last_vehicle result=no last vehicle");
            return;
        }
    };
    if !entity_exists(last) {
        log("vehicle_tools: action=bring_last_vehicle result=no last vehicle (missing)");
        return;
    }
    if current_vehicle() == Some(last) {
        log("vehicle_tools: action=bring_last_vehicle result=already in it");
        return;
    }
    let heading = call_native(NAT_GET_ENTITY_HEADING, &[ped[0], ped[1]])
        .map(|r| f32::from_bits(r[0] as u32))
        .filter(|h| h.is_finite());
    let Some(heading) = heading else {
        log("vehicle_tools: action=bring_last_vehicle result=no heading");
        return;
    };
    let offset = call_native(
        NAT_GET_OFFSET_FROM_ENTITY_IN_WORLD_COORDS,
        &[ped[0], ped[1], pack_xy(0.0, 5.0), fbits(0.0)],
    );
    let Some(offset) = offset else {
        log("vehicle_tools: action=bring_last_vehicle result=no offset");
        return;
    };
    let [x, y, z] = unpack_vec3(offset);
    if ![x, y, z].iter().all(|v| v.is_finite()) || x == 0.0 && y == 0.0 && z == 0.0 {
        log(format!(
            "vehicle_tools: action=bring_last_vehicle result=invalid offset ({x},{y},{z})"
        ));
        return;
    }
    let placed = call_native(
        NAT_SET_ENTITY_COORDS,
        &[
            last[0],
            last[1],
            pack_xy(x, y),
            fbits(z),
            0,
            0,
            0,
            0,
            0,
        ],
    )
    .is_some();
    let turned = call_native(
        NAT_SET_ENTITY_HEADING,
        &[last[0], last[1], fbits(heading)],
    )
    .is_some();
    let grounded = call_native(
        NAT_SET_VEHICLE_ON_GROUND_PROPERLY,
        &[last[0], last[1], 0, 0, 0],
    )
    .is_some();
    let readback = if CAP_MASK.load(Ordering::Acquire) & CAP_COORD_READ != 0 {
        call_native(NAT_GET_ENTITY_COORDS, &[last[0], last[1], 0])
            .map(unpack_vec3)
            .filter(|p| p.iter().all(|v| v.is_finite()))
            .map(|p| format!("({:.1},{:.1},{:.1})", p[0], p[1], p[2]))
            .unwrap_or_else(|| "n/a".into())
    } else {
        "n/a".into()
    };
    log(format!(
        "vehicle_tools: action=bring_last_vehicle vehicle=0x{:x}:0x{:x} path=native:GET_PLAYERS_LAST_VEHICLE+GET_OFFSET_FROM_ENTITY_IN_WORLD_COORDS+SET_ENTITY_COORDS+SET_ENTITY_HEADING+SET_VEHICLE_ON_GROUND_PROPERLY placed={placed} turned={turned} grounded={grounded} target=({x:.1},{y:.1},{z:.1}) heading={heading:.1} readback={readback}",
        last[0], last[1]
    ));
}

#[derive(Clone, Copy)]
struct ToggleSlot {
    was_desired: bool,
    applied_vehicle: Option<[u64; 2]>,
    logged_not_in_vehicle: bool,
    logged_unavailable: bool,
}

impl ToggleSlot {
    const fn new() -> Self {
        Self {
            was_desired: false,
            applied_vehicle: None,
            logged_not_in_vehicle: false,
            logged_unavailable: false,
        }
    }
}

// Full health does not imply intact glass or lights. Refresh periodically
// even without a health delta, with a shorter interval for impact damage.
fn repair_due(elapsed_ms: u128, body: Option<f32>) -> bool {
    elapsed_ms >= 750 || (elapsed_ms >= 100 && body.is_some_and(|v| v < 0.999))
}

struct FiberState {
    saved: Protection,
    last_repair: Option<std::time::Instant>,
    last_engine_log: Option<std::time::Instant>,
    engine: EngineWatch,
    toggles: [ToggleSlot; TOGGLE_COUNT],
}

static mut FIBER_STATE: FiberState = FiberState {
    saved: Protection { damage: None, burst: None },
    last_repair: None,
    last_engine_log: None,
    engine: EngineWatch::new(),
    toggles: [ToggleSlot::new(); TOGGLE_COUNT],
};

/// Runs once per ViceHook script fiber tick (called from the Vehicles tab tick).
pub unsafe fn tick() {
    if !SERVICE_OK.load(Ordering::Acquire) {
        return;
    }

    garage::tick();
    let requests = {
        let mut q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
        if q.is_empty() {
            Vec::new()
        } else {
            core::mem::take(&mut *q)
        }
    };
    for a in requests {
        run_action(a);
    }

    tick_toggles(DESIRED_TOGGLES.load(Ordering::Acquire));
}

unsafe fn tick_toggles(desired_mask: u32) {
    let state = &mut *core::ptr::addr_of_mut!(FIBER_STATE);
    let any_applied = state.toggles.iter().any(|s| s.applied_vehicle.is_some());
    let current = if desired_mask != 0 || any_applied {
        current_vehicle()
    } else {
        None
    };

    // Share one repair when both toggles are active, before reapplying flags.
    let mut repair_log = String::new();
    if let Some(veh) = current {
        let mut held = false;
        let mut first = false;
        for t in [Toggle::NoVehicleDamage, Toggle::AutoRepair] {
            let i = t as usize;
            if desired_mask & (1 << i) != 0 && toggle_supported(t) {
                held = true;
                first |= state.toggles[i].applied_vehicle != Some(veh);
            }
        }
        if held && (first || state.last_repair.is_none_or(|last| {
            repair_due(last.elapsed().as_millis(), get_health(NAT_GET_VEHICLE_BODY_HEALTH, veh))
        })) {
            let result = repair(veh);
            state.last_repair = Some(std::time::Instant::now());
            if first {
                let (e, b, p) = health_triplet(veh);
                repair_log = format!(" {result} engine={} body={} tank={}", fmt_f(e), fmt_f(b), fmt_f(p));
            }
        }
    }

    if desired_mask & (1 << Toggle::InvincibleEngine as usize) != 0 && toggle_supported(Toggle::InvincibleEngine) {
        match current {
            Some(veh) => revive_engine(&mut state.engine, veh),
            None => state.engine = EngineWatch::new(),
        }
    }

    for (i, &t) in ALL_TOGGLES.iter().enumerate() {
        let desired = (desired_mask >> i) & 1 != 0;
        // The other toggle that shares SET_DISABLE_VEHICLE_ENGINE_FIRES (state before this one's change).
        let other = match t {
            Toggle::NoVehicleDamage => Some(Toggle::InvincibleEngine),
            Toggle::InvincibleEngine => Some(Toggle::NoVehicleDamage),
            _ => None,
        }
        .map(|o| (state.toggles[o as usize].applied_vehicle, (desired_mask >> o as usize) & 1 != 0));
        let slot = &mut state.toggles[i];
        if desired {
            if !slot.was_desired {
                slot.logged_not_in_vehicle = false;
                slot.logged_unavailable = false;
            }
            if !toggle_supported(t) {
                if !slot.logged_unavailable {
                    log(format!(
                        "vehicle_tools: toggle={} desired=on result=unavailable (missing native)",
                        t.name()
                    ));
                    slot.logged_unavailable = true;
                }
            } else if let Some(veh) = current {
                if slot.applied_vehicle != Some(veh) {
                    if let Some(prev) = slot.applied_vehicle {
                        if entity_exists(prev) {
                            let res = restore_toggle(t, prev, state.saved, fires_kept(other, prev));
                            log(format!(
                                "vehicle_tools: toggle={} retarget old_vehicle=0x{:x}:0x{:x} path=restore result={res}",
                                t.name(),
                                prev[0],
                                prev[1]
                            ));
                        }
                    }
                    if t == Toggle::NoVehicleDamage {
                        state.saved = protection(veh);
                    }
                    let mut res = apply_toggle(t, veh, true, state.saved);
                    if matches!(t, Toggle::NoVehicleDamage | Toggle::AutoRepair) {
                        res.push_str(&repair_log);
                    }
                    log(format!(
                        "vehicle_tools: toggle={} SET on vehicle=0x{:x}:0x{:x} {res}",
                        t.name(),
                        veh[0],
                        veh[1]
                    ));
                    slot.applied_vehicle = Some(veh);
                } else if t != Toggle::AutoRepair {
                    let res = apply_toggle(t, veh, false, state.saved);
                    // Held engine repair: log at most every 2 s, never per frame.
                    if !res.is_empty() && state.last_engine_log.is_none_or(|l| l.elapsed().as_secs() >= 2) {
                        state.last_engine_log = Some(std::time::Instant::now());
                        log(format!("vehicle_tools: toggle={} held repair vehicle=0x{:x}:0x{:x} {res}", t.name(), veh[0], veh[1]));
                    }
                }
            } else if matches!(t, Toggle::NoVehicleDamage | Toggle::InvincibleEngine) && slot.applied_vehicle.is_some() {
                if let Some(prev) = slot.applied_vehicle.take().filter(|v| entity_exists(*v)) {
                    let res = restore_toggle(t, prev, state.saved, fires_kept(other, prev));
                    log(format!("vehicle_tools: toggle={} exit vehicle={prev:x?} restore {res}", t.name()));
                }
            } else if !slot.was_desired && !slot.logged_not_in_vehicle {
                log(format!(
                    "vehicle_tools: toggle={} desired=on result=not in a vehicle",
                    t.name()
                ));
                slot.logged_not_in_vehicle = true;
            }
        } else if slot.was_desired {
            if let Some(prev) = slot.applied_vehicle {
                if entity_exists(prev) {
                    let res = restore_toggle(t, prev, state.saved, fires_kept(other, prev));
                    log(format!(
                        "vehicle_tools: toggle={} SET off vehicle=0x{:x}:0x{:x} path=restore result={res}",
                        t.name(),
                        prev[0],
                        prev[1]
                    ));
                } else {
                    log(format!(
                        "vehicle_tools: toggle={} SET off result=ok (vehicle gone)",
                        t.name()
                    ));
                }
            } else {
                log(format!(
                    "vehicle_tools: toggle={} SET off result=ok (nothing applied)",
                    t.name()
                ));
            }
            slot.applied_vehicle = None;
            slot.logged_not_in_vehicle = false;
            slot.logged_unavailable = false;
        }
        slot.was_desired = desired;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU8;

    unsafe extern "C" fn f_reset(at: usize) {
        assert_eq!(at, POWERTRAIN_MEM.as_ptr() as usize);
        ENGINE_MEM[0xed].store(0, Ordering::SeqCst);
    }
    pub(super) unsafe fn powertrain(_: [u64; 2]) -> Option<(usize, ResetEngines)> {
        POWERTRAIN_MEM[0xe8 / 8].store(1 << 32, Ordering::SeqCst); // count at +0xEC
        POWERTRAIN_MEM[0xf0 / 8].store(ENGINE_MEM.as_ptr() as usize, Ordering::SeqCst);
        Some((POWERTRAIN_MEM.as_ptr() as usize, f_reset))
    }

    #[test]
    fn repair_cadence_handles_cosmetic_damage_and_impacts() {
        assert!(!repair_due(99, Some(0.7)));
        assert!(repair_due(100, Some(0.7)));
        assert!(!repair_due(749, Some(1.0)));
        assert!(repair_due(750, Some(1.0)));
        assert!(repair_due(750, None));
    }

    #[test]
    fn packing_matches_native_layout() {
        let xy = pack_xy(1.5, -2.25);
        assert_eq!(f32::from_bits(xy as u32), 1.5);
        assert_eq!(f32::from_bits((xy >> 32) as u32), -2.25);
        let v = unpack_vec3([xy, fbits(3.0)]);
        assert_eq!(v, [1.5, -2.25, 3.0]);
    }

    #[test]
    fn toggle_count_and_names() {
        assert_eq!(ALL_TOGGLES.len(), TOGGLE_COUNT);
        assert_eq!(Toggle::NoVehicleGravity as usize, 4);
        assert_eq!(Toggle::InvincibleEngine as usize, 5);
        assert_eq!(Toggle::AutoRepair.name(), "auto_repair");
        assert_eq!(Toggle::InvincibleEngine.name(), "invincible_engine");
    }

    #[test]
    fn refill_only_raises_health() {
        assert!(engine_needs_refill(Some(0.0)));
        assert!(engine_needs_refill(Some(0.999)));
        assert!(!engine_needs_refill(Some(1.0)));
        assert!(!engine_needs_refill(Some(1000.0)));
        assert!(!engine_needs_refill(Some(f32::NAN)));
        assert!(!engine_needs_refill(None));
    }

    // --- fake native layer: records every call, no game involved ---
    static TEST_LOCK: Mutex<()> = Mutex::new(());
    static CALLS: Mutex<Vec<(u64, Vec<u64>)>> = Mutex::new(Vec::new());
    static PENDING: Mutex<(u64, Vec<u64>)> = Mutex::new((0, Vec::new()));
    static ENGINE_H: AtomicU32 = AtomicU32::new(0);
    static VEH: AtomicUsize = AtomicUsize::new(0);
    static RUNNING: AtomicBool = AtomicBool::new(true);
    static SITTING: AtomicBool = AtomicBool::new(true);
    static DRIVEABLE: AtomicBool = AtomicBool::new(true);
    // One engine laid out like the game's: failed byte at +0xED.
    static ENGINE_MEM: [AtomicU8; 0x120] = [const { AtomicU8::new(0) }; 0x120];
    static POWERTRAIN_MEM: [AtomicUsize; 0x20] = [const { AtomicUsize::new(0) }; 0x20];
    static MISSING: AtomicUsize = AtomicUsize::new(0);
    static mut RET: [u64; 2] = [0; 2];

    unsafe extern "C-unwind" fn f_init(h: u64) {
        *PENDING.lock().unwrap() = (h, Vec::new());
    }
    unsafe extern "C-unwind" fn f_push(a: u64) {
        PENDING.lock().unwrap().1.push(a);
    }
    unsafe extern "C-unwind" fn f_call() -> *mut u64 {
        let (h, args) = PENDING.lock().unwrap().clone();
        let veh = VEH.load(Ordering::SeqCst) as u64;
        let ret = match h {
            NAT_PLAYER_PED_ID => [1, 1],
            NAT_IS_PED_IN_ANY_VEHICLE => [u64::from(veh != 0), 0],
            NAT_GET_VEHICLE_PED_IS_USING => [veh, 1],
            NAT_DOES_ENTITY_EXIST => [1, 0],
            NAT_GET_VEHICLE_ENGINE_HEALTH => [ENGINE_H.load(Ordering::SeqCst) as u64, 0],
            NAT_SET_VEHICLE_ENGINE_HEALTH => {
                ENGINE_H.store(args[2] as u32, Ordering::SeqCst);
                [0, 0]
            }
            NAT_GET_IS_VEHICLE_ENGINE_RUNNING => [u64::from(RUNNING.load(Ordering::SeqCst)), 0],
            NAT_IS_PED_SITTING_IN_ANY_VEHICLE => [u64::from(SITTING.load(Ordering::SeqCst)), 0],
            NAT_IS_VEHICLE_DRIVEABLE => [u64::from(DRIVEABLE.load(Ordering::SeqCst)), 0],
            NAT_SET_VEHICLE_ENGINE_ON => {
                // Like the game: a failed engine or an undriveable car refuses to start.
                let can_start = ENGINE_MEM[0xed].load(Ordering::SeqCst) == 0 && DRIVEABLE.load(Ordering::SeqCst);
                RUNNING.store(args[2] != 0 && can_start, Ordering::SeqCst);
                [0, 0]
            }
            _ => [0, 0],
        };
        CALLS.lock().unwrap().push((h, args));
        let p = core::ptr::addr_of_mut!(RET);
        *p = ret;
        p.cast()
    }
    unsafe extern "C-unwind" fn f_exists(h: u64) -> u8 {
        u8::from(h != MISSING.load(Ordering::SeqCst) as u64)
    }

    struct Fake(#[allow(dead_code)] std::sync::MutexGuard<'static, ()>);
    impl Fake {
        fn new(caps: u32) -> Self {
            let g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            NAT_INIT.store(f_init as *const () as usize, Ordering::SeqCst);
            NAT_PUSH.store(f_push as *const () as usize, Ordering::SeqCst);
            NAT_CALL.store(f_call as *const () as usize, Ordering::SeqCst);
            NAT_EXISTS.store(f_exists as *const () as usize, Ordering::SeqCst);
            CAP_MASK.store(caps, Ordering::SeqCst);
            SERVICE_OK.store(true, Ordering::SeqCst);
            ENGINE_H.store(1.0f32.to_bits(), Ordering::SeqCst);
            VEH.store(7, Ordering::SeqCst);
            RUNNING.store(true, Ordering::SeqCst);
            SITTING.store(true, Ordering::SeqCst);
            DRIVEABLE.store(true, Ordering::SeqCst);
            ENGINE_MEM[0xed].store(0, Ordering::SeqCst);
            MISSING.store(0, Ordering::SeqCst);
            CALLS.lock().unwrap().clear();
            unsafe {
                *core::ptr::addr_of_mut!(FIBER_STATE) = FiberState {
                    saved: Protection { damage: None, burst: None },
                    last_repair: None,
                    last_engine_log: None,
                    engine: EngineWatch::new(),
                    toggles: [ToggleSlot::new(); TOGGLE_COUNT],
                };
            }
            Fake(g)
        }
        fn tick(&self, mask: u32) {
            unsafe { tick_toggles(mask) }
        }
        fn take(&self) -> Vec<(u64, Vec<u64>)> {
            std::mem::take(&mut *CALLS.lock().unwrap())
        }
    }
    impl Drop for Fake {
        fn drop(&mut self) {
            SERVICE_OK.store(false, Ordering::SeqCst);
            CAP_MASK.store(0, Ordering::SeqCst);
            for a in [&NAT_INIT, &NAT_PUSH, &NAT_CALL, &NAT_EXISTS] {
                a.store(0, Ordering::SeqCst);
            }
        }
    }

    const ALL_CAPS: u32 = u32::MAX;
    const NVD: u32 = 1 << Toggle::NoVehicleDamage as usize;
    const IE: u32 = 1 << Toggle::InvincibleEngine as usize;
    fn fires(calls: &[(u64, Vec<u64>)]) -> Vec<u64> {
        calls.iter().filter(|c| c.0 == NAT_SET_DISABLE_VEHICLE_ENGINE_FIRES).map(|c| c.1[2]).collect()
    }

    #[test]
    fn invincible_engine_availability_follows_probed_natives() {
        let _f = Fake::new(CAP_BASE | CAP_INV_ENGINE);
        assert!(toggle_supported(Toggle::InvincibleEngine), "degrade native is optional");
        for missing in [CAP_BASE, CAP_INV_ENGINE] {
            CAP_MASK.store((CAP_BASE | CAP_INV_ENGINE) & !missing, Ordering::SeqCst);
            assert!(!toggle_supported(Toggle::InvincibleEngine));
        }
    }

    #[test]
    fn invincible_engine_tops_up_only_engine_and_never_touches_body() {
        let f = Fake::new(ALL_CAPS);
        ENGINE_H.store(0.2f32.to_bits(), Ordering::SeqCst);
        f.tick(IE);
        assert_eq!(f32::from_bits(ENGINE_H.load(Ordering::SeqCst)), 1.0, "restored on switch-on");
        let first = f.take();
        // Later frames: full health -> read only, no write.
        f.tick(IE);
        f.tick(IE);
        let idle = f.take();
        assert!(idle.iter().all(|c| c.0 != NAT_SET_VEHICLE_ENGINE_HEALTH), "{idle:?}");
        // Heavy hit between two ticks -> refilled on the next tick.
        ENGINE_H.store(0.0f32.to_bits(), Ordering::SeqCst);
        f.tick(IE);
        assert_eq!(f32::from_bits(ENGINE_H.load(Ordering::SeqCst)), 1.0);
        // Higher than full is never lowered.
        ENGINE_H.store(1000.0f32.to_bits(), Ordering::SeqCst);
        f.tick(IE);
        assert_eq!(f32::from_bits(ENGINE_H.load(Ordering::SeqCst)), 1000.0);
        let all: Vec<_> = first.into_iter().chain(idle).chain(f.take()).collect();
        let forbidden = [
            NAT_SET_VEHICLE_FIXED, NAT_SET_VEHICLE_TYRE_FIXED, NAT_SET_ENTITY_CAN_BE_DAMAGED,
            NAT_SET_VEHICLE_TYRES_CAN_BURST, NAT_SET_VEHICLE_BODY_HEALTH, NAT_SET_VEHICLE_PETROL_TANK_HEALTH,
            NAT_SET_VEHICLE_STRONG, NAT_SET_VEHICLE_CAN_BE_VISIBLY_DAMAGED, NAT_SET_VEHICLE_HAS_UNBREAKABLE_LIGHTS,
            NAT_SET_DISABLE_VEHICLE_PETROL_TANK_FIRES, NAT_SET_VEHICLE_ENGINE_ON,
        ];
        assert!(all.iter().all(|c| !forbidden.contains(&c.0)), "{all:?}");
        assert!(all.iter().any(|c| c.0 == NAT_SET_VEHICLE_ENGINE_CAN_DEGRADE && c.1[2] == 0));
    }

    #[test]
    fn invincible_engine_works_without_the_degrade_native() {
        let f = Fake::new(ALL_CAPS & !CAP_ENGINE_DEGRADE);
        ENGINE_H.store(0.1f32.to_bits(), Ordering::SeqCst);
        f.tick(IE);
        assert_eq!(f32::from_bits(ENGINE_H.load(Ordering::SeqCst)), 1.0);
        f.tick(0);
        let calls = f.take();
        assert!(calls.iter().all(|c| c.0 != NAT_SET_VEHICLE_ENGINE_CAN_DEGRADE), "{calls:?}");
    }

    #[test]
    fn switching_off_restores_flags_but_never_lowers_health() {
        let f = Fake::new(ALL_CAPS);
        f.tick(IE);
        f.take();
        ENGINE_H.store(0.6f32.to_bits(), Ordering::SeqCst);
        f.tick(0);
        let off = f.take();
        assert_eq!(fires(&off), [0]);
        assert!(off.iter().any(|c| c.0 == NAT_SET_VEHICLE_ENGINE_CAN_DEGRADE && c.1[2] == 1));
        assert!(off.iter().any(|c| c.0 == NAT_SET_VEHICLE_CAN_ENGINE_MISSFIRE && c.1[2] == 1));
        assert!(off.iter().all(|c| c.0 != NAT_SET_VEHICLE_ENGINE_HEALTH), "{off:?}");
        // Nothing keeps being written once off.
        f.tick(0);
        assert!(f.take().is_empty());
    }

    /// A hit takes `health` and shuts the engine down; returns the restart calls of the next ticks.
    fn crash(f: &Fake, health: f32) -> Vec<Vec<u64>> {
        f.take();
        ENGINE_H.store(health.to_bits(), Ordering::SeqCst);
        RUNNING.store(false, Ordering::SeqCst);
        if health == 0.0 {
            ENGINE_MEM[0xed].store(1, Ordering::SeqCst);
        }
        for _ in 0..3 {
            f.tick(IE);
        }
        f.take().into_iter().filter(|c| c.0 == NAT_SET_VEHICLE_ENGINE_ON).map(|c| c.1).collect()
    }

    #[test]
    fn engine_stopped_by_a_hit_is_started_again() {
        let f = Fake::new(ALL_CAPS);
        f.tick(IE);
        assert_eq!(crash(&f, 0.3), [[7, 1, 1, 1, 0]], "one restart, then it runs");
        assert_eq!(crash(&f, 0.0).len(), 1, "works for every further hit");
        // Already dead and damaged when the toggle is switched on.
        drop(f);
        let f = Fake::new(ALL_CAPS);
        assert_eq!(crash(&f, 0.3).len(), 1);
    }

    #[test]
    fn engine_destroyed_in_one_crash_is_reset_and_started() {
        let f = Fake::new(ALL_CAPS);
        f.tick(IE);
        assert_eq!(crash(&f, 0.0).len(), 1);
        assert!(RUNNING.load(Ordering::SeqCst), "start is refused until the failed mark is gone");
        assert_eq!(unsafe { failed_engines(powertrain([7, 1]).unwrap().0) }, Some((0, 1)));
        drop(f);
        // Wrecked or submerged: nothing is reset, and the attempts end.
        let f = Fake::new(ALL_CAPS);
        f.tick(IE);
        DRIVEABLE.store(false, Ordering::SeqCst);
        crash(&f, 0.0);
        assert!(!RUNNING.load(Ordering::SeqCst));
        assert_eq!(ENGINE_MEM[0xed].load(Ordering::SeqCst), 1);
        unsafe { (*core::ptr::addr_of_mut!(FIBER_STATE)).engine.restart = Some((RESTART_TRIES, None)) };
        f.take();
        f.tick(IE);
        f.tick(IE);
        assert!(f.take().iter().all(|c| c.0 != NAT_SET_VEHICLE_ENGINE_ON));
        drop(f);
        // Switched off in the menu after the engine failed: stays off and untouched.
        let f = Fake::new(ALL_CAPS);
        f.tick(IE);
        ENGINE_MEM[0xed].store(1, Ordering::SeqCst);
        unsafe { run_action(Action::Engine(false)) };
        assert!(crash(&f, 1.0).is_empty());
        assert_eq!(ENGINE_MEM[0xed].load(Ordering::SeqCst), 1);
    }

    #[test]
    fn engine_stays_off_when_no_hit_stopped_it() {
        // Stopped without damage (script, flooding).
        let f = Fake::new(ALL_CAPS);
        f.tick(IE);
        assert!(crash(&f, 1.0).is_empty());
        drop(f);
        // Getting out.
        let f = Fake::new(ALL_CAPS);
        f.tick(IE);
        SITTING.store(false, Ordering::SeqCst);
        assert!(crash(&f, 0.3).is_empty());
        drop(f);
        // Switched off in the menu right after a hit.
        let f = Fake::new(ALL_CAPS);
        f.tick(IE);
        ENGINE_H.store(0.3f32.to_bits(), Ordering::SeqCst);
        f.tick(IE);
        unsafe { run_action(Action::Engine(false)) };
        assert!(crash(&f, 1.0).is_empty());
        drop(f);
        // Natives missing: the rest of the toggle still works.
        let f = Fake::new(ALL_CAPS & !CAP_ENGINE_RESTART);
        f.tick(IE);
        assert!(crash(&f, 0.3).is_empty());
        assert_eq!(f32::from_bits(ENGINE_H.load(Ordering::SeqCst)), 1.0);
    }

    #[test]
    fn leaving_and_changing_vehicle_follow_the_toggle_mechanism() {
        let f = Fake::new(ALL_CAPS);
        f.tick(IE);
        f.take();
        VEH.store(8, Ordering::SeqCst); // new vehicle: old one released, new one held
        f.tick(IE);
        let c = f.take();
        assert!(c.iter().any(|c| c.0 == NAT_SET_DISABLE_VEHICLE_ENGINE_FIRES && c.1[0] == 7 && c.1[2] == 0));
        assert!(c.iter().any(|c| c.0 == NAT_SET_DISABLE_VEHICLE_ENGINE_FIRES && c.1[0] == 8 && c.1[2] == 1));
        VEH.store(0, Ordering::SeqCst); // left the vehicle
        f.tick(IE);
        let c = f.take();
        assert!(c.iter().any(|c| c.0 == NAT_SET_DISABLE_VEHICLE_ENGINE_FIRES && c.1[0] == 8 && c.1[2] == 0));
    }

    #[test]
    fn shared_engine_fire_flag_survives_either_switch_off_order() {
        // Invincible Engine off first, No Vehicle Damage keeps the flag.
        let f = Fake::new(ALL_CAPS);
        f.tick(NVD | IE);
        f.take();
        f.tick(NVD);
        assert!(!fires(&f.take()).contains(&0), "flag cancelled while No Vehicle Damage is on");
        f.tick(0);
        assert_eq!(fires(&f.take()).last(), Some(&0));
        drop(f);
        // No Vehicle Damage off first, Invincible Engine keeps the flag.
        let f = Fake::new(ALL_CAPS);
        f.tick(NVD | IE);
        f.take();
        f.tick(IE);
        assert!(!fires(&f.take()).contains(&0), "flag cancelled while Invincible Engine is on");
        f.tick(0);
        assert_eq!(fires(&f.take()).last(), Some(&0));
        drop(f);
        // Both off in the same tick, and on in either order.
        let f = Fake::new(ALL_CAPS);
        f.tick(NVD);
        f.tick(NVD | IE);
        f.take();
        f.tick(0);
        assert_eq!(fires(&f.take()).last(), Some(&0));
    }

    #[test]
    fn fire_flag_sharing_decision() {
        let v = [7, 1];
        assert!(fires_kept(Some((Some(v), true)), v));
        assert!(!fires_kept(Some((Some(v), false)), v));
        assert!(!fires_kept(Some((Some([8, 1]), true)), v));
        assert!(!fires_kept(Some((None, true)), v));
        assert!(!fires_kept(None, v));
    }
}
