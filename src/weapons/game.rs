//! Game-side work for the Weapons tab.
//!
//! Natives go through ViceHook's nativeInit/nativePush64/nativeCall path on
//! the script fiber (same as player.rs). Weapon inventory operations use the
//! game's own functions (RVAs and calling conventions are facts from the ViceX
//! reference, GTA VI build 1.0.2.1); every RVA is validated by its prologue
//! bytes before it is ever called.
#[path = "finish.rs"]
mod finish;
#[path = "attachments.rs"]
pub mod attachments;


use super::data::{Category, WEAPONS};
use crate::log;
use std::{
    ffi::c_void,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicUsize, Ordering},
    },
};
use windows::{
    Win32::{
        Foundation::HMODULE,
        System::{LibraryLoader::*, Threading::GetCurrentProcess},
    },
    core::s,
};

// --- ViceHook native hashes (GTA VI build 1.0.2.1) ---
const NAT_PLAYER_PED_ID: u64 = 0x6471_F11F_F69D_8A77;
const NAT_IS_PED_SHOOTING: u64 = 0x32F8_0E5E_CB9E_97D7;
const NAT_GET_GAMEPLAY_CAM_COORD: u64 = 0xF467_A691_A6AC_DFDF;
const NAT_GET_GAMEPLAY_CAM_ROT: u64 = 0xA7D6_A859_FDAD_2D4A;
const NAT_START_SHAPE_TEST: u64 = 0x5CE1_AA79_C886_F927;
const NAT_GET_SHAPE_TEST_RESULT: u64 = 0xAEF7_04E2_1217_5383;
const NAT_ADD_EXPLOSION: u64 = 0x6256_DACF_8290_A709;
const NAT_SET_ENTITY_COORDS: u64 = 0xF9F5_FD94_F97B_C258;
const NAT_IS_PED_IN_ANY_VEHICLE: u64 = 0xE2DA_35F4_6685_4298;
const NAT_GET_VEHICLE_PED_IS_USING: u64 = 0xE5D1_5782_9F6B_52FE;
const NAT_IS_WEAPON_VALID: u64 = 0xA30C_CB4C_6C83_8EE9;
const NAT_GUID_AT_SLOT: u64 = 0xA71A_DD9A_96D6_1DDE;
const NAT_REMOVE_GUID: u64 = 0x6E7E_EB7A_AE3C_48EA;
const NAT_PLAYER_INDEX: u64 = 0x26A8_372B_B81C_7A4F;
const NAT_FREE_AIM: u64 = 0xF47C_F152_597E_83EE;
const NAT_TARGET: u64 = 0x6637_598F_5199_C222;
const NAT_IS_PED: u64 = 0xD225_B15A_307E_896E;
const NAT_IS_PLAYER: u64 = 0x7393_4974_EDAC_B3CB;
const NAT_GET_HEALTH: u64 = 0x158C_3F08_7DC9_7878;
const NAT_SET_HEALTH: u64 = 0x7420_54EA_53D8_9812;
const NAT_OBJECT_TINT_GET: u64 = 0x0474_5BDC_452B_1AF1;
const NAT_OBJECT_TINT_SET: u64 = 0xACDB_2FCC_68E2_5FFA;
const NAT_PED_NEARBY_PEDS: u64 = 0x8173_B594_DC07_0A03;
const NAT_DAMAGED_BY_ENTITY: u64 = 0xEEBC_5379_8491_8413;
const NAT_CLEAR_LAST_DAMAGE: u64 = 0xB231_F044_E653_82;
const NAT_MAKE_PED_DROP_WEAPON: u64 = 0x1AFD_2C98_310B_39A2;
const NAT_REMOVE_ALL_PED_AMMO: u64 = 0x1434_4DEB_E47C_3F21;

type NativeInitFn = unsafe extern "C-unwind" fn(u64);
type NativePush64Fn = unsafe extern "C-unwind" fn(u64);
type NativeCallFn = unsafe extern "C-unwind" fn() -> *mut u64;
type NativeExistsFn = unsafe extern "C-unwind" fn(u64) -> u8;

static NAT_INIT: AtomicUsize = AtomicUsize::new(0);
static NAT_PUSH: AtomicUsize = AtomicUsize::new(0);
static NAT_CALL: AtomicUsize = AtomicUsize::new(0);
static NAT_EXISTS: AtomicUsize = AtomicUsize::new(0);

static NATIVES_PROBED: AtomicBool = AtomicBool::new(false);
static CAP_IS_SHOOTING: AtomicBool = AtomicBool::new(false);
static CAP_CAM: AtomicBool = AtomicBool::new(false);
static CAP_SHAPE: AtomicBool = AtomicBool::new(false);
static CAP_EXPLODE_NAT: AtomicBool = AtomicBool::new(false);
static CAP_SET_COORDS: AtomicBool = AtomicBool::new(false);
static CAP_CAR: AtomicBool = AtomicBool::new(false);
static CAP_PLAYER_NAT: AtomicBool = AtomicBool::new(false);
static CAP_WEAPON_VALID_NAT: AtomicBool = AtomicBool::new(false);
static CAP_TINT_GET: AtomicBool = AtomicBool::new(false);
static CAP_TINT_SET: AtomicBool = AtomicBool::new(false);
static CAP_DROP_WEAPON: AtomicBool = AtomicBool::new(false);
static CAP_HIT_SCAN: AtomicBool = AtomicBool::new(false);
static CAP_CLEAR_DAMAGE: AtomicBool = AtomicBool::new(false);
static SHOT_NATIVE_AVAILABLE: AtomicBool = AtomicBool::new(false);
static CURRENT_HASH: AtomicU32 = AtomicU32::new(0);

// --- Direct game functions (GTA VI build 1.0.2.1 RVAs, prologue checked) ---
const RVA_LOCAL_PLAYER_PED: usize = 0x0AB5_6E38;
const RVA_PED_INVENTORY: usize = 0x50AB_0D0;
// The inventory getter used by the game's own weapon removal functions
// (_REMOVE_ALL_PED_AMMO, RemoveAllWeapons). Same wrapper shape as 0x50AB0D0.
const RVA_INVENTORY_GAME: usize = 0x4DD_470;
const RVA_ADD_WEAPON: usize = 0x2EE_4C60;
const RVA_ADD_WEAPON_AMMO: usize = 0x2EE_4FF0;
const RVA_REMOVE_CATEGORY: usize = 0x2ED_7180;
const RVA_SET_PED_INFINITE_AMMO: usize = 0x1DB_4130;
const RVA_SET_PED_INFINITE_CLIP: usize = 0x2EE_5150;
const RVA_SET_WEAPON_INFINITE: usize = 0x101_8080;
const RVA_WEAPON_MANAGER: usize = 0x51C_ADA0;
const RVA_CURRENT_WEAPON: usize = 0x509_75B0;
const RVA_WEAPON_FROM_SLOT: usize = 0x6C1_1E0;
const RVA_SET_AMMO_IN_CLIP: usize = 0xDFA_360;
const RVA_PED_AMMO: usize = 0x4EDB_7B0;
const RVA_EQUIP_WEAPON: usize = 0x4AA_2E50;

const PROLOGUE_PED_INVENTORY: [u8; 16] = [
    0x48, 0x83, 0xEC, 0x28, 0xE8, 0x17, 0x00, 0x00, 0x00, 0x48, 0x85, 0xC0, 0x74, 0x09, 0x48, 0x8B,
];
const PROLOGUE_ADD_WEAPON: [u8; 16] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0xD8,
];
const PROLOGUE_ADD_WEAPON_AMMO: [u8; 16] = [
    0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x38, 0x48, 0x89, 0xCB, 0x44, 0x89, 0xC1, 0x4C,
];
const PROLOGUE_REMOVE_CATEGORY: [u8; 16] = [
    0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x58, 0x48, 0x89, 0xD6, 0x44,
];
const PROLOGUE_SET_PED_INFINITE_AMMO: [u8; 16] = [
    0x8A, 0x81, 0xBD, 0x02, 0x00, 0x00, 0xF6, 0xD2, 0xC0, 0xE2, 0x04, 0x80, 0xCA, 0x0F, 0x0F, 0xB6,
];
const PROLOGUE_SET_PED_INFINITE_CLIP: [u8; 16] = [
    0x8A, 0x81, 0xBE, 0x02, 0x00, 0x00, 0x24, 0xFE, 0x08, 0xD0, 0x88, 0x81, 0xBE, 0x02, 0x00, 0x00,
];
const PROLOGUE_SET_WEAPON_INFINITE: [u8; 16] = [
    0x56, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x8B, 0x81, 0x48, 0x03, 0x00, 0x00, 0x48, 0x85, 0xC0,
];
const PROLOGUE_WEAPON_MANAGER: [u8; 16] = [
    0x89, 0xC8, 0x25, 0x00, 0x00, 0x3E, 0x00, 0x3D, 0x00, 0x00, 0x06, 0x00, 0x75, 0x23, 0x81, 0xE1,
];
const PROLOGUE_CURRENT_WEAPON: [u8; 16] = [
    0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x89, 0xCE, 0xE8, 0xC2, 0x00, 0x00, 0x00, 0x48, 0x85,
];
const PROLOGUE_WEAPON_FROM_SLOT: [u8; 16] = [
    0x48, 0x83, 0xEC, 0x28, 0x48, 0x8B, 0x11, 0x48, 0x85, 0xD2, 0x74, 0x1D, 0x48, 0x83, 0xE9, 0x80,
];
const PROLOGUE_SET_AMMO_IN_CLIP: [u8; 16] = [
    0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x28, 0xF6, 0x81, 0xCB, 0x11,
];
const PROLOGUE_PED_AMMO: [u8; 16] = [
    0x89, 0xC8, 0x25, 0x00, 0x00, 0x3E, 0x00, 0x3D, 0x00, 0x00, 0x06, 0x00, 0x75, 0x3A, 0x81, 0xE1,
];
const PROLOGUE_EQUIP_WEAPON: [u8; 16] = [
    0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x85, 0xC9, 0x0F,
];

static FN_PED_INVENTORY: AtomicUsize = AtomicUsize::new(0);
static FN_INVENTORY_GAME: AtomicUsize = AtomicUsize::new(0);
static FN_ADD_WEAPON: AtomicUsize = AtomicUsize::new(0);
static FN_ADD_WEAPON_AMMO: AtomicUsize = AtomicUsize::new(0);
static FN_REMOVE_CATEGORY: AtomicUsize = AtomicUsize::new(0);
static FN_SET_PED_INFINITE_AMMO: AtomicUsize = AtomicUsize::new(0);
static FN_SET_PED_INFINITE_CLIP: AtomicUsize = AtomicUsize::new(0);
static FN_SET_WEAPON_INFINITE: AtomicUsize = AtomicUsize::new(0);
static FN_WEAPON_MANAGER: AtomicUsize = AtomicUsize::new(0);
static FN_CURRENT_WEAPON: AtomicUsize = AtomicUsize::new(0);
static FN_WEAPON_FROM_SLOT: AtomicUsize = AtomicUsize::new(0);
static FN_SET_AMMO_IN_CLIP: AtomicUsize = AtomicUsize::new(0);
static FN_PED_AMMO: AtomicUsize = AtomicUsize::new(0);
static FN_EQUIP_WEAPON: AtomicUsize = AtomicUsize::new(0);
static IMAGE_SIZE: AtomicUsize = AtomicUsize::new(0);
static IMAGE_BASE: AtomicUsize = AtomicUsize::new(0);

// Offsets and reasons (GTA VI build 1.0.2.1, facts from the ViceX reference).
const OFF_ENTITY_ID: usize = 0x9C;
const OFF_INVENTORY_WEAPONS: usize = 0x190;
const OFF_WEAPON_MANAGER_CURRENT: usize = 0x1410;
const OFF_MANAGER_SLOTS: usize = 0x1488;
const OFF_MANAGER_SLOT_COUNT: usize = 0x1490;
const OFF_WEAPON_ITEM: usize = 0x28;
const OFF_ITEM_HASH: usize = 0x20;
const OFF_WEAPON_CLIP_MAX: usize = 0x11A0;
const OFF_WEAPON_SHOT_NEXT: usize = 0x310;
const OFF_PED_AMMO_BITS: usize = 0x15D4;
const REASON_GIVE_LOADOUT: u32 = 0x0665_32DD;
const REASON_WEAPON_ADD: u32 = 0xE519_1663;
const REASON_ADD_ITEM: u32 = 0xBC94_03C8;
const CATEGORY_WEAPON: u32 = 0x26A8_A803;
const CATEGORY_WEAPON2: u32 = 0x4DD3_07D3;
const SLOT_DEFAULT: u32 = 0xA121_2100;

pub const F_GIVE: u32 = 1 << 0;
pub const F_INFINITE: u32 = 1 << 1;
pub const F_NORELOAD: u32 = 1 << 2;
pub const F_DAMAGE: u32 = 1 << 3;
pub const F_REFILL: u32 = 1 << 4;
pub const F_CLEAR: u32 = 1 << 5;
pub const F_ROUNDS: u32 = 1 << 6;
pub const F_WARP: u32 = 1 << 7;
pub const F_VALIDATE: u32 = 1 << 8;
pub const F_TINT: u32 = 1 << 9;
pub const F_DROP: u32 = 1 << 10;
pub const F_ANYWHERE: u32 = 1 << 11;
static FLAGS: AtomicU32 = AtomicU32::new(0);

pub fn flags() -> u32 {
    FLAGS.load(Ordering::Acquire)
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn ReadProcessMemory(
        process: *mut c_void,
        base_address: *const c_void,
        buffer: *mut c_void,
        size: usize,
        bytes_read: *mut usize,
    ) -> i32;
}

unsafe fn safe_read_bytes(addr: usize, buf: &mut [u8]) -> bool {
    if addr < 0x10000 || addr.checked_add(buf.len()).is_none() {
        return false;
    }
    let mut read = 0usize;
    ReadProcessMemory(
        GetCurrentProcess().0,
        addr as *const c_void,
        buf.as_mut_ptr().cast(),
        buf.len(),
        &mut read,
    ) != 0
        && read == buf.len()
}

unsafe fn read_u32(addr: usize) -> Option<u32> {
    let mut b = [0u8; 4];
    if safe_read_bytes(addr, &mut b) {
        Some(u32::from_le_bytes(b))
    } else {
        None
    }
}

unsafe fn read_u16(addr: usize) -> Option<u16> {
    let mut b = [0u8; 2];
    if safe_read_bytes(addr, &mut b) {
        Some(u16::from_le_bytes(b))
    } else {
        None
    }
}

unsafe fn read_i32(addr: usize) -> Option<i32> {
    read_u32(addr).map(|v| v as i32)
}

unsafe fn read_f32(addr: usize) -> Option<f32> {
    read_u32(addr).map(f32::from_bits)
}

unsafe fn read_ptr(addr: usize) -> Option<usize> {
    let mut b = [0u8; 8];
    if safe_read_bytes(addr, &mut b) {
        Some(u64::from_le_bytes(b) as usize)
    } else {
        None
    }
}

unsafe fn write_u32(addr: usize, v: u32) {
    if read_u32(addr).is_some() {
        core::ptr::write_volatile(addr as *mut u32, v);
    }
}

fn plausible_ptr(p: usize) -> bool {
    p >= 0x10000 && ((p - 0x10000) >> 16) < 0x7FFF_FFFF && (p & 3) == 0
}

unsafe fn check_prologue(base: usize, image_size: usize, rva: usize, expected: &[u8; 16]) -> usize {
    if rva + expected.len() > image_size {
        return 0;
    }
    let Some(addr) = base.checked_add(rva) else {
        return 0;
    };
    let mut got = [0u8; 16];
    if safe_read_bytes(addr, &mut got) && &got == expected {
        addr
    } else {
        0
    }
}

unsafe fn native_exists(hash: u64) -> bool {
    let f = NAT_EXISTS.load(Ordering::Acquire);
    if f == 0 {
        return false;
    }
    let exists: NativeExistsFn = core::mem::transmute(f);
    exists(hash) != 0
}

unsafe fn probe_natives() {
    if NATIVES_PROBED.swap(true, Ordering::AcqRel) {
        return;
    }
    if NAT_INIT.load(Ordering::Acquire) == 0
        || NAT_PUSH.load(Ordering::Acquire) == 0
        || NAT_CALL.load(Ordering::Acquire) == 0
        || NAT_EXISTS.load(Ordering::Acquire) == 0
    {
        return;
    }
    let player = native_exists(NAT_PLAYER_PED_ID);
    let shooting = native_exists(NAT_IS_PED_SHOOTING);
    let cam_c = native_exists(NAT_GET_GAMEPLAY_CAM_COORD);
    let cam_r = native_exists(NAT_GET_GAMEPLAY_CAM_ROT);
    let start = native_exists(NAT_START_SHAPE_TEST);
    let result = native_exists(NAT_GET_SHAPE_TEST_RESULT);
    CAP_PLAYER_NAT.store(player, Ordering::Release);
    SHOT_NATIVE_AVAILABLE.store(shooting, Ordering::Release);
    CAP_IS_SHOOTING.store(shooting, Ordering::Release);
    CAP_CAM.store(cam_c && cam_r, Ordering::Release);
    CAP_SHAPE.store(start && result, Ordering::Release);
    CAP_EXPLODE_NAT.store(native_exists(NAT_ADD_EXPLOSION), Ordering::Release);
    CAP_SET_COORDS.store(native_exists(NAT_SET_ENTITY_COORDS), Ordering::Release);
    let car = native_exists(NAT_IS_PED_IN_ANY_VEHICLE) && native_exists(NAT_GET_VEHICLE_PED_IS_USING);
    CAP_CAR.store(car, Ordering::Release);
    CAP_WEAPON_VALID_NAT.store(native_exists(NAT_IS_WEAPON_VALID), Ordering::Release);
    CAP_TINT_GET.store(native_exists(NAT_OBJECT_TINT_GET), Ordering::Release);
    CAP_TINT_SET.store(native_exists(NAT_OBJECT_TINT_SET), Ordering::Release);
    CAP_DROP_WEAPON.store(native_exists(NAT_MAKE_PED_DROP_WEAPON), Ordering::Release);
    CAP_HIT_SCAN.store(
        native_exists(NAT_PED_NEARBY_PEDS) && native_exists(NAT_DAMAGED_BY_ENTITY),
        Ordering::Release,
    );
    CAP_CLEAR_DAMAGE.store(native_exists(NAT_CLEAR_LAST_DAMAGE), Ordering::Release);
}

/// Validates prologues and probed natives once when ViceHook attaches.
pub unsafe fn init(vh: HMODULE, base: usize, image_size: usize) {
    IMAGE_SIZE.store(image_size, Ordering::Release);
    IMAGE_BASE.store(base, Ordering::Release);
    let init_fn = GetProcAddress(vh, s!("nativeInit")).map(|f| f as usize).unwrap_or(0);
    let push_fn = GetProcAddress(vh, s!("nativePush64")).map(|f| f as usize).unwrap_or(0);
    let call_fn = GetProcAddress(vh, s!("nativeCall")).map(|f| f as usize).unwrap_or(0);
    let exists_fn = GetProcAddress(vh, s!("nativeExists")).map(|f| f as usize).unwrap_or(0);
    if init_fn != 0 && push_fn != 0 && call_fn != 0 {
        NAT_INIT.store(init_fn, Ordering::Release);
        NAT_PUSH.store(push_fn, Ordering::Release);
        NAT_CALL.store(call_fn, Ordering::Release);
        NAT_EXISTS.store(exists_fn, Ordering::Release);
        probe_natives();
    }

    let ped_inventory = check_prologue(base, image_size, RVA_PED_INVENTORY, &PROLOGUE_PED_INVENTORY);
    let inventory_game = check_prologue(base, image_size, RVA_INVENTORY_GAME, &PROLOGUE_PED_INVENTORY);
    let add_weapon = check_prologue(base, image_size, RVA_ADD_WEAPON, &PROLOGUE_ADD_WEAPON);
    let add_weapon_ammo = check_prologue(base, image_size, RVA_ADD_WEAPON_AMMO, &PROLOGUE_ADD_WEAPON_AMMO);
    let remove_category = check_prologue(base, image_size, RVA_REMOVE_CATEGORY, &PROLOGUE_REMOVE_CATEGORY);
    let set_inf_ammo = check_prologue(base, image_size, RVA_SET_PED_INFINITE_AMMO, &PROLOGUE_SET_PED_INFINITE_AMMO);
    let set_inf_clip = check_prologue(base, image_size, RVA_SET_PED_INFINITE_CLIP, &PROLOGUE_SET_PED_INFINITE_CLIP);
    let set_weapon_inf = check_prologue(base, image_size, RVA_SET_WEAPON_INFINITE, &PROLOGUE_SET_WEAPON_INFINITE);
    let weapon_manager = check_prologue(base, image_size, RVA_WEAPON_MANAGER, &PROLOGUE_WEAPON_MANAGER);
    let current_weapon = check_prologue(base, image_size, RVA_CURRENT_WEAPON, &PROLOGUE_CURRENT_WEAPON);
    let weapon_from_slot = check_prologue(base, image_size, RVA_WEAPON_FROM_SLOT, &PROLOGUE_WEAPON_FROM_SLOT);
    let set_ammo_in_clip = check_prologue(base, image_size, RVA_SET_AMMO_IN_CLIP, &PROLOGUE_SET_AMMO_IN_CLIP);
    let ped_ammo = check_prologue(base, image_size, RVA_PED_AMMO, &PROLOGUE_PED_AMMO);
    let equip_weapon = check_prologue(base, image_size, RVA_EQUIP_WEAPON, &PROLOGUE_EQUIP_WEAPON);

    FN_PED_INVENTORY.store(ped_inventory, Ordering::Release);
    FN_INVENTORY_GAME.store(inventory_game, Ordering::Release);
    FN_ADD_WEAPON.store(add_weapon, Ordering::Release);
    FN_ADD_WEAPON_AMMO.store(add_weapon_ammo, Ordering::Release);
    FN_REMOVE_CATEGORY.store(remove_category, Ordering::Release);
    FN_SET_PED_INFINITE_AMMO.store(set_inf_ammo, Ordering::Release);
    FN_SET_PED_INFINITE_CLIP.store(set_inf_clip, Ordering::Release);
    FN_SET_WEAPON_INFINITE.store(set_weapon_inf, Ordering::Release);
    FN_WEAPON_MANAGER.store(weapon_manager, Ordering::Release);
    FN_CURRENT_WEAPON.store(current_weapon, Ordering::Release);
    FN_WEAPON_FROM_SLOT.store(weapon_from_slot, Ordering::Release);
    FN_SET_AMMO_IN_CLIP.store(set_ammo_in_clip, Ordering::Release);
    FN_PED_AMMO.store(ped_ammo, Ordering::Release);
    FN_EQUIP_WEAPON.store(equip_weapon, Ordering::Release);

    let local_ped_ok = RVA_LOCAL_PLAYER_PED + 8 <= image_size;
    let give = local_ped_ok
        && ped_inventory != 0
        && add_weapon != 0
        && add_weapon_ammo != 0
        && equip_weapon != 0;
    let infinite = (ped_inventory != 0 && set_inf_ammo != 0)
        || (weapon_manager != 0 && current_weapon != 0 && set_weapon_inf != 0);
    let noreload = (ped_inventory != 0 && set_inf_clip != 0) || ped_ammo != 0;
    let refill = weapon_manager != 0
        && current_weapon != 0
        && (set_ammo_in_clip != 0 || (ped_inventory != 0 && add_weapon_ammo != 0));
    let clear_native = native_exists(NAT_GUID_AT_SLOT) && native_exists(NAT_REMOVE_GUID);
    let clear = local_ped_ok && ped_inventory != 0 && remove_category != 0
        && weapon_manager != 0 && current_weapon != 0 && weapon_from_slot != 0;
    let shot_timing = weapon_manager != 0 && current_weapon != 0;
    let detect = SHOT_NATIVE_AVAILABLE.load(Ordering::Acquire) || shot_timing;
    let aim = CAP_CAM.load(Ordering::Acquire) && CAP_SHAPE.load(Ordering::Acquire);
    let shots = detect && aim && CAP_PLAYER_NAT.load(Ordering::Acquire);
    let native_aim = native_exists(NAT_PLAYER_INDEX)
        && (native_exists(NAT_FREE_AIM) || native_exists(NAT_TARGET));
    let damage_natives = [NAT_IS_PED, NAT_IS_PLAYER, NAT_GET_HEALTH, NAT_SET_HEALTH]
        .into_iter()
        .all(|hash| native_exists(hash));
    let hit_scan = CAP_HIT_SCAN.load(Ordering::Acquire) && damage_natives;
    let damage = CAP_PLAYER_NAT.load(Ordering::Acquire)
        && damage_natives
        && (hit_scan || (detect && (aim || native_aim)));
    let rounds = shots && CAP_EXPLODE_NAT.load(Ordering::Acquire);
    let warp = shots && CAP_SET_COORDS.load(Ordering::Acquire);
    let validate = CAP_WEAPON_VALID_NAT.load(Ordering::Acquire);
    let player_ok = CAP_PLAYER_NAT.load(Ordering::Acquire);
    let tint = player_ok && validate
        && shot_timing && finish::supported(base, image_size)
        && CAP_TINT_GET.load(Ordering::Acquire)
        && CAP_TINT_SET.load(Ordering::Acquire);
    let drop = player_ok && CAP_DROP_WEAPON.load(Ordering::Acquire);
    anywhere::init(base, image_size);
    let anywhere = player_ok && anywhere::supported();

    let mut flags = 0;
    if give { flags |= F_GIVE; }
    if infinite { flags |= F_INFINITE; }
    if noreload { flags |= F_NORELOAD; }
    if damage { flags |= F_DAMAGE; }
    if refill { flags |= F_REFILL; }
    if clear { flags |= F_CLEAR; }
    if rounds { flags |= F_ROUNDS; }
    if warp { flags |= F_WARP; }
    if validate { flags |= F_VALIDATE; }
    if tint { flags |= F_TINT; }
    if drop { flags |= F_DROP; }
    if anywhere { flags |= F_ANYWHERE; }
    FLAGS.store(flags, Ordering::Release);

    crate::weapons::preview3d::init(vh, base, image_size);
    log(format!(
        "weapons: init flags=0x{flags:x} give={} infinite={} noreload={} damage={} (aim_native={} free_aim={} target={}) refill={} clear={} (native={} direct={}) rounds={} warp={} validate={} tint={} drop={} anywhere={}",
        u8::from(give),
        u8::from(infinite),
        u8::from(noreload),
        u8::from(damage),
        u8::from(native_aim),
        u8::from(native_exists(NAT_FREE_AIM)),
        u8::from(native_exists(NAT_TARGET)),
        u8::from(refill),
        u8::from(clear),
        u8::from(clear_native),
        u8::from(clear),
        u8::from(rounds),
        u8::from(warp),
        u8::from(validate),
        u8::from(tint),
        u8::from(drop),
        u8::from(anywhere),
    ));
}

// --- Shared UI <-> fiber state ---

static ENDLESS: AtomicBool = AtomicBool::new(false);
static NO_RELOAD: AtomicBool = AtomicBool::new(false);
static EXPLOSIVE: AtomicBool = AtomicBool::new(false);
static INCENDIARY: AtomicBool = AtomicBool::new(false);
static WARP: AtomicBool = AtomicBool::new(false);
static ONE_SHOT: AtomicBool = AtomicBool::new(false);
static EQUIP_REQ: AtomicU32 = AtomicU32::new(0);
const REQ_REFILL: u32 = 1;
const REQ_CLEAR: u32 = 2;
const REQ_DROP: u32 = 4;
static REQ_BITS: AtomicU32 = AtomicU32::new(0);
static TINT_REQ: AtomicI32 = AtomicI32::new(-1);
static VALID_MASK: [AtomicU64; 8] = [
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
];
static TABLE_CHECKED: AtomicBool = AtomicBool::new(false);
static TABLE_REV: AtomicU32 = AtomicU32::new(0);
static TICK_COUNT: AtomicU32 = AtomicU32::new(0);

pub fn table_rev() -> u32 {
    TABLE_REV.load(Ordering::Acquire)
}

pub fn set_endless(on: bool) {
    ENDLESS.store(on, Ordering::Release);
}
pub fn set_no_reload(on: bool) {
    NO_RELOAD.store(on, Ordering::Release);
}
pub fn set_explosive(on: bool) {
    if EXPLOSIVE.swap(on, Ordering::AcqRel) != on {
        log(format!("weapons: action=explosive path=shot result=enabled:{on}"));
    }
}
pub fn set_incendiary(on: bool) {
    if INCENDIARY.swap(on, Ordering::AcqRel) != on {
        log(format!("weapons: action=incendiary path=shot result=enabled:{on}"));
    }
}
pub fn set_warp(on: bool) {
    if WARP.swap(on, Ordering::AcqRel) != on {
        log(format!("weapons: action=warp path=shot result=enabled:{on}"));
    }
}
pub fn set_one_shot(on: bool) {
    if ONE_SHOT.swap(on, Ordering::AcqRel) != on {
        log(format!("weapons: action=one_shot path=hit_scan result=enabled:{on}"));
    }
}

#[path = "anywhere.rs"]
mod anywhere;
pub use anywhere::set_anywhere;

/// Restores runtime code patches on DLL unload (called from DllMain detach).
/// Safe and idempotent: only applied patches are restored, and a second call
/// (or a call when the toggle was never enabled) does nothing.
pub fn shutdown() {
    unsafe {
        anywhere::shutdown();
    }
}

pub fn request_equip(hash: u32) {
    attachments::build::cancel();
    EQUIP_REQ.store(hash, Ordering::Release);
}
pub fn request_refill() {
    REQ_BITS.fetch_or(REQ_REFILL, Ordering::AcqRel);
}
pub fn request_clear() {
    attachments::build::cancel();
    REQ_BITS.fetch_or(REQ_CLEAR, Ordering::AcqRel);
}
pub fn request_drop() {
    attachments::build::cancel();
    REQ_BITS.fetch_or(REQ_DROP, Ordering::AcqRel);
}
pub fn request_tint(index: i32) {
    TINT_REQ.store(index.clamp(0, 7), Ordering::Release);
}

pub fn current_weapon_hash() -> u32 {
    CURRENT_HASH.load(Ordering::Acquire)
}

pub fn current_finish_mask() -> u16 {
    crate::weapons::finish_meta::finish_mask(current_weapon_hash())
}

pub fn weapon_valid(idx: usize) -> bool {
    if idx >= WEAPONS.len() {
        return false;
    }
    if !TABLE_CHECKED.load(Ordering::Acquire) {
        return false;
    }
    VALID_MASK
        .get(idx / 64)
        .map(|w| w.load(Ordering::Acquire) & (1u64 << (idx % 64)) != 0)
        .unwrap_or(false)
}

// --- Fiber helpers ---

unsafe fn call_native4(hash: u64, args: &[u64]) -> Option<[u64; 4]> {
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
    for &arg in args {
        push_fn(arg);
    }
    let ret = call_fn();
    if ret.is_null() {
        return None;
    }
    Some([*ret, *ret.add(1), *ret.add(2), *ret.add(3)])
}

unsafe fn local_ped(base: usize) -> Option<(usize, u32)> {
    let image_size = IMAGE_SIZE.load(Ordering::Acquire);
    if RVA_LOCAL_PLAYER_PED + 8 > image_size {
        return None;
    }
    let ped = read_ptr(base.wrapping_add(RVA_LOCAL_PLAYER_PED))?;
    if !plausible_ptr(ped) || ped < 0x10000 {
        return None;
    }
    let id = read_u32(ped.wrapping_add(OFF_ENTITY_ID))?;
    if id == 0 || (id & 0x1FFFF) == 0x1FFFF {
        return None;
    }
    Some((ped, id))
}

unsafe fn current_weapon(id: u32) -> usize {
    let mgr_addr = FN_WEAPON_MANAGER.load(Ordering::Acquire);
    let cur_addr = FN_CURRENT_WEAPON.load(Ordering::Acquire);
    if mgr_addr == 0 || cur_addr == 0 || id == 0 {
        return 0;
    }
    let manager_fn: unsafe extern "C-unwind" fn(u32) -> usize = core::mem::transmute(mgr_addr);
    let manager = manager_fn(id);
    if !plausible_ptr(manager) {
        return 0;
    }
    let current_fn: unsafe extern "C-unwind" fn(usize, u32) -> usize = core::mem::transmute(cur_addr);
    let weapon = current_fn(manager.wrapping_add(OFF_WEAPON_MANAGER_CURRENT), 0);
    if plausible_ptr(weapon) { weapon } else { 0 }
}

/// The weapons the player carries: current weapon first, then manager slots.
unsafe fn carried_weapons(id: u32, out: &mut [usize; 33]) -> Option<usize> {
    for slot in out.iter_mut() {
        *slot = 0;
    }
    let mgr_addr = FN_WEAPON_MANAGER.load(Ordering::Acquire);
    let cur_addr = FN_CURRENT_WEAPON.load(Ordering::Acquire);
    if mgr_addr == 0 || cur_addr == 0 || id == 0 {
        return None;
    }
    let manager_fn: unsafe extern "C-unwind" fn(u32) -> usize = core::mem::transmute(mgr_addr);
    let manager = manager_fn(id);
    if !plausible_ptr(manager) {
        return None;
    }
    let current_fn: unsafe extern "C-unwind" fn(usize, u32) -> usize = core::mem::transmute(cur_addr);
    let current = current_fn(manager.wrapping_add(OFF_WEAPON_MANAGER_CURRENT), 0);
    let mut n = 0usize;
    if plausible_ptr(current) {
        out[0] = current;
        n = 1;
    }
    let from_slot_addr = FN_WEAPON_FROM_SLOT.load(Ordering::Acquire);
    if from_slot_addr == 0 {
        return Some(n);
    }
    let Some(array) = read_ptr(manager.wrapping_add(OFF_MANAGER_SLOTS)) else { return None };
    let Some(count) = read_u16(manager.wrapping_add(OFF_MANAGER_SLOT_COUNT)) else { return None };
    if count == 0 { return Some(n); }
    if !plausible_ptr(array) {
        return None;
    }
    let from_slot: unsafe extern "C-unwind" fn(usize) -> usize = core::mem::transmute(from_slot_addr);
    let count = count.min(32) as usize;
    for i in 0..count {
        if n >= out.len() {
            break;
        }
        let slot = read_ptr(array.wrapping_add(i * 8))?;
        if slot == 0 { continue; }
        if !plausible_ptr(slot) || read_ptr(slot).is_none() { return None; }
        let weapon = from_slot(slot);
        if plausible_ptr(weapon) && !out[..n].contains(&weapon) {
            out[n] = weapon;
            n += 1;
        }
    }
    Some(n)
}

#[inline]
fn bits_of(f: f32) -> u64 {
    f.to_bits() as u64
}

#[inline]
fn pack_xy(x: f32, y: f32) -> u64 {
    bits_of(x) | (bits_of(y) << 32)
}

#[inline]
fn as_float(slot: u64, half: u32) -> f32 {
    let bits = if half == 0 { slot as u32 } else { (slot >> 32) as u32 };
    f32::from_bits(bits)
}

unsafe fn equip_now(base: usize, hash: u32, preset: bool) -> Option<bool> {
    if hash == 0 || flags() & F_GIVE == 0 {
        log(format!("weapons: action=equip hash=0x{hash:08X} result=unavailable flags=0x{:x}", flags()));
        return Some(false);
    }
    let Some((ped, id)) = local_ped(base) else {
        log(format!("weapons: action=equip hash=0x{hash:08X} result=no_player_ped"));
        return Some(false);
    };
    let inv_addr = FN_PED_INVENTORY.load(Ordering::Acquire);
    let inv_fn: unsafe extern "C-unwind" fn(u32) -> usize = core::mem::transmute(inv_addr);
    let inventory = inv_fn(id);
    if !plausible_ptr(inventory) {
        // The player may still be loading; keep the request for the next tick.
        return None;
    }
    let add_addr = FN_ADD_WEAPON.load(Ordering::Acquire);
    let add_ammo_addr = FN_ADD_WEAPON_AMMO.load(Ordering::Acquire);
    let equip_addr = FN_EQUIP_WEAPON.load(Ordering::Acquire);
    let add_fn: unsafe extern "C-unwind" fn(usize, *mut u32, *const u8, *mut u8) =
        core::mem::transmute(add_addr);
    let add_ammo: unsafe extern "C-unwind" fn(usize, *mut u32, u32, i64, u32) =
        core::mem::transmute(add_ammo_addr);
    let equip_fn: unsafe extern "C-unwind" fn(usize, u32, u8, i32, u8, u8, u32) =
        core::mem::transmute(equip_addr);

    // The inventory's own id, from its second virtual function (optional: the
    // game also accepts the weapon with target 0).
    let base = base;
    let mut inventory_id = 0u32;
    if let Some(vtable) = read_ptr(inventory)
        && plausible_ptr(vtable)
        && let Some(id_fn) = read_ptr(vtable.wrapping_add(8))
        && id_fn > base
        && id_fn < base.wrapping_add(IMAGE_SIZE.load(Ordering::Acquire))
    {
        let id_fn: unsafe extern "C-unwind" fn(usize) -> u32 = core::mem::transmute(id_fn);
        inventory_id = id_fn(inventory);
    }
    // Avoid trying to add a duplicate, even if it is in a holstered slot.
    let mut carried = [0; 33];
    let owned = preset && carried_weapons(id, &mut carried).is_some_and(|n| {
        carried[..n].iter().any(|&p| read_u32(p + 0x10) == Some(hash))
    });
    let mut added = owned;
    let tries: [(usize, u32, u8); 5] = [
        (0x64, inventory_id, 0),
        (0x64, 0, 0),
        (0x64, inventory_id, 1),
        (0x64, 0, 1),
        (0x60, inventory_id, 0),
    ];
    for (hash_at, target, bypass) in tries {
        if added { break; }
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
        add_fn(
            inventory.wrapping_add(OFF_INVENTORY_WEAPONS),
            &mut done,
            desc.as_ptr(),
            callback.as_mut_ptr(),
        );
        if done != 0 {
            added = true;
            break;
        }
    }
    if !added {
        log(format!(
            "weapons: action=equip hash=0x{hash:08X} result=refused path=AddWeapon ped=0x{ped:x} id=0x{id:x} inv=0x{inventory:x}"
        ));
        return Some(false);
    }
    let takes_ammo = WEAPONS
        .iter()
        .find(|w| w.hash == hash)
        .map(|w| w.category != Category::Melee)
        .unwrap_or(true);
    let mut ammo_done = 0u32;
    let mut amount: i64 = 0;
    if takes_ammo {
        amount = 999;
        add_ammo(
            inventory.wrapping_add(OFF_INVENTORY_WEAPONS),
            &mut ammo_done,
            hash,
            amount,
            REASON_GIVE_LOADOUT,
        );
    }
    equip_fn(ped, hash, 1, 0, 1, 1, 0);
    if !preset { attachments::queue_auto(hash); }
    let result = if owned { "equip_existing" } else { "added" };
    log(format!(
        "weapons: action=equip hash=0x{hash:08X} result={result} path=AddWeapon+AddWeaponAmmo+EquipWeapon ped=0x{ped:x} id=0x{id:x} inv=0x{inventory:x} ammo={amount} ammo_done={ammo_done}"
    ));
    Some(true)
}

// Shared by Refill and verified presets. Re-read capacity after magazine swaps.
unsafe fn fill_clip(weapon: usize) -> bool {
    let clip_addr = FN_SET_AMMO_IN_CLIP.load(Ordering::Acquire);
    if flags() & F_REFILL != 0 && clip_addr != 0 && plausible_ptr(weapon)
        && let Some(most) = read_i32(weapon.wrapping_add(OFF_WEAPON_CLIP_MAX))
        && most > 0 && most <= 2000
    {
        let f: unsafe extern "C-unwind" fn(usize, i32, i32) = core::mem::transmute(clip_addr);
        f(weapon, most, -1);
        return true;
    }
    false
}

unsafe fn refill_now(base: usize) {
    if flags() & F_REFILL == 0 {
        return;
    }
    let Some((_ped, id)) = local_ped(base) else { return };
    let mut weapons = [0usize; 33];
    let n = carried_weapons(id, &mut weapons).unwrap_or(0);
    let inv_addr = FN_PED_INVENTORY.load(Ordering::Acquire);
    let inventory = if inv_addr != 0 {
        let f: unsafe extern "C-unwind" fn(u32) -> usize = core::mem::transmute(inv_addr);
        let inv = f(id);
        if plausible_ptr(inv) { inv } else { 0 }
    } else {
        0
    };
    let ammo_addr = FN_ADD_WEAPON_AMMO.load(Ordering::Acquire);
    let mut clip_filled = 0usize;
    let mut ammo_added = 0usize;
    for &weapon in &weapons[..n] {
        if fill_clip(weapon) { clip_filled += 1; }
        if inventory != 0 && ammo_addr != 0 {
            let item = read_ptr(weapon.wrapping_add(OFF_WEAPON_ITEM)).unwrap_or(0);
            if plausible_ptr(item)
                && let Some(hash) = read_u32(item.wrapping_add(OFF_ITEM_HASH))
                && hash != 0
            {
                let f: unsafe extern "C-unwind" fn(usize, *mut u32, u32, i64, u32) =
                    core::mem::transmute(ammo_addr);
                for reason in [REASON_GIVE_LOADOUT, REASON_ADD_ITEM, REASON_WEAPON_ADD] {
                    let mut done = 0u32;
                    f(inventory.wrapping_add(OFF_INVENTORY_WEAPONS), &mut done, hash, 999, reason);
                    if done != 0 {
                        ammo_added += 1;
                        break;
                    }
                }
            }
        }
    }
    log(format!(
        "weapons: action=refill path=direct id=0x{id:x} inv=0x{inventory:x} weapons={n} clip_filled={clip_filled} ammo_added={ammo_added}"
    ));
}

unsafe fn inventory_getter(addr: usize, id: u32) -> usize {
    if addr == 0 {
        return 0;
    }
    let f: unsafe extern "C-unwind" fn(u32) -> usize = core::mem::transmute(addr);
    let inv = f(id);
    if plausible_ptr(inv) { inv } else { 0 }
}

fn inventory_fields(inv: usize) -> String {
    if inv == 0 {
        return "none".into();
    }
    format!(
        "(c={:?},p10={:?},d8={:?},p190={:?})",
        unsafe { read_u32(inv + 0xc) },
        unsafe { read_ptr(inv + 0x10) },
        unsafe { read_u32(inv + 0xd8) },
        unsafe { read_ptr(inv + 0x190) },
    )
}

// 0x2ED7180(inventory, &done, category, reason) needs a live inventory object.
// Both the script-pool and gameplay-pool getters are tried because the game's
// own removal functions resolve the inventory through 0x4DD470.
unsafe fn remove_categories(inv: usize) -> Result<[u32; 2], &'static str> {
    let remove_addr = FN_REMOVE_CATEGORY.load(Ordering::Acquire);
    if remove_addr == 0 || !plausible_ptr(inv) {
        return Err("no_fn");
    }
    let vtable_ok = read_ptr(inv)
        .is_some_and(|v| plausible_ptr(v) && read_ptr(v.wrapping_add(8)).is_some_and(plausible_ptr));
    let p10_ok = read_ptr(inv + 0x10)
        .is_some_and(|p| plausible_ptr(p) && read_u32(p).is_some());
    if !vtable_ok || !p10_ok || read_u32(inv + 0xd8).is_none() {
        return Err("no_inventory");
    }
    let remove: unsafe extern "C-unwind" fn(usize, *mut u32, u32, u32) =
        core::mem::transmute(remove_addr);
    let mut done = [0u32; 2];
    for (i, category) in [CATEGORY_WEAPON2, CATEGORY_WEAPON].into_iter().enumerate() {
        remove(inv, &mut done[i], category, REASON_GIVE_LOADOUT);
    }
    Ok(done)
}

unsafe fn clear_inventory_now(base: usize) {
    use std::fmt::Write as _;
    if flags() & F_CLEAR == 0 {
        log("weapons: action=clear result=unavailable");
        return;
    }
    let Some((ped, id)) = local_ped(base) else {
        log("weapons: action=clear result=no_player_ped");
        return;
    };
    let mut carried = [0; 33];
    let Some(before) = carried_weapons(id, &mut carried) else {
        log(format!("weapons: action=clear id=0x{id:x} result=unreadable_before"));
        return;
    };
    if before == 0 {
        log(format!("weapons: action=clear id=0x{id:x} before=0 after=0 result=empty"));
        return;
    }
    let inv_script = inventory_getter(FN_PED_INVENTORY.load(Ordering::Acquire), id);
    let inv_game = inventory_getter(FN_INVENTORY_GAME.load(Ordering::Acquire), id);
    let mut cats = String::new();
    let mut extra = String::new();
    let mut after = before;

    for (label, inv) in [("script", inv_script), ("game", inv_game)] {
        if after == 0 {
            break;
        }
        let entry = match remove_categories(inv) {
            Ok(done) => {
                let n = carried_weapons(id, &mut carried).unwrap_or(after);
                after = n;
                format!("{label}=0x{inv:x}:done={done:?}:after={n}")
            }
            Err(why) => format!("{label}=0x{inv:x}:{why}"),
        };
        if !cats.is_empty() {
            cats.push(' ');
        }
        let _ = write!(cats, "{entry}");
    }

    let me_ref = player_ref();
    if after > 0 && native_exists(NAT_REMOVE_ALL_PED_AMMO)
        && let Some(me) = me_ref
    {
        let r = call_native4(NAT_REMOVE_ALL_PED_AMMO, &[me[0], me[1]]);
        let n = carried_weapons(id, &mut carried).unwrap_or(after);
        after = n;
        let _ = write!(extra, " remove_all_ammo_called={} after={n}", r.is_some());
    }

    if after > 0 && native_exists(NAT_GUID_AT_SLOT) && native_exists(NAT_REMOVE_GUID)
        && let Some(me) = me_ref
    {
        // 0x1079670 takes an output GUID pointer, attach point 0..17 and
        // alternate flag. Snapshot distinct primary GUIDs before slots move.
        let mut guids = Vec::new();
        for slot in 0..=17u64 {
            let mut guid = [0u32; 4];
            let args = [me[0], me[1], guid.as_mut_ptr() as u64, slot, 0];
            if call_native4(NAT_GUID_AT_SLOT, &args).is_some_and(|r| r[0] & 255 != 0)
                && guid != [0; 4] && !guids.contains(&guid)
            {
                guids.push(guid);
            }
        }
        let mut results = Vec::new();
        for guid in &guids {
            if local_ped(base) != Some((ped, id)) {
                break;
            }
            let args = [me[0], me[1], guid.as_ptr() as u64, REASON_GIVE_LOADOUT as u64];
            let ret = call_native4(NAT_REMOVE_GUID, &args).map(|r| r[0] as i32);
            results.push((format!("{:08x}", guid[0]), ret));
        }
        let n = carried_weapons(id, &mut carried).unwrap_or(after);
        after = n;
        let _ = write!(extra, " guid_count={} guid_ret={results:?} after={n}", guids.len());
    }

    // Last resort: detach every occupied attach slot with the drop native and
    // createPickup=false (arg4) so no world item is left behind. arg5 also
    // clears the detached weapon entity; try that first, then the plain drop.
    if after > 0 {
        for (pass, cleanup) in [(0, 1u64), (1, 0u64)] {
            let Some(me) = player_ref() else { break };
            let mut calls = 0usize;
            let mut returned = 0usize;
            for slot in 0..=17u64 {
                if local_ped(base) != Some((ped, id)) {
                    break;
                }
                let args = [me[0], me[1], 1, slot, 0, cleanup];
                let out = call_native4(NAT_MAKE_PED_DROP_WEAPON, &args);
                calls += 1;
                if out.is_some_and(|o| o[0] != 0 || o[1] != 0) {
                    returned += 1;
                }
            }
            let n = carried_weapons(id, &mut carried).unwrap_or(after);
            after = n;
            let _ = write!(
                extra,
                " drop{pass}[cleanup={cleanup} calls={calls} returned={returned} after={n}]"
            );
            if after == 0 {
                break;
            }
        }
    }

    if local_ped(base) != Some((ped, id)) {
        log(format!(
            "weapons: action=clear id=0x{id:x} before={before} cat={cats} extra={} after=unknown result=ped_changed",
            extra.trim()
        ));
        return;
    }
    let result = if after == 0 { "empty" } else if after < before { "partial" } else { "unchanged" };
    log(format!(
        "weapons: action=clear path=categories+guid+drop inv_script=0x{inv_script:x}{} inv_game=0x{inv_game:x}{} same={} cat=[{cats}] extra=[{}] before={before} after={after} result={result}",
        inventory_fields(inv_script),
        inventory_fields(inv_game),
        inv_script == inv_game && inv_script != 0,
        extra.trim()
    ));
}

unsafe fn apply_infinite(id: u32, on: bool) {
    let inv_addr = FN_PED_INVENTORY.load(Ordering::Acquire);
    let ammo_addr = FN_SET_PED_INFINITE_AMMO.load(Ordering::Acquire);
    let mut inventory_ok = false;
    if inv_addr != 0 && ammo_addr != 0 {
        let inv_fn: unsafe extern "C-unwind" fn(u32) -> usize = core::mem::transmute(inv_addr);
        let inventory = inv_fn(id);
        if plausible_ptr(inventory) {
            let f: unsafe extern "C-unwind" fn(usize, u8) = core::mem::transmute(ammo_addr);
            f(inventory.wrapping_add(OFF_INVENTORY_WEAPONS), u8::from(on));
            inventory_ok = true;
        }
    }
    let weapon_addr = FN_SET_WEAPON_INFINITE.load(Ordering::Acquire);
    let mut weapons_done = 0usize;
    if weapon_addr != 0 {
        let f: unsafe extern "C-unwind" fn(usize, u8) = core::mem::transmute(weapon_addr);
        let mut weapons = [0usize; 33];
        let n = carried_weapons(id, &mut weapons).unwrap_or(0);
        for &weapon in &weapons[..n] {
            f(weapon, u8::from(on));
        }
        weapons_done = n;
    }
    log(format!(
        "weapons: action=endless on={on} path=SetPedInfiniteAmmo+SetWeaponInfinite id=0x{id:x} inventory_ok={inventory_ok} weapons={weapons_done}"
    ));
}

unsafe fn apply_no_reload(id: u32, on: bool) {
    let inv_addr = FN_PED_INVENTORY.load(Ordering::Acquire);
    let clip_addr = FN_SET_PED_INFINITE_CLIP.load(Ordering::Acquire);
    let mut inventory_ok = false;
    if inv_addr != 0 && clip_addr != 0 {
        let inv_fn: unsafe extern "C-unwind" fn(u32) -> usize = core::mem::transmute(inv_addr);
        let inventory = inv_fn(id);
        if plausible_ptr(inventory) {
            let f: unsafe extern "C-unwind" fn(usize, u8) = core::mem::transmute(clip_addr);
            f(inventory.wrapping_add(OFF_INVENTORY_WEAPONS), u8::from(on));
            inventory_ok = true;
        }
    }
    let mut bits_done = false;
    let ped_ammo_addr = FN_PED_AMMO.load(Ordering::Acquire);
    if ped_ammo_addr != 0 {
        let f: unsafe extern "C-unwind" fn(u32) -> usize = core::mem::transmute(ped_ammo_addr);
        let ammo = f(id);
        if plausible_ptr(ammo) {
            let at = ammo.wrapping_add(OFF_PED_AMMO_BITS);
            if let Some(bits) = read_u32(at) {
                let next = if on { bits | (1u32 << 11) } else { bits & !(1u32 << 11) };
                write_u32(at, next);
                bits_done = true;
            }
        }
    }
    let mut clip_filled = false;
    if on {
        let clip_fill_addr = FN_SET_AMMO_IN_CLIP.load(Ordering::Acquire);
        let weapon = current_weapon(id);
        if clip_fill_addr != 0
            && weapon != 0
            && let Some(most) = read_i32(weapon.wrapping_add(OFF_WEAPON_CLIP_MAX))
            && most > 0
            && most <= 2000
        {
            let f: unsafe extern "C-unwind" fn(usize, i32, i32) = core::mem::transmute(clip_fill_addr);
            f(weapon, most, -1);
            clip_filled = true;
        }
    }
    log(format!(
        "weapons: action=noreload on={on} path=SetPedInfiniteClip+PedAmmo+SetAmmoInClip id=0x{id:x} inventory_ok={inventory_ok} bits_ok={bits_done} clip_filled={clip_filled}"
    ));
}

static LAST_ENDLESS: AtomicBool = AtomicBool::new(false);
static LAST_NORELOAD: AtomicBool = AtomicBool::new(false);

unsafe fn step_holds(frame: u32) {
    let desired_inf = ENDLESS.load(Ordering::Acquire) && flags() & F_INFINITE != 0;
    let desired_nr = NO_RELOAD.load(Ordering::Acquire) && flags() & F_NORELOAD != 0;
    let last_inf = LAST_ENDLESS.load(Ordering::Acquire);
    let last_nr = LAST_NORELOAD.load(Ordering::Acquire);
    if desired_inf == last_inf && desired_nr == last_nr {
        return;
    }
    let _ = frame;
    // Read the ped once; the weapons carried may still be loading.
    let Some((_ped, id)) = base_ped() else { return };
    if desired_inf != last_inf {
        apply_infinite(id, desired_inf);
        LAST_ENDLESS.store(desired_inf, Ordering::Release);
    }
    if desired_nr != last_nr {
        apply_no_reload(id, desired_nr);
        LAST_NORELOAD.store(desired_nr, Ordering::Release);
    }
}

// Current tick base for helpers that need the image base.
static TICK_BASE: AtomicUsize = AtomicUsize::new(0);
unsafe fn base_ped() -> Option<(usize, u32)> {
    let base = TICK_BASE.load(Ordering::Acquire);
    if base == 0 {
        return None;
    }
    local_ped(base)
}

/// Reapplies infinite ammo / no reload when the player's carried weapon set
/// changes while the switch stays on (the game resets some flags per weapon).
/// Runs every fiber tick so a newly equipped weapon is covered on the next tick.
unsafe fn step_hold_changes(_frame: u32) {
    let want_inf = ENDLESS.load(Ordering::Acquire) && flags() & F_INFINITE != 0;
    let want_nr = NO_RELOAD.load(Ordering::Acquire) && flags() & F_NORELOAD != 0;
    if !want_inf && !want_nr {
        return;
    }
    let Some((_ped, id)) = base_ped() else { return };
    let cur = current_weapon(id);
    let sig = ((id as u64) << 32) ^ (cur as u64);
    let prev = LAST_WEAPON_SIG.swap(sig, Ordering::AcqRel);
    if prev == sig {
        return;
    }
    if want_inf {
        apply_infinite(id, true);
    }
    if want_nr {
        apply_no_reload(id, true);
    }
}
static LAST_WEAPON_SIG: AtomicU64 = AtomicU64::new(0);

// Direct camera struct (GTA VI build 1.0.2.1, ViceX reference GameDirect.*):
// right/forward/up as float[4] each at +0xA02CF40, packed position at +0x30,
// vertical FOV at +0xA02CF90.
const CAMERA_RVA: usize = 0x0A02_CF40;
const CAMERA_FOV_RVA: usize = 0x0A02_CF90;

fn finite3(v: [f32; 3], limit: f32) -> bool {
    v.iter().all(|x| x.is_finite() && x.abs() <= limit)
}

unsafe fn read_camera(base: usize) -> Option<([f32; 3], [f32; 3])> {
    if CAMERA_FOV_RVA + 4 > IMAGE_SIZE.load(Ordering::Acquire) {
        return None;
    }
    let cam = base.wrapping_add(CAMERA_RVA);
    let mut axes_raw = [0u8; 48];
    if !safe_read_bytes(cam, &mut axes_raw) {
        return None;
    }
    let mut axes = [0f32; 12];
    for i in 0..12 {
        axes[i] = f32::from_le_bytes(axes_raw[i * 4..i * 4 + 4].try_into().ok()?);
    }
    let right = [axes[0], axes[1], axes[2]];
    let forward = [axes[4], axes[5], axes[6]];
    let up = [axes[8], axes[9], axes[10]];
    if !finite3(right, 2.0) || !finite3(forward, 2.0) || !finite3(up, 2.0) {
        return None;
    }
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let unit = |v: [f32; 3]| (dot(v, v) - 1.0).abs() < 0.05;
    if !unit(right) || !unit(forward) || !unit(up) || dot(right, forward).abs() >= 0.05 {
        return None;
    }
    let fov = read_f32(base.wrapping_add(CAMERA_FOV_RVA))?;
    if !(5.0..170.0).contains(&fov) {
        return None;
    }
    let mut raw = [0u8; 16];
    if !safe_read_bytes(cam.wrapping_add(0x30), &mut raw) {
        return None;
    }
    let f = [
        f32::from_le_bytes(raw[0..4].try_into().ok()?),
        f32::from_le_bytes(raw[4..8].try_into().ok()?),
        f32::from_le_bytes(raw[8..12].try_into().ok()?),
    ];
    let cell_x = i16::from_le_bytes([raw[12], raw[13]]) as f32;
    let cell_y = i16::from_le_bytes([raw[14], raw[15]]) as f32;
    let pos = [f[0] + cell_x * 32.0, f[1] + cell_y * 32.0, f[2]];
    if !finite3(pos, 100000.0) {
        return None;
    }
    Some((pos, forward))
}

struct AimResult {
    from: [f32; 3],
    dir: [f32; 3],
    hit: bool,
    entity: [u64; 2],
    point: [f32; 3],
    fallback: bool,
    path: &'static str,
}

/// One LOS probe from `from` along `dir`, ignoring one script entity.
/// Keep the entity paired with its validated impact point.
unsafe fn shape_probe(
    from: [f32; 3],
    dir: [f32; 3],
    ignore: [u64; 2],
) -> Option<(bool, Option<[f32; 3]>, [u64; 2])> {
    let reach = 400.0f32;
    let to = [
        from[0] + dir[0] * reach,
        from[1] + dir[1] * reach,
        from[2] + dir[2] * reach,
    ];
    let probe = [
        pack_xy(from[0], from[1]),
        bits_of(from[2]),
        pack_xy(to[0], to[1]),
        bits_of(to[2]),
        0xFFFF_FFFF,
        ignore[0],
        ignore[1],
        7,
    ];
    let handle = call_native4(NAT_START_SHAPE_TEST, &probe)?;
    let mut hit_flag = [0u64; 4];
    // The result handler uses aligned SIMD stores for both vectors.
    #[repr(align(16))]
    struct Vector([f32; 4]);
    let mut end = Vector([0.0; 4]);
    let mut normal = Vector([0.0; 4]);
    let mut entity = [0u64; 4];
    let ask = [
        handle[0],
        (&mut hit_flag as *mut [u64; 4]) as usize as u64,
        end.0.as_mut_ptr() as u64,
        normal.0.as_mut_ptr() as u64,
        (&mut entity as *mut [u64; 4]) as usize as u64,
        0,
    ];
    if call_native4(NAT_GET_SHAPE_TEST_RESULT, &ask)?[0] != 2 {
        return None;
    }
    let hit = (hit_flag[0] & 0xFF) != 0;
    if !hit {
        return Some((false, None, [0; 2]));
    }
    let [x, y, z, _] = end.0;
    let c = [x, y, z];
    if finite3(c, 100000.0) {
        let v = [c[0] - from[0], c[1] - from[1], c[2] - from[2]];
        let t = v[0] * dir[0] + v[1] * dir[1] + v[2] * dir[2];
        if t < 0.3 || t > reach + 1.0 {
            return Some((true, None, [0; 2]));
        }
        let off = [
            v[0] - t * dir[0],
            v[1] - t * dir[1],
            v[2] - t * dir[2],
        ];
        let miss = (off[0] * off[0] + off[1] * off[1] + off[2] * off[2]).sqrt();
        if miss > 0.75f32.max(t * 0.02) {
            return Some((true, None, [0; 2]));
        }
        return Some((true, Some(c), [entity[0], entity[1]]));
    }
    Some((true, None, [0; 2]))
}

unsafe fn aim_point(base: usize, me: [u64; 2], vehicle: Option<[u64; 2]>) -> Option<AimResult> {
    let (from, dir, path) = if let Some((pos, forward)) = read_camera(base) {
        (pos, forward, "camera_mem")
    } else {
        if !CAP_CAM.load(Ordering::Acquire) {
            return None;
        }
        let cam = call_native4(NAT_GET_GAMEPLAY_CAM_COORD, &[])?;
        let rot = call_native4(NAT_GET_GAMEPLAY_CAM_ROT, &[2])?;
        let from = [
            as_float(cam[0], 0),
            as_float(cam[0], 1),
            as_float(cam[1], 0),
        ];
        let pitch = as_float(rot[0], 0);
        let heading = as_float(rot[1], 0);
        if !finite3(from, 100000.0) || !pitch.is_finite() || !heading.is_finite() {
            return None;
        }
        let deg = 3.141_592_65f32 / 180.0;
        let (p, h) = (pitch * deg, heading * deg);
        let dir = [-h.sin() * p.cos(), h.cos() * p.cos(), p.sin()];
        (from, dir, "native_rot")
    };
    let primary = shape_probe(from, dir, me);
    let mut hit = false;
    let mut point = None;
    let mut best_dist = 0.0f32;
    let mut entity = [0; 2];
    if let Some((h, p, who)) = primary {
        entity = who;
        hit = h;
        if let Some(pt) = p {
            let d = (pt[0] - from[0]).powi(2) + (pt[1] - from[1]).powi(2) + (pt[2] - from[2]).powi(2);
            best_dist = d;
            point = Some(pt);
        }
    }
    // If seated, also probe ignoring the vehicle: a third-person camera ray can
    // clip the player's own car before reaching the target.
    if let Some(car) = vehicle {
        if let Some((h2, p2, who)) = shape_probe(from, dir, car) {
            if let Some(pt) = p2 {
                let d = (pt[0] - from[0]).powi(2) + (pt[1] - from[1]).powi(2) + (pt[2] - from[2]).powi(2);
                if point.is_none() || d > best_dist {
                    best_dist = d;
                    point = Some(pt);
                    hit = h2;
                    entity = who;
                }
            } else if !hit && h2 {
                hit = true;
            }
        }
    }
    let (point, fallback) = match point {
        Some(p) => (p, false),
        None => (
            [
                from[0] + dir[0] * 50.0,
                from[1] + dir[1] * 50.0,
                from[2] + dir[2] * 50.0,
            ],
            true,
        ),
    };
    let _ = best_dist;
    Some(AimResult {
        from,
        entity,
        dir,
        hit,
        point,
        fallback,
        path,
    })
}

static LAST_SHOT_WEAPON: AtomicUsize = AtomicUsize::new(0);
static LAST_SHOT_NEXT: AtomicU32 = AtomicU32::new(0);

static SHOOTING: AtomicBool = AtomicBool::new(false);

// A held native shooting flag spans multiple fiber ticks. Prefer distinct
// nonzero deadlines on the same weapon and use a rising edge without timing.
fn detected(edge: bool, same: bool, prev: u32, next: u32) -> bool {
    if same && next != 0 { next != prev } else { edge }
}

unsafe fn shot_fired(id: u32, me: [u64; 2]) -> bool {
    let shooting = CAP_IS_SHOOTING.load(Ordering::Acquire)
        && call_native4(NAT_IS_PED_SHOOTING, &me).is_some_and(|r| r[0] & 255 != 0);
    let edge = !SHOOTING.swap(shooting, Ordering::AcqRel) && shooting;
    let weapon = current_weapon(id);
    let next = if weapon != 0 {
        read_u32(weapon + OFF_WEAPON_SHOT_NEXT).unwrap_or(0)
    } else { 0 };
    let same = LAST_SHOT_WEAPON.swap(weapon, Ordering::AcqRel) == weapon;
    let prev = LAST_SHOT_NEXT.swap(next, Ordering::AcqRel);
    detected(edge, same, prev, next)
}

// Fresh hit: the ped's health dropped since our previous observation while
// the game also reports the player as its damager.
fn fresh_hit(prev: Option<i32>, now: i32, damaged: bool) -> bool {
    damaged && prev.is_some_and(|old| now < old)
}

// Both game queries write a two-word entity reference via 0x2A6520.
// Prefer the actual reticle target, then lock-on. Never use a nearby bystander.
unsafe fn aimed_entity(hash: u64, player: u64) -> [u64; 2] {
    #[repr(align(16))]
    struct Output([u64; 2]);
    let mut out = Output([0; 2]);
    if native_exists(hash)
        && call_native4(hash, &[player, out.0.as_mut_ptr() as u64]).is_some_and(|r| r[0] & 255 != 0)
    {
        out.0
    } else {
        [0; 2]
    }
}

fn candidates(free: [u64; 2], locked: [u64; 2], ray: [u64; 2], me: [u64; 2])
    -> impl Iterator<Item = (&'static str, [u64; 2])>
{
    [("free_aim", free), ("lock_on", locked), ("ray", ray)]
        .into_iter()
        .filter(move |&(_, e)| e[0] != 0 && e != me)
}

// Fallback only when the hit-scan natives are unavailable: a detected shot
// kills the aim/ray target without requiring a hit.
unsafe fn damage_hit(aim: Option<&AimResult>, me: [u64; 2]) -> String {
    let (free, locked) = if native_exists(NAT_PLAYER_INDEX)
        && let Some(id) = call_native4(NAT_PLAYER_INDEX, &[])
        && id[0] < 255
    {
        (aimed_entity(NAT_FREE_AIM, id[0]), aimed_entity(NAT_TARGET, id[0]))
    } else {
        ([0; 2], [0; 2])
    };
    let ray = aim.filter(|a| a.hit && !a.fallback).map_or([0; 2], |a| a.entity);
    let mut reason = "no_entity";
    for (source, target) in candidates(free, locked, ray, me) {
        if !call_native4(NAT_IS_PED, &target).is_some_and(|v| v[0] & 255 != 0) {
            reason = "non_ped";
            continue;
        }
        if !call_native4(NAT_IS_PLAYER, &target).is_some_and(|v| v[0] & 255 == 0) {
            reason = "skip_player";
            continue;
        }
        let Some(before) = call_native4(NAT_GET_HEALTH, &target).map(|r| r[0] as i32)
            .filter(|&hp| hp > 0) else {
                reason = "no_live_ped";
                continue;
            };
        let set = call_native4(NAT_SET_HEALTH, &[target[0], target[1], 0, 0, 0, 0, 0]);
        let after = call_native4(NAT_GET_HEALTH, &target).map(|r| r[0] as i32);
        return format!(" target_path={source} target={:#x} damage=SET_ENTITY_HEALTH one_shot=true fallback=true before={before} requested=0 called={} after={after:?}", target[1], set.is_some());
    }
    format!(" target_path=free_aim+lock_on+ray damage={reason} refs=({:#x},{:#x},{:#x})", free[1], locked[1], ray[1])
}

#[cfg(test)]
mod shot_tests {
    use super::*;
    #[test]
    fn target_priority_without_a_ray() {
        let me = [1, 1];
        let target = [1, 2];
        assert_eq!(candidates(target, me, [0; 2], me).next(), Some(("free_aim", target)));
        assert_eq!(candidates(me, target, [1, 3], me).next(), Some(("lock_on", target)));
        assert_eq!(candidates([0; 2], me, target, me).next(), Some(("ray", target)));
        assert!(candidates(me, [0; 2], [0; 2], me).next().is_none());
    }
    #[test]
    fn held_shot_does_not_repeat() {
        assert!(detected(true, false, 0, 100));
        assert!(!detected(true, true, 100, 100));
        assert!(detected(false, true, 100, 120));
        assert!(!detected(false, true, 120, 0));
        assert!(detected(true, true, 0, 0));
    }
    #[test]
    fn fresh_hit_requires_a_health_drop_and_player_damage() {
        assert!(fresh_hit(Some(100), 70, true));
        assert!(!fresh_hit(Some(100), 100, true));
        assert!(!fresh_hit(Some(100), 70, false));
        assert!(!fresh_hit(None, 70, true));
        assert!(!fresh_hit(Some(70), 100, true));
    }
}

static LAST_SHOT_LOG: AtomicU32 = AtomicU32::new(0);

#[derive(Clone, Copy)]
struct PedSample {
    lo: u64,
    hi: u64,
    hp: i32,
}

impl PedSample {
    const EMPTY: Self = Self { lo: 0, hi: 0, hp: 0 };
}

// Per-ped last observed health. Entries are rebuilt from the current nearby
// ped list every active frame, so dead/despawned peds are pruned automatically.
static HIT_TABLE: Mutex<[PedSample; 64]> = Mutex::new([PedSample::EMPTY; 64]);

fn hit_table_clear() {
    let mut table = HIT_TABLE.lock().unwrap_or_else(|e| e.into_inner());
    if table.iter().any(|s| s.hp != 0) {
        *table = [PedSample::EMPTY; 64];
    }
}

unsafe fn nearby_peds(me: [u64; 2], out: &mut [[u64; 2]; 64]) -> usize {
    let mut slot: u64 = 0;
    let args = [
        me[0],
        me[1],
        (&mut slot as *mut u64) as u64,
        0xFFFF_FFFFu64,
    ];
    if call_native4(NAT_PED_NEARBY_PEDS, &args).is_none() {
        return 0;
    }
    let arr = slot as usize;
    if !plausible_ptr(arr) {
        return 0;
    }
    let count = read_u32(arr + 8).unwrap_or(0) as usize;
    let size = read_u32(arr + 0x10).unwrap_or(16) as usize;
    let pointer_mode = read_u32(arr + 0x14).unwrap_or(0) & 1 != 0;
    let mut n = 0usize;
    for i in 0..count.min(out.len()) {
        let (lo, hi) = if pointer_mode {
            let p = read_ptr(arr + 0x28 + i * 8).unwrap_or(0);
            if p == 0 {
                continue;
            }
            (
                read_ptr(p).unwrap_or(0) as u64,
                read_ptr(p + 8).unwrap_or(0) as u64,
            )
        } else {
            let stride = if size >= 16 { size } else { 16 };
            let p = arr + 0x28 + i * stride;
            (
                read_ptr(p).unwrap_or(0) as u64,
                read_ptr(p + 8).unwrap_or(0) as u64,
            )
        };
        if lo == 0 && hi == 0 {
            continue;
        }
        out[n] = [lo, hi];
        n += 1;
    }
    n
}

// Kill any ped the player has actually hit. A hit requires a health drop since
// our previous observation of that ped AND the game's damaged-by-player flag;
// the damaged flag is cleared after handling so it cannot stay sticky.
unsafe fn one_shot_hit_scan(me: [u64; 2]) {
    if !CAP_HIT_SCAN.load(Ordering::Acquire) {
        return;
    }
    let mut refs = [[0u64; 2]; 64];
    let n = nearby_peds(me, &mut refs);
    let mut next = [PedSample::EMPTY; 64];
    let mut next_n = 0usize;
    let mut table = HIT_TABLE.lock().unwrap_or_else(|e| e.into_inner());
    for target in &refs[..n] {
        let target = *target;
        if target == me
            || next[..next_n]
                .iter()
                .any(|s| s.lo == target[0] && s.hi == target[1])
        {
            continue;
        }
        if !call_native4(NAT_IS_PED, &target).is_some_and(|v| v[0] & 255 != 0) {
            continue;
        }
        if !call_native4(NAT_IS_PLAYER, &target).is_some_and(|v| v[0] & 255 == 0) {
            continue;
        }
        let Some(health) = call_native4(NAT_GET_HEALTH, &target).map(|r| r[0] as i32) else {
            continue;
        };
        if health <= 0 {
            continue;
        }
        let prev = table
            .iter()
            .find(|s| s.lo == target[0] && s.hi == target[1] && s.lo != 0)
            .map(|s| s.hp);
        let damaged = call_native4(
            NAT_DAMAGED_BY_ENTITY,
            &[target[0], target[1], me[0], me[1], 1, 1],
        )
        .is_some_and(|r| r[0] & 255 != 0);
        let mut stored_hp = health;
        if damaged {
            let fresh = fresh_hit(prev, health, true);
            let before = prev.unwrap_or(health);
            let game_damage = (before - health).max(0);
            if fresh {
                let set = call_native4(
                    NAT_SET_HEALTH,
                    &[target[0], target[1], 0, 0, 0, 0, 0],
                );
                let after = call_native4(NAT_GET_HEALTH, &target).map(|r| r[0] as i32);
                stored_hp = after.unwrap_or(health);
                log(format!(
                    "weapons: action=one_shot path=hit_scan target={:#x} before={before} game_damage={game_damage} set=0 called={} after={after:?} result={}",
                    target[1],
                    set.is_some(),
                    if after == Some(0) { "killed" } else { "pending" }
                ));
            }
            if CAP_CLEAR_DAMAGE.load(Ordering::Acquire) {
                let _ = call_native4(NAT_CLEAR_LAST_DAMAGE, &[target[0], target[1]]);
            }
        }
        if next_n < next.len() {
            next[next_n] = PedSample {
                lo: target[0],
                hi: target[1],
                hp: stored_hp,
            };
            next_n += 1;
        }
    }
    *table = next;
}

unsafe fn step_shots(frame: u32, base: usize) {
    let want_explode = EXPLOSIVE.load(Ordering::Acquire) && flags() & F_ROUNDS != 0;
    let want_fire = INCENDIARY.load(Ordering::Acquire) && flags() & F_ROUNDS != 0;
    let want_warp = WARP.load(Ordering::Acquire) && flags() & F_WARP != 0;
    let kill = ONE_SHOT.load(Ordering::Acquire);
    let damage = kill && flags() & F_DAMAGE != 0;
    let hit_scan = CAP_HIT_SCAN.load(Ordering::Acquire);
    if !damage || !hit_scan {
        hit_table_clear();
    }
    if !want_explode && !want_fire && !want_warp && !damage {
        LAST_SHOT_WEAPON.store(0, Ordering::Release);
        SHOOTING.store(false, Ordering::Release);
        return;
    }
    if !CAP_PLAYER_NAT.load(Ordering::Acquire) {
        return;
    }
    let Some(me_out) = call_native4(NAT_PLAYER_PED_ID, &[]) else { return };
    let me = [me_out[0], me_out[1]];
    if me[0] == 0 && me[1] == 0 {
        return;
    }
    let Some((_ped, id)) = base_ped() else { return };
    let shot = shot_fired(id, me);
    if damage && hit_scan {
        one_shot_hit_scan(me);
    }
    if !shot {
        return;
    }
    let mut vehicle: Option<[u64; 2]> = None;
    if CAP_CAR.load(Ordering::Acquire)
        && let Some(in_car) = call_native4(NAT_IS_PED_IN_ANY_VEHICLE, &[me[0], me[1], 0, 0, 0])
        && (in_car[0] & 0xFF) != 0
        && let Some(car) = call_native4(NAT_GET_VEHICLE_PED_IS_USING, &[me[0], me[1], 0])
        && (car[0] != 0 || car[1] != 0)
    {
        vehicle = Some([car[0], car[1]]);
    }
    let aim = CAP_SHAPE.load(Ordering::Acquire).then(|| aim_point(base, me, vehicle)).flatten();
    let mut effects = String::new();
    if want_explode { effects.push_str(" explode"); }
    if want_fire { effects.push_str(" fire"); }
    if want_warp { effects.push_str(" warp"); }
    if damage && !hit_scan {
        effects.push_str(&damage_hit(aim.as_ref(), me));
    }
    let log_due = damage || frame.wrapping_sub(LAST_SHOT_LOG.load(Ordering::Relaxed)) >= 2;
    match &aim {
        Some(a) => {
            if log_due {
                LAST_SHOT_LOG.store(frame, Ordering::Relaxed);
                log(format!(
                    "weapons: shot frame={frame} path={} from=({:.2},{:.2},{:.2}) dir=({:.3},{:.3},{:.3}) hit={} fallback={} point=({:.2},{:.2},{:.2}) effects={}",
                    a.path, a.from[0], a.from[1], a.from[2], a.dir[0], a.dir[1], a.dir[2],
                    u8::from(a.hit), u8::from(a.fallback), a.point[0], a.point[1], a.point[2],
                    effects.trim()
                ));
            }
        }
        None => {
            if log_due {
                LAST_SHOT_LOG.store(frame, Ordering::Relaxed);
                log(format!(
                    "weapons: shot frame={frame} path=none result=no_aim effects={}",
                    effects.trim()
                ));
            }
            return;
        }
    }
    let Some(a) = aim else { return };
    let hit = a.point;
    if want_explode && CAP_EXPLODE_NAT.load(Ordering::Acquire) {
        let args = [
            pack_xy(hit[0], hit[1]),
            bits_of(hit[2]),
            0,
            bits_of(1.0f32),
            1,
            0,
            bits_of(0.5f32),
        ];
        let _ = call_native4(NAT_ADD_EXPLOSION, &args);
    }
    if want_fire && CAP_EXPLODE_NAT.load(Ordering::Acquire) {
        let args = [
            pack_xy(hit[0], hit[1]),
            bits_of(hit[2]),
            3,
            bits_of(1.0f32),
            1,
            0,
            bits_of(0.5f32),
        ];
        let _ = call_native4(NAT_ADD_EXPLOSION, &args);
    }
    if want_warp && CAP_SET_COORDS.load(Ordering::Acquire) {
        let entity = vehicle.unwrap_or(me);
        let args = [
            entity[0],
            entity[1],
            pack_xy(hit[0], hit[1]),
            bits_of(hit[2] + 0.5),
            0,
            0,
            0,
            0,
            0,
        ];
        let _ = call_native4(NAT_SET_ENTITY_COORDS, &args);
    }
}

unsafe fn player_ref() -> Option<[u64; 2]> {
    if !CAP_PLAYER_NAT.load(Ordering::Acquire) {
        return None;
    }
    let me_out = call_native4(NAT_PLAYER_PED_ID, &[])?;
    let me = [me_out[0], me_out[1]];
    if me[0] == 0 && me[1] == 0 {
        None
    } else {
        Some(me)
    }
}


// MAKE_PED_DROP_WEAPON: (ped, bool, int slot, bool, bool); slot 0 is the
// weapon in hand in the holder's slot table (same slot index CurrentWeapon
// uses with 0). Parameters: drop current weapon, create pickup, no extra purge.
unsafe fn drop_now() {
    if flags() & F_DROP == 0 {
        log("weapons: action=drop result=unavailable");
        return;
    }
    let Some(me) = player_ref() else {
        log("weapons: action=drop result=no_player_ref");
        return;
    };
    let out = call_native4(
        NAT_MAKE_PED_DROP_WEAPON,
        &[me[0], me[1], 1, 0, 1, 0],
    );
    let (ret0, ret1) = out.map(|o| (o[0], o[1])).unwrap_or((0, 0));
    log(format!(
        "weapons: action=drop path=MAKE_PED_DROP_WEAPON params=(1,slot=0,1,0) called={} returned=({ret0:#x},{ret1:#x})",
        out.is_some()
    ));
}

unsafe fn validate_table() {
    if TABLE_CHECKED.swap(true, Ordering::AcqRel) {
        return;
    }
    if WEAPONS.is_empty() || flags() & F_VALIDATE == 0 {
        TABLE_REV.fetch_add(1, Ordering::AcqRel);
        return;
    }
    for (i, w) in WEAPONS.iter().enumerate() {
        let ok = call_native4(NAT_IS_WEAPON_VALID, &[w.hash as u64])
            .map(|out| (out[0] & 0xFF) != 0)
            .unwrap_or(false);
        if ok && i / 64 < VALID_MASK.len() {
            VALID_MASK[i / 64].fetch_or(1u64 << (i % 64), Ordering::AcqRel);
        }
    }
    TABLE_REV.fetch_add(1, Ordering::AcqRel);
}

/// Runs once per game frame inside ViceHook's SEH-guarded script fiber.
pub unsafe fn tick(base: usize) {
    TICK_BASE.store(base, Ordering::Release);
    let frame = TICK_COUNT.fetch_add(1, Ordering::Relaxed);
    if !TABLE_CHECKED.load(Ordering::Acquire) {
        validate_table();
    }
    let req = REQ_BITS.swap(0, Ordering::AcqRel);
    if req & REQ_REFILL != 0 {
        refill_now(base);
    }
    if req & REQ_CLEAR != 0 {
        clear_inventory_now(base);
    }
    if req & REQ_DROP != 0 {
        drop_now();
    }
    if let Some((_ped, id)) = local_ped(base) {
        let weapon = current_weapon(id);
        let hash = if plausible_ptr(weapon) {
            read_u32(weapon + 0x10).unwrap_or(0)
        } else {
            0
        };
        if hash != 0 {
            CURRENT_HASH.store(hash, Ordering::Release);
        }
    }
    attachments::tick(base, frame);
    let tint_req = TINT_REQ.swap(-1, Ordering::AcqRel);
    finish::tick(base, tint_req);
    let equip = EQUIP_REQ.swap(0, Ordering::AcqRel);
    if equip != 0 && equip_now(base, equip, false).is_none() {
        let _ = EQUIP_REQ.compare_exchange(0, equip, Ordering::AcqRel, Ordering::Relaxed);
    }
    step_holds(frame);
    step_hold_changes(frame);
    anywhere::step();
    step_shots(frame, base);
    crate::weapons::preview3d::tick(base);
}
