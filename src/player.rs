#[path = "hair.rs"]
pub(crate) mod hair;
use crate::log;
use crate::tabs::player::clothing_data;
use crate::tabs::player::story_outfit;
#[path = "tabs/player/kit_plans.rs"]
mod kit_plans;
#[path = "tabs/player/outfit_watch.rs"]
mod outfit_watch;

pub fn unsupported_kit(character: u32, id: u32) -> bool {
    kit_plans::plan(character, id).0 == "unsupported"
}

pub fn equipped_id(character: u32, id: u32) -> u32 {
    kit_plans::plan(character, id).1
}

/// Whether two worn kit ids occupy a shared body slot (top/bottom/dress,
/// shoes, hats, ...) or the same catalog category (jewellery etc.).
pub fn kits_conflict(a: u32, b: u32) -> bool {
    if a == b || a == 0 || b == 0 {
        return false;
    }
    let (sa, sb) = (clothing_data::kit_slots(a), clothing_data::kit_slots(b));
    if sa != 0 && sb != 0 && sa & sb != 0 {
        return true;
    }
    matches!(
        (clothing_data::kit_category(a), clothing_data::kit_category(b)),
        (Some(x), Some(y)) if x == y
    )
}

pub fn kit_is_hat(id: u32) -> bool {
    clothing_data::kit_slots(id) & clothing_data::SLOT_HAT != 0
        || matches!(clothing_data::kit_category(id), Some(0x9925C067 | 0x119F1244))
}

pub fn kit_is_garment(id: u32) -> bool {
    clothing_data::kit_slots(id) != 0 || clothing_data::kit_category(id).is_some()
}

pub fn kit_slot_names(mask: u32) -> String {
    let mut out = String::new();
    for (bit, name) in SLOT_NAMES {
        if mask & bit != 0 {
            if !out.is_empty() {
                out.push('+');
            }
            out.push_str(name);
        }
    }
    if out.is_empty() {
        out.push_str("category");
    }
    out
}

const SLOT_NAMES: [(u32, &str); 10] = [
    (clothing_data::SLOT_TOP, "top"),
    (clothing_data::SLOT_BOTTOM, "bottom"),
    (clothing_data::SLOT_SHOES, "shoes"),
    (clothing_data::SLOT_HAT, "hat"),
    (clothing_data::SLOT_GLASSES, "glasses"),
    (clothing_data::SLOT_GLOVES, "gloves"),
    (clothing_data::SLOT_BAG, "bag"),
    (clothing_data::SLOT_MASK, "mask"),
    (clothing_data::SLOT_SOCKS, "socks"),
    (clothing_data::SLOT_HAIR, "hair"),
];

/// Garment slots covered by a cleared set of kit ids (for the outfit switch log).
pub fn cleared_slots_summary(ids: &[u32]) -> String {
    let mut bits = 0u32;
    let mut cats = std::collections::BTreeSet::new();
    for &id in ids {
        let slots = clothing_data::kit_slots(id);
        if slots != 0 {
            bits |= slots;
        } else if let Some(cat) = clothing_data::kit_category(id) {
            cats.insert(cat);
        }
    }
    let mut out: Vec<String> = SLOT_NAMES
        .iter()
        .filter(|(bit, _)| bits & bit != 0)
        .map(|(_, name)| (*name).to_string())
        .collect();
    out.extend(cats.into_iter().map(|cat| format!("cat:{cat:08X}")));
    format!("[{}]", out.join(","))
}

/// Per-slot readback of the garment kits currently on the outfit-state handle.
/// Base/unknown body pairs (not in the clothing catalog) are left out.
pub fn outfit_slot_readback(ids: &[u32]) -> String {
    let mut out = Vec::new();
    for (bit, name) in SLOT_NAMES {
        let mut vals = Vec::new();
        for &id in ids {
            if clothing_data::kit_slots(id) & bit != 0 {
                vals.push(format!("{id:08X}"));
            }
        }
        let value = if vals.is_empty() { "-".to_string() } else { vals.join("|") };
        out.push(format!("{name}={value}"));
    }
    let mut cats: std::collections::BTreeMap<u32, Vec<u32>> = std::collections::BTreeMap::new();
    for &id in ids {
        if clothing_data::kit_slots(id) == 0
            && let Some(cat) = clothing_data::kit_category(id)
        {
            cats.entry(cat).or_default().push(id);
        }
    }
    for (cat, values) in cats {
        let vals: Vec<String> = values.into_iter().map(|id| format!("{id:08X}")).collect();
        out.push(format!("cat:{cat:08X}={}", vals.join("|")));
    }
    format!("[{}]", out.join(","))
}

/// Single-slot hat readback for exact outfit/wardrobe logs ("-" when no hat).
pub fn hat_readback(ids: &[u32]) -> String {
    let hats: Vec<String> = ids
        .iter()
        .filter(|&&id| clothing_data::kit_slots(id) & clothing_data::SLOT_HAT != 0)
        .map(|id| format!("{id:08X}"))
        .collect();
    if hats.is_empty() {
        "-".to_string()
    } else {
        hats.join("|")
    }
}
use std::{
    ffi::c_void,
    sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicUsize, Ordering},
};
use windows::{
    Win32::{
        Foundation::HMODULE,
        System::{LibraryLoader::*, Threading::GetCurrentProcess},
        UI::Input::KeyboardAndMouse::GetAsyncKeyState,
    },
    core::{PCWSTR, s},
};

// Script native hashes (GTA VI build 1.0.2.1, called via ViceHook.dll).
const NAT_PLAYER_PED_ID: u64 = 0x6471_F11F_F69D_8A77;
const NAT_SET_ENTITY_INVINCIBLE: u64 = 0x3BD9_0347_5A3C_78C9;
const NAT_CLEAR_PLAYER_WANTED_LEVEL: u64 = 0x6D73_8559_B1B4_6693;
const NAT_SET_MAX_WANTED_LEVEL: u64 = 0x11DC_91E6_D75B_42D3;
const NAT_SET_POLICE_IGNORE_PLAYER: u64 = 0x3CDC_5451_252F_7504;
// PERSCHAR::_SET_PERSCHAR_OUTFIT / VPED wanted inhibit are not used unless
// nativeExists finds them; see the capability probes below.
const NAT_SET_DISABLE_PLAYER_WANTED_LEVEL: u64 = 0xC6E0_04E4_798B_2EC7;
const NAT_GET_ENTITY_HEALTH: u64 = 0x158C_3F08_7DC9_7878;
const NAT_GET_ENTITY_MAX_HEALTH: u64 = 0x92E8_F3C3_EA28_A89F;
const NAT_SET_ENTITY_HEALTH: u64 = 0x7420_54EA_53D8_9812;
// Health / protections
const NAT_SET_ENTITY_PROOFS: u64 = 0x9076_F447_0511_F663;
const NAT_GET_PLAYER_INDEX: u64 = 0x26A8_372B_B81C_7A4F;
// Movement
const NAT_GAMEPLAY_ROT: u64 = 0xA7D6_A859_FDAD_2D4A;
const NAT_ON_FOOT: u64 = 0x4C80_A64D_FE01_1982;
// Body Size follow-camera (scripted cam) natives.
const NAT_GET_GAMEPLAY_CAM_COORD: u64 = 0xF467_A691_A6AC_DFDF;
const NAT_GET_GAMEPLAY_CAM_ROT: u64 = 0xA7D6_A859_FDAD_2D4A;
const NAT_GET_GAMEPLAY_CAM_FOV: u64 = 0x3113_91AF_0956_91A5;
const NAT_CREATE_CAMERA: u64 = 0x15B9_93B9_A832_0786;
const NAT_SET_CAM_COORD: u64 = 0x611B_6219_0611_82BE;
const NAT_SET_CAM_ROT: u64 = 0xF528_78E6_9C20_597E;
const NAT_SET_CAM_FOV: u64 = 0x7726_2BD6_D899_91A6;
const NAT_SET_CAM_ACTIVE: u64 = 0x9EC7_FF37_78D6_A435;
const NAT_RENDER_SCRIPT_CAMS: u64 = 0x1B6B_D1B0_CCD7_EE98;
const NAT_DESTROY_CAM: u64 = 0x2802_AEBA_B198_1F49;
const NAT_DOES_CAM_EXIST: u64 = 0x89B0_28FB_EAC5_2BA8;
const NAT_IS_GAMEPLAY_CAM_RENDERING: u64 = 0xB7CB_1BED_799F_158E;
const NAT_IS_FIRST_PERSON_CAMERA: u64 = 0xE391_F2AC_5DB3_E2CB;
const NAT_IS_FULL_FIRST_PERSON: u64 = 0x6BA5_5EF6_A2A1_54F5;
const NAT_IS_FIRST_PERSON_AIM_CAM: u64 = 0xB491_3DED_09CE_CB3A;
const NAT_IS_PED_DEAD_OR_DYING: u64 = 0x7736_AFC7_CCE8_2124;
const NAT_IS_PED_RAGDOLL: u64 = 0xA7E3_A4AA_B81B_1688;
const NAT_IS_ENTITY_DEAD: u64 = 0x18AF_B445_82A4_E077;
const NAT_DOES_ENTITY_EXIST: u64 = 0xD1F0_E988_2BD4_2914;
const NAT_IS_PED_IN_ANY_VEHICLE: u64 = 0xE2DA_35F4_6685_4298;
const NAT_IS_CINEMATIC_CAM_RENDERING: u64 = 0xCE55_2407_4083_87F8;
const NAT_IS_CINEMATIC_IDLE_CAM_RENDERING: u64 = 0x7A1B_32DF_74B5_2D9A;
const NAT_IS_CUTSCENE_PLAYING: u64 = 0x5729_0336_25ED_A6F2;
const NAT_IS_SCREEN_FADED_OUT: u64 = 0x20D0_07B8_0AB8_D37F;
const NAT_IS_SCREEN_FADING_IN: u64 = 0x005D_10DB_F313_339C;
const NAT_IS_SCREEN_FADING_OUT: u64 = 0x1847_72FF_FD0C_6410;
const NAT_IS_PLAYER_SWITCH_IN_PROGRESS: u64 = 0xAD68_86E2_12DF_34E0;
const NAT_START_SHAPE_TEST: u64 = 0x5CE1_AA79_C886_F927;
const NAT_GET_SHAPE_TEST_RESULT: u64 = 0xAEF7_04E2_1217_5383;
const SIZE_CAM_KIND: u32 = 0x0192_86A9; // joaat("DEFAULT_SCRIPTED_CAMERA")
const NAT_GET_HEADING: u64 = 0x91D0_AAF8_3DCF_226A;
const NAT_IS_PED_RUNNING: u64 = 0xE890_D75D_3AD7_9003;
const NAT_IS_PED_SPRINTING: u64 = 0xD3F0_3E97_A81B_A832;
const NAT_SET_PED_MOVE_RATE_OVERRIDE: u64 = 0x5AF5_C62E_F7A4_07F0;
const NAT_CLEAR_MOVE_RATE_OVERRIDE: u64 = 0xA61F_8F08_4BE6_748A;
const NAT_SET_PED_CAN_RAGDOLL: u64 = 0xA95A_B1D5_4ED7_C88F;
const NAT_CHANGE_PED_STAMINA: u64 = 0x3F17_9461_3C2B_48AB;
const NAT_GET_PED_STAMINA: u64 = 0x76C5_574A_88A5_E358;
const NAT_GET_PED_MAX_STAMINA: u64 = 0x49EC_11AA_34BD_501D;
const NAT_SET_PED_MAX_TIME_UNDERWATER: u64 = 0xD726_1ADD_945B_D73A;
const NAT_IS_PED_JUMPING: u64 = 0xFF5F_4068_3125_43A6;
const NAT_IS_ENTITY_IN_AIR: u64 = 0xB68D_FF49_7791_C813;
const NAT_IS_PED_FALLING: u64 = 0x0E3B_205C_046D_5EFD;
const NAT_IS_CONTROL_PRESSED: u64 = 0x6A8D_A5B5_0C5D_E432;
const NAT_GET_ENTITY_FORWARD_VECTOR: u64 = 0xA44F_6468_DBED_263F;
const NAT_SET_ENTITY_VELOCITY: u64 = 0x9169_2E90_E366_4484;
const NAT_SET_PED_GRAVITY: u64 = 0x4952_69F5_600B_B849;
const NAT_SET_ENTITY_COLLISION: u64 = 0xF6BA_C473_0990_7DF6;
const NAT_FREEZE_ENTITY_POSITION: u64 = 0x294E_68AB_8261_0485;
const NAT_SET_PLAYER_CONTROL: u64 = 0xD9EE_36D7_A7D5_5161;
const NAT_IS_PLAYER_CONTROL_ON: u64 = 0xBF30_72E0_CFFA_E89E;
const NAT_GET_ENTITY_COORDS: u64 = 0x6C66_0BB2_5792_A0F9;
const NAT_SET_ENTITY_COORDS_NO_OFFSET: u64 = 0x53E2_5C7A_DC65_CCAE;
const NAT_SET_ENTITY_HAS_GRAVITY: u64 = 0x5EF7_C058_F312_48D7;
const NAT_GET_ENTITY_COLLISION_DISABLED: u64 = 0xF0BA_5625_55D0_522C;
const NAT_SET_ENTITY_ALPHA: u64 = 0xE261_8458_F208_96D4;
const NAT_RESET_ENTITY_ALPHA: u64 = 0xB886_2654_8BB4_610B;
const NAT_GET_ENTITY_ALPHA: u64 = 0xB050_D415_E44A_FE9D;
const NAT_CLEAR_PED_BLOOD_DAMAGE: u64 = 0x5A5B_A7E8_701D_D98A;
const NAT_CLEAR_PED_WETNESS: u64 = 0x255B_C181_638D_F889;
const NAT_CLEAR_PED_ENV_DIRT: u64 = 0x597B_AD5A_9A7A_26AA;
// Extras
const NAT_CHARGE_SPECIAL_ABILITY: u64 = 0x8C63_A232_9E25_363C;
const NAT_GET_PLAYER_SPECIAL_ABILITY_AMOUNT: u64 = 0xCB46_5154_10D6_6217;
// Script natives that drive the consumable (food/drink) buffs and Focus fill:
// - 0x4508320 -> 0x282FC10 sets the Focus amount to fraction * active cap
//   through the same 0x186A850 engine path the scripts use.
// - 0x4508430 -> 0x4510230 adds/removes the ped-config stamina buff entry id 0xB.
// - 0x45082A0 -> 0x45103C0 adds/removes the ped-config Focus buff entry id 0xC.
const NAT_SET_SPECIAL_ABILITY_FRACTION: u64 = 0x74C5_D2DA_F356_C98E;
const NAT_FILL_SPECIAL_ABILITY_PART: u64 = 0xFBAE_C255_4BC0_3245;
const NAT_STAMINA_BUFF: u64 = 0x5C73_00FD_B87C_96D6;
const NAT_FOCUS_BUFF: u64 = 0x2156_8C71_16B0_B85B;
const STAMINA_BUFF_ENTRY_ID: u32 = 0x0B;
const FOCUS_BUFF_ENTRY_ID: u32 = 0x0C;
// Ability kind the HUD Focus getter 0x388AC0 selects via 0x4E737F0(slot0,
// slot1, 2). The player info has two ability slots ([info+0x70]/[info+0x78])
// whose kinds can differ; the meter natives index the raw slot, so the mod
// must resolve the same slot as the HUD.
const FOCUS_ABILITY_TYPE: i32 = 2;
// Look: size, stance and outfits (build 1.0.2.1 native table).
const NAT_VI_PLAYER_CHARACTER_HASH: u64 = 0x6BB6_83FC_651C_CE47;
const NAT_GET_PERSCHAR_OUTFIT: u64 = 0x8213_FCAC_2369_AA2B;
const NAT_SET_PERSCHAR_OUTFIT: u64 = 0x12E2_F421_D207_632D;
// PERSCHAR::_CLEAR_PERSCHAR_OUTFIT(charHash, outfitHash) (handler 0x04BC8720
// -> 0x145884700 -> 0x141B8B510): clears the held/story outfit override only
// when it matches the given outfit id and propagates to child characters.
// Unlike _SET_PERSCHAR_OUTFIT, it does not need the id in the model outfit
// table, so it is the native the game uses to drop a held outfit.
const NAT_CLEAR_PERSCHAR_OUTFIT: u64 = 0x2D40_9706_ACA5_9955;
// Live ped outfit setter (handler 0x3E8F1D0 -> 0x3E99E20 -> 0x19E50C0).
// Kept for the capability log only: it applies item/variation ids through the
// ped active-variation map and silently ignores outfit ids not in that map.
const NAT_SET_PED_OUTFIT_LIVE: u64 = 0xD91A_A37E_72B9_1618;
// Character outfit/appearance kit API (script handlers map to these calls):
// - get handle: 0x0E21C2761D0FB0EB(id, type) -> 16-bit outfit-state handle
//   (handler 0x3E85A00 -> 0x1143180, same lookup used by 0x27C62F0).
// - request outfit assets: 0x417DA746507A12C5(outfit id, ped, out ptr)
//   (handler 0x3E85BC0 -> 0x3EB15A0).
// - apply whole outfit: 0x3E3C457F9E0D201B(handle, outfit id, ped) -> bool
//   (handler 0x3E82870 -> 0x3EB94C0: records the outfit ref and equips its
//   base kit list through 0x1D8E120 on the character outfit handle).
// - equip one kit: 0x702229C7017811F7(handle, kit | state<<32) -> bool
//   (handler 0x3E82810 -> 0x3EB9560 -> 0x1D8E120).
const NAT_GET_OUTFIT_HANDLE: u64 = 0x0E21_C276_1D0F_B0EB;
const NAT_OUTFIT_REQUEST: u64 = 0x417D_A746_507A_12C5;
const NAT_OUTFIT_APPLY: u64 = 0x3E3C_457F_9E0D_201B;
const NAT_EQUIP_KIT: u64 = 0x7022_29C7_0178_11F7;
// Outfit collection copy: _REQUEST_OUTFIT_COLLECTION() -> handle,
// _COPY_PED_OUTFIT_TO_COLLECTION(Ped, handle) copies every MetaPed component
// (shop/wardrobe clothing plus managed body/face/hair kits) into the
// collection's pair list, _RELEASE_OUTFIT_COLLECTION(handle) frees it.
const NAT_REQUEST_OUTFIT_COLLECTION: u64 = 0xF3C8_7E2F_9F2F_F6B1;
const NAT_COPY_PED_OUTFIT_TO_COLLECTION: u64 = 0xB50C_7619_AE6B_8700;
const NAT_RELEASE_OUTFIT_COLLECTION: u64 = 0x8D7F_C247_5110_7432;
const NAT_SET_PED_DRUNKNESS: u64 = 0xA4FB_052C_BF93_30AA;
const NAT_GET_PED_DRUNKNESS: u64 = 0xB965_4297_9048_9BBD;
const NAT_FAKE_SET_PED_LOCO_INJURED: u64 = 0xA716_7B7E_74C3_4F7E;

// Direct engine RVAs (GTA VI build 1.0.2.1), each prologue-checked before use.
const RVA_LOCAL_PLAYER_PED: usize = 0x0AB5_6E38;
const RVA_MAX_WANTED_LEVEL: usize = 0x0A02_06CC;
const RVA_WANTED_THRESHOLD: usize = 0x0A02_06C8;
const RVA_SET_WANTED_LEVEL: usize = 0x0236_7480;
const RVA_WANTED_COMPONENT: usize = 0x00D0_1E10;
const RVA_WANTED_THRESHOLD_FN: usize = 0x009B_1520;
const RVA_WANTED_LEVEL_FROM_HEAT: usize = 0x009B_1490;
const RVA_CLEAR_BOUNTY: usize = 0x02AF_50A0;
const RVA_PED_NET_PLAYER: usize = 0x00E4_F330;
const RVA_PED_CONFIG_FLAGS: usize = 0x04EF_6280;
// Ped id -> player info object (VI_GET_PLAYER_SPECIAL_ABILITY_AMOUNT's handler
// 0x1248370 jumps here); +0x70 is the current player's special-ability object.
const RVA_PLAYER_INFO_FROM_ID: usize = 0x0504_FD60;
const PROLOGUE_PLAYER_INFO_FROM_ID: [u8; 16] = [
    0x89, 0xC8, 0x25, 0x00, 0x00, 0x3E, 0x00, 0x3D, 0x00, 0x00, 0x06, 0x00, 0x75, 0x3A, 0x81, 0xE1,
];
// Special-ability object -> stat view object (+0x38 sum min(A*B, C)
// effective max, +0x3c cap aggregate used by the engine fraction setter,
// +0x40 current).
const RVA_SPECIAL_ABILITY_VIEW: usize = 0x0388_C40;
const PROLOGUE_SPECIAL_ABILITY_VIEW: [u8; 16] = [
    0x56, 0x48, 0x83, 0xEC, 0x20, 0xF6, 0x81, 0xAC, 0x00, 0x00, 0x00, 0x10, 0x75, 0x0D, 0x48, 0x83,
];
// HUD Focus getter 0x388AC0 calls 0x4E737F0([info+0x70],[info+0x78],2):
// prefer slot 0 when [slot0+0x68]==2, else slot 1 when [slot1+0x68]==2,
// else 0. The Focus buff native 0x45103C0 uses the equivalent 0x5A0DE80.
const RVA_ABILITY_SELECTOR: usize = 0x04E7_37F0;
const PROLOGUE_ABILITY_SELECTOR: [u8; 16] = [
    0x48, 0x85, 0xC9, 0x74, 0x09, 0x48, 0x89, 0xC8, 0x44, 0x39, 0x41, 0x68, 0x74, 0x10, 0x48, 0x85,
];
// Ped internal id -> stamina component (rax); component -> meter view
// (= component + 0x18, fields +0x38 max/+0x3c extended cap/+0x40 current).
const RVA_STAMINA_COMPONENT: usize = 0x050D_BE50;
const PROLOGUE_STAMINA_COMPONENT: [u8; 16] = [
    0x89, 0xC8, 0x25, 0x00, 0x00, 0x3E, 0x00, 0x3D, 0x00, 0x00, 0x06, 0x00, 0x75, 0x23, 0x81, 0xE1,
];
const RVA_METER_FROM_COMPONENT: usize = 0x04DF_8430;
const PROLOGUE_METER_FROM_COMPONENT: [u8; 5] = [0x48, 0x8D, 0x41, 0x18, 0xC3];
// Ped id -> pooled movement component object (returns pointer in rax).
const RVA_MOVEMENT_COMPONENT: usize = 0x004D_9F7C0;
// Look routines: ped scale component, its getter and setter, and the per-model
// outfit table lookup (the table pointer itself is resolved at runtime).
const RVA_SCALE_COMPONENT: usize = 0x04E7_26B0;
const RVA_SCALE_GET: usize = 0x0522_CF70;
const RVA_SCALE_SET: usize = 0x0296_88F0;
const RVA_OUTFIT_TABLE: usize = 0x078A_9640;
const RVA_OUTFIT_LOOKUP: usize = 0x0277_2640;
// Persistent-character outfit map: key (character hash) -> state object.
// Map layout: [0] bucket count (mask n-1), [8] bucket pointer, bucket 0x110
// bytes: 16 tag bytes then 16 entries of { key u32, pad, value ptr }.
const RVA_PERSCHAR_LOOKUP: usize = 0x04FC_D1C0;
const RVA_PERSCHAR_MAP: usize = 0x078B_0DC0;
// Ped internal id -> character state; +0x58 holds the appearance/outfit state
// object whose first dword is the object id used for the outfit handle lookup.
const RVA_PLAYER_STATE: usize = 0x04E5_9150;
const OFF_STATE_APPEARANCE: usize = 0x58;
const HANDLE_TYPE_OUTFIT: u32 = 0x3DB5_F65A;
// Kit way-of-wearing state used by the default/base outfit kit list.
const KIT_STATE_BASE: u32 = 0x44E2_1C90;
// 16-bit handle -> character outfit state object.
const RVA_HANDLE_OBJ: usize = 0x0277_2490;
// Ped id -> character appearance manager updated by 0x3999740 (entry count at +0x344).
const RVA_APPEARANCE_MGR: usize = 0x00FE_83B0;
const OFF_OUTFIT_FLAG_BOUND: usize = 0x7B;
const OFF_OUTFIT_FLAG_COMMITTED: usize = 0x7C;
const OFF_OUTFIT_FLAG_APPLIED: usize = 0x7D;

const OFF_ENTITY_ID: usize = 0x9C;
const OFF_MODEL_INFO: usize = 0x20;
const OFF_MODEL_OUTFIT_GROUP: usize = 0x21C;
// Model/archetype key used by the outfit table lookup (0xDDDF80 -> 0xBF810).
// Game code resolves the ped's model info object ([ped + 0x20]) and reads its
// +0x60 key (0x27A57F0 resolves the object from the id and reads 0x60; the
// same object carries the outfit table key at +0x21C). Reading +0x60 on the
// ped entity itself is a different, changing field and is not a valid key.
const OFF_MODEL_KEY: usize = 0x60;
// Ped entity field used only as the last-resort fallback if model info is unreadable.
pub const CHAR_HASH_JASON: u32 = 0x072B_3FF4;
pub const CHAR_HASH_LUCIA: u32 = 0xD058_819F;
const MAX_OUTFITS: usize = 64;

// Per-character clothing catalogs are generated from the game RPFs in
// src/tabs/player/clothing_data.rs (Task 63b).
const OFF_MOVEMENT_RATE: usize = 0x1D1C;
const OFF_MOVEMENT_ACTIVE: usize = 0x1D20;
const OFF_WANTED_HEAT: usize = 0x5F28;
const OFF_WANTED_LEVEL: usize = 0x5F2C;
const OFF_NET_WANTED_FLOOR: usize = 0xB224;

const PROLOGUE_SET_WANTED: [u8; 16] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0xD8,
];
const PROLOGUE_WANTED_COMP: [u8; 16] = [
    0x89, 0xC8, 0x25, 0x00, 0x00, 0x3E, 0x00, 0x3D, 0x00, 0x00, 0x06, 0x00, 0x75, 0x23, 0x81, 0xE1,
];
const PROLOGUE_CLEAR_BOUNTY: [u8; 16] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x28,
];
const PROLOGUE_PED_NET_PLAYER: [u8; 16] = [
    0x56, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x44, 0x89, 0xC3, 0x89, 0xD6, 0xE8, 0x40, 0x98, 0x11, 0x04,
];
const PROLOGUE_PED_CONFIG_FLAGS: [u8; 16] = [
    0x89, 0xC8, 0x25, 0x00, 0x00, 0x3E, 0x00, 0x3D, 0x00, 0x00, 0x06, 0x00, 0x75, 0x3A, 0x81, 0xE1,
];
const PROLOGUE_WANTED_THRESHOLD_FN: [u8; 16] = [
    0x48, 0x83, 0xEC, 0x28, 0xE8, 0xB7, 0xA7, 0x59, 0x00, 0x48, 0x85, 0xC0, 0x74, 0x0B, 0x8B, 0x80,
];
const PROLOGUE_WANTED_LEVEL_FROM_HEAT: [u8; 16] = [
    0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x89, 0xCE, 0xB9, 0x06, 0x00, 0x00, 0x00, 0xBF, 0x06, 0x00,
];
const PROLOGUE_MOVEMENT_COMPONENT: [u8; 16] = [
    0x89, 0xC8, 0x25, 0x00, 0x00, 0x3E, 0x00, 0x3D, 0x00, 0x00, 0x06, 0x00, 0x75, 0x3A, 0x81, 0xE1,
];
// 0x4E726B0 shares its first 16 bytes with 0x4D9F7C0, so compare 41 bytes.
const PROLOGUE_SCALE_COMPONENT: [u8; 41] = [0x89, 0xC8, 0x25, 0x00, 0x00, 0x3E, 0x00, 0x3D, 0x00, 0x00, 0x06, 0x00, 0x75, 0x3A, 0x81, 0xE1, 0xFF, 0xFF, 0x01, 0x00, 0x0F, 0xAF, 0x0D, 0x01, 0xC8, 0xD4, 0x05, 0x48, 0x8B, 0x05, 0x06, 0xC8, 0xD4, 0x05, 0x83, 0xC1, 0x22, 0x0F, 0xB7, 0x04, 0x48];
const PROLOGUE_SCALE_GET: [u8; 16] = [0xC5, 0xFA, 0x10, 0x41, 0x3C, 0xC5, 0xF0, 0x57, 0xC9, 0xC5, 0xF8, 0x2E, 0xC1, 0x0F, 0x87, 0x1D];
const PROLOGUE_SCALE_SET: [u8; 16] = [0xC5, 0xFA, 0x10, 0x41, 0x30, 0xC5, 0xF8, 0x2E, 0xC1, 0x75, 0x02, 0x7B, 0x0A, 0xC5, 0xFA, 0x11];
const PROLOGUE_OUTFIT_LOOKUP: [u8; 16] = [0x56, 0x53, 0x48, 0x8B, 0x05, 0xF7, 0x6F, 0x13, 0x05, 0x48, 0x85, 0xC0, 0x41, 0x0F, 0x94, 0xC0];
const PROLOGUE_PLAYER_STATE: [u8; 16] = [
    0x89, 0xC8, 0x25, 0x00, 0x00, 0x3E, 0x00, 0x3D, 0x00, 0x00, 0x06, 0x00, 0x75, 0x3A, 0x81, 0xE1,
];
const PROLOGUE_HANDLE_OBJ: [u8; 16] = [
    0x0F, 0xB7, 0xC1, 0x3B, 0x05, 0x3B, 0x10, 0x13, 0x05, 0x73, 0x21, 0xC1, 0xE0, 0x07, 0x48, 0x8D,
];
const PROLOGUE_PERSCHAR_LOOKUP: [u8; 16] = [
    0x56, 0x44, 0x8B, 0x05, 0xF8, 0x3B, 0x8E, 0x02, 0x45, 0x85, 0xC0, 0x0F, 0x84, 0x95, 0x00, 0x00,
];
const PROLOGUE_APPEARANCE_MGR: [u8; 16] = [
    0x89, 0xC8, 0x25, 0x00, 0x00, 0x3E, 0x00, 0x3D, 0x00, 0x00, 0x06, 0x00, 0x75, 0x34, 0x81, 0xE1,
];

const INVINCIBLE_REFRESH_TICKS: u32 = 30;
const WANTED_POLL_TICKS: u32 = 15;
// Keep Vitals Full reads the Energy and Focus current/max pairs every few
// ticks and only calls a setter for a value that is below max (~100 ms at
// 60 fps). Health is filled once when the switch turns on and never here.
const KEEP_VITALS_CHECK_TICKS: u32 = 6;
const KEEP_VITALS_FAIL_LOG_MS: u64 = 5_000;
const VITAL_FULL_EPS: f32 = 0.01;
const HEALTH_FULL_EPS: f32 = 0.5;
// ViceHook ticks plugin fibers on about 10 of 78 frames, so refresh held natives
// every few ticks (roughly every half second at 60 fps).
const HELD_REFRESH_TICKS: u32 = 4;

// SET_ENTITY_PROOFS bits: bullets 1, fire 2, explosions 4, falls/crashes 8, melee 16.
const PROOF_ALL: u32 = 31;

type NativeInitFn = unsafe extern "C-unwind" fn(u64);
type NativePush64Fn = unsafe extern "C-unwind" fn(u64);
type NativeCallFn = unsafe extern "C-unwind" fn() -> *mut u64;
type NativeExistsFn = unsafe extern "C-unwind" fn(u64) -> u8;
type StaminaComponentFn = unsafe extern "C-unwind" fn(u32) -> usize;
type MeterViewFn = unsafe extern "C-unwind" fn(usize) -> usize;

type SetWantedFn = unsafe extern "C-unwind" fn(usize, i32, u8, u8, u8);
type WantedStateFn = unsafe extern "C-unwind" fn(u32) -> usize;
type ClearBountyFn = unsafe extern "C-unwind" fn(usize, u8);
type PedNetPlayerFn = unsafe extern "C-unwind" fn(u32, u8, u8) -> usize;
type PedConfigFlagsFn = unsafe extern "C-unwind" fn(u32) -> usize;
type PerscharLookupFn = unsafe extern "C-unwind" fn(u32) -> usize;
type AppearanceMgrFn = unsafe extern "C-unwind" fn(u32) -> usize;
type PlayerInfoFromIdFn = unsafe extern "C-unwind" fn(u32) -> usize;
type SpecialAbilityViewFn = unsafe extern "C-unwind" fn(usize) -> usize;
type AbilitySelectorFn = unsafe extern "C-unwind" fn(usize, usize, u32) -> usize;

// ViceHook native exports (resolved once when ViceHook attaches).
static NAT_INIT: AtomicUsize = AtomicUsize::new(0);
static NAT_PUSH: AtomicUsize = AtomicUsize::new(0);
static NAT_CALL: AtomicUsize = AtomicUsize::new(0);
static NAT_EXISTS: AtomicUsize = AtomicUsize::new(0);

// Capability flags discovered from ViceHook + verified RVAs.
static CAP_INVINCIBLE: AtomicBool = AtomicBool::new(false);
static CAP_HEALTH: AtomicBool = AtomicBool::new(false);
static CAP_VITAL_HEALTH: AtomicBool = AtomicBool::new(false);
static CAP_VITAL_ENERGY: AtomicBool = AtomicBool::new(false);
static CAP_VITAL_FOCUS: AtomicBool = AtomicBool::new(false);
static CAP_VITAL_STAMINA_BUFF: AtomicBool = AtomicBool::new(false);
static CAP_VITAL_FOCUS_BUFF: AtomicBool = AtomicBool::new(false);
static CAP_WANTED: AtomicBool = AtomicBool::new(false);
static CAP_CLEAR_WANTED_NAT: AtomicBool = AtomicBool::new(false);
static CAP_WANTED_MAX: AtomicBool = AtomicBool::new(false);
static CAP_POLICE_IGNORE: AtomicBool = AtomicBool::new(false);
static CAP_WANTED_DISABLE: AtomicBool = AtomicBool::new(false);
static NATIVES_PROBED: AtomicBool = AtomicBool::new(false);
static CAP_PROOFS: AtomicBool = AtomicBool::new(false);
static CAP_MOVE_RATE: AtomicBool = AtomicBool::new(false);
static CAP_RAGDOLL: AtomicBool = AtomicBool::new(false);
static CAP_STAMINA: AtomicBool = AtomicBool::new(false);
static CAP_BREATH: AtomicBool = AtomicBool::new(false);
static CAP_JUMP: AtomicBool = AtomicBool::new(false);
static CAP_GRAVITY: AtomicBool = AtomicBool::new(false);
static CAP_COLLISION: AtomicBool = AtomicBool::new(false);
static CAP_FREEZE: AtomicBool = AtomicBool::new(false);
static CAP_NOCLIP: AtomicBool = AtomicBool::new(false);
static CAP_ALPHA: AtomicBool = AtomicBool::new(false);
static CAP_ALPHA_GET: AtomicBool = AtomicBool::new(false);
static CAP_CLEAN: AtomicBool = AtomicBool::new(false);
static CAP_SPECIAL: AtomicBool = AtomicBool::new(false);
static CAP_SIZE: AtomicBool = AtomicBool::new(false);
static CAP_STANCE: AtomicBool = AtomicBool::new(false);
static CAP_OUTFITS: AtomicBool = AtomicBool::new(false);
static CAP_PERSCHAR_CLEAR: AtomicBool = AtomicBool::new(false);
static CAP_OUTFIT_COLLECTION: AtomicBool = AtomicBool::new(false);

// Verified direct function addresses (0 when unavailable).
static FN_SET_WANTED: AtomicUsize = AtomicUsize::new(0);
static FN_WANTED_GET: AtomicUsize = AtomicUsize::new(0);
static WANTED_LEVEL_OFF: AtomicUsize = AtomicUsize::new(0);
static FN_WANTED_COMP: AtomicUsize = AtomicUsize::new(0);
static FN_CLEAR_BOUNTY: AtomicUsize = AtomicUsize::new(0);
static FN_PED_NET_PLAYER: AtomicUsize = AtomicUsize::new(0);
static FN_PED_CONFIG_FLAGS: AtomicUsize = AtomicUsize::new(0);
static FN_WANTED_THRESHOLD: AtomicUsize = AtomicUsize::new(0);
static FN_WANTED_FROM_HEAT: AtomicUsize = AtomicUsize::new(0);
static FN_MOVEMENT_COMPONENT: AtomicUsize = AtomicUsize::new(0);
static FN_SCALE_COMPONENT: AtomicUsize = AtomicUsize::new(0);
static FN_SCALE_GET: AtomicUsize = AtomicUsize::new(0);
static FN_SCALE_SET: AtomicUsize = AtomicUsize::new(0);
static FN_PERSCHAR_LOOKUP: AtomicUsize = AtomicUsize::new(0);
static FN_PLAYER_STATE: AtomicUsize = AtomicUsize::new(0);
static FN_PLAYER_INFO_FROM_ID: AtomicUsize = AtomicUsize::new(0);
static FN_SPECIAL_ABILITY_VIEW: AtomicUsize = AtomicUsize::new(0);
static FN_ABILITY_SELECTOR: AtomicUsize = AtomicUsize::new(0);
static FN_STAMINA_COMPONENT: AtomicUsize = AtomicUsize::new(0);
static FN_METER_FROM_COMPONENT: AtomicUsize = AtomicUsize::new(0);
static FOCUS_MAX_BITS: AtomicU32 = AtomicU32::new(0);
static LAST_KEEP_VITALS_FAIL_MS: AtomicU64 = AtomicU64::new(0);
static LAST_KEEP_VITALS_BUFF_LOG_MS: AtomicU64 = AtomicU64::new(0);
static FN_HANDLE_OBJ: AtomicUsize = AtomicUsize::new(0);
static FN_APPEARANCE_MGR: AtomicUsize = AtomicUsize::new(0);
static CAP_CLEAR_MOVE_RATE: AtomicBool = AtomicBool::new(false);
static LAST_COMPONENT_PED_ID: AtomicU32 = AtomicU32::new(0);
static IMAGE_SIZE: AtomicUsize = AtomicUsize::new(0);
static BASE_ADDR: AtomicUsize = AtomicUsize::new(0);

// Shared state between UI thread and ViceHook script fiber.
static INVINCIBLE: AtomicBool = AtomicBool::new(false);
static INVINCIBLE_DIRTY: AtomicBool = AtomicBool::new(false);
static NO_POLICE: AtomicBool = AtomicBool::new(false);
static NO_POLICE_DIRTY: AtomicBool = AtomicBool::new(false);
static WANTED_REQ: AtomicI32 = AtomicI32::new(-1);
static WANTED_LIVE: AtomicI32 = AtomicI32::new(-1);
static VITALS_REQ: AtomicBool = AtomicBool::new(false);
static TICK_COUNT: AtomicU32 = AtomicU32::new(0);

// Player settings shared with the fiber.
static PROT_BITS: AtomicU32 = AtomicU32::new(0);
static KEEP_VITALS: AtomicBool = AtomicBool::new(false);
static KEEP_VITALS_PENDING_ON: AtomicBool = AtomicBool::new(false);
static KEEP_VITALS_PENDING_OFF: AtomicBool = AtomicBool::new(false);
// Consumable buffs we enabled ourselves are released on toggle OFF; a buff
// the player already had from eating/drinking is left to the game.
static KEEP_STAMINA_BUFF_OWNED: AtomicBool = AtomicBool::new(false);
static KEEP_FOCUS_BUFF_OWNED: AtomicBool = AtomicBool::new(false);
static KEEP_ENERGY_BASE_BITS: AtomicU32 = AtomicU32::new(0);
static KEEP_ENERGY_BUFFED_BITS: AtomicU32 = AtomicU32::new(0);
static KEEP_FOCUS_BASE_BITS: AtomicU32 = AtomicU32::new(0);
static KEEP_FOCUS_BUFFED_BITS: AtomicU32 = AtomicU32::new(0);
static RUN_SPEED: AtomicU32 = AtomicU32::new(1000);
static SUPER_JUMP: AtomicBool = AtomicBool::new(false);
static NEVER_RAGDOLL: AtomicBool = AtomicBool::new(false);
static UNLIMITED_STAMINA: AtomicBool = AtomicBool::new(false);
static UNLIMITED_BREATH: AtomicBool = AtomicBool::new(false);
static NO_GRAVITY: AtomicBool = AtomicBool::new(false);
static NO_COLLISION: AtomicBool = AtomicBool::new(false);
static FREEZE_SELF: AtomicBool = AtomicBool::new(false);
static NOCLIP: AtomicBool = AtomicBool::new(false);
static OPACITY: AtomicU32 = AtomicU32::new(100);
static SPECIAL_ABILITY: AtomicBool = AtomicBool::new(false);
static LAUNCH_REQ: AtomicBool = AtomicBool::new(false);
static CLEAN_REQ: AtomicBool = AtomicBool::new(false);
static APPLIED_NO_POLICE: AtomicBool = AtomicBool::new(false);
static LAST_WANTED_LOG_MS: AtomicU64 = AtomicU64::new(0);
static HOLD_SIX: AtomicBool = AtomicBool::new(false);
static LOGGED_SIX: AtomicBool = AtomicBool::new(false);
static LOG_STAMINA: AtomicU64 = AtomicU64::new(0);

// Fiber-side bookkeeping of what was applied last.
static APPLIED_PROOFS: AtomicI32 = AtomicI32::new(-1);
#[path = "surf.rs"]
mod surf;
pub use surf::{can_stay_on_vehicles, set_stay_on_vehicles, stay_on_vehicles};
static APPLIED_BREATH: AtomicBool = AtomicBool::new(false);
static APPLIED_GRAVITY: AtomicBool = AtomicBool::new(false);
static APPLIED_COLLISION: AtomicBool = AtomicBool::new(false);
static APPLIED_FREEZE: AtomicBool = AtomicBool::new(false);
static APPLIED_RATE: AtomicU32 = AtomicU32::new(0);
static APPLIED_ALPHA: AtomicU32 = AtomicU32::new(ALPHA_RESET);
static OPACITY_LOGGED: AtomicU32 = AtomicU32::new(u32::MAX);
// Sentinel for "alpha reset applied"; 0..=255 are real alpha values (0 = invisible).
const ALPHA_RESET: u32 = 256;
/// Effective opacity levels adopted for the row: 0/33/67/100 %. See
/// research/OPACITY.md: the exe stores the full byte and the renderer gets a
/// linear float, so the four visible levels come from the observed 2-bit
/// bucket behaviour (`alpha >> 6`) rather than a located CPU quantiser.
/// Values 85/170 sit in buckets 1/2 and also read as 33/67 % if linear.
pub const OPACITY_LEVEL_COUNT: usize = 4;
pub const OPACITY_LEVEL_PCT: [u32; OPACITY_LEVEL_COUNT] = [0, 33, 67, 100];
/// Representative alpha byte hitting each bucket; 255/100 % uses RESET.
pub const OPACITY_LEVEL_ALPHA: [u32; OPACITY_LEVEL_COUNT] = [0, 85, 170, 255];

/// Nearest real opacity level index for a saved/requested percentage.
pub fn opacity_level_index(percent: u32) -> usize {
    let p = percent.min(100);
    let mut best = 0usize;
    let mut best_d = u32::MAX;
    for (i, &level) in OPACITY_LEVEL_PCT.iter().enumerate() {
        let d = p.abs_diff(level);
        if d < best_d {
            best = i;
            best_d = d;
        }
    }
    best
}

/// Snap an old saved percentage to the nearest real level (ties go lower).
pub fn normalize_opacity_pct(percent: u32) -> u32 {
    OPACITY_LEVEL_PCT[opacity_level_index(percent)]
}
static CLIPPING: AtomicBool = AtomicBool::new(false);
static LANDING: AtomicU32 = AtomicU32::new(0);
static CAP_POSITION: AtomicBool = AtomicBool::new(false);
static LAUNCH_Z: AtomicU32 = AtomicU32::new(0);
static LAUNCH_DELAY: AtomicU32 = AtomicU32::new(0);
static PRE_HOLD_MAX: AtomicU32 = AtomicU32::new(5);

// Look state shared between UI and fiber.
pub const SIZE_CHOICES: [u32; 16] = [
    50, 60, 70, 80, 90, 100, 110, 120, 130, 140, 150, 160, 170, 180, 190, 200,
];
// Body Size follow-camera scaling bounds (50%..200% -> 0.5x..2.0x). The build
// has no per-update orbit/follow-distance native, so the third-person camera
// distance is scaled with a scripted camera: it copies the gameplay camera's
// rotation/FOV and is pushed along the view ray from the ped by
// (factor - 1) * distance, clamped by a shape-test collision probe. Approach
// per Kerosene (MIT, orientation only): CREATE_CAMERA + RENDER_SCRIPT_CAMS and
// copying GET_GAMEPLAY_CAM_ROT units unchanged to SET_CAM_ROT.
pub const SIZE_CAM_MIN_FACTOR: f32 = 0.5;
pub const SIZE_CAM_MAX_FACTOR: f32 = 2.0;
pub const SIZE_CAM_PATH: &str = "scripted_cam";
pub const SIZE_CAM_LERP_RATE: f32 = 8.0;
pub const SIZE_CAM_MIN_DISTANCE: f32 = 0.55;
pub const SIZE_CAM_WALL_MARGIN: f32 = 0.25;
pub const SIZE_CAM_TARGET_Z: f32 = 0.6;
pub const SIZE_CAM_MIN_BASE_DIST: f32 = 0.5;
pub const SIZE_CAM_MAX_BASE_DIST: f32 = 120.0;

/// Snap a body-size percentage to the nearest offered 10% step (50..200, ties lower).
pub fn normalize_size_pct(percent: u32) -> u32 {
    let mut best = SIZE_CHOICES[0];
    let mut best_d = u32::MAX;
    for &p in &SIZE_CHOICES {
        let d = p.abs_diff(percent);
        if d < best_d {
            best_d = d;
            best = p;
        }
    }
    best
}

/// Distance factor for the third-person gameplay camera: 200% -> 2x, 150% -> 1.5x,
/// 100% -> 1x, 50% -> 0.5x.
pub fn size_cam_factor(pct: u32) -> f32 {
    (normalize_size_pct(pct) as f32 / 100.0).clamp(SIZE_CAM_MIN_FACTOR, SIZE_CAM_MAX_FACTOR)
}

/// Factor that should be applied right now, or `None` at 100% or in first person.
#[allow(dead_code)]
pub fn size_cam_active_factor(pct: u32, first_person: bool) -> Option<f32> {
    let pct = normalize_size_pct(pct);
    (!first_person && pct != 100).then(|| size_cam_factor(pct))
}

/// Runtime conditions that must all be clear for the scripted follow camera.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SizeCamInputs {
    pub pct: u32,
    pub no_player: bool,
    pub first_person: bool,
    pub in_vehicle: bool,
    pub dead: bool,
    pub cutscene: bool,
    pub faded: bool,
    pub player_switch: bool,
    pub gameplay_cam_off: bool,
    pub freecam: bool,
    pub noclip: bool,
    pub gore_cam: bool,
}

/// Hard runtime blockers (everything except the 100% settle): the scripted
/// camera must release immediately and let the normal camera take over.
pub fn size_cam_blocker_reason(input: SizeCamInputs) -> Option<&'static str> {
    if input.no_player {
        return Some("no_player");
    }
    if input.first_person {
        return Some("first_person");
    }
    if input.in_vehicle {
        return Some("vehicle");
    }
    if input.dead {
        return Some("dead");
    }
    if input.cutscene {
        return Some("cutscene");
    }
    if input.faded {
        return Some("faded");
    }
    if input.player_switch {
        return Some("player_switch");
    }
    if input.gameplay_cam_off {
        return Some("gameplay_cam_off");
    }
    if input.freecam {
        return Some("freecam");
    }
    if input.noclip {
        return Some("noclip");
    }
    if input.gore_cam {
        return Some("gore_cam");
    }
    None
}

/// `None` when the scripted follow camera should run; otherwise the reason it
/// must be released (so the normal gameplay camera is restored untouched).
#[allow(dead_code)]
pub fn size_cam_off_reason(input: SizeCamInputs) -> Option<&'static str> {
    if normalize_size_pct(input.pct) == 100 {
        return Some("size_100");
    }
    size_cam_blocker_reason(input)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SizeCamDecision {
    Idle,
    Release(&'static str),
    Apply {
        factor: f32,
        target: f32,
        settling_off: bool,
    },
}

/// Pure per-tick state machine for Body Size's scripted follow camera.
/// Hard blockers release immediately; 100% eases the factor back to 1.0 over
/// a few ticks and only then releases with reason `size_100`.
pub fn size_cam_step(
    active: bool,
    current: f32,
    pct: u32,
    blocker: Option<&'static str>,
    dt_secs: f32,
) -> SizeCamDecision {
    if let Some(reason) = blocker {
        return if active {
            SizeCamDecision::Release(reason)
        } else {
            SizeCamDecision::Idle
        };
    }
    let pct = normalize_size_pct(pct);
    if pct == 100 {
        if !active {
            return SizeCamDecision::Idle;
        }
        let factor = size_cam_smooth_factor(current, 1.0, dt_secs);
        if (factor - 1.0).abs() <= 0.005 {
            return SizeCamDecision::Release("size_100");
        }
        return SizeCamDecision::Apply {
            factor,
            target: 1.0,
            settling_off: true,
        };
    }
    let target = size_cam_factor(pct);
    SizeCamDecision::Apply {
        factor: size_cam_smooth_factor(if active { current } else { 1.0 }, target, dt_secs),
        target,
        settling_off: false,
    }
}

/// True while a body scale or the size camera still needs the Player fiber.
pub fn size_cam_keeps_fiber(pct: u32, cam_active: bool) -> bool {
    normalize_size_pct(pct) != 100 || cam_active
}

pub fn size_cam_needs_fiber() -> bool {
    let cam_active = SIZE_CAM_RT
        .try_lock()
        .map_or(true, |rt| rt.active || rt.cam >= 0);
    size_cam_keeps_fiber(SIZE_PCT.load(Ordering::Acquire), cam_active)
}

/// One smoothed step toward the target factor (frame-rate independent, clamped).
pub fn size_cam_smooth_factor(current: f32, target: f32, dt_secs: f32) -> f32 {
    let target = if target.is_finite() {
        target.clamp(SIZE_CAM_MIN_FACTOR, SIZE_CAM_MAX_FACTOR)
    } else {
        1.0
    };
    let current = if current.is_finite() {
        current.clamp(SIZE_CAM_MIN_FACTOR, SIZE_CAM_MAX_FACTOR)
    } else {
        1.0
    };
    let dt = if dt_secs.is_finite() {
        dt_secs.clamp(0.0, 0.25)
    } else {
        0.0
    };
    let next = current + (target - current) * (1.0 - (-dt * SIZE_CAM_LERP_RATE).exp());
    if (next - target).abs() <= 0.005 {
        target
    } else {
        next.clamp(SIZE_CAM_MIN_FACTOR, SIZE_CAM_MAX_FACTOR)
    }
}

/// Camera forward unit vector from `GET_GAMEPLAY_CAM_ROT(2)` radians (pitch, roll, yaw).
pub fn size_cam_forward(rot: [f32; 3]) -> [f32; 3] {
    let (p, h) = (rot[0], rot[2]);
    [
        -h.sin() * p.cos(),
        h.cos() * p.cos(),
        p.sin(),
    ]
}

/// Backward displacement along the view ray for a factor and camera-ped distance.
pub fn size_cam_extra_distance(base_distance: f32, factor: f32) -> f32 {
    let factor = if factor.is_finite() {
        factor.clamp(SIZE_CAM_MIN_FACTOR, SIZE_CAM_MAX_FACTOR)
    } else {
        1.0
    };
    let base = if base_distance.is_finite() {
        base_distance.max(0.0)
    } else {
        0.0
    };
    (factor - 1.0) * base
}

/// Desired scripted camera position: gameplay camera pushed along the view ray.
pub fn size_cam_desired_pos(
    cam_pos: [f32; 3],
    fwd: [f32; 3],
    base_distance: f32,
    factor: f32,
) -> [f32; 3] {
    let extra = size_cam_extra_distance(base_distance, factor);
    [
        cam_pos[0] - fwd[0] * extra,
        cam_pos[1] - fwd[1] * extra,
        cam_pos[2] - fwd[2] * extra,
    ]
}

/// Collision clamp for the camera distance from the player target. A hit is the
/// probe distance along that ray; the camera stays `SIZE_CAM_WALL_MARGIN` before it.
pub fn size_cam_clamp_distance(desired: f32, hit: Option<f32>) -> f32 {
    let desired = if desired.is_finite() {
        desired.max(0.05)
    } else {
        SIZE_CAM_MIN_DISTANCE
    };
    match hit.filter(|h| h.is_finite() && *h >= 0.0) {
        Some(h) => desired.min((h - SIZE_CAM_WALL_MARGIN).max(0.15)),
        None => desired.max(SIZE_CAM_MIN_DISTANCE),
    }
}

pub fn size_cam_log_line(factor: f32, path: &str, result: &str) -> String {
    format!("player: size_cam on factor={factor:.2} path={path} result={result}")
}

pub fn size_cam_off_log_line(reason: &str, path: &str) -> String {
    format!("player: size_cam off reason={reason} path={path} result=stopped")
}

pub fn size_cam_failure_log_line(factor: f32, path: &str, reason: &str) -> String {
    format!("player: size_cam on factor={factor:.2} path={path} result=failed reason={reason}")
}

/// Emits one `size_cam` line only when scaling starts, changes factor, or stops.
#[derive(Default)]
pub struct SizeCamLog {
    active: Option<u32>,
}
impl SizeCamLog {
    pub const fn new() -> Self {
        Self { active: None }
    }
    pub fn is_active(&self) -> bool {
        self.active.is_some()
    }
    pub fn update(
        &mut self,
        active_factor: Option<f32>,
        reason: &str,
        path: &str,
    ) -> Option<String> {
        let next = active_factor.map(f32::to_bits);
        if next == self.active {
            return None;
        }
        let prev = self.active;
        self.active = next;
        match (prev, next) {
            (None, Some(_)) => Some(size_cam_log_line(
                active_factor.unwrap_or(1.0),
                path,
                "started",
            )),
            (Some(_), Some(_)) => Some(size_cam_log_line(
                active_factor.unwrap_or(1.0),
                path,
                "factor_changed",
            )),
            (Some(_), None) => Some(size_cam_off_log_line(reason, path)),
            (None, None) => None,
        }
    }
}
pub const STANCE_CHOICES: [&str; 3] = ["Default", "Drunk", "Injured"];
static SIZE_PCT: AtomicU32 = AtomicU32::new(100);
static SIZE_DIRTY: AtomicBool = AtomicBool::new(false);
static SIZE_LAST_PED: AtomicU32 = AtomicU32::new(0);
// 100 = untouched: the default must never write a scale (Lucia is 0.942 by nature).
static SIZE_LAST_APPLIED: AtomicU32 = AtomicU32::new(100);
// f32 bits of the ped's own scale before our first write; 0 = unknown.
static SIZE_NATURAL: AtomicU32 = AtomicU32::new(0);
static STANCE_IDX: AtomicU32 = AtomicU32::new(0);
static STANCE_REQ: AtomicI32 = AtomicI32::new(-1);
static STANCE_LAST_PED: AtomicU32 = AtomicU32::new(0);
static STANCE_APPLIED: AtomicU32 = AtomicU32::new(u32::MAX);

pub const CLOTHING_TYPE_COUNT: usize = 19;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ClothingType {
    Outfits,
    Tops,
    Bottoms,
    Shoes,
    Accessories,
    Hats,
    Glasses,
    Gloves,
    Bags,
    Jewellery,
    Masks,
    Socks,
    Hair,
    Dresses,
    Coveralls,
    Swimsuits,
    Vests,
    BodyArmor,
    Headphones,
}
impl ClothingType {
    pub const ALL: [ClothingType; CLOTHING_TYPE_COUNT] = [
        ClothingType::Outfits,
        ClothingType::Tops,
        ClothingType::Bottoms,
        ClothingType::Shoes,
        ClothingType::Accessories,
        ClothingType::Hats,
        ClothingType::Glasses,
        ClothingType::Gloves,
        ClothingType::Bags,
        ClothingType::Jewellery,
        ClothingType::Masks,
        ClothingType::Socks,
        ClothingType::Hair,
        ClothingType::Dresses,
        ClothingType::Coveralls,
        ClothingType::Swimsuits,
        ClothingType::Vests,
        ClothingType::BodyArmor,
        ClothingType::Headphones,
    ];
    pub fn index(self) -> usize {
        match self {
            ClothingType::Outfits => 0,
            ClothingType::Tops => 1,
            ClothingType::Bottoms => 2,
            ClothingType::Shoes => 3,
            ClothingType::Accessories => 4,
            ClothingType::Hats => 5,
            ClothingType::Glasses => 6,
            ClothingType::Gloves => 7,
            ClothingType::Bags => 8,
            ClothingType::Jewellery => 9,
            ClothingType::Masks => 10,
            ClothingType::Socks => 11,
            ClothingType::Hair => 12,
            ClothingType::Dresses => 13,
            ClothingType::Coveralls => 14,
            ClothingType::Swimsuits => 15,
            ClothingType::Vests => 16,
            ClothingType::BodyArmor => 17,
            ClothingType::Headphones => 18,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            ClothingType::Outfits => "Outfits",
            ClothingType::Tops => "Tops",
            ClothingType::Bottoms => "Bottoms",
            ClothingType::Shoes => "Shoes",
            ClothingType::Accessories => "Accessories",
            ClothingType::Hats => "Hats",
            ClothingType::Glasses => "Glasses",
            ClothingType::Gloves => "Gloves",
            ClothingType::Bags => "Bags",
            ClothingType::Jewellery => "Jewellery",
            ClothingType::Masks => "Masks",
            ClothingType::Socks => "Socks",
            ClothingType::Hair => "Hair",
            ClothingType::Dresses => "Dresses",
            ClothingType::Coveralls => "Coveralls",
            ClothingType::Swimsuits => "Swimsuits",
            ClothingType::Vests => "Vests & Gilets",
            ClothingType::BodyArmor => "Body Armor",
            ClothingType::Headphones => "Headphones",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct OutfitSnapshot {
    /// Low words of the live kit pairs. None means readback was unavailable.
    pub worn: Option<[u32; 255]>,
    pub char_hash: u32,
    pub count: u8,
    pub ids: [u32; MAX_OUTFITS],
    /// Per-outfit base/variation id from outfit entry +4 (used by the game
    /// when resolving an outfit to component variations).
    pub base_ids: [u32; MAX_OUTFITS],
    /// First few variation ids from entry +0x10 (bounded static read).
    pub variant_ids: [[u32; 4]; MAX_OUTFITS],
    pub current_id: u32,
    /// Persistent-character outfit key (character hash) for GET/SET_PERSCHAR_OUTFIT.
    pub handle: u32,
    /// Persistent-character state object resolved through RVA_PERSCHAR_LOOKUP.
    pub perschar: usize,
    pub valid: bool,
    /// Why the probe could not fully resolve the outfit state ("" when usable).
    pub reason: &'static str,
}
impl Default for OutfitSnapshot {
    fn default() -> Self {
        Self {
            worn: None,
            char_hash: 0,
            count: 0,
            ids: [0; MAX_OUTFITS],
            base_ids: [0; MAX_OUTFITS],
            variant_ids: [[0; 4]; MAX_OUTFITS],
            current_id: 0,
            handle: 0,
            perschar: 0,
            valid: false,
            reason: "",
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct OutfitRows {
    pub random: bool,
    pub outfits: bool,
    pub tops: bool,
    pub bottoms: bool,
    pub shoes: bool,
    pub accessories: bool,
    pub hats: bool,
    pub glasses: bool,
    pub gloves: bool,
    pub bags: bool,
    pub jewellery: bool,
    pub masks: bool,
    pub socks: bool,
    pub hair: bool,
    pub dresses: bool,
    pub coveralls: bool,
    pub swimsuits: bool,
    pub vests: bool,
    pub body_armor: bool,
    pub headphones: bool,
}
impl OutfitRows {
    pub fn kind_available(&self, kind: ClothingType) -> bool {
        match kind {
            ClothingType::Outfits => self.outfits,
            ClothingType::Tops => self.tops,
            ClothingType::Bottoms => self.bottoms,
            ClothingType::Shoes => self.shoes,
            ClothingType::Accessories => self.accessories,
            ClothingType::Hats => self.hats,
            ClothingType::Glasses => self.glasses,
            ClothingType::Gloves => self.gloves,
            ClothingType::Bags => self.bags,
            ClothingType::Jewellery => self.jewellery,
            ClothingType::Masks => self.masks,
            ClothingType::Socks => self.socks,
            ClothingType::Hair => self.hair,
            ClothingType::Dresses => self.dresses,
            ClothingType::Coveralls => self.coveralls,
            ClothingType::Swimsuits => self.swimsuits,
            ClothingType::Vests => self.vests,
            ClothingType::BodyArmor => self.body_armor,
            ClothingType::Headphones => self.headphones,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum OutfitCommand {
    Random,
    RestoreStory {
        char_hash: u32,
        id: u32,
    },
    Set {
        remove: bool,
        char_hash: u32,
        kind: ClothingType,
        id: u32,
    },
}

static OUTFIT_CMD: std::sync::Mutex<Option<OutfitCommand>> = std::sync::Mutex::new(None);
static OUTFIT_SNAP: std::sync::Mutex<OutfitSnapshot> = std::sync::Mutex::new(OutfitSnapshot {
    worn: None,
    char_hash: 0,
    count: 0,
    ids: [0; MAX_OUTFITS],
    base_ids: [0; MAX_OUTFITS],
    variant_ids: [[0; 4]; MAX_OUTFITS],
    current_id: 0,
    handle: 0,
    perschar: 0,
    valid: false,
    reason: "",
});
static OUTFIT_SNAP_REV: AtomicU64 = AtomicU64::new(1);
static OUTFIT_ACTION_REV: AtomicU64 = AtomicU64::new(0);
static OUTFIT_LAST_PED: AtomicU32 = AtomicU32::new(0);

#[inline]
fn bump_outfit_snap_rev() {
    OUTFIT_SNAP_REV.fetch_add(1, Ordering::Release);
}

#[inline]
fn bump_outfit_action_rev() {
    OUTFIT_ACTION_REV.fetch_add(1, Ordering::Release);
}

pub fn outfit_snap_rev() -> u64 {
    OUTFIT_SNAP_REV.load(Ordering::Acquire)
}

pub fn outfit_action_rev() -> u64 {
    OUTFIT_ACTION_REV.load(Ordering::Acquire)
}

// One pending live-apply verification; at most one outfit action in flight.
#[derive(Default)]
struct OutfitPending {
    menu_id: u32,
    class: &'static str,
    slot: u32,
    wear: u32,
    conflicts: Vec<u32>,
    restored: Vec<u32>,
    requeued: Vec<u32>,
    removed: Vec<u32>,
    cleared: Vec<u32>,
    rolled_back: Vec<u32>,
    story_saved: u32,
    ped_id: u32,
    ped: usize,
    live_before: u64,
    waited: u8,
    action: &'static str,
    kind: &'static str,
    name: String,
    char_hash: u32,
    target_id: u32,
    current_before: u32,
    handle: u32,
    perschar: usize,
    base: u32,
    key_ok: bool,
    set_called: bool,
    clear_called: bool,
    clear_ok: bool,
    perschar_op: &'static str,
    readback: u32,
    /// Late PERSCHAR readback after the restore/apply (id 0 may stay stale).
    perschar_after: u32,
    /// Outfit refs were cleared from the persistent handle after an
    /// ordinary whole-outfit NAT_OUTFIT_APPLY (pushes compose kit-only).
    refs_cleared: bool,
    /// Whole-outfit clean reset mode: "none", "base" (captured managed base
    /// kit list), "fallback" (old catalog-only clear) or "failed".
    clean_reset: &'static str,
    clean_base_pairs: usize,
    clean_exact: bool,
    clean_restored: Vec<u32>,
    /// Ped look-record key update result after the latest push: none/ok/
    /// no_record/unavailable/unsupported_key.
    look_record: &'static str,
    /// All ModMenu pushes remove the MetaPed appearance layer entry created
    /// by the composed-key push after its components were applied.
    cleanup_layer: bool,
    layer_before: u32,
    layer_after: u32,
    layer_removed: u32,
    layer_fp: u64,
    /// Transient composed load-handle refs count and pushed 12-byte key shape
    /// (key bytes as three dwords; `push_ref` = outfit-reference key type 4).
    load_refs: u8,
    push_key0: u32,
    push_key1: u32,
    push_key2: u32,
    /// Bounded re-issues of `_SET_PERSCHAR_OUTFIT(0)` while the getter is stale.
    perschar_reissues: u8,
    path: &'static str,
    outfit_handle: u32,
    h_obj: usize,
    req_ok: bool,
    req_id: u64,
    applied: bool,
    apply_ok: bool,
    load_handle: Option<LoadedOutfit>,
    load_ready: bool,
    push_ok: bool,
    hair_pair: u64,
    push_flags_before: u8,
    push_flags_after: u8,
    app_entries_before: u32,
    key_src: &'static str,
    entity_key: u64,
    kits_before: u8,
    refs_before: u8,
    kit_fp_before: u64,
    retries: u8,
    /// Exact target pair list to re-equip when restoring a captured id-0
    /// baseline (handle baseline merged with the full ped outfit collection).
    restore_pairs: Vec<u64>,
    /// Handle baseline pairs (legacy original pair list, for logging/fallback).
    restore_baseline_pairs: Vec<u64>,
    /// Captured visible MetaPed component set (category<<32 | item).
    restore_visible: Vec<u64>,
    /// The live ped already showed the captured original look; skip rebuild
    /// and destructive compose/push.
    already_original: bool,
    /// Non-baseline pairs found on the handle before the exact restore rebuild.
    extras_removed: Vec<u32>,
}
static OUTFIT_PENDING: std::sync::Mutex<Option<OutfitPending>> = std::sync::Mutex::new(None);
// Wait longer than the old 30 ticks (~0.8 s): clothing assets can stream in
// after the first push, and the push is retried while the live figure is slow.
const OUTFIT_VERIFY_TICKS: u8 = 90;
// Checkpoints for re-pushing an accepted load whose live figure has not changed yet.
pub fn outfit_should_repush(waited: u8) -> bool {
    matches!(waited, 12 | 24 | 40 | 60)
}
// Streaming request settles for a short bounded time before the handle apply.
const OUTFIT_REQUEST_SETTLE_TICKS: u8 = 2;

// Actions the game rejected (apply native false): mark unavailable in the menu
// and skip them on the next cycle instead of failing silently again.
static OUTFIT_BLOCKED: std::sync::Mutex<Vec<(u32, u8, u32)>> = std::sync::Mutex::new(Vec::new());
pub fn outfit_is_blocked(char_hash: u32, kind: ClothingType, id: u32) -> bool {
    crate::core::perf::lock_timed(&OUTFIT_BLOCKED)
        .contains(&(char_hash, kind.index() as u8, id))
}
pub fn outfit_blocked_for(char_hash: u32) -> Vec<(u8, u32)> {
    crate::core::perf::lock_timed(&OUTFIT_BLOCKED)
        .iter()
        .filter(|&&(ch, _, _)| ch == char_hash)
        .map(|&(_, kind, id)| (kind, id))
        .collect()
}
fn block_outfit(char_hash: u32, kind: ClothingType, id: u32) {
    let mut b = crate::core::perf::lock_timed(&OUTFIT_BLOCKED);
    let key = (char_hash, kind.index() as u8, id);
    if !b.contains(&key) {
        b.push(key);
        drop(b);
        bump_outfit_snap_rev();
    }
}
/// Next cycle index within `0..len`, skipping any action blocked for this character/kind.
pub fn next_clothing_index(
    snapshot: &OutfitSnapshot,
    kind: ClothingType,
    cur: usize,
    len: usize,
    up: bool,
) -> usize {
    if len == 0 {
        return 0;
    }
    let cur = cur.min(len - 1);
    for step in 1..=len {
        let idx = if up {
            (cur + step) % len
        } else {
            (cur + len - (step % len)) % len
        };
        if let Some(id) = clothing_item(snapshot, kind, idx) {
            if !outfit_is_blocked(snapshot.char_hash, kind, id) {
                return idx;
            }
        }
    }
    cur
}

#[derive(Clone, Copy, Default)]
struct OutfitStateProbe {
    kits: u8,
    refs: u8,
    kit_fp: u64,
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
    fn GetTickCount64() -> u64;
}

pub(super) unsafe fn safe_read_bytes(addr: usize, buf: &mut [u8]) -> bool {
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

pub(super) unsafe fn safe_read<T: Copy>(addr: usize) -> Option<T> {
    if addr < 0x10000 || addr.checked_add(core::mem::size_of::<T>()).is_none() {
        return None;
    }
    let mut out = core::mem::MaybeUninit::<T>::uninit();
    let mut read = 0usize;
    let ok = ReadProcessMemory(
        GetCurrentProcess().0,
        addr as *const c_void,
        out.as_mut_ptr().cast(),
        core::mem::size_of::<T>(),
        &mut read,
    ) != 0
        && read == core::mem::size_of::<T>();
    if ok { Some(out.assume_init()) } else { None }
}

#[inline]
pub(super) fn plausible_ptr(p: usize) -> bool {
    p >= 0x10000 && ((p - 0x10000) >> 16) < 0x7FFF_FFFF && (p & 3) == 0
}

#[inline]
fn fbits(v: f32) -> u64 {
    v.to_bits() as u64
}

#[inline]
fn pack_f32(a: f32, b: f32) -> u64 {
    fbits(a) | (fbits(b) << 32)
}

#[inline]
fn unpack_f32(packed: u64, high: bool) -> f32 {
    let bits = if high { (packed >> 32) as u32 } else { packed as u32 };
    f32::from_bits(bits)
}

fn prologue_matches(actual: &[u8], expected: &[u8]) -> bool {
    actual.len() >= expected.len() && &actual[..expected.len()] == expected
}

fn missing_flag_names(checks: &[(&'static str, bool)]) -> String {
    checks
        .iter()
        .filter(|(_, ok)| !*ok)
        .map(|(name, _)| *name)
        .collect::<Vec<_>>()
        .join(",")
}

unsafe fn check_prologue(base: usize, image_size: usize, rva: usize, expected: &[u8]) -> usize {
    if rva.checked_add(expected.len()).is_none_or(|end| end > image_size) || expected.len() > 64 {
        return 0;
    }
    let Some(addr) = base.checked_add(rva) else {
        return 0;
    };
    let mut got = [0u8; 64];
    let got = &mut got[..expected.len()];
    if safe_read_bytes(addr, got) && prologue_matches(got, expected) {
        addr
    } else {
        0
    }
}

/// Initializes ViceHook native exports and verifies direct Player RVAs.
/// Safe to call from the UI thread inside `sound::init`.
pub unsafe fn init(vh: HMODULE, base: usize, image_size: usize) {
    IMAGE_SIZE.store(image_size, Ordering::Release);
    BASE_ADDR.store(base, Ordering::Release);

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

    // Verify SetWantedLevel and extract WantedGet + WantedLevelAt from its own body.
    let set_wanted = check_prologue(base, image_size, RVA_SET_WANTED_LEVEL, &PROLOGUE_SET_WANTED);
    let mut wanted_get = 0usize;
    let mut wanted_off = 0usize;
    if set_wanted != 0 && RVA_SET_WANTED_LEVEL + 96 <= image_size {
        let mut body = [0u8; 96];
        if safe_read_bytes(set_wanted, &mut body)
            && body[39..45] == [0x8B, 0x9E, 0x9C, 0x00, 0x00, 0x00]
            && body[39 + 24] == 0xE8
            && body[39 + 38..39 + 41] == [0x44, 0x8B, 0xA0]
        {
            let rel = i32::from_le_bytes([body[64], body[65], body[66], body[67]]) as isize;
            let tgt_rva = (RVA_SET_WANTED_LEVEL as isize) + 39 + 29 + rel;
            let off = u32::from_le_bytes([body[80], body[81], body[82], body[83]]) as usize;
            if tgt_rva > 0 && (tgt_rva as usize) < image_size && off != 0 && off < 0x10000 {
                wanted_get = base.wrapping_add(tgt_rva as usize);
                wanted_off = off;
            }
        }
    }

    let wanted_comp = check_prologue(base, image_size, RVA_WANTED_COMPONENT, &PROLOGUE_WANTED_COMP);
    let clear_bounty = check_prologue(base, image_size, RVA_CLEAR_BOUNTY, &PROLOGUE_CLEAR_BOUNTY);
    let ped_net = check_prologue(base, image_size, RVA_PED_NET_PLAYER, &PROLOGUE_PED_NET_PLAYER);
    let ped_flags = check_prologue(base, image_size, RVA_PED_CONFIG_FLAGS, &PROLOGUE_PED_CONFIG_FLAGS);
    let wanted_threshold = check_prologue(
        base,
        image_size,
        RVA_WANTED_THRESHOLD_FN,
        &PROLOGUE_WANTED_THRESHOLD_FN,
    );
    let wanted_from_heat = check_prologue(
        base,
        image_size,
        RVA_WANTED_LEVEL_FROM_HEAT,
        &PROLOGUE_WANTED_LEVEL_FROM_HEAT,
    );

    let movement_comp = check_prologue(
        base,
        image_size,
        RVA_MOVEMENT_COMPONENT,
        &PROLOGUE_MOVEMENT_COMPONENT,
    );
    FN_MOVEMENT_COMPONENT.store(movement_comp, Ordering::Release);
    let player_info = check_prologue(
        base,
        image_size,
        RVA_PLAYER_INFO_FROM_ID,
        &PROLOGUE_PLAYER_INFO_FROM_ID,
    );
    FN_PLAYER_INFO_FROM_ID.store(player_info, Ordering::Release);
    let ability_view = check_prologue(
        base,
        image_size,
        RVA_SPECIAL_ABILITY_VIEW,
        &PROLOGUE_SPECIAL_ABILITY_VIEW,
    );
    FN_SPECIAL_ABILITY_VIEW.store(ability_view, Ordering::Release);
    let ability_selector = check_prologue(
        base,
        image_size,
        RVA_ABILITY_SELECTOR,
        &PROLOGUE_ABILITY_SELECTOR,
    );
    FN_ABILITY_SELECTOR.store(ability_selector, Ordering::Release);
    let stamina_component = check_prologue(
        base,
        image_size,
        RVA_STAMINA_COMPONENT,
        &PROLOGUE_STAMINA_COMPONENT,
    );
    FN_STAMINA_COMPONENT.store(stamina_component, Ordering::Release);
    let meter_from_component = check_prologue(
        base,
        image_size,
        RVA_METER_FROM_COMPONENT,
        &PROLOGUE_METER_FROM_COMPONENT,
    );
    FN_METER_FROM_COMPONENT.store(meter_from_component, Ordering::Release);
    LAST_COMPONENT_PED_ID.store(0, Ordering::Release);
    if movement_comp == 0 {
        log(format!(
            "player: Run Speed readback disabled: RVA {RVA_MOVEMENT_COMPONENT:#x} prologue mismatch"
        ));
    }
    let scale_component = check_prologue(
        base,
        image_size,
        RVA_SCALE_COMPONENT,
        &PROLOGUE_SCALE_COMPONENT,
    );
    let scale_get = check_prologue(base, image_size, RVA_SCALE_GET, &PROLOGUE_SCALE_GET);
    let scale_set = check_prologue(base, image_size, RVA_SCALE_SET, &PROLOGUE_SCALE_SET);
    let outfit_lookup = player_file_fn(
        base,
        image_size,
        RVA_OUTFIT_LOOKUP,
        &PROLOGUE_OUTFIT_LOOKUP,
    );
    let perschar_lookup = player_file_fn(
        base,
        image_size,
        RVA_PERSCHAR_LOOKUP,
        &PROLOGUE_PERSCHAR_LOOKUP,
    );
    let perschar_map_ok = RVA_PERSCHAR_MAP + 0x10 <= image_size;
    let player_state = player_file_fn(
        base,
        image_size,
        RVA_PLAYER_STATE,
        &PROLOGUE_PLAYER_STATE,
    );
    let handle_obj = player_file_fn(base, image_size, RVA_HANDLE_OBJ, &PROLOGUE_HANDLE_OBJ);
    let load = outfit_load_api(base, image_size);
    let look_record = look_record_api(base, image_size);
    let look_record_ok = look_record.is_some();
    let outfit_compose = load.as_ref().map_or(0, |api| api.compose as usize);
    let outfit_push = load.as_ref().map_or(0, |api| api.push as usize);
    if let Some(api) = load {
        let _ = OUTFIT_LOAD.set(api);
    }
    if let Some(api) = look_record {
        let _ = LOOK_RECORD.set(api);
    }
    let appearance_mgr = player_file_fn(
        base,
        image_size,
        RVA_APPEARANCE_MGR,
        &PROLOGUE_APPEARANCE_MGR,
    );
    FN_PERSCHAR_LOOKUP.store(perschar_lookup, Ordering::Release);
    FN_PLAYER_STATE.store(player_state, Ordering::Release);
    FN_HANDLE_OBJ.store(handle_obj, Ordering::Release);
    FN_APPEARANCE_MGR.store(appearance_mgr, Ordering::Release);
    FN_SCALE_COMPONENT.store(scale_component, Ordering::Release);
    FN_SCALE_GET.store(scale_get, Ordering::Release);
    FN_SCALE_SET.store(scale_set, Ordering::Release);
    CAP_SIZE.store(
        scale_component != 0 && scale_get != 0 && scale_set != 0,
        Ordering::Release,
    );
    let has_drunk = native_exists(NAT_SET_PED_DRUNKNESS);
    let has_injured = native_exists(NAT_FAKE_SET_PED_LOCO_INJURED);
    let stance_set = has_drunk && has_injured;
    CAP_STANCE.store(stance_set, Ordering::Release);
    let outfit_checks = [
        ("outfit_lookup", outfit_lookup != 0),
        ("perschar_lookup", perschar_lookup != 0),
        ("player_state", player_state != 0),
        ("handle_obj", handle_obj != 0),
        ("outfit_compose", outfit_compose != 0),
        ("outfit_push", outfit_push != 0),
        ("perschar_map", perschar_map_ok),
        ("vi_char_hash", native_exists(NAT_VI_PLAYER_CHARACTER_HASH)),
        ("get_perschar_outfit", native_exists(NAT_GET_PERSCHAR_OUTFIT)),
        ("set_perschar_outfit", native_exists(NAT_SET_PERSCHAR_OUTFIT)),
        ("get_outfit_handle", native_exists(NAT_GET_OUTFIT_HANDLE)),
        ("outfit_request", native_exists(NAT_OUTFIT_REQUEST)),
        ("outfit_apply", native_exists(NAT_OUTFIT_APPLY)),
        ("equip_kit", native_exists(NAT_EQUIP_KIT)),
    ];
    let outfits_ok = outfit_checks.iter().all(|(_, ok)| *ok);
    CAP_OUTFITS.store(outfits_ok, Ordering::Release);
    let has_perschar_clear = native_exists(NAT_CLEAR_PERSCHAR_OUTFIT);
    CAP_PERSCHAR_CLEAR.store(has_perschar_clear, Ordering::Release);
    let has_outfit_collection = native_exists(NAT_REQUEST_OUTFIT_COLLECTION)
        && native_exists(NAT_COPY_PED_OUTFIT_TO_COLLECTION)
        && native_exists(NAT_RELEASE_OUTFIT_COLLECTION);
    CAP_OUTFIT_COLLECTION.store(has_outfit_collection, Ordering::Release);

    FN_SET_WANTED.store(set_wanted, Ordering::Release);
    FN_WANTED_THRESHOLD.store(wanted_threshold, Ordering::Release);
    FN_WANTED_FROM_HEAT.store(wanted_from_heat, Ordering::Release);
    FN_WANTED_GET.store(wanted_get, Ordering::Release);
    WANTED_LEVEL_OFF.store(wanted_off, Ordering::Release);
    FN_WANTED_COMP.store(wanted_comp, Ordering::Release);
    FN_CLEAR_BOUNTY.store(clear_bounty, Ordering::Release);
    FN_PED_NET_PLAYER.store(ped_net, Ordering::Release);
    FN_PED_CONFIG_FLAGS.store(ped_flags, Ordering::Release);

    let wanted_ok = set_wanted != 0
        && wanted_get != 0
        && wanted_off != 0
        && RVA_LOCAL_PLAYER_PED + 8 <= image_size;
    CAP_WANTED.store(wanted_ok, Ordering::Release);

    log(format!(
        "player: init inv={} vitals={} (health={} energy={} focus={}) wanted={} (set_wanted={} wanted_get={} off=0x{:x} comp={} bounty={} net={} flags={} clear_wanted={} max_wanted={} police_ignore={} disable_wanted={} threshold={} from_heat={}) extra=(proofs={} rate={} ragdoll={} stamina={} breath={} jump={} grav={} col={} freeze={} noclip={} alpha={} clean={} special={} cash_inventory={})",
        CAP_INVINCIBLE.load(Ordering::Acquire),
        can_vitals(),
        CAP_VITAL_HEALTH.load(Ordering::Acquire),
        CAP_VITAL_ENERGY.load(Ordering::Acquire),
        CAP_VITAL_FOCUS.load(Ordering::Acquire),
        wanted_ok,
        set_wanted != 0,
        wanted_get != 0,
        wanted_off,
        wanted_comp != 0,
        clear_bounty != 0,
        ped_net != 0,
        ped_flags != 0,
        CAP_CLEAR_WANTED_NAT.load(Ordering::Acquire),
        CAP_WANTED_MAX.load(Ordering::Acquire),
        CAP_POLICE_IGNORE.load(Ordering::Acquire),
        CAP_WANTED_DISABLE.load(Ordering::Acquire),
        wanted_threshold != 0,
        wanted_from_heat != 0,
        CAP_PROOFS.load(Ordering::Acquire),
        CAP_MOVE_RATE.load(Ordering::Acquire),
        CAP_RAGDOLL.load(Ordering::Acquire),
        CAP_STAMINA.load(Ordering::Acquire),
        CAP_BREATH.load(Ordering::Acquire),
        CAP_JUMP.load(Ordering::Acquire),
        CAP_GRAVITY.load(Ordering::Acquire),
        CAP_COLLISION.load(Ordering::Acquire),
        CAP_FREEZE.load(Ordering::Acquire),
        CAP_NOCLIP.load(Ordering::Acquire),
        CAP_ALPHA.load(Ordering::Acquire),
        CAP_CLEAN.load(Ordering::Acquire),
        CAP_SPECIAL.load(Ordering::Acquire),
        can_add_cash(),
    ));
    log(format!(
        "player: Look size={} (component={} get={} set={}) stance={} (drunk={} injured={}) outfits={} (lookup={}; key={}/{}; set/get=0x{:x}/0x{:x}; clear=0x{:x}/{}; live=0x{:x}; apply=0x{:x}; push={}/{})",
        CAP_SIZE.load(Ordering::Acquire),
        scale_component != 0,
        scale_get != 0,
        scale_set != 0,
        CAP_STANCE.load(Ordering::Acquire),
        has_drunk,
        has_injured,
        CAP_OUTFITS.load(Ordering::Acquire),
        outfit_lookup != 0,
        perschar_lookup != 0,
        perschar_map_ok,
        NAT_SET_PERSCHAR_OUTFIT,
        NAT_GET_PERSCHAR_OUTFIT,
        NAT_CLEAR_PERSCHAR_OUTFIT,
        has_perschar_clear,
        NAT_SET_PED_OUTFIT_LIVE,
        NAT_OUTFIT_APPLY,
        outfit_compose,
        outfit_push,
    ));
    crate::physique::init(
        base,
        image_size,
        init_fn != 0 && push_fn != 0 && call_fn != 0,
        |h| native_exists(h),
    );
    if !CAP_SIZE.load(Ordering::Acquire) {
        log("player: Look Size unavailable: scale routine prologue mismatch".to_string());
    }
    if !CAP_STANCE.load(Ordering::Acquire) {
        log("player: Look Stance unavailable: drunk/injured locomotion natives missing".to_string());
    }
    if !CAP_OUTFITS.load(Ordering::Acquire) {
        log(format!(
            "player: Look Outfits unavailable: missing=[{}]",
            missing_flag_names(&outfit_checks)
        ));
    }
    log(format!(
        "player: Look outfit collection available={} copy=0x{:X}/{} look_record={}",
        has_outfit_collection,
        NAT_COPY_PED_OUTFIT_TO_COLLECTION,
        has_outfit_collection,
        look_record_ok
    ));
    crate::wallet::init(base, image_size);
    crate::player_plus::init(image_size);

    let mut unload_module = HMODULE::default();
    let mut size_cam_unload_ok = false;
    if let Some(register) = GetProcAddress(vh, s!("unloadHandlerRegister"))
        .map(|f| std::mem::transmute::<_, unsafe extern "C" fn(HMODULE, extern "C" fn())>(f))
        && GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            PCWSTR(size_cam_unload as *const () as *const u16),
            &mut unload_module,
        )
        .is_ok()
    {
        register(unload_module, size_cam_unload);
        size_cam_unload_ok = true;
    }
    log(format!(
        "player: size_cam init path={SIZE_CAM_PATH} unload={size_cam_unload_ok}"
    ));
}

extern "C" fn size_cam_unload() {
    unsafe {
        shutdown();
    }
}

pub(super) fn native_ready() -> bool {
    NAT_INIT.load(Ordering::Acquire) != 0
        && NAT_PUSH.load(Ordering::Acquire) != 0
        && NAT_CALL.load(Ordering::Acquire) != 0
}

pub(super) unsafe fn native_exists(hash: u64) -> bool {
    let f = NAT_EXISTS.load(Ordering::Acquire);
    if f == 0 {
        return true;
    }
    let exists: NativeExistsFn = core::mem::transmute(f);
    exists(hash) != 0
}

unsafe fn probe_natives() {
    if NAT_INIT.load(Ordering::Acquire) == 0
        || NAT_PUSH.load(Ordering::Acquire) == 0
        || NAT_CALL.load(Ordering::Acquire) == 0
    {
        return;
    }
    let has_ped = native_exists(NAT_PLAYER_PED_ID);
    if !has_ped {
        return;
    }
    let has_inv = native_exists(NAT_SET_ENTITY_INVINCIBLE);
    let has_health = native_exists(NAT_GET_ENTITY_HEALTH)
        && native_exists(NAT_GET_ENTITY_MAX_HEALTH)
        && native_exists(NAT_SET_ENTITY_HEALTH);
    let has_energy = native_exists(NAT_GET_PED_STAMINA)
        && native_exists(NAT_GET_PED_MAX_STAMINA)
        && native_exists(NAT_CHANGE_PED_STAMINA);
    let has_focus = native_exists(NAT_GET_PLAYER_SPECIAL_ABILITY_AMOUNT)
        && (native_exists(NAT_SET_SPECIAL_ABILITY_FRACTION)
            || (native_exists(NAT_FILL_SPECIAL_ABILITY_PART)
                && native_exists(NAT_CHARGE_SPECIAL_ABILITY)));
    let has_stamina_buff = native_exists(NAT_STAMINA_BUFF);
    let has_focus_buff = native_exists(NAT_FOCUS_BUFF);
    let has_clear_wanted = native_exists(NAT_CLEAR_PLAYER_WANTED_LEVEL);
    let has_wanted_max = native_exists(NAT_SET_MAX_WANTED_LEVEL);
    let has_police_ignore = native_exists(NAT_SET_POLICE_IGNORE_PLAYER);
    let has_wanted_disable = native_exists(NAT_SET_DISABLE_PLAYER_WANTED_LEVEL);
    let has_proofs = native_exists(NAT_SET_ENTITY_PROOFS);
    let has_rate = native_exists(NAT_SET_PED_MOVE_RATE_OVERRIDE);
    // Legacy GTA V hashes only. Neither name is in the build's native database.
    // Probe registration for diagnostics, never invoke an unverified signature.
    crate::log_tagged("player", &format!(
        "Run Speed nativeExists move_rate={has_rate} legacy_SET_RUN_SPRINT_MULTIPLIER_FOR_PLAYER={} legacy_SET_SWIM_MULTIPLIER_FOR_PLAYER={}",
        native_exists(0x6DB4_7AA7_7FD9_4E09), native_exists(0xA91C_6F0F_F7D1_6A13)));
    let has_ragdoll = native_exists(NAT_SET_PED_CAN_RAGDOLL);
    let has_stamina = native_exists(NAT_CHANGE_PED_STAMINA);
    let has_breath = native_exists(NAT_SET_PED_MAX_TIME_UNDERWATER);
    let has_jump = native_exists(NAT_IS_PED_JUMPING)
        && native_exists(NAT_IS_ENTITY_IN_AIR)
        && native_exists(NAT_IS_PED_FALLING)
        && native_exists(NAT_IS_CONTROL_PRESSED)
        && native_exists(NAT_GET_ENTITY_FORWARD_VECTOR)
        && native_exists(NAT_SET_ENTITY_VELOCITY);
    let has_gravity = native_exists(NAT_SET_PED_GRAVITY) && native_exists(NAT_SET_ENTITY_HAS_GRAVITY);
    let has_collision = native_exists(NAT_SET_ENTITY_COLLISION);
    let has_freeze = native_exists(NAT_FREEZE_ENTITY_POSITION);
    let position = native_exists(NAT_GET_ENTITY_COORDS)
        && native_exists(NAT_SET_ENTITY_COORDS_NO_OFFSET)
        && native_exists(NAT_SET_ENTITY_VELOCITY);
    CAP_POSITION.store(position, Ordering::Release);
    let has_noclip = native_exists(NAT_GAMEPLAY_ROT) && position && has_freeze && has_inv && has_gravity && has_collision
        && native_exists(NAT_IS_ENTITY_IN_AIR) && native_exists(NAT_IS_PED_FALLING);
    let has_alpha =
        native_exists(NAT_SET_ENTITY_ALPHA) && native_exists(NAT_RESET_ENTITY_ALPHA);
    let has_alpha_get = native_exists(NAT_GET_ENTITY_ALPHA);
    let has_clean = native_exists(NAT_CLEAR_PED_BLOOD_DAMAGE)
        && native_exists(NAT_CLEAR_PED_WETNESS)
        && native_exists(NAT_CLEAR_PED_ENV_DIRT);
    let has_special = native_exists(NAT_CHARGE_SPECIAL_ABILITY);

    CAP_INVINCIBLE.store(has_inv, Ordering::Release);
    CAP_HEALTH.store(has_health, Ordering::Release);
    CAP_VITAL_HEALTH.store(has_health, Ordering::Release);
    CAP_VITAL_ENERGY.store(has_energy, Ordering::Release);
    CAP_VITAL_FOCUS.store(has_focus, Ordering::Release);
    CAP_VITAL_STAMINA_BUFF.store(has_stamina_buff, Ordering::Release);
    CAP_VITAL_FOCUS_BUFF.store(has_focus_buff, Ordering::Release);
    CAP_CLEAR_WANTED_NAT.store(has_clear_wanted, Ordering::Release);
    CAP_WANTED_MAX.store(has_wanted_max, Ordering::Release);
    CAP_POLICE_IGNORE.store(has_police_ignore, Ordering::Release);
    CAP_WANTED_DISABLE.store(has_wanted_disable, Ordering::Release);
    CAP_PROOFS.store(has_proofs, Ordering::Release);
    CAP_MOVE_RATE.store(has_rate, Ordering::Release);
    CAP_CLEAR_MOVE_RATE.store(native_exists(NAT_CLEAR_MOVE_RATE_OVERRIDE), Ordering::Release);
    surf::probe();
    CAP_RAGDOLL.store(has_ragdoll, Ordering::Release);
    CAP_STAMINA.store(has_stamina, Ordering::Release);
    CAP_BREATH.store(has_breath, Ordering::Release);
    CAP_JUMP.store(has_jump, Ordering::Release);
    CAP_GRAVITY.store(has_gravity, Ordering::Release);
    CAP_COLLISION.store(has_collision, Ordering::Release);
    CAP_FREEZE.store(has_freeze, Ordering::Release);
    CAP_NOCLIP.store(has_noclip, Ordering::Release);
    CAP_ALPHA.store(has_alpha, Ordering::Release);
    CAP_ALPHA_GET.store(has_alpha_get, Ordering::Release);
    CAP_CLEAN.store(has_clean, Ordering::Release);
    CAP_SPECIAL.store(has_special, Ordering::Release);
    NATIVES_PROBED.store(true, Ordering::Release);
}

// --- UI thread API ---

pub fn can_invincible() -> bool {
    CAP_INVINCIBLE.load(Ordering::Acquire)
}
pub fn can_wanted() -> bool {
    CAP_WANTED.load(Ordering::Acquire)
}
pub fn can_vitals() -> bool {
    CAP_VITAL_HEALTH.load(Ordering::Acquire)
        && CAP_VITAL_ENERGY.load(Ordering::Acquire)
        && CAP_VITAL_FOCUS.load(Ordering::Acquire)
}
pub fn invincible() -> bool {
    INVINCIBLE.load(Ordering::Acquire)
}
pub fn set_invincible(on: bool) {
    INVINCIBLE.store(on, Ordering::Release);
    INVINCIBLE_DIRTY.store(true, Ordering::Release);
}
pub fn no_police() -> bool {
    NO_POLICE.load(Ordering::Acquire)
}
pub fn set_no_police(on: bool) {
    let was = NO_POLICE.swap(on, Ordering::AcqRel);
    NO_POLICE_DIRTY.store(true, Ordering::Release);
    if on {
        HOLD_SIX.store(false, Ordering::Release);
        WANTED_REQ.store(0, Ordering::Release);
    }
    if was && !on {
        WANTED_REQ.store(-1, Ordering::Release);
    }
    if was != on {
        crate::log_tagged(
            "player",
            &format!("Never Wanted toggled {}", if on { "ON" } else { "OFF" }),
        );
    }
}
pub fn wanted_level() -> i32 {
    let req = WANTED_REQ.load(Ordering::Acquire);
    if req >= 0 {
        return req.clamp(0, 6);
    }
    if NO_POLICE.load(Ordering::Acquire) {
        return 0;
    }
    let live = WANTED_LIVE.load(Ordering::Acquire);
    if live >= 0 { live.clamp(0, 6) } else { 0 }
}
pub fn set_wanted_level(level: i32) {
    let clamped = level.clamp(0, 6);
    if clamped > 0 && no_police() {
        set_no_police(false);
    }
    HOLD_SIX.store(clamped == 6, Ordering::Release);
    LOGGED_SIX.store(false, Ordering::Release);
    WANTED_REQ.store(clamped, Ordering::Release);
}
pub fn request_restore_vitals() {
    VITALS_REQ.store(true, Ordering::Release);
}

pub fn can_protection() -> bool {
    CAP_PROOFS.load(Ordering::Acquire)
}
pub fn protection_bits() -> u32 {
    PROT_BITS.load(Ordering::Acquire)
}
pub fn set_protection(bit: u32, on: bool) {
    if on {
        PROT_BITS.fetch_or(bit, Ordering::AcqRel);
    } else {
        PROT_BITS.fetch_and(!bit, Ordering::AcqRel);
    }
}
pub fn keep_vitals() -> bool {
    KEEP_VITALS.load(Ordering::Acquire)
}
pub fn set_keep_vitals(on: bool) {
    let old = KEEP_VITALS.swap(on, Ordering::AcqRel);
    if old == on {
        return;
    }
    if on {
        LAST_KEEP_VITALS_FAIL_MS.store(0, Ordering::Release);
        KEEP_VITALS_PENDING_OFF.store(false, Ordering::Release);
        // The fiber fills Health once on the next tick, applies the food/drink
        // stamina/focus buff entries and fills both bars; the periodic tick then
        // maintains the buff and Energy/Focus only (never Health).
        KEEP_VITALS_PENDING_ON.store(true, Ordering::Release);
    } else {
        KEEP_VITALS_PENDING_ON.store(false, Ordering::Release);
        // Release our buff entries on the fiber (native calls), then log OFF.
        KEEP_VITALS_PENDING_OFF.store(true, Ordering::Release);
    }
}
pub fn can_run_speed() -> bool {
    CAP_MOVE_RATE.load(Ordering::Acquire)
}

// 0x4BE35C0 rejects rates above the float at 0x616264C. The pooled
// reset at 0x4FD5C8F writes 1.0 even with +0x1D20 set. Immediate
// readback of a higher component value does not establish a speed gain.
pub(crate) fn run_speed_cap_milli() -> u32 {
    1150
}

pub(crate) fn run_speed_slider_max() -> f64 {
    run_speed_cap_milli() as f64 / 1000.0
}

fn clamp_run_speed_requested(milli: u32) -> u32 {
    milli.clamp(1000, run_speed_cap_milli())
}

pub fn run_speed() -> u32 {
    clamp_run_speed_requested(RUN_SPEED.load(Ordering::Acquire))
}

pub fn set_run_speed(milli: u32) {
    RUN_SPEED.store(clamp_run_speed_requested(milli), Ordering::Release);
}

pub fn can_super_jump() -> bool {
    CAP_JUMP.load(Ordering::Acquire) && crate::player_plus::can_jump()
}
pub fn super_jump() -> bool {
    SUPER_JUMP.load(Ordering::Acquire)
}
pub fn set_super_jump(on: bool) {
    let old = SUPER_JUMP.swap(on, Ordering::AcqRel);
    if old != on {
        crate::log_tagged("player", &format!("Super Jump toggled {}", if on { "ON" } else { "OFF" }));
    }
}
pub fn can_never_ragdoll() -> bool {
    CAP_RAGDOLL.load(Ordering::Acquire)
}
pub fn never_ragdoll() -> bool {
    NEVER_RAGDOLL.load(Ordering::Acquire)
}
pub fn set_never_ragdoll(on: bool) {
    let old = NEVER_RAGDOLL.swap(on, Ordering::AcqRel);
    if old != on {
        crate::log_tagged("player", &format!("Never Ragdoll toggled {}", if on { "ON" } else { "OFF" }));
    }
}
pub fn can_stamina() -> bool {
    CAP_STAMINA.load(Ordering::Acquire)
}
pub fn unlimited_stamina() -> bool {
    UNLIMITED_STAMINA.load(Ordering::Acquire)
}
pub fn set_unlimited_stamina(on: bool) {
    let old = UNLIMITED_STAMINA.swap(on, Ordering::AcqRel);
    if old != on {
        crate::log_tagged("player", &format!("Unlimited Stamina toggled {}", if on { "ON" } else { "OFF" }));
    }
}
pub fn can_unlimited_breath() -> bool {
    CAP_BREATH.load(Ordering::Acquire)
}
pub fn unlimited_breath() -> bool {
    UNLIMITED_BREATH.load(Ordering::Acquire)
}
pub fn set_unlimited_breath(on: bool) {
    let old = UNLIMITED_BREATH.swap(on, Ordering::AcqRel);
    if old != on {
        crate::log_tagged("player", &format!("Unlimited Breath toggled {}", if on { "ON" } else { "OFF" }));
    }
}
pub fn can_no_gravity() -> bool {
    CAP_GRAVITY.load(Ordering::Acquire)
}
pub fn no_gravity() -> bool {
    NO_GRAVITY.load(Ordering::Acquire)
}
pub fn set_no_gravity(on: bool) {
    let old = NO_GRAVITY.swap(on, Ordering::AcqRel);
    if old != on {
        crate::log_tagged("player", &format!("No Gravity toggled {}", if on { "ON" } else { "OFF" }));
    }
}
pub fn can_no_collision() -> bool {
    CAP_COLLISION.load(Ordering::Acquire)
}
pub fn no_collision() -> bool {
    NO_COLLISION.load(Ordering::Acquire)
}
pub fn set_no_collision(on: bool) {
    let old = NO_COLLISION.swap(on, Ordering::AcqRel);
    if old != on {
        crate::log_tagged("player", &format!("No Collision toggled {}", if on { "ON" } else { "OFF" }));
    }
}
pub fn can_freeze_self() -> bool {
    CAP_FREEZE.load(Ordering::Acquire)
}
pub fn freeze_self() -> bool {
    FREEZE_SELF.load(Ordering::Acquire)
}
pub fn set_freeze_self(on: bool) {
    let old = FREEZE_SELF.swap(on, Ordering::AcqRel);
    if old != on {
        crate::log_tagged("player", &format!("Freeze Yourself toggled {}", if on { "ON" } else { "OFF" }));
    }
}
pub fn can_launch() -> bool {
    CAP_POSITION.load(Ordering::Acquire)
}
pub fn request_launch() {
    LAUNCH_REQ.store(true, Ordering::Release);
}
pub fn can_noclip() -> bool {
    CAP_NOCLIP.load(Ordering::Acquire) && crate::freecam::is_ready()
}
pub fn noclip() -> bool {
    NOCLIP.load(Ordering::Acquire)
}
pub fn set_noclip(on: bool) {
    let old = NOCLIP.swap(on, Ordering::AcqRel);
    if old != on {
        crate::log_tagged("player", &format!("NoClip toggled {}", if on { "ON" } else { "OFF" }));
    }
}
pub fn can_opacity() -> bool {
    CAP_ALPHA.load(Ordering::Acquire)
}
pub fn opacity() -> u32 {
    OPACITY.load(Ordering::Acquire)
}
pub fn set_opacity(percent: u32) {
    OPACITY.store(normalize_opacity_pct(percent), Ordering::Release);
}
pub fn can_clean() -> bool {
    CAP_CLEAN.load(Ordering::Acquire)
}
pub fn request_clean() {
    CLEAN_REQ.store(true, Ordering::Release);
}
// --- Add Cash (legacy hidden compatibility row) ---
// The whole wallet/bank implementation lives in `crate::wallet`.
pub fn cash_step(amount: u32) -> bool {
    matches!(amount, 1_000 | 5_000 | 10_000 | 50_000 | 100_000 | 500_000 | 1_000_000)
}

pub fn can_add_cash() -> bool {
    crate::wallet::available()
}

pub fn request_add_cash(amount: u32) -> bool {
    if !cash_step(amount) {
        return false;
    }
    crate::wallet::request_add_cash(i64::from(amount))
}

#[test]
fn cash_rejects_non_steps() {
    for amount in [0, 1, 9_999, 10_001, 250_000, 2_000_000, u32::MAX] {
        assert!(!cash_step(amount));
    }
}

pub fn can_special_ability() -> bool {
    CAP_SPECIAL.load(Ordering::Acquire)
}
pub fn special_ability() -> bool {
    SPECIAL_ABILITY.load(Ordering::Acquire)
}
pub fn set_special_ability(on: bool) {
    SPECIAL_ABILITY.store(on, Ordering::Release);
}

// --- Look: size / stance / outfits ---
pub fn can_size() -> bool {
    CAP_SIZE.load(Ordering::Acquire)
}
pub fn size_pct() -> u32 {
    normalize_size_pct(SIZE_PCT.load(Ordering::Acquire))
}
pub fn set_size_pct(pct: u32) {
    let pct = normalize_size_pct(pct);
    if SIZE_PCT.swap(pct, Ordering::AcqRel) != pct || SIZE_DIRTY.load(Ordering::Acquire) {
        SIZE_DIRTY.store(true, Ordering::Release);
    }
}
/// How much taller than the character's own body the current Size setting
/// makes them (0 at or below 100%, capped for the standing skeleton hook).
pub fn stand_height_share() -> f32 {
    let pct = normalize_size_pct(SIZE_PCT.load(Ordering::Acquire));
    if pct <= 100 {
        return 0.0;
    }
    let natural = f32::from_bits(SIZE_NATURAL.load(Ordering::Acquire));
    let on_ped = pct as f32 / 100.0;
    let share = if natural.is_finite() && natural > 0.5 && natural < 1.25 {
        on_ped / natural - 1.0
    } else {
        on_ped - 1.0
    };
    share.clamp(0.0, 1.0)
}
pub fn can_stance() -> bool {
    CAP_STANCE.load(Ordering::Acquire)
}
pub fn stance_idx() -> u32 {
    STANCE_IDX.load(Ordering::Acquire).min((STANCE_CHOICES.len() - 1) as u32)
}
pub fn request_stance(idx: u32) -> bool {
    if idx as usize >= STANCE_CHOICES.len() {
        return false;
    }
    STANCE_IDX.store(idx, Ordering::Release);
    STANCE_REQ.store(idx as i32, Ordering::Release);
    true
}

pub fn can_outfits() -> bool {
    CAP_OUTFITS.load(Ordering::Acquire)
}
pub fn outfit_snapshot() -> OutfitSnapshot {
    *crate::core::perf::lock_timed(&OUTFIT_SNAP)
}
pub fn outfit_char_name(hash: u32) -> &'static str {
    match hash {
        CHAR_HASH_JASON => "Jason",
        CHAR_HASH_LUCIA => "Lucia",
        _ => "Other",
    }
}
pub fn clothing_items(char_hash: u32, kind: ClothingType) -> &'static [clothing_data::KitItem] {
    if kind == ClothingType::Outfits {
        &[]
    } else {
        clothing_data::items(char_hash, kind.index())
    }
}
pub fn clothing_len(snapshot: &OutfitSnapshot, kind: ClothingType) -> usize {
    match kind {
        ClothingType::Outfits => {
            if snapshot.valid {
                (snapshot.count as usize).min(MAX_OUTFITS)
            } else {
                0
            }
        }
        _ => clothing_items(snapshot.char_hash, kind).len(),
    }
}
pub fn clothing_item(snapshot: &OutfitSnapshot, kind: ClothingType, idx: usize) -> Option<u32> {
    if idx >= clothing_len(snapshot, kind) {
        return None;
    }
    match kind {
        ClothingType::Outfits => snapshot.ids.get(idx).copied().filter(|&id| id != 0),
        _ => clothing_items(snapshot.char_hash, kind).get(idx).map(|e| e.id),
    }
}
pub fn clothing_choice_text(snapshot: &OutfitSnapshot, kind: ClothingType, idx: usize) -> String {
    let Some(id) = clothing_item(snapshot, kind, idx) else {
        return "--".into();
    };
    let name = match kind {
        ClothingType::Outfits => format!("Outfit {:02}", idx + 1),
        _ => clothing_items(snapshot.char_hash, kind)
            .get(idx)
            .map_or_else(|| format!("0x{id:08X}"), |e| crate::tabs::player::clothing_names::name(e.id).unwrap_or(e.name).to_string()),
    };
    if outfit_is_blocked(snapshot.char_hash, kind, id) {
        format!("{name} (Unavailable)")
    } else {
        name
    }
}
/// Readable name for logs; falls back to the hex id for unknown entries.
pub fn clothing_name_for(snapshot: &OutfitSnapshot, kind: ClothingType, id: u32) -> String {
    if kind == ClothingType::Outfits {
        return snapshot
            .ids
            .iter()
            .take(snapshot.count as usize)
            .position(|&v| v == id)
            .map_or_else(|| format!("Outfit 0x{id:08X}"), |i| format!("Outfit {:02}", i + 1));
    }
    clothing_items(snapshot.char_hash, kind)
        .iter()
        .find(|e| e.id == id)
        .map_or_else(|| format!("0x{id:08X}"), |e| e.name.to_string())
}
pub fn outfit_rows_for(snapshot: &OutfitSnapshot, caps: bool) -> OutfitRows {
    // Whole-outfit rows only need the ped's real outfit list; the persistent
    // key is only required to *store* a chosen whole outfit, not to list it.
    let list = caps && snapshot.valid && snapshot.count > 0;
    let has = |kind| !clothing_items(snapshot.char_hash, kind).is_empty();
    OutfitRows {
        random: list,
        outfits: list,
        tops: caps && has(ClothingType::Tops),
        bottoms: caps && has(ClothingType::Bottoms),
        shoes: caps && has(ClothingType::Shoes),
        accessories: caps && has(ClothingType::Accessories),
        hats: caps && has(ClothingType::Hats),
        glasses: caps && has(ClothingType::Glasses),
        gloves: caps && has(ClothingType::Gloves),
        bags: caps && has(ClothingType::Bags),
        jewellery: caps && has(ClothingType::Jewellery),
        masks: caps && has(ClothingType::Masks),
        socks: caps && has(ClothingType::Socks),
        hair: caps && has(ClothingType::Hair),
        dresses: caps && has(ClothingType::Dresses),
        coveralls: caps && has(ClothingType::Coveralls),
        swimsuits: caps && has(ClothingType::Swimsuits),
        vests: caps && has(ClothingType::Vests),
        body_armor: caps && has(ClothingType::BodyArmor),
        headphones: caps && has(ClothingType::Headphones),
    }
}
pub fn clothing_unavailable_reason(snapshot: &OutfitSnapshot, caps: bool, kind: ClothingType) -> &'static str {
    if !caps {
        return "outfit natives unavailable in this build";
    }
    match kind {
        ClothingType::Outfits => {
            if snapshot.valid && snapshot.count > 0 {
                ""
            } else if snapshot.reason.is_empty()
                || snapshot.reason == "no perschar key for current character"
            {
                "no outfit list for current ped"
            } else {
                snapshot.reason
            }
        }
        _ => {
            if matches!(snapshot.char_hash, CHAR_HASH_JASON | CHAR_HASH_LUCIA) {
                if clothing_items(snapshot.char_hash, kind).is_empty() {
                    "no real items parsed for this type"
                } else {
                    ""
                }
            } else if snapshot.char_hash == 0 && !snapshot.reason.is_empty() {
                snapshot.reason
            } else {
                "no real item catalog for current character"
            }
        }
    }
}
#[allow(dead_code)]
pub fn outfit_choice_text(snapshot: &OutfitSnapshot, idx: usize) -> String {
    clothing_choice_text(snapshot, ClothingType::Outfits, idx)
}
pub fn request_outfit_random() -> bool {
    if !can_outfits() {
        return false;
    }
    *OUTFIT_CMD.lock().unwrap_or_else(|e| e.into_inner()) = Some(OutfitCommand::Random);
    true
}
pub fn request_outfit_set(char_hash: u32, kind: ClothingType, id: u32) -> bool {
    request_clothing_change(char_hash, kind, id, false)
}

/// Queue restoring the current protagonist's saved mission/story outfit
/// override (read before our first clothing change). Fails with one log line
/// when the natives, character or saved outfit are unavailable.
pub fn request_outfit_restore_story() -> bool {
    if !can_outfits() {
        crate::log_tagged(
            "player",
            "Outfit action=restore_story result=unavailable reason=outfit natives unavailable in this build ok=false",
        );
        return false;
    }
    let snap = outfit_snapshot();
    let perschar = snap.handle != 0 && snap.perschar != 0;
    let id = match story_outfit::availability_with_perschar(snap.char_hash, true, perschar) {
        Ok(id) => id,
        Err(reason) => {
            crate::log_tagged(
                "player",
                &format!(
                    "Outfit action=restore_story char={} result=unavailable reason={reason} ok=false",
                    outfit_char_name(snap.char_hash)
                ),
            );
            return false;
        }
    };
    if !perschar {
        crate::log_tagged(
            "player",
            &format!(
                "Outfit action=restore_story char={} id=0x{id:08X} result=unavailable reason=no_perschar_key ok=false",
                outfit_char_name(snap.char_hash)
            ),
        );
        return false;
    }
    *crate::core::perf::lock_timed(&OUTFIT_CMD) = Some(OutfitCommand::RestoreStory {
        char_hash: snap.char_hash,
        id,
    });
    true
}

pub fn request_clothing_change(char_hash: u32, kind: ClothingType, id: u32, remove: bool) -> bool {
    if !can_outfits() || id == 0 || (remove && kind == ClothingType::Outfits)
        || (!remove && kind != ClothingType::Outfits && unsupported_kit(char_hash, id))
        || (!remove && outfit_is_blocked(char_hash, kind, id)) {
        return false;
    }
    *crate::core::perf::lock_timed(&OUTFIT_CMD) = Some(OutfitCommand::Set {
        remove,
        char_hash,
        kind,
        id,
    });
    true
}
pub fn pick_random_index(count: usize, seed: u64, current: Option<usize>) -> usize {
    if count == 0 {
        return 0;
    }
    let mut pick = (seed % count as u64) as usize;
    if count > 1 && Some(pick) == current {
        pick = (pick + 1) % count;
    }
    pick
}

// --- ViceHook fiber helpers (no Drop values, no panicking code) ---

pub(super) unsafe fn call_native(hash: u64, args: &[u64]) -> Option<[u64; 2]> {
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
    Some([*ret, *ret.add(1)])
}

unsafe fn player_handle() -> Option<[u64; 2]> {
    let out = call_native(NAT_PLAYER_PED_ID, &[])?;
    if out[0] != 0 { Some(out) } else { None }
}

pub(super) unsafe fn local_ped(base: usize) -> Option<(usize, u32)> {
    let image_size = IMAGE_SIZE.load(Ordering::Acquire);
    if RVA_LOCAL_PLAYER_PED + 8 > image_size {
        return None;
    }
    let ped: usize = safe_read(base.wrapping_add(RVA_LOCAL_PLAYER_PED))?;
    if !plausible_ptr(ped) {
        return None;
    }
    let id: u32 = safe_read(ped.wrapping_add(OFF_ENTITY_ID))?;
    if id == 0 || (id & 0x1FFFF) == 0x1FFFF {
        return None;
    }
    Some((ped, id))
}

unsafe fn read_wanted_state(id: u32) -> i32 {
    let get_addr = FN_WANTED_GET.load(Ordering::Acquire);
    let off = WANTED_LEVEL_OFF.load(Ordering::Acquire);
    if get_addr == 0 || off == 0 {
        return -1;
    }
    let get_fn: WantedStateFn = core::mem::transmute(get_addr);
    let state = get_fn(id);
    if !plausible_ptr(state) {
        return -1;
    }
    match safe_read::<u32>(state.wrapping_add(off)) {
        Some(v) if v <= 6 => v as i32,
        _ => -1,
    }
}

unsafe fn wanted_component(id: u32) -> Option<usize> {
    let comp_addr = FN_WANTED_COMP.load(Ordering::Acquire);
    if comp_addr == 0 {
        return None;
    }
    let comp_fn: WantedStateFn = core::mem::transmute(comp_addr);
    let wanted = comp_fn(id);
    plausible_ptr(wanted).then_some(wanted)
}

unsafe fn wanted_heat_points(id: u32) -> Option<i32> {
    let wanted = wanted_component(id)?;
    safe_read::<i32>(wanted.wrapping_add(OFF_WANTED_HEAT)).filter(|&v| v >= 0)
}

unsafe fn wanted_floor(id: u32) -> Option<u32> {
    let addr = FN_PED_NET_PLAYER.load(Ordering::Acquire);
    if addr == 0 {
        return None;
    }
    let f: PedNetPlayerFn = core::mem::transmute(addr);
    let net = f(id, 0, 0);
    if !plausible_ptr(net) {
        return None;
    }
    safe_read::<u32>(net.wrapping_add(OFF_NET_WANTED_FLOOR))
}

// 0x9B1520(level) -> heat points needed for that star level (level 1..6).
unsafe fn wanted_threshold(level: u32) -> Option<i32> {
    let addr = FN_WANTED_THRESHOLD.load(Ordering::Acquire);
    if addr == 0 || !(1..=6).contains(&level) {
        return None;
    }
    let f: unsafe extern "C-unwind" fn(u32) -> i32 = core::mem::transmute(addr);
    let points = f(level);
    (points > 0).then_some(points)
}

// 0x9B1490(heat_points) -> highest star level whose threshold is reached.
unsafe fn wanted_level_from_points(points: i32) -> Option<i32> {
    let addr = FN_WANTED_FROM_HEAT.load(Ordering::Acquire);
    if addr == 0 || points < 0 {
        return None;
    }
    let f: unsafe extern "C-unwind" fn(u32) -> i32 = core::mem::transmute(addr);
    let level = f(points as u32);
    (0..=6).contains(&level).then_some(level)
}

unsafe fn read_heat_level(id: u32) -> i32 {
    if let Some(points) = wanted_heat_points(id)
        && let Some(level) = wanted_level_from_points(points)
    {
        return level;
    }
    // Fallback for builds where the heat helpers were not verified.
    let Some(wanted) = wanted_component(id) else {
        return -1;
    };
    match safe_read::<i32>(wanted.wrapping_add(OFF_WANTED_LEVEL)) {
        Some(v) if (0..=6).contains(&v) => v,
        _ => -1,
    }
}

unsafe fn clear_ped_flag(id: u32, flag: u32) {
    let flags_addr = FN_PED_CONFIG_FLAGS.load(Ordering::Acquire);
    if flags_addr == 0 {
        return;
    }
    let flags_fn: PedConfigFlagsFn = core::mem::transmute(flags_addr);
    let comp = flags_fn(id);
    if !plausible_ptr(comp) {
        return;
    }
    let word_off = ((flag >> 5) as usize).wrapping_mul(4);
    let bit = 1u32 << (flag & 31);
    for table in [0x10usize, 0x9Cusize] {
        let addr = comp.wrapping_add(table).wrapping_add(word_off);
        if let Some(bits) = safe_read::<u32>(addr) {
            core::ptr::write_volatile(addr as *mut u32, bits & !bit);
        }
    }
}

unsafe fn clear_heat(ped: usize, id: u32) {
    let bounty_addr = FN_CLEAR_BOUNTY.load(Ordering::Acquire);
    if bounty_addr != 0 {
        let f: ClearBountyFn = core::mem::transmute(bounty_addr);
        // 0x2367A16 calls this routine with the entity pointer and flag 1.
        f(ped, 1);
    }
    clear_ped_flag(id, 5); // has a bounty
    let set_addr = FN_SET_WANTED.load(Ordering::Acquire);
    if set_addr != 0 {
        let f: SetWantedFn = core::mem::transmute(set_addr);
        f(ped, 0, 1, 1, 1);
    }
    let net_addr = FN_PED_NET_PLAYER.load(Ordering::Acquire);
    if net_addr != 0 {
        let f: PedNetPlayerFn = core::mem::transmute(net_addr);
        let net = f(id, 0, 0);
        if plausible_ptr(net) {
            let floor_addr = net.wrapping_add(OFF_NET_WANTED_FLOOR);
            if safe_read::<u32>(floor_addr).is_some() {
                core::ptr::write_volatile(floor_addr as *mut u32, 0);
            }
        }
    }
    if let Some(wanted) = wanted_component(id) {
        let heat_addr = wanted.wrapping_add(OFF_WANTED_HEAT);
        if safe_read::<i32>(heat_addr).is_some() {
            core::ptr::write_volatile(heat_addr as *mut i32, 0);
        }
    }
}

// The engine setter updates both the cap and the heat threshold.
unsafe fn max_wanted(base: usize) -> Option<u32> {
    const GET_MAX: u64 = 0x1D48_67B5_2FB3_052E;
    if native_exists(GET_MAX) && let Some(v) = call_native(GET_MAX, &[])
        && v[0] as u32 <= 6 {
        return Some(v[0] as u32);
    }
    if RVA_MAX_WANTED_LEVEL + 4 > IMAGE_SIZE.load(Ordering::Acquire) {
        return None;
    }
    safe_read::<u32>(base + RVA_MAX_WANTED_LEVEL).filter(|&n| n <= 6)
}

unsafe fn wanted_log(base: usize, level: i32, before: Option<u32>, ok: bool, path: &str) {
    let (mut live, mut heat, mut heat_points, mut floor) = (-1, -1, None, None);
    if let Some((_, id)) = local_ped(base) {
        live = read_wanted_state(id);
        heat = read_heat_level(id);
        heat_points = wanted_heat_points(id);
        floor = wanted_floor(id);
    }
    let threshold = safe_read::<u16>(base + RVA_WANTED_THRESHOLD);
    let threshold_text = threshold.map_or_else(|| "NA".to_string(), |v| format!("{v:#x}"));
    crate::log_tagged("player", &format!(
        "wanted: {path} level={level} max_before={before:?} max_after={:?} threshold={threshold_text} native_ok={ok} readback_level={live} heat={heat} heat_points={heat_points:?} floor={floor:?}",
        max_wanted(base)));
}

// The game recomputes wanted level (0x5F2C) from the heat value (0x5F28)
// against the per-level threshold table (0x9B1520). Setting only 0x5F2C is
// overwritten back to 5 on the next wanted update.
unsafe fn write_heat_level(id: u32, level: i32) {
    let level = level.clamp(0, 6);
    let Some(wanted) = wanted_component(id) else {
        return;
    };
    let heat_addr = wanted.wrapping_add(OFF_WANTED_HEAT);
    let level_addr = wanted.wrapping_add(OFF_WANTED_LEVEL);
    if level == 0 {
        if safe_read::<i32>(heat_addr).is_some() {
            core::ptr::write_volatile(heat_addr as *mut i32, 0);
        }
        if safe_read::<u32>(level_addr).is_some() {
            core::ptr::write_volatile(level_addr as *mut u32, 0);
        }
        return;
    }
    match wanted_threshold(level as u32) {
        Some(points) => {
            if safe_read::<i32>(heat_addr).is_some() {
                core::ptr::write_volatile(heat_addr as *mut i32, points);
            }
            if safe_read::<u32>(level_addr).is_some() {
                core::ptr::write_volatile(level_addr as *mut u32, level as u32);
            }
        }
        None => {
            if safe_read::<u32>(level_addr).is_some() {
                core::ptr::write_volatile(level_addr as *mut u32, level as u32);
            }
        }
    }
}

unsafe fn apply_wanted(base: usize, level: i32, report: bool) {
    let Some((ped, id)) = local_ped(base) else {
        return;
    };
    let set_addr = FN_SET_WANTED.load(Ordering::Acquire);
    if set_addr == 0 {
        return;
    }
    let set_fn: SetWantedFn = core::mem::transmute(set_addr);
    let manual = report && !no_police();
    let before = if manual { max_wanted(base) } else { None };
    let mut ok = true;
    if level == 6 {
        ok = CAP_WANTED_MAX.load(Ordering::Acquire)
            && call_native(NAT_SET_MAX_WANTED_LEVEL, &[6]).is_some();
        // Only dispatch the game event on the first change; holding 6 must not
        // enqueue a new wanted event every time the game recomputes 5.
        if !LOGGED_SIX.load(Ordering::Acquire) {
            set_fn(ped, 6, 1, 1, 1);
        }
        write_heat_level(id, 6);
    }
    let now = read_wanted_state(id);
    let heat = read_heat_level(id);
    if level != 6 && ((now >= 0 && now != level) || (heat >= 0 && heat != level)) {
        let cur = now.max(heat);
        let lower = if level < cur { 1 } else { 0 };
        set_fn(ped, level, lower, 1, 1);
        if heat > level {
            write_heat_level(id, level);
        }
    }
    if level == 0 {
        if CAP_CLEAR_WANTED_NAT.load(Ordering::Acquire)
            && let Some(me) = player_handle()
        {
            let _ = call_native(NAT_CLEAR_PLAYER_WANTED_LEVEL, &[me[0], me[1]]);
        }
        clear_heat(ped, id);
    }
    let after = read_wanted_state(id);
    let after_heat = read_heat_level(id);
    if manual {
        let action = if level == 6 && LOGGED_SIX.load(Ordering::Acquire) {
            "reassert 6 after poll=5"
        } else {
            "change police_ignore=false disable=false"
        };
        wanted_log(base, level, before, ok, action);
    }
    let combined = after.max(after_heat);
    if combined >= 0 {
        WANTED_LIVE.store(combined.clamp(0, 6), Ordering::Release);
    } else if level == 0 {
        WANTED_LIVE.store(0, Ordering::Release);
    }
}

/// Game-state readback around the shared wanted/heat clear path.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct WantedSnapshot {
    /// Wanted level field (CPedECS_C4A + 0x5F2C).
    pub level: i32,
    /// Heat-derived wanted level from +0x5F28.
    pub heat: i32,
    /// Network wanted floor when the ped network component is readable.
    pub floor: Option<u32>,
}

impl WantedSnapshot {
    pub(crate) fn combined(self) -> i32 {
        self.level.max(self.heat)
    }

    pub(crate) fn cleared(self) -> bool {
        self.combined() == 0 && self.floor.unwrap_or(0) == 0
    }
}

/// Reads the current wanted/heat state for verification; `None` when the
/// player ped or verified wanted readers are unavailable.
pub(crate) unsafe fn wanted_snapshot() -> Option<WantedSnapshot> {
    let base = BASE_ADDR.load(Ordering::Acquire);
    if base == 0 || !CAP_WANTED.load(Ordering::Acquire) {
        return None;
    }
    let (_, id) = local_ped(base)?;
    let level = read_wanted_state(id);
    let heat = read_heat_level(id);
    if level < 0 || heat < 0 {
        return None;
    }
    Some(WantedSnapshot {
        level,
        heat,
        floor: wanted_floor(id),
    })
}

/// Runs the same engine clear path as Clean Stolen Vehicle
/// (`apply_wanted(0)` -> SetWanted level 0 + PLAYER::CLEAR_PLAYER_WANTED_LEVEL
/// + clear_heat) without emitting the per-call `wanted:` log. The crime action
/// drives its bounded retries and writes one terminal readback line.
pub(crate) unsafe fn clear_wanted_once() -> Option<WantedSnapshot> {
    let base = BASE_ADDR.load(Ordering::Acquire);
    if base == 0 || !CAP_WANTED.load(Ordering::Acquire) {
        return None;
    }
    HOLD_SIX.store(false, Ordering::Release);
    LOGGED_SIX.store(false, Ordering::Release);
    // Cancel any queued slider target so it cannot re-raise the cleared level.
    WANTED_REQ.store(-1, Ordering::Release);
    apply_wanted(base, 0, false);
    wanted_snapshot()
}

#[derive(Clone, Copy, Debug)]
struct VitalPart {
    before: f32,
    after: f32,
    max: f32,
    // Max before this feature applied the consumable buff entry (equal to max
    // when no buff was added or the buff was already active naturally).
    base_max: f32,
    // Consumable buff entry (stamina id 0xB / focus id 0xC) is present.
    buff: bool,
    read: bool,
    ok: bool,
}

impl VitalPart {
    fn unreadable() -> Self {
        Self {
            before: 0.0,
            after: 0.0,
            max: 0.0,
            base_max: 0.0,
            buff: false,
            read: false,
            ok: false,
        }
    }

    fn plain(before: f32, after: f32, max: f32, ok: bool) -> Self {
        Self {
            before,
            after,
            max,
            base_max: max,
            buff: false,
            read: true,
            ok,
        }
    }
}

/// Diagnostics appended to the restore_vitals log line so the next live test
/// proves which ability slot/view the HUD and the mod both used.
#[derive(Clone, Copy, Debug)]
struct FocusDiag {
    slot: i32,
    type0: i32,
    type1: i32,
    subview: bool,
    hud_selected: bool,
    view38: f32,
    view3c: f32,
    view40: f32,
    hud_fill: f32,
    setter_called: bool,
}

impl FocusDiag {
    fn unknown() -> Self {
        Self {
            slot: -1,
            type0: -1,
            type1: -1,
            subview: false,
            hud_selected: false,
            view38: 0.0,
            view3c: 0.0,
            view40: 0.0,
            hud_fill: 0.0,
            setter_called: false,
        }
    }
}

#[derive(Clone, Copy)]
struct VitalsReport {
    health: VitalPart,
    energy: VitalPart,
    focus: VitalPart,
    focus_diag: FocusDiag,
    no_player: bool,
}

impl VitalsReport {
    fn no_player() -> Self {
        Self {
            health: VitalPart::unreadable(),
            energy: VitalPart::unreadable(),
            focus: VitalPart::unreadable(),
            focus_diag: FocusDiag::unknown(),
            no_player: true,
        }
    }

    fn ok(&self) -> bool {
        self.reason() == "ok"
    }

    /// Restore Vitals and Keep Vitals Full ON share the same success criteria:
    /// Health must be full, and Energy/Focus must have their buff entries active
    /// AND be full at the resulting buffed max. Reporting ok on base-only values
    /// while the bonus/buffed caps are absent is a failure.
    fn reason(&self) -> &'static str {
        keep_on_reason(&self.health, &self.energy, &self.focus, self.no_player)
    }
}

fn vital_full(cur: f32, max: f32) -> bool {
    max > 0.0 && cur + VITAL_FULL_EPS >= max
}

fn fmt_vital(v: f32) -> String {
    if !v.is_finite() {
        return "0".into();
    }
    let rounded = v.round();
    if (v - rounded).abs() < 0.05 {
        if rounded == 0.0 {
            "0".into()
        } else {
            format!("{rounded:.0}")
        }
    } else {
        format!("{v:.1}")
    }
}

fn focus_sel_label(d: &FocusDiag) -> &'static str {
    if d.slot < 0 {
        "none"
    } else if d.hud_selected {
        "hud"
    } else {
        "fallback"
    }
}

fn restore_log_line(r: &VitalsReport) -> String {
    format!(
        "player: restore_vitals health={}->{}/{} energy={}->{}/{} base_energy={} buff_energy={} focus={}->{}/{} base_focus={} buff_focus={} result={} reason={} focus_slot={} focus_types={}/{} focus_sub={} focus_sel={} focus_view={}/{}/{} focus_hud={:.2} focus_set={}",
        fmt_vital(r.health.before),
        fmt_vital(r.health.after),
        fmt_vital(r.health.max),
        fmt_vital(r.energy.before),
        fmt_vital(r.energy.after),
        fmt_vital(r.energy.max),
        fmt_vital(r.energy.base_max),
        r.energy.buff as u8,
        fmt_vital(r.focus.before),
        fmt_vital(r.focus.after),
        fmt_vital(r.focus.max),
        fmt_vital(r.focus.base_max),
        r.focus.buff as u8,
        if r.ok() { "ok" } else { "failed" },
        r.reason(),
        r.focus_diag.slot,
        r.focus_diag.type0,
        r.focus_diag.type1,
        r.focus_diag.subview as u8,
        focus_sel_label(&r.focus_diag),
        fmt_vital(r.focus_diag.view38),
        fmt_vital(r.focus_diag.view3c),
        fmt_vital(r.focus_diag.view40),
        r.focus_diag.hud_fill,
        r.focus_diag.setter_called as u8,
    )
}

fn keep_on_reason(
    h: &VitalPart,
    energy: &VitalPart,
    focus: &VitalPart,
    no_player: bool,
) -> &'static str {
    if no_player {
        "no_player"
    } else if !h.read {
        "health_unreadable"
    } else if !h.ok {
        "health_not_full"
    } else if !energy.read {
        "energy_unreadable"
    } else if !energy.buff {
        "energy_buff_missing"
    } else if !energy.ok {
        "energy_not_full"
    } else if !focus.read {
        "focus_unreadable"
    } else if !focus.buff {
        "focus_buff_missing"
    } else if !focus.ok {
        "focus_not_full"
    } else {
        "ok"
    }
}

fn keep_toggle_on_log_line(
    h: &VitalPart,
    energy: &VitalPart,
    focus: &VitalPart,
    no_player: bool,
) -> String {
    let reason = keep_on_reason(h, energy, focus, no_player);
    format!(
        "player: Keep Vitals Full toggled ON health={}->{}/{} energy={}->{}/{} base_energy={} buff_energy={} focus={}->{}/{} base_focus={} buff_focus={} result={} reason={}",
        fmt_vital(h.before),
        fmt_vital(h.after),
        fmt_vital(h.max),
        fmt_vital(energy.before),
        fmt_vital(energy.after),
        fmt_vital(energy.max),
        fmt_vital(energy.base_max),
        energy.buff as u8,
        fmt_vital(focus.before),
        fmt_vital(focus.after),
        fmt_vital(focus.max),
        fmt_vital(focus.base_max),
        focus.buff as u8,
        if reason == "ok" { "ok" } else { "failed" },
        reason,
    )
}

fn keep_off_log_line(
    energy: &VitalPart,
    focus: &VitalPart,
    result: &'static str,
    reason: &'static str,
) -> String {
    format!(
        "player: Keep Vitals Full toggled OFF energy={}->{}/{} base_energy={} buff_energy={} focus={}->{}/{} base_focus={} buff_focus={} result={} reason={}",
        fmt_vital(energy.before),
        fmt_vital(energy.after),
        fmt_vital(energy.max),
        fmt_vital(energy.base_max),
        energy.buff as u8,
        fmt_vital(focus.before),
        fmt_vital(focus.after),
        fmt_vital(focus.max),
        fmt_vital(focus.base_max),
        focus.buff as u8,
        result,
        reason,
    )
}

fn keep_reason(energy: &VitalPart, focus: &VitalPart) -> &'static str {
    if !energy.read {
        "energy_unreadable"
    } else if !energy.buff {
        "energy_buff_missing"
    } else if !energy.ok {
        "energy_not_full"
    } else if !focus.read {
        "focus_unreadable"
    } else if !focus.buff {
        "focus_buff_missing"
    } else if !focus.ok {
        "focus_not_full"
    } else {
        "ok"
    }
}

fn part_from_reading(reading: Option<(f32, f32)>) -> VitalPart {
    match reading {
        Some((cur, max)) => VitalPart::plain(cur, cur, max, vital_full(cur, max)),
        None => VitalPart::unreadable(),
    }
}

/// Whether a meter buff entry must be (re)applied: entry probe is authoritative
/// when available; otherwise fall back to the max dropping below the buffed max.
fn buff_needs_reapply(probe: Option<bool>, max: f32, buffed_max: f32) -> bool {
    match probe {
        Some(present) => !present,
        None => !(buffed_max > VITAL_FULL_EPS && max + VITAL_FULL_EPS >= buffed_max),
    }
}

fn buff_is_active(probe: Option<bool>, max: f32, buffed_max: f32) -> bool {
    match probe {
        Some(present) => present,
        None => buffed_max > VITAL_FULL_EPS && max + VITAL_FULL_EPS >= buffed_max,
    }
}

fn bits_f32(bits: u32) -> f32 {
    let v = f32::from_bits(bits);
    if v.is_finite() && v > 0.0 && v < 1.0e6 { v } else { 0.0 }
}

/// Base (unbuffed) max to report/keep for a bar. When this feature already
/// owns an active buff entry, keep the recorded pre-buff max so a second
/// Restore press or Keep ON does not overwrite base_energy/base_focus with the
/// buffed max; otherwise the pre-call max is the base (existing natural-buff
/// behavior).
fn buff_base_max(prev_owned: bool, buff_active: bool, cached_base: f32, orig_max: f32) -> f32 {
    if buff_active && prev_owned && cached_base > VITAL_FULL_EPS {
        cached_base
    } else {
        orig_max
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct KeepRefillPlan {
    energy: bool,
    focus: bool,
}

/// Keep Vitals Full only ever refills Energy and Focus; Health is filled once
/// when the switch turns on and is never read or written by the periodic tick.
fn keep_refill_plan(energy: Option<(f32, f32)>, focus: Option<(f32, f32)>) -> KeepRefillPlan {
    KeepRefillPlan {
        energy: energy.is_none_or(|(cur, max)| !vital_full(cur, max)),
        focus: focus.is_none_or(|(cur, max)| !vital_full(cur, max)),
    }
}

fn keep_vitals_log_line(energy: &VitalPart, focus: &VitalPart) -> String {
    format!(
        "player: keep_vitals refill_failed energy={}->{}/{} base_energy={} buff_energy={} focus={}->{}/{} base_focus={} buff_focus={} reason={}",
        fmt_vital(energy.before),
        fmt_vital(energy.after),
        fmt_vital(energy.max),
        fmt_vital(energy.base_max),
        energy.buff as u8,
        fmt_vital(focus.before),
        fmt_vital(focus.after),
        fmt_vital(focus.max),
        fmt_vital(focus.base_max),
        focus.buff as u8,
        keep_reason(energy, focus),
    )
}

unsafe fn read_health(me: [u64; 2]) -> Option<(f32, f32)> {
    let cur = call_native(NAT_GET_ENTITY_HEALTH, &[me[0], me[1]])?;
    let max = call_native(NAT_GET_ENTITY_MAX_HEALTH, &[me[0], me[1], 0])?;
    let cur = (cur[0] as u32) as i32 as f32;
    let max = (max[0] as u32) as i32 as f32;
    if cur.is_finite()
        && max.is_finite()
        && max >= 1.0
        && max < 1.0e6
        && cur >= -1.0
        && cur <= max + 1.0
    {
        Some((cur.max(0.0), max))
    } else {
        None
    }
}

unsafe fn fill_health(me: [u64; 2]) -> VitalPart {
    let Some((before, max)) = read_health(me) else {
        return VitalPart::unreadable();
    };
    let mut after = before;
    if before + HEALTH_FULL_EPS < max {
        let hp = max.round().max(0.0) as u32 as u64;
        let _ = call_native(NAT_SET_ENTITY_HEALTH, &[me[0], me[1], hp, 0, 0, 0, 0]);
        after = read_health(me).map(|(cur, _)| cur).unwrap_or(before);
    }
    let ok = max > 0.0 && after + HEALTH_FULL_EPS >= max;
    VitalPart::plain(before, after, max, ok)
}

unsafe fn read_energy(me: [u64; 2]) -> Option<(f32, f32)> {
    let cur = call_native(NAT_GET_PED_STAMINA, &[me[0], me[1]])?;
    let max = call_native(NAT_GET_PED_MAX_STAMINA, &[me[0], me[1]])?;
    let cur = f32::from_bits(cur[0] as u32);
    let max = f32::from_bits(max[0] as u32);
    if cur.is_finite()
        && max.is_finite()
        && max > VITAL_FULL_EPS
        && max < 1.0e6
        && cur >= -VITAL_FULL_EPS
        && cur <= max + 1.0
    {
        Some((cur.max(0.0), max))
    } else {
        None
    }
}

unsafe fn fill_energy(me: [u64; 2]) -> VitalPart {
    let Some((before, max)) = read_energy(me) else {
        return VitalPart::unreadable();
    };
    let mut after = before;
    if before + VITAL_FULL_EPS < max {
        let delta = (max - before).max(0.0);
        let _ = call_native(NAT_CHANGE_PED_STAMINA, &[me[0], me[1], fbits(delta)]);
        after = read_energy(me).map(|(cur, _)| cur).unwrap_or(before);
    }
    let ok = vital_full(after, max);
    VitalPart::plain(before, after, max, ok)
}

unsafe fn read_focus_amount(me: [u64; 2], index: u64) -> Option<f32> {
    let out = call_native(
        NAT_GET_PLAYER_SPECIAL_ABILITY_AMOUNT,
        &[me[0], me[1], index],
    )?;
    let cur = f32::from_bits(out[0] as u32);
    (cur.is_finite() && cur >= -VITAL_FULL_EPS && cur < 1.0e6).then_some(cur.max(0.0))
}

/// Focus/ability target resolved exactly like the HUD getter 0x388AC0:
/// `0x4E737F0([info+0x70], [info+0x78], 2)` picks the ability object whose
/// kind ([ability+0x68]) is 2. The meter getter/setter natives index the raw
/// ability slot ([info+0x70+idx*8]), so `slot` is the index matching that
/// selected object; `view` is 0x388C40(ability), which also resolves the
/// alternate sub-view when `[ability+0xac] & 0x10` is set.
#[derive(Clone, Copy, Debug)]
struct FocusTarget {
    slot: u8,
    view: usize,
    type0: i32,
    type1: i32,
    subview: bool,
    hud_selected: bool,
}

fn focus_slot_index(selected: usize, slot0: usize, slot1: usize) -> u8 {
    if selected != 0 && selected == slot1 && selected != slot0 {
        1
    } else {
        0
    }
}

fn focus_fallback_slot(type0: Option<i32>, type1: Option<i32>) -> u8 {
    if type0 == Some(FOCUS_ABILITY_TYPE) {
        0
    } else if type1 == Some(FOCUS_ABILITY_TYPE) {
        1
    } else {
        0
    }
}

/// HUD Focus normalized fill 0x388C80: current / [view+0x38] clamped 0..1
/// (0 when +0x38 <= 0). The bar is visually full once current >= +0x38,
/// even though the engine fraction setter fills to the +0x3c cap aggregate.
fn focus_hud_fill(cur: f32, view38: f32) -> f32 {
    if !cur.is_finite() || !view38.is_finite() || view38 <= 0.0 {
        return 0.0;
    }
    let r = cur / view38;
    if r < 0.0 { 0.0 } else { r.min(1.0) }
}

unsafe fn focus_target(base: usize) -> Option<FocusTarget> {
    let info_addr = FN_PLAYER_INFO_FROM_ID.load(Ordering::Acquire);
    let view_addr = FN_SPECIAL_ABILITY_VIEW.load(Ordering::Acquire);
    if info_addr == 0 || view_addr == 0 {
        return None;
    }
    let (_, id) = local_ped(base)?;
    let info_fn: PlayerInfoFromIdFn = core::mem::transmute(info_addr);
    let info = info_fn(id);
    if !plausible_ptr(info) {
        return None;
    }
    let raw0 = safe_read::<usize>(info.wrapping_add(0x70)).unwrap_or(0);
    let raw1 = safe_read::<usize>(info.wrapping_add(0x78)).unwrap_or(0);
    let slot0 = if plausible_ptr(raw0) { raw0 } else { 0 };
    let slot1 = if plausible_ptr(raw1) { raw1 } else { 0 };
    let type0 = if slot0 != 0 {
        safe_read::<i32>(slot0.wrapping_add(0x68)).unwrap_or(-1)
    } else {
        -1
    };
    let type1 = if slot1 != 0 {
        safe_read::<i32>(slot1.wrapping_add(0x68)).unwrap_or(-1)
    } else {
        -1
    };
    let mut ability = 0usize;
    let mut hud_selected = false;
    let selector_addr = FN_ABILITY_SELECTOR.load(Ordering::Acquire);
    if selector_addr != 0 && (slot0 != 0 || slot1 != 0) {
        let selector: AbilitySelectorFn = core::mem::transmute(selector_addr);
        let picked = selector(slot0, slot1, FOCUS_ABILITY_TYPE as u32);
        if plausible_ptr(picked) {
            ability = picked;
            hud_selected = true;
        }
    }
    if ability == 0 {
        let fallback = focus_fallback_slot(
            (slot0 != 0).then_some(type0),
            (slot1 != 0).then_some(type1),
        );
        ability = match fallback {
            1 if slot1 != 0 => slot1,
            _ if slot0 != 0 => slot0,
            _ if slot1 != 0 => slot1,
            _ => 0,
        };
    }
    if ability == 0 {
        return None;
    }
    let slot = focus_slot_index(ability, slot0, slot1);
    let subview = safe_read::<u8>(ability.wrapping_add(0xac))
        .map(|b| b & 0x10 != 0)
        .unwrap_or(false);
    let view_fn: SpecialAbilityViewFn = core::mem::transmute(view_addr);
    let view = view_fn(ability);
    if !plausible_ptr(view) {
        return None;
    }
    Some(FocusTarget {
        slot,
        view,
        type0,
        type1,
        subview,
        hud_selected,
    })
}

unsafe fn focus_view_fields(view: usize) -> (f32, f32, f32) {
    (
        safe_read::<f32>(view.wrapping_add(0x38)).unwrap_or(0.0),
        safe_read::<f32>(view.wrapping_add(0x3c)).unwrap_or(0.0),
        safe_read::<f32>(view.wrapping_add(0x40)).unwrap_or(0.0),
    )
}

unsafe fn stamina_view(base: usize) -> Option<usize> {
    let comp_addr = FN_STAMINA_COMPONENT.load(Ordering::Acquire);
    let meter_addr = FN_METER_FROM_COMPONENT.load(Ordering::Acquire);
    if comp_addr == 0 || meter_addr == 0 {
        return None;
    }
    let (_, id) = local_ped(base)?;
    let comp_fn: StaminaComponentFn = core::mem::transmute(comp_addr);
    let comp = comp_fn(id);
    if !plausible_ptr(comp) {
        return None;
    }
    let meter_fn: MeterViewFn = core::mem::transmute(meter_addr);
    let view = meter_fn(comp);
    plausible_ptr(view).then_some(view)
}

/// Meter view layout: +0x04 entry count, +0x08 entry array (stride 0x44),
/// entry id plaintext at +0x00. Read-only probe for the buff entries.
unsafe fn meter_has_entry(view: usize, entry_id: u32) -> Option<bool> {
    let count = safe_read::<u32>(view.wrapping_add(4))?;
    if count > 64 {
        return None;
    }
    if count == 0 {
        return Some(false);
    }
    let entries = safe_read::<usize>(view.wrapping_add(8))?;
    if !plausible_ptr(entries) {
        return None;
    }
    for i in 0..count as usize {
        let id = safe_read::<u32>(entries.wrapping_add(i * 0x44))?;
        if id == entry_id {
            return Some(true);
        }
    }
    Some(false)
}

unsafe fn stamina_buff_probe(base: usize) -> Option<bool> {
    meter_has_entry(stamina_view(base)?, STAMINA_BUFF_ENTRY_ID)
}

unsafe fn focus_buff_probe(base: usize) -> Option<bool> {
    meter_has_entry(focus_target(base)?.view, FOCUS_BUFF_ENTRY_ID)
}

/// Focus/ability fill cap from the ability stat view fields: the engine
/// fraction setter 0x282FC10 (`_SET_PLAYER_SPECIAL_ABILITY_METER`) picks
/// `[view+0x3c]` when it is positive, else `[view+0x38]`, and fills entries up
/// to their cap aggregate through `0x186A850(view, v, 1)`.
/// Live proof (22:19 session, build 87746c09): the view reported +0x38 = 17
/// (base) / 22 (buff entry 0xC) while +0x3c was 20 / 25.  With the old read of
/// +0x38 only, Focus current 17 matched max 17, so Restore skipped the setter
/// and the player's Focus stayed at the partially filled 17/20 (Keep ON filled
/// it to 25 and looked maximized).  `0x8DC4A0` stores `sum min(A*B, C)` in
/// +0x38 and `sum C` in +0x3c; `0x186A850` with r8=1 fills each entry to C.
fn focus_active_cap(base_max: f32, cap_max: f32) -> Option<f32> {
    for v in [cap_max, base_max] {
        if v.is_finite() && v > VITAL_FULL_EPS && v < 1.0e6 {
            return Some(v);
        }
    }
    None
}

/// Whether a Focus readback is plausible for a one-shot/keep refill. `cur`
/// may sit above the base +0x38 effective max (up to the +0x3c cap after the
/// metering setter or a buff withdrawal), so do not reject over-max values as
/// unreadable; only reject non-finite/absurd values.
fn focus_reading_valid(cur: f32, max: f32) -> bool {
    cur.is_finite()
        && max.is_finite()
        && max > VITAL_FULL_EPS
        && max < 1.0e6
        && cur >= -VITAL_FULL_EPS
        && cur < 1.0e6
}

unsafe fn read_focus(base: usize, me: [u64; 2]) -> Option<(f32, f32)> {
    let target = focus_target(base)?;
    let cur = read_focus_amount(me, target.slot as u64)?;
    let (base_max, cap_max, _) = focus_view_fields(target.view);
    let mut max = focus_active_cap(base_max, cap_max);
    if let Some(m) = max {
        FOCUS_MAX_BITS.store(m.to_bits(), Ordering::Release);
    } else {
        let cached = f32::from_bits(FOCUS_MAX_BITS.load(Ordering::Acquire));
        if cached.is_finite() && cached > VITAL_FULL_EPS && cached < 1.0e6 {
            max = Some(cached);
        }
    }
    let max = max?;
    focus_reading_valid(cur, max).then_some((cur, max))
}

/// 0x4508320 -> 0x282FC10: sets Focus current to fraction * active cap
/// (`[view+0x3c]` when positive, else `[view+0x38]`) through the engine's
/// 0x186A850(view, v, 1) setter, which fills entries up to their cap sum.
unsafe fn set_special_ability_fraction(me: [u64; 2], index: u64, fraction: f32) -> bool {
    if !native_exists(NAT_SET_SPECIAL_ABILITY_FRACTION) {
        return false;
    }
    call_native(
        NAT_SET_SPECIAL_ABILITY_FRACTION,
        &[me[0], me[1], index, fbits(fraction)],
    )
    .is_some()
}

unsafe fn charge_special_ability(me: [u64; 2], index: u64) {
    // VI_CHARGE_SPECIAL_ABILITY multiplies its delta by ability+0x50, which the
    // base constructor initializes to -1.0 (a negative delta is ignored).
    // VI_FILL_PLAYER_SPECIAL_ABILITY_PART (part 0) sets that multiplier to 1.0
    // first, matching the script call sequence. Both natives take the slot index.
    let _ = call_native(NAT_FILL_SPECIAL_ABILITY_PART, &[me[0], me[1], index, 0]);
    let _ = call_native(
        NAT_CHARGE_SPECIAL_ABILITY,
        &[me[0], me[1], index, fbits(1.0), 0, 0],
    );
}

unsafe fn fill_focus(base: usize, me: [u64; 2]) -> (VitalPart, FocusDiag) {
    let mut diag = FocusDiag::unknown();
    let Some(target) = focus_target(base) else {
        // The amount native may still work when the cap view RVA is unavailable.
        let Some(before) = read_focus_amount(me, 0) else {
            return (VitalPart::unreadable(), diag);
        };
        diag.slot = 0;
        let setter = set_special_ability_fraction(me, 0, 1.0);
        diag.setter_called = setter;
        if !setter {
            charge_special_ability(me, 0);
        }
        let after = read_focus_amount(me, 0).unwrap_or(before);
        diag.view40 = after;
        if after > before + VITAL_FULL_EPS {
            let max = after;
            FOCUS_MAX_BITS.store(max.to_bits(), Ordering::Release);
            return (VitalPart::plain(before, after, max, true), diag);
        }
        return (VitalPart::unreadable(), diag);
    };
    diag.slot = target.slot as i32;
    diag.type0 = target.type0;
    diag.type1 = target.type1;
    diag.subview = target.subview;
    diag.hud_selected = target.hud_selected;
    let (view38, view3c, _) = focus_view_fields(target.view);
    let Some((before, max_before)) = read_focus_amount(me, target.slot as u64)
        .zip(focus_active_cap(view38, view3c))
    else {
        // Cap unreadable but the amount native works: try filling once and
        // accept a strict increase as the new max (legacy fallback).
        let Some(before) = read_focus_amount(me, target.slot as u64) else {
            return (VitalPart::unreadable(), diag);
        };
        let setter = set_special_ability_fraction(me, target.slot as u64, 1.0);
        diag.setter_called = setter;
        if !setter {
            charge_special_ability(me, target.slot as u64);
        }
        let after = read_focus_amount(me, target.slot as u64).unwrap_or(before);
        let (v38, v3c, v40) = focus_view_fields(target.view);
        diag.view38 = v38;
        diag.view3c = v3c;
        diag.view40 = v40;
        diag.hud_fill = focus_hud_fill(after, v38);
        if after > before + VITAL_FULL_EPS {
            let max = after;
            FOCUS_MAX_BITS.store(max.to_bits(), Ordering::Release);
            return (VitalPart::plain(before, after, max, true), diag);
        }
        return (VitalPart::unreadable(), diag);
    };
    let mut after = before;
    if before + VITAL_FULL_EPS < max_before {
        let setter = set_special_ability_fraction(me, target.slot as u64, 1.0);
        diag.setter_called = setter;
        if !setter {
            charge_special_ability(me, target.slot as u64);
        }
        after = read_focus_amount(me, target.slot as u64).unwrap_or(before);
    }
    let (view38_after, view3c_after, view40_after) = focus_view_fields(target.view);
    diag.view38 = view38_after;
    diag.view3c = view3c_after;
    diag.view40 = view40_after;
    diag.hud_fill = focus_hud_fill(after, view38_after);
    let mut max = focus_active_cap(view38_after, view3c_after).unwrap_or(max_before);
    if after > max + VITAL_FULL_EPS {
        max = after;
        FOCUS_MAX_BITS.store(max.to_bits(), Ordering::Release);
    }
    let ok = vital_full(after, max);
    if ok {
        FOCUS_MAX_BITS.store(max.to_bits(), Ordering::Release);
    }
    (VitalPart::plain(before, after, max, ok), diag)
}

/// 0x4508430 -> 0x4510230: adds/removes the stamina buff entry (id 0xB) from
/// the ped config in the stamina meter. Same native scripts call when a
/// consumable buffs stamina ("Stamina buffed").
unsafe fn set_stamina_buff(me: [u64; 2], on: bool) -> bool {
    if !native_exists(NAT_STAMINA_BUFF) {
        return false;
    }
    call_native(NAT_STAMINA_BUFF, &[me[0], me[1], u64::from(on), 0]).is_some()
}

/// 0x45082A0 -> 0x45103C0: adds/removes the Focus buff entry (id 0xC) from
/// the ped config in the special-ability meter ("Focus buffed").
unsafe fn set_focus_buff(me: [u64; 2], on: bool) -> bool {
    if !native_exists(NAT_FOCUS_BUFF) {
        return false;
    }
    call_native(NAT_FOCUS_BUFF, &[me[0], me[1], u64::from(on), 0]).is_some()
}

fn stamp_stamina_part(base: usize, part: &mut VitalPart, base_max: f32) {
    if !part.read {
        return;
    }
    let buffed = f32::from_bits(KEEP_ENERGY_BUFFED_BITS.load(Ordering::Acquire));
    part.base_max = if base_max > VITAL_FULL_EPS {
        base_max
    } else {
        part.max
    };
    part.buff = buff_is_active(unsafe { stamina_buff_probe(base) }, part.max, buffed);
}

fn stamp_focus_part(base: usize, part: &mut VitalPart, base_max: f32) {
    if !part.read {
        return;
    }
    let buffed = f32::from_bits(KEEP_FOCUS_BUFFED_BITS.load(Ordering::Acquire));
    part.base_max = if base_max > VITAL_FULL_EPS {
        base_max
    } else {
        part.max
    };
    part.buff = buff_is_active(unsafe { focus_buff_probe(base) }, part.max, buffed);
}

/// Applies the stamina consumable buff entry if absent, fills stamina to the
/// resulting max and records base/buffed max for logs and OFF cleanup.
unsafe fn buffed_stamina_part(base: usize, me: [u64; 2]) -> VitalPart {
    if !CAP_VITAL_ENERGY.load(Ordering::Acquire) {
        return VitalPart::unreadable();
    }
    let orig = read_energy(me);
    let orig_max = orig.map(|(_, m)| m).unwrap_or(0.0);
    let probe_before = stamina_buff_probe(base);
    let prev_owned = KEEP_STAMINA_BUFF_OWNED.load(Ordering::Acquire);
    let mut buff_active = probe_before == Some(true);
    let mut owned = prev_owned;
    if !buff_active {
        let _ = set_stamina_buff(me, true);
        let probe_after = stamina_buff_probe(base);
        let max_after = read_energy(me).map(|(_, m)| m).unwrap_or(0.0);
        buff_active = probe_after == Some(true)
            || (probe_after.is_none() && max_after > orig_max + VITAL_FULL_EPS);
        owned = buff_active;
    }
    KEEP_STAMINA_BUFF_OWNED.store(owned, Ordering::Release);
    let cached_base = bits_f32(KEEP_ENERGY_BASE_BITS.load(Ordering::Acquire));
    let base_max = buff_base_max(prev_owned, buff_active, cached_base, orig_max);
    KEEP_ENERGY_BASE_BITS.store(base_max.to_bits(), Ordering::Release);
    let mut part = fill_energy(me);
    if part.read {
        part.before = orig.map(|(c, _)| c).unwrap_or(part.before);
        part.base_max = base_max;
        part.buff = buff_active;
        KEEP_ENERGY_BUFFED_BITS.store(part.max.to_bits(), Ordering::Release);
    }
    part
}

/// Same for Focus: adds buff entry id 0xC, then fills via the engine fraction
/// setter to the buffed cap aggregate (+0x3c) max.
unsafe fn buffed_focus_part(base: usize, me: [u64; 2]) -> (VitalPart, FocusDiag) {
    if !CAP_VITAL_FOCUS.load(Ordering::Acquire) {
        return (VitalPart::unreadable(), FocusDiag::unknown());
    }
    let orig = read_focus(base, me);
    let orig_max = orig.map(|(_, m)| m).unwrap_or(0.0);
    let probe_before = focus_buff_probe(base);
    let prev_owned = KEEP_FOCUS_BUFF_OWNED.load(Ordering::Acquire);
    let mut buff_active = probe_before == Some(true);
    let mut owned = prev_owned;
    if !buff_active {
        let _ = set_focus_buff(me, true);
        let probe_after = focus_buff_probe(base);
        let max_after = read_focus(base, me).map(|(_, m)| m).unwrap_or(0.0);
        buff_active = probe_after == Some(true)
            || (probe_after.is_none() && max_after > orig_max + VITAL_FULL_EPS);
        owned = buff_active;
    }
    KEEP_FOCUS_BUFF_OWNED.store(owned, Ordering::Release);
    let cached_base = bits_f32(KEEP_FOCUS_BASE_BITS.load(Ordering::Acquire));
    let base_max = buff_base_max(prev_owned, buff_active, cached_base, orig_max);
    KEEP_FOCUS_BASE_BITS.store(base_max.to_bits(), Ordering::Release);
    let (mut part, diag) = fill_focus(base, me);
    if part.read {
        part.before = orig.map(|(c, _)| c).unwrap_or(part.before);
        part.base_max = base_max;
        part.buff = buff_active;
        KEEP_FOCUS_BUFFED_BITS.store(part.max.to_bits(), Ordering::Release);
    }
    (part, diag)
}

/// Shared one-shot apply/refill path used by both Restore Vitals (run once)
/// and Keep Vitals Full toggle ON (then maintained by the periodic tick). It
/// fills Health, applies the stamina/focus consumable buff entries if absent,
/// and fills Energy/Focus to the resulting buffed maxima.
unsafe fn apply_vitals_once(base: usize, me: [u64; 2]) -> VitalsReport {
    let health = if CAP_VITAL_HEALTH.load(Ordering::Acquire) {
        fill_health(me)
    } else {
        VitalPart::unreadable()
    };
    let energy = if CAP_VITAL_ENERGY.load(Ordering::Acquire) {
        buffed_stamina_part(base, me)
    } else {
        VitalPart::unreadable()
    };
    let (focus, focus_diag) = if CAP_VITAL_FOCUS.load(Ordering::Acquire) {
        buffed_focus_part(base, me)
    } else {
        (VitalPart::unreadable(), FocusDiag::unknown())
    };
    VitalsReport {
        health,
        energy,
        focus,
        focus_diag,
        no_player: false,
    }
}

/// Restores Health, Energy (stamina) and Focus (special ability) using the
/// exact same apply/refill path as Keep Vitals Full ON, once. The stamina and
/// focus bonus buff entries are applied if absent and left active afterwards;
/// Armour/ped vital slots are not touched.
unsafe fn restore_vitals(base: usize) -> VitalsReport {
    let Some(me) = player_handle() else {
        return VitalsReport::no_player();
    };
    apply_vitals_once(base, me)
}

/// One-time Health fill for switching Keep Vitals Full on, plus applying the
/// food/drink stamina/focus buff entries and filling both bars. Later ticks
/// never touch Health again; toggle OFF releases the buff entries we added.
unsafe fn keep_vitals_toggle_on(base: usize) {
    let Some(me) = player_handle() else {
        crate::log_tagged(
            "player",
            &keep_toggle_on_log_line(
                &VitalPart::unreadable(),
                &VitalPart::unreadable(),
                &VitalPart::unreadable(),
                true,
            ),
        );
        return;
    };
    let report = apply_vitals_once(base, me);
    crate::log_tagged(
        "player",
        &keep_toggle_on_log_line(&report.health, &report.energy, &report.focus, false),
    );
}

unsafe fn reapply_stamina_buff(base: usize, me: [u64; 2]) -> bool {
    if !CAP_VITAL_ENERGY.load(Ordering::Acquire) {
        return false;
    }
    let probe = stamina_buff_probe(base);
    let max = read_energy(me).map(|(_, m)| m).unwrap_or(0.0);
    let buffed = f32::from_bits(KEEP_ENERGY_BUFFED_BITS.load(Ordering::Acquire));
    if !buff_needs_reapply(probe, max, buffed) {
        return false;
    }
    let _ = set_stamina_buff(me, true);
    let probe_after = stamina_buff_probe(base);
    let max_after = read_energy(me).map(|(_, m)| m).unwrap_or(0.0);
    let active = probe_after == Some(true)
        || (probe_after.is_none()
            && max_after > VITAL_FULL_EPS
            && (buffed <= VITAL_FULL_EPS || max_after + VITAL_FULL_EPS >= buffed));
    if active {
        KEEP_STAMINA_BUFF_OWNED.store(true, Ordering::Release);
        if max_after > VITAL_FULL_EPS {
            KEEP_ENERGY_BUFFED_BITS.store(max_after.to_bits(), Ordering::Release);
        }
    }
    active
}

unsafe fn reapply_focus_buff(base: usize, me: [u64; 2]) -> bool {
    if !CAP_VITAL_FOCUS.load(Ordering::Acquire) {
        return false;
    }
    let probe = focus_buff_probe(base);
    let max = read_focus(base, me).map(|(_, m)| m).unwrap_or(0.0);
    let buffed = f32::from_bits(KEEP_FOCUS_BUFFED_BITS.load(Ordering::Acquire));
    if !buff_needs_reapply(probe, max, buffed) {
        return false;
    }
    let _ = set_focus_buff(me, true);
    let probe_after = focus_buff_probe(base);
    let max_after = read_focus(base, me).map(|(_, m)| m).unwrap_or(0.0);
    let active = probe_after == Some(true)
        || (probe_after.is_none()
            && max_after > VITAL_FULL_EPS
            && (buffed <= VITAL_FULL_EPS || max_after + VITAL_FULL_EPS >= buffed));
    if active {
        KEEP_FOCUS_BUFF_OWNED.store(true, Ordering::Release);
        if max_after > VITAL_FULL_EPS {
            KEEP_FOCUS_BUFFED_BITS.store(max_after.to_bits(), Ordering::Release);
        }
    }
    active
}

/// Periodic Keep Vitals Full maintenance. Health is deliberately absent: it is
/// filled once on toggle ON and left alone afterwards so damage and death work.
/// The stamina/focus food/drink buff entries are re-applied if the game
/// dropped them (e.g. after wasted/respawn) and both bars are refilled to the
/// buffed max when drained.
unsafe fn keep_vitals_tick(base: usize) {
    let Some(me) = player_handle() else {
        return;
    };
    let reapplied_energy = reapply_stamina_buff(base, me);
    let reapplied_focus = reapply_focus_buff(base, me);
    if reapplied_energy || reapplied_focus {
        let now = GetTickCount64();
        let last = LAST_KEEP_VITALS_BUFF_LOG_MS.load(Ordering::Acquire);
        if now.saturating_sub(last) >= KEEP_VITALS_FAIL_LOG_MS {
            LAST_KEEP_VITALS_BUFF_LOG_MS.store(now, Ordering::Release);
            let em = read_energy(me).map(|(_, m)| m).unwrap_or(0.0);
            let fm = read_focus(base, me).map(|(_, m)| m).unwrap_or(0.0);
            crate::log_tagged(
                "player",
                &format!(
                    "player: keep_vitals buff_reapplied energy_buff={} focus_buff={} energy_max={} focus_max={}",
                    reapplied_energy as u8,
                    reapplied_focus as u8,
                    fmt_vital(em),
                    fmt_vital(fm),
                ),
            );
        }
    }
    let energy = if CAP_VITAL_ENERGY.load(Ordering::Acquire) {
        read_energy(me)
    } else {
        None
    };
    let focus = if CAP_VITAL_FOCUS.load(Ordering::Acquire) {
        read_focus(base, me)
    } else {
        None
    };
    let plan = keep_refill_plan(energy, focus);
    let base_energy = bits_f32(KEEP_ENERGY_BASE_BITS.load(Ordering::Acquire));
    let base_focus = bits_f32(KEEP_FOCUS_BASE_BITS.load(Ordering::Acquire));
    let mut energy_part = if plan.energy && CAP_VITAL_ENERGY.load(Ordering::Acquire) {
        fill_energy(me)
    } else {
        part_from_reading(energy)
    };
    stamp_stamina_part(base, &mut energy_part, base_energy);
    let mut focus_part = if plan.focus && CAP_VITAL_FOCUS.load(Ordering::Acquire) {
        fill_focus(base, me).0
    } else {
        part_from_reading(focus)
    };
    stamp_focus_part(base, &mut focus_part, base_focus);
    if !(energy_part.ok && energy_part.buff && focus_part.ok && focus_part.buff) {
        let now = GetTickCount64();
        let last = LAST_KEEP_VITALS_FAIL_MS.load(Ordering::Acquire);
        if now.saturating_sub(last) >= KEEP_VITALS_FAIL_LOG_MS {
            LAST_KEEP_VITALS_FAIL_MS.store(now, Ordering::Release);
            crate::log_tagged("player", &keep_vitals_log_line(&energy_part, &focus_part));
        }
    }
}

/// Stops Keep Vitals Full maintenance. Releases only the stamina/focus buff
/// entries this feature added (a naturally consumed buff is left alone) and
/// logs the readback proving normal max/current is back.
unsafe fn keep_vitals_toggle_off(base: usize) {
    let Some(me) = player_handle() else {
        crate::log_tagged(
            "player",
            &keep_off_log_line(
                &VitalPart::unreadable(),
                &VitalPart::unreadable(),
                "failed",
                "no_player",
            ),
        );
        return;
    };
    let before_energy = read_energy(me);
    let before_focus = read_focus(base, me);
    let owned_energy = KEEP_STAMINA_BUFF_OWNED.swap(false, Ordering::AcqRel);
    let owned_focus = KEEP_FOCUS_BUFF_OWNED.swap(false, Ordering::AcqRel);
    let mut native_ok = true;
    if owned_energy && !set_stamina_buff(me, false) {
        native_ok = false;
    }
    if owned_focus && !set_focus_buff(me, false) {
        native_ok = false;
    }
    let after_energy = read_energy(me);
    let after_focus = read_focus(base, me);
    let probe_energy = stamina_buff_probe(base);
    let probe_focus = focus_buff_probe(base);
    let base_energy = bits_f32(KEEP_ENERGY_BASE_BITS.load(Ordering::Acquire));
    let base_focus = bits_f32(KEEP_FOCUS_BASE_BITS.load(Ordering::Acquire));
    let buffed_energy = f32::from_bits(KEEP_ENERGY_BUFFED_BITS.load(Ordering::Acquire));
    let buffed_focus = f32::from_bits(KEEP_FOCUS_BUFFED_BITS.load(Ordering::Acquire));
    let mut energy_part = part_from_reading(after_energy);
    if energy_part.read {
        energy_part.before = before_energy.map(|(c, _)| c).unwrap_or(energy_part.before);
        energy_part.base_max = if base_energy > VITAL_FULL_EPS {
            base_energy
        } else {
            energy_part.max
        };
        energy_part.buff = buff_is_active(probe_energy, energy_part.max, buffed_energy);
    }
    let mut focus_part = part_from_reading(after_focus);
    if focus_part.read {
        focus_part.before = before_focus.map(|(c, _)| c).unwrap_or(focus_part.before);
        focus_part.base_max = if base_focus > VITAL_FULL_EPS {
            base_focus
        } else {
            focus_part.max
        };
        focus_part.buff = buff_is_active(probe_focus, focus_part.max, buffed_focus);
    }
    let reason = if !native_ok {
        "release_failed"
    } else if owned_energy && probe_energy == Some(true) {
        "energy_buff_still_active"
    } else if owned_focus && probe_focus == Some(true) {
        "focus_buff_still_active"
    } else {
        "ok"
    };
    KEEP_ENERGY_BUFFED_BITS.store(0, Ordering::Release);
    KEEP_FOCUS_BUFFED_BITS.store(0, Ordering::Release);
    crate::log_tagged(
        "player",
        &keep_off_log_line(
            &energy_part,
            &focus_part,
            if reason == "ok" { "ok" } else { "failed" },
            reason,
        ),
    );
}

#[test]
fn vitals_fill_thresholds() {
    assert!(!vital_full(99.0, 100.0));
    assert!(vital_full(99.995, 100.0));
    assert!(vital_full(100.0, 100.0));
    assert!(!vital_full(0.0, 0.0));
    assert!(!vital_full(10.0, 0.0));
    // Focus can exceed the +0x38 effective max up to the +0x3c cap aggregate.
    assert!(vital_full(20.0, 20.0));
    assert!(vital_full(25.0, 25.0));
    assert!(vital_full(20.5, 20.0));
}

#[test]
fn focus_active_cap_prefers_engine_cap_3c() {
    // Live base: view+0x38 = 17, view+0x3c = 20 -> the engine fraction setter
    // fills to 20, so 20 is the active max.
    assert_eq!(focus_active_cap(17.0, 20.0), Some(20.0));
    // Live buffed (entry id 0xC): +0x38 = 22, +0x3c = 25.
    assert_eq!(focus_active_cap(22.0, 25.0), Some(25.0));
    // Fallback to +0x38 when +0x3c is not usable.
    assert_eq!(focus_active_cap(17.0, 0.0), Some(17.0));
    assert_eq!(focus_active_cap(17.0, -1.0), Some(17.0));
    assert_eq!(focus_active_cap(17.0, f32::NAN), Some(17.0));
    assert_eq!(focus_active_cap(17.0, f32::INFINITY), Some(17.0));
    assert_eq!(focus_active_cap(0.0, 0.0), None);
}

#[test]
fn focus_reading_accepts_at_and_above_base_38_cap() {
    assert!(focus_reading_valid(17.0, 20.0));
    assert!(focus_reading_valid(20.0, 20.0));
    assert!(focus_reading_valid(25.0, 25.0));
    // After a buff withdrawal or engine fill current may sit above +0x38;
    // that must stay readable instead of producing focus_unreadable.
    assert!(focus_reading_valid(25.0, 20.0));
    assert!(focus_reading_valid(20.0, 17.0));
    assert!(!focus_reading_valid(0.0, 0.0));
    assert!(!focus_reading_valid(f32::NAN, 20.0));
    assert!(!focus_reading_valid(-1.0, 20.0));
}

#[test]
fn focus_slot_matches_hud_type2_selector() {
    // HUD 0x388AC0 selects kind 2 via 0x4E737F0(slot0, slot1, 2); the meter
    // natives index the raw slot, so slot 1 must be used when kind 2 lives
    // there instead of blindly reading/writing [info+0x70].
    assert_eq!(focus_slot_index(0x1000, 0x1000, 0x2000), 0);
    assert_eq!(focus_slot_index(0x2000, 0x1000, 0x2000), 1);
    // Same pointer in both slots / no slot1 keeps slot 0.
    assert_eq!(focus_slot_index(0x1000, 0x1000, 0x1000), 0);
    assert_eq!(focus_slot_index(0x1000, 0x1000, 0), 0);
    // Selector unavailable: fall back to whichever slot carries kind 2.
    assert_eq!(focus_fallback_slot(Some(2), Some(9)), 0);
    assert_eq!(focus_fallback_slot(Some(9), Some(2)), 1);
    assert_eq!(focus_fallback_slot(None, Some(2)), 1);
    assert_eq!(focus_fallback_slot(Some(9), Some(8)), 0);
    assert_eq!(focus_fallback_slot(None, None), 0);
}

#[test]
fn focus_hud_fill_matches_getter_0x388c80() {
    // HUD normalized Focus fill = current / view+0x38 clamped to 0..1.
    assert_eq!(focus_hud_fill(0.0, 17.0), 0.0);
    assert_eq!(focus_hud_fill(8.5, 17.0), 0.5);
    assert_eq!(focus_hud_fill(17.0, 17.0), 1.0);
    // Engine setter fills to +0x3c (20); the HUD bar clamps to full.
    assert_eq!(focus_hud_fill(20.0, 17.0), 1.0);
    assert_eq!(focus_hud_fill(25.0, 22.0), 1.0);
    assert_eq!(focus_hud_fill(-1.0, 17.0), 0.0);
    assert_eq!(focus_hud_fill(10.0, 0.0), 0.0);
    assert_eq!(focus_hud_fill(f32::NAN, 17.0), 0.0);
}

#[test]
fn restore_log_line_reports_slot1_hud_selection() {
    let report = VitalsReport {
        health: VitalPart::plain(190.0, 190.0, 190.0, true),
        energy: VitalPart {
            before: 61.2,
            after: 78.2,
            max: 78.2,
            base_max: 61.2,
            buff: true,
            read: true,
            ok: true,
        },
        focus: VitalPart {
            before: 20.0,
            after: 25.0,
            max: 25.0,
            base_max: 20.0,
            buff: true,
            read: true,
            ok: true,
        },
        focus_diag: FocusDiag {
            slot: 1,
            type0: 9,
            type1: 2,
            subview: false,
            hud_selected: true,
            view38: 22.0,
            view3c: 25.0,
            view40: 25.0,
            hud_fill: 1.0,
            setter_called: true,
        },
        no_player: false,
    };
    assert_eq!(
        restore_log_line(&report),
        "player: restore_vitals health=190->190/190 energy=61.2->78.2/78.2 base_energy=61.2 buff_energy=1 focus=20->25/25 base_focus=20 buff_focus=1 result=ok reason=ok focus_slot=1 focus_types=9/2 focus_sub=0 focus_sel=hud focus_view=22/25/25 focus_hud=1.00 focus_set=1"
    );
}

#[test]
fn restore_log_line_reports_cap_3c_max_for_focus() {
    let live = VitalsReport {
        health: VitalPart::plain(115.0, 190.0, 190.0, true),
        energy: VitalPart {
            before: 61.2,
            after: 78.2,
            max: 78.2,
            base_max: 61.2,
            buff: true,
            read: true,
            ok: true,
        },
        focus: VitalPart {
            before: 17.0,
            after: 25.0,
            max: 25.0,
            base_max: 20.0,
            buff: true,
            read: true,
            ok: true,
        },
        focus_diag: FocusDiag {
            slot: 0,
            type0: 2,
            type1: 9,
            subview: false,
            hud_selected: true,
            view38: 22.0,
            view3c: 25.0,
            view40: 25.0,
            hud_fill: 1.0,
            setter_called: true,
        },
        no_player: false,
    };
    assert_eq!(
        restore_log_line(&live),
        "player: restore_vitals health=115->190/190 energy=61.2->78.2/78.2 base_energy=61.2 buff_energy=1 focus=17->25/25 base_focus=20 buff_focus=1 result=ok reason=ok focus_slot=0 focus_types=2/9 focus_sub=0 focus_sel=hud focus_view=22/25/25 focus_hud=1.00 focus_set=1"
    );
    let health = VitalPart::plain(190.0, 190.0, 190.0, true);
    let energy = VitalPart {
        before: 61.2,
        after: 78.2,
        max: 78.2,
        base_max: 61.2,
        buff: true,
        read: true,
        ok: true,
    };
    let focus = VitalPart {
        before: 17.0,
        after: 25.0,
        max: 25.0,
        base_max: 20.0,
        buff: true,
        read: true,
        ok: true,
    };
    assert_eq!(
        keep_toggle_on_log_line(&health, &energy, &focus, false),
        "player: Keep Vitals Full toggled ON health=190->190/190 energy=61.2->78.2/78.2 base_energy=61.2 buff_energy=1 focus=17->25/25 base_focus=20 buff_focus=1 result=ok reason=ok"
    );
}

#[test]
fn restore_log_line_format() {
    let ok = VitalsReport {
        health: VitalPart::plain(40.0, 200.0, 200.0, true),
        energy: VitalPart {
            before: 10.0,
            after: 120.0,
            max: 120.0,
            base_max: 80.0,
            buff: true,
            read: true,
            ok: true,
        },
        focus: VitalPart {
            before: 0.0,
            after: 120.0,
            max: 120.0,
            base_max: 100.0,
            buff: true,
            read: true,
            ok: true,
        },
        focus_diag: FocusDiag::unknown(),
        no_player: false,
    };
    assert_eq!(
        restore_log_line(&ok),
        "player: restore_vitals health=40->200/200 energy=10->120/120 base_energy=80 buff_energy=1 focus=0->120/120 base_focus=100 buff_focus=1 result=ok reason=ok focus_slot=-1 focus_types=-1/-1 focus_sub=0 focus_sel=none focus_view=0/0/0 focus_hud=0.00 focus_set=0"
    );
    let failed = VitalsReport {
        health: VitalPart::plain(40.0, 40.0, 200.0, false),
        energy: VitalPart::unreadable(),
        focus: VitalPart::plain(12.5, 12.5, 100.0, false),
        focus_diag: FocusDiag::unknown(),
        no_player: false,
    };
    assert_eq!(
        restore_log_line(&failed),
        "player: restore_vitals health=40->40/200 energy=0->0/0 base_energy=0 buff_energy=0 focus=12.5->12.5/100 base_focus=100 buff_focus=0 result=failed reason=health_not_full focus_slot=-1 focus_types=-1/-1 focus_sub=0 focus_sel=none focus_view=0/0/0 focus_hud=0.00 focus_set=0"
    );
    let keep_line = keep_vitals_log_line(&failed.energy, &failed.focus);
    assert_eq!(
        keep_line,
        "player: keep_vitals refill_failed energy=0->0/0 base_energy=0 buff_energy=0 focus=12.5->12.5/100 base_focus=100 buff_focus=0 reason=energy_unreadable"
    );
    assert!(!keep_line.contains("health="));
    let mut focus_buffed = failed.focus;
    focus_buffed.base_max = 80.0;
    focus_buffed.buff = true;
    assert_eq!(
        keep_vitals_log_line(&failed.energy, &focus_buffed),
        "player: keep_vitals refill_failed energy=0->0/0 base_energy=0 buff_energy=0 focus=12.5->12.5/100 base_focus=80 buff_focus=1 reason=energy_unreadable"
    );
}

#[test]
fn restore_fails_when_buffed_caps_missing() {
    let health = VitalPart::plain(200.0, 200.0, 200.0, true);
    let energy_base = VitalPart::plain(100.0, 100.0, 100.0, true);
    let focus_base = VitalPart::plain(100.0, 100.0, 100.0, true);
    let mut energy_buffed = energy_base;
    energy_buffed.buff = true;
    let mut focus_buffed = focus_base;
    focus_buffed.buff = true;
    // Base bars full but no bonus buff entries: must not report ok.
    let base_only = VitalsReport {
        health,
        energy: energy_base,
        focus: focus_base,
        focus_diag: FocusDiag::unknown(),
        no_player: false,
    };
    assert!(!base_only.ok());
    assert_eq!(base_only.reason(), "energy_buff_missing");
    let no_focus_buff = VitalsReport {
        health,
        energy: energy_buffed,
        focus: focus_base,
        focus_diag: FocusDiag::unknown(),
        no_player: false,
    };
    assert_eq!(no_focus_buff.reason(), "focus_buff_missing");
    let both = VitalsReport {
        health,
        energy: energy_buffed,
        focus: focus_buffed,
        focus_diag: FocusDiag::unknown(),
        no_player: false,
    };
    assert!(both.ok());
    assert_eq!(both.reason(), "ok");
    // Restore and Keep ON share the same failure reason for base-only values.
    assert_eq!(
        both.reason(),
        keep_on_reason(&both.health, &both.energy, &both.focus, both.no_player)
    );
    assert_eq!(
        base_only.reason(),
        keep_on_reason(
            &base_only.health,
            &base_only.energy,
            &base_only.focus,
            base_only.no_player
        )
    );
}

#[test]
fn buff_base_max_preserves_owned_base_across_reapply() {
    // First Restore/Keep ON: buff added now, base is the pre-buff max.
    assert_eq!(buff_base_max(false, true, 0.0, 61.2), 61.2);
    // Second Restore / Keep ON while our buff is still active: keep 61.2.
    assert_eq!(buff_base_max(true, true, 61.2, 78.2), 61.2);
    // Natural buff (not owned) keeps existing behavior: base = current max.
    assert_eq!(buff_base_max(false, true, 61.2, 78.2), 78.2);
    // No buff: pre-call max is the base.
    assert_eq!(buff_base_max(true, false, 61.2, 61.2), 61.2);
    // Missing cached base falls back to the pre-call max.
    assert_eq!(buff_base_max(true, true, 0.0, 78.2), 78.2);
}

#[test]
fn keep_toggle_on_logs_health_once_and_buffed_bars() {
    let health = VitalPart::plain(40.0, 200.0, 200.0, true);
    let energy = VitalPart {
        before: 61.2,
        after: 73.4,
        max: 73.4,
        base_max: 61.2,
        buff: true,
        read: true,
        ok: true,
    };
    let focus = VitalPart {
        before: 17.0,
        after: 20.0,
        max: 20.0,
        base_max: 17.0,
        buff: true,
        read: true,
        ok: true,
    };
    assert_eq!(
        keep_toggle_on_log_line(&health, &energy, &focus, false),
        "player: Keep Vitals Full toggled ON health=40->200/200 energy=61.2->73.4/73.4 base_energy=61.2 buff_energy=1 focus=17->20/20 base_focus=17 buff_focus=1 result=ok reason=ok"
    );
    let short = VitalPart::plain(40.0, 40.0, 200.0, false);
    assert_eq!(
        keep_toggle_on_log_line(&short, &energy, &focus, false),
        "player: Keep Vitals Full toggled ON health=40->40/200 energy=61.2->73.4/73.4 base_energy=61.2 buff_energy=1 focus=17->20/20 base_focus=17 buff_focus=1 result=failed reason=health_not_full"
    );
    let mut no_buff = energy;
    no_buff.buff = false;
    assert_eq!(
        keep_toggle_on_log_line(&health, &no_buff, &focus, false),
        "player: Keep Vitals Full toggled ON health=40->200/200 energy=61.2->73.4/73.4 base_energy=61.2 buff_energy=0 focus=17->20/20 base_focus=17 buff_focus=1 result=failed reason=energy_buff_missing"
    );
    let mut no_focus_buff = focus;
    no_focus_buff.buff = false;
    assert_eq!(
        keep_toggle_on_log_line(&health, &energy, &no_focus_buff, false),
        "player: Keep Vitals Full toggled ON health=40->200/200 energy=61.2->73.4/73.4 base_energy=61.2 buff_energy=1 focus=17->20/20 base_focus=17 buff_focus=0 result=failed reason=focus_buff_missing"
    );
    assert_eq!(
        keep_toggle_on_log_line(
            &VitalPart::unreadable(),
            &VitalPart::unreadable(),
            &VitalPart::unreadable(),
            true
        ),
        "player: Keep Vitals Full toggled ON health=0->0/0 energy=0->0/0 base_energy=0 buff_energy=0 focus=0->0/0 base_focus=0 buff_focus=0 result=failed reason=no_player"
    );
}

#[test]
fn keep_toggle_off_logs_restored_normal_max() {
    let energy = VitalPart {
        before: 73.4,
        after: 61.2,
        max: 61.2,
        base_max: 61.2,
        buff: false,
        read: true,
        ok: true,
    };
    let focus = VitalPart {
        before: 20.0,
        after: 17.0,
        max: 17.0,
        base_max: 17.0,
        buff: false,
        read: true,
        ok: true,
    };
    assert_eq!(
        keep_off_log_line(&energy, &focus, "ok", "ok"),
        "player: Keep Vitals Full toggled OFF energy=73.4->61.2/61.2 base_energy=61.2 buff_energy=0 focus=20->17/17 base_focus=17 buff_focus=0 result=ok reason=ok"
    );
    assert_eq!(
        keep_off_log_line(
            &VitalPart::unreadable(),
            &VitalPart::unreadable(),
            "failed",
            "no_player"
        ),
        "player: Keep Vitals Full toggled OFF energy=0->0/0 base_energy=0 buff_energy=0 focus=0->0/0 base_focus=0 buff_focus=0 result=failed reason=no_player"
    );
}

#[test]
fn buff_reapply_decision_uses_entry_probe_or_max() {
    assert!(!buff_needs_reapply(Some(true), 73.4, 73.4));
    assert!(buff_needs_reapply(Some(false), 61.2, 73.4));
    assert!(!buff_needs_reapply(None, 73.4, 73.4));
    assert!(buff_needs_reapply(None, 61.2, 73.4));
    assert!(buff_is_active(Some(true), 0.0, 0.0));
    assert!(!buff_is_active(Some(false), 73.4, 73.4));
    assert!(buff_is_active(None, 73.4, 73.4));
    assert!(!buff_is_active(None, 61.2, 73.4));
    assert_eq!(bits_f32(73.4f32.to_bits()), 73.4);
    assert_eq!(bits_f32(0), 0.0);
    assert_eq!(bits_f32(f32::NAN.to_bits()), 0.0);
}

#[test]
fn keep_refill_plan_is_energy_focus_only() {
    let full = Some((100.0, 100.0));
    let low = Some((25.0, 100.0));
    let plan = keep_refill_plan(full, full);
    assert!(!plan.energy && !plan.focus);
    let plan = keep_refill_plan(low, full);
    assert!(plan.energy && !plan.focus);
    let plan = keep_refill_plan(full, low);
    assert!(!plan.energy && plan.focus);
    let plan = keep_refill_plan(None, None);
    assert!(plan.energy && plan.focus);
    // A drained Health value is not even an input to the periodic Keep tick:
    // the plan only knows Energy and Focus.
    let plan = keep_refill_plan(full, full);
    assert_eq!(plan, KeepRefillPlan { energy: false, focus: false });
    let mut buffed_full = VitalPart::plain(10.0, 10.0, 10.0, true);
    buffed_full.buff = true;
    let mut buffed_short = VitalPart::plain(5.0, 5.0, 10.0, false);
    buffed_short.buff = true;
    assert_eq!(keep_reason(&buffed_full, &buffed_full), "ok");
    assert_eq!(keep_reason(&buffed_short, &buffed_full), "energy_not_full");
    assert_eq!(keep_reason(&buffed_full, &buffed_short), "focus_not_full");
    let mut no_buff = buffed_full;
    no_buff.buff = false;
    assert_eq!(keep_reason(&no_buff, &buffed_full), "energy_buff_missing");
    assert_eq!(keep_reason(&buffed_full, &no_buff), "focus_buff_missing");
}

#[test]
fn vitals_report_reason_priority() {
    let full = VitalPart::plain(10.0, 10.0, 10.0, true);
    let mut full_buffed = full;
    full_buffed.buff = true;
    let unread = VitalPart::unreadable();
    let short = VitalPart::plain(5.0, 5.0, 10.0, false);
    let mut short_buffed = short;
    short_buffed.buff = true;
    let make = |h, e, f| VitalsReport {
        health: h,
        energy: e,
        focus: f,
        focus_diag: FocusDiag::unknown(),
        no_player: false,
    };
    assert_eq!(make(full, full_buffed, full_buffed).reason(), "ok");
    assert_eq!(make(short, full_buffed, full_buffed).reason(), "health_not_full");
    assert_eq!(make(full, unread, full_buffed).reason(), "energy_unreadable");
    assert_eq!(make(full, full, full_buffed).reason(), "energy_buff_missing");
    assert_eq!(make(full, short_buffed, full_buffed).reason(), "energy_not_full");
    assert_eq!(make(full, full_buffed, unread).reason(), "focus_unreadable");
    assert_eq!(make(full, full_buffed, full).reason(), "focus_buff_missing");
    assert_eq!(make(full, full_buffed, short_buffed).reason(), "focus_not_full");
    assert_eq!(
        VitalsReport::no_player().reason(),
        "no_player"
    );
}

#[test]
fn fmt_vital_compact() {
    assert_eq!(fmt_vital(0.0), "0");
    assert_eq!(fmt_vital(-0.0), "0");
    assert_eq!(fmt_vital(200.0), "200");
    assert_eq!(fmt_vital(12.5), "12.5");
    assert_eq!(fmt_vital(f32::NAN), "0");
}

#[inline]
unsafe fn key_down(vk: i32) -> bool {
    (GetAsyncKeyState(vk) as u16 & 0x8000) != 0
}

fn wanted_log_rate_limited(msg: String) {
    let now = unsafe { GetTickCount64() };
    let last = LAST_WANTED_LOG_MS.load(Ordering::Acquire);
    if now.saturating_sub(last) >= 1000 {
        LAST_WANTED_LOG_MS.store(now, Ordering::Release);
        crate::log_tagged("player", &msg);
    }
}

/// Applies or releases the reactive Never Wanted hold: SET_MAX_WANTED_LEVEL(0)
/// stops the police from handing out any stars, SET_POLICE_IGNORE_PLAYER stops
/// them reacting, and CLEAR_PLAYER_WANTED_LEVEL + ClearHeat wipe an existing one.
unsafe fn never_wanted_hold_tick(me: Option<[u64; 2]>, base: usize, frame: u32) {
    let on = NO_POLICE.load(Ordering::Acquire);
    let prev = APPLIED_NO_POLICE.load(Ordering::Acquire);
    if on == prev && !(on && frame % HELD_REFRESH_TICKS == 0) {
        return;
    }
    let want_ignore = CAP_POLICE_IGNORE.load(Ordering::Acquire);
    let want_disable = CAP_WANTED_DISABLE.load(Ordering::Acquire);
    // Wait for a ped handle so the entity holds can be applied/released too.
    if on != prev && (want_ignore || want_disable) && me.is_none() {
        return;
    }
    let mut max_ok = false;
    let mut ignore_ok = false;
    let mut disable_ok = false;
    let before = if on != prev { max_wanted(base) } else { None };
    if on && !prev {
        PRE_HOLD_MAX.store(before.unwrap_or(5), Ordering::Release);
    }
    let stars = if on { 0 } else { PRE_HOLD_MAX.load(Ordering::Acquire) };
    if CAP_WANTED_MAX.load(Ordering::Acquire) {
        max_ok = call_native(NAT_SET_MAX_WANTED_LEVEL, &[stars as u64]).is_some();
    }
    if let Some(me) = me {
        if want_ignore {
            ignore_ok = call_native(
                NAT_SET_POLICE_IGNORE_PLAYER,
                &[me[0], me[1], u64::from(on)],
            )
            .is_some();
        }
        if want_disable {
            disable_ok = call_native(
                NAT_SET_DISABLE_PLAYER_WANTED_LEVEL,
                &[me[0], me[1], u64::from(on)],
            )
            .is_some();
        }
    }
    let released = (!CAP_WANTED_MAX.load(Ordering::Acquire) || max_ok)
        && (!want_ignore || ignore_ok) && (!want_disable || disable_ok);
    if on != prev {
        static RETRY: AtomicBool = AtomicBool::new(false);
        if !RETRY.swap(!on && !released, Ordering::AcqRel) || released {
            let action = if on { "applied" } else if released { "released" } else { "retry release" };
            wanted_log(base, stars as i32, before, max_ok, &format!(
                "Never Wanted {action} police_ignore={on} ok={ignore_ok} disable={on} ok={disable_ok}"));
        }
        if on || released {
            APPLIED_NO_POLICE.store(on, Ordering::Release);
        }
    }
}

fn log_apply(slot: &AtomicU64, interval_ms: u64, msg: String) {
    let now = unsafe { GetTickCount64() };
    let last = slot.load(Ordering::Acquire);
    if now.saturating_sub(last) >= interval_ms {
        slot.store(now, Ordering::Release);
        crate::log_tagged("player", &msg);
    }
}

unsafe fn control_pressed(control: u32) -> bool {
    call_native(NAT_IS_CONTROL_PRESSED, &[0, control as u64])
        .map(|o| (o[0] & 0xFF) != 0)
        .unwrap_or(false)
}

unsafe fn position(me: [u64; 2]) -> Option<[f32; 3]> {
    let v = call_native(NAT_GET_ENTITY_COORDS, &[me[0], me[1], 0])?;
    let pos = [unpack_f32(v[0], false), unpack_f32(v[0], true), unpack_f32(v[1], false)];
    pos.iter().all(|n| n.is_finite()).then_some(pos)
}

unsafe fn place(me: [u64; 2], [x, y, z]: [f32; 3]) -> bool {
    call_native(NAT_SET_ENTITY_COORDS_NO_OFFSET,
        &[me[0], me[1], pack_f32(x, y), fbits(z), 0, 0, 0, 0]).is_some()
}

pub(crate) fn clipping() -> bool {
    CLIPPING.load(Ordering::Acquire)
}

// GET_GAMEPLAY_CAM_ROT (0x3CD1FC0 -> 0x1B4F1D0 order 2) returns radians:
// its atan2 path uses pi/pi/2 constants and no 180/pi factor. Convert to
// degrees before feeding the freecam basis (yaw 0 = +Y, 90 = -X).
fn camera_degrees(yaw_rad: f32, pitch_rad: f32) -> (f32, f32) {
    (yaw_rad.to_degrees(), pitch_rad.to_degrees())
}

// Sample keys and gameplay camera together on the game fiber. Only the fiber
// calls natives; the old camera-thread sample was dropped by a thread-id check.
unsafe fn move_player(me: [u64; 2], starting: bool) {
    static LAST: AtomicU64 = AtomicU64::new(0);
    static LAST_CAM_LOG: AtomicU64 = AtomicU64::new(0);
    static SAMPLES: AtomicU32 = AtomicU32::new(0);
    static FIRST_LOGGED: AtomicBool = AtomicBool::new(false);
    static MOVED_LOGGED: AtomicBool = AtomicBool::new(false);
    let now = GetTickCount64();
    let last = LAST.swap(now, Ordering::AcqRel);
    if starting || last == 0 {
        SAMPLES.store(0, Ordering::Release);
        LAST_CAM_LOG.store(0, Ordering::Release);
        FIRST_LOGGED.store(false, Ordering::Release);
        MOVED_LOGGED.store(false, Ordering::Release);
        return;
    }
    let samples = SAMPLES.fetch_add(1, Ordering::Relaxed) + 1;
    let dt = now.saturating_sub(last).min(200) as f32 * 0.001;
    let rot_rad = call_native(NAT_GAMEPLAY_ROT, &[2])
        .map(|r| (unpack_f32(r[1], false), unpack_f32(r[0], false)))
        .filter(|(yaw, pitch)| yaw.is_finite() && pitch.is_finite());
    let rot_deg = rot_rad.map(|(yaw, pitch)| camera_degrees(yaw, pitch));
    let velocity = rot_deg.map_or([0.; 3], |(yaw, pitch)| {
        crate::freecam::noclip_motion(yaw, pitch, false)
    });
    let moving = rot_deg.is_some() && dt > 0. && velocity != [0.; 3];
    let target = position(me).map(|mut pos| {
        if moving {
            for (x, v) in pos.iter_mut().zip(velocity) {
                *x += v * dt;
            }
        }
        pos
    });
    let placed = moving && target.is_some_and(|p| place(me, p));
    let heading = call_native(NAT_GET_HEADING, &me)
        .map(|v| unpack_f32(v[0], false))
        .filter(|h| h.is_finite());
    let yaw = rot_deg.map(|(y, _)| y);
    let pitch = rot_deg.map(|(_, p)| p);
    let first = !FIRST_LOGGED.swap(true, Ordering::AcqRel);
    let first_move = moving && !MOVED_LOGGED.load(Ordering::Acquire);
    if moving {
        MOVED_LOGGED.store(true, Ordering::Release);
    }
    let cam_due = moving && now.saturating_sub(LAST_CAM_LOG.load(Ordering::Acquire)) >= 1000;
    if first || first_move || cam_due {
        if cam_due {
            LAST_CAM_LOG.store(now, Ordering::Release);
        }
        let tid = windows::Win32::System::Threading::GetCurrentThreadId();
        let tag = if first { "diag" } else if first_move { "moved" } else { "cam" };
        let readback = if placed { position(me) } else { target };
        crate::log_tagged("player", &format!(
            "NoClip {tag} samples={samples} fiber_tid={tid} dt_ms={} camera_rad={rot_rad:?} camera_yaw_deg={} camera_pitch_deg={} ped_heading_deg={} velocity={velocity:?} target={target:?} place={placed} readback={readback:?}",
            (dt * 1000.0) as u32,
            yaw.map_or_else(|| "NA".to_string(), |v| format!("{v:.1}")),
            pitch.map_or_else(|| "NA".to_string(), |v| format!("{v:.1}")),
            heading.map_or_else(|| "NA".to_string(), |v| format!("{v:.1}"))));
    }
}

unsafe fn movement_tick(me: [u64; 2]) {
    let active = noclip() && can_noclip();
    let changed = CLIPPING.swap(active, Ordering::AcqRel) != active;
    if changed || active {
        let stopped = call_native(NAT_SET_ENTITY_VELOCITY, &[me[0], me[1], 0, 0]).is_some();
        if changed {
            crate::freecam::reset_noclip_input();
            LANDING.store(if active { 0 } else { 4 }, Ordering::Release);
            crate::log_tagged("player", &format!(
                "NoClip on={active} gameplay_rot + coords_no_offset stopped={stopped} pos={:?}", position(me)));
        }
    }

    // Require consecutive grounded samples after unfreezing. The first air
    // query can still describe the frozen frame.
    let grace = LANDING.load(Ordering::Acquire);
    if active || grace > 0 {
        let mut protect = true;
        if !active && !changed {
            let grounded = [NAT_IS_ENTITY_IN_AIR, NAT_IS_PED_FALLING].iter().all(|&hash|
                call_native(hash, &me).is_some_and(|v| v[0] & 255 == 0));
            let left = if grounded { grace - 1 } else { 4 };
            LANDING.store(left, Ordering::Release);
            protect = left > 0;
        }
        let inv = protect || invincible();
        call_native(NAT_SET_ENTITY_INVINCIBLE, &[me[0], me[1], u64::from(inv)]);
    }

    // A failed call can have partially changed the ped. Remember to restore
    // both layers, and retry failed restores without logging each retry.
    static LAST_GRAV: AtomicBool = AtomicBool::new(false);
    static LAST_COL: AtomicBool = AtomicBool::new(false);
    let grav = active || no_gravity();
    let prev = APPLIED_GRAVITY.load(Ordering::Acquire);
    if can_no_gravity() && (grav || prev) {
        let args = [me[0], me[1], u64::from(!grav)];
        let entity = call_native(NAT_SET_ENTITY_HAS_GRAVITY, &args).is_some();
        let ped = call_native(NAT_SET_PED_GRAVITY, &args).is_some();
        if grav || (entity && ped) {
            APPLIED_GRAVITY.store(grav, Ordering::Release);
        }
        if LAST_GRAV.swap(grav, Ordering::AcqRel) != grav {
            let air = native_exists(NAT_IS_ENTITY_IN_AIR).then(||
                call_native(NAT_IS_ENTITY_IN_AIR, &me).map(|v| v[0] & 255));
            crate::log_tagged("player", &format!("No Gravity on={grav} entity={entity} ped={ped} air={air:?}"));
        }
    }
    let col = active || no_collision();
    let prev = APPLIED_COLLISION.load(Ordering::Acquire);
    if can_no_collision() && (col || prev) {
        let ok = call_native(NAT_SET_ENTITY_COLLISION,
            &[me[0], me[1], u64::from(!col), 0, 1]).is_some();
        if col || ok {
            APPLIED_COLLISION.store(col, Ordering::Release);
        }
        if LAST_COL.swap(col, Ordering::AcqRel) != col {
            let disabled = native_exists(NAT_GET_ENTITY_COLLISION_DISABLED).then(||
                call_native(NAT_GET_ENTITY_COLLISION_DISABLED, &me).map(|v| v[0] & 255));
            crate::log_tagged("player", &format!("No Collision on={col} full=true ok={ok} disabled={disabled:?}"));
        }
    }
    if active {
        move_player(me, changed);
    }
}

#[derive(Clone, Copy)]
struct RunBoostState {
    last_ms: u64,
    last_pos: Option<[f32; 3]>,
    last_diag_ms: u64,
    win_dist: f32,
    win_ms: u32,
}

static RUN_BOOST_STATE: std::sync::Mutex<RunBoostState> = std::sync::Mutex::new(RunBoostState {
    last_ms: 0,
    last_pos: None,
    last_diag_ms: 0,
    win_dist: 0.0,
    win_ms: 0,
});

fn reset_run_boost() {
    let mut st = RUN_BOOST_STATE.lock().unwrap_or_else(|e| e.into_inner());
    st.last_pos = None;
    st.last_ms = 0;
    st.win_dist = 0.0;
    st.win_ms = 0;
}

fn validate_component_values(rate: Option<f32>, flag: Option<u8>) -> bool {
    rate.is_some_and(|r| r.is_finite() && (0.1..=5.0).contains(&r))
        && flag.is_some_and(|f| f <= 1)
}

type MovementComponentFn = unsafe extern "C-unwind" fn(u32) -> usize;

unsafe fn resolve_movement_component(id: u32) -> Option<usize> {
    let addr = FN_MOVEMENT_COMPONENT.load(Ordering::Acquire);
    if addr == 0 || id == 0 {
        return None;
    }
    let f: MovementComponentFn = core::mem::transmute(addr);
    let comp = f(id);
    if !plausible_ptr(comp) || safe_read::<u8>(comp).is_none() {
        return None;
    }
    Some(comp)
}

unsafe fn read_component_rate_flag(comp: usize) -> Option<(f32, u8)> {
    if comp == 0 {
        return None;
    }
    let rate = safe_read::<f32>(comp.wrapping_add(OFF_MOVEMENT_RATE))?;
    let flag = safe_read::<u8>(comp.wrapping_add(OFF_MOVEMENT_ACTIVE))?;
    Some((rate, flag))
}

unsafe fn validate_movement_component(id: u32) -> Option<(usize, f32, u8)> {
    let comp = resolve_movement_component(id)?;
    let (rate, flag) = read_component_rate_flag(comp)?;
    if !validate_component_values(Some(rate), Some(flag)) {
        return None;
    }
    Some((comp, rate, flag))
}

unsafe fn run_speed_diag(
    me: [u64; 2],
    milli: u32,
    now: u64,
    native_ok: Option<bool>,
    before: Option<(f32, u8)>,
    after: Option<(f32, u8)>,
) {
    let pos = position(me);
    let mut st = *RUN_BOOST_STATE.lock().unwrap_or_else(|e| e.into_inner());
    let dt_ms = now.saturating_sub(st.last_ms);
    let prev = st.last_pos;
    st.last_ms = now;
    st.last_pos = pos;
    if let (Some(prev), Some(p)) = (prev, pos)
        && dt_ms > 0
        && dt_ms <= 500
    {
        let d = [p[0] - prev[0], p[1] - prev[1], p[2] - prev[2]];
        let dist = d[0].hypot(d[1]);
        let speed = dist / (dt_ms as f32 * 0.001);
        if dist.is_finite() && speed.is_finite() && speed <= 100.0 {
            st.win_dist += dist;
            st.win_ms = st.win_ms.saturating_add(dt_ms as u32);
        }
    }
    if now.saturating_sub(st.last_diag_ms) >= 1000 {
        st.last_diag_ms = now;
        let measured_speed = if st.win_ms > 0 {
            st.win_dist / (st.win_ms as f32 * 0.001)
        } else {
            0.0
        };
        st.win_dist = 0.0;
        st.win_ms = 0;
        let running = call_native(NAT_IS_PED_RUNNING, &me).map(|v| v[0] & 255 != 0);
        let sprinting = call_native(NAT_IS_PED_SPRINTING, &me).map(|v| v[0] & 255 != 0);
        let on_foot = call_native(NAT_ON_FOOT, &me).map(|v| v[0] & 255 != 0);
        crate::log_tagged("player", &format!(
            "Run Speed diag requested=x{:.2} method=native native_ok={native_ok:?} component_written=false before_tick_write={before:?} immediate={after:?} measured_speed={measured_speed:.2} running={running:?} sprinting={sprinting:?} on_foot={on_foot:?}",
            milli as f32 / 1000.0));
    }
    *RUN_BOOST_STATE.lock().unwrap_or_else(|e| e.into_inner()) = st;
}

#[cfg(test)]
#[test]
fn run_speed_cap_range_and_prologue_helpers() {
    assert!(prologue_matches(&PROLOGUE_MOVEMENT_COMPONENT, &PROLOGUE_MOVEMENT_COMPONENT));
    let mut bad = PROLOGUE_MOVEMENT_COMPONENT;
    bad[15] ^= 1;
    assert!(!prologue_matches(&bad, &PROLOGUE_MOVEMENT_COMPONENT));
    assert!(!prologue_matches(&[0u8; 8], &PROLOGUE_MOVEMENT_COMPONENT));
    assert_eq!(run_speed_slider_max(), 1.15);
    assert_eq!(clamp_run_speed_requested(500), 1000);
    assert_eq!(clamp_run_speed_requested(1100), 1100);
    assert_eq!(clamp_run_speed_requested(3000), 1150);
    assert!(validate_component_values(Some(1.0), Some(0)));
    assert!(validate_component_values(Some(5.0), Some(1)));
    assert!(!validate_component_values(Some(0.09), Some(0)));
    assert!(!validate_component_values(Some(5.01), Some(1)));
    assert!(!validate_component_values(Some(f32::NAN), Some(0)));
    assert!(!validate_component_values(Some(1.0), Some(2)));
    assert!(!validate_component_values(None, Some(0)));
}

#[cfg(test)]
#[test]
fn camera_degrees_converts_gameplay_rot_radians() {
    let (yaw, pitch) = camera_degrees(std::f32::consts::FRAC_PI_2, -0.13704185);
    assert!((yaw - 90.0).abs() < 1e-4);
    assert!((pitch - (-7.8518)).abs() < 1e-3);
}

unsafe fn launch_tick(me: [u64; 2]) {
    let delay = LAUNCH_DELAY.load(Ordering::Acquire);
    if delay > 0 {
        LAUNCH_DELAY.store(delay - 1, Ordering::Release);
        if delay == 1 {
            let start = f32::from_bits(LAUNCH_Z.load(Ordering::Acquire));
            let height = position(me).map(|p| p[2] - start);
            crate::log_tagged("player", &format!("Launch Up after 8 ticks delta_z={height:?}"));
        }
    }
    if !LAUNCH_REQ.swap(false, Ordering::AcqRel) || !can_launch() {
        return;
    }
    let Some([x, y, z]) = position(me) else {
        crate::log_tagged("player", "Launch Up failed to read coordinates");
        return;
    };
    let detached = place(me, [x, y, z + 1.5]);
    let impulse = call_native(NAT_SET_ENTITY_VELOCITY, &[me[0], me[1], 0, fbits(120.)]).is_some();
    LAUNCH_Z.store(z.to_bits(), Ordering::Release);
    LAUNCH_DELAY.store(8, Ordering::Release);
    crate::log_tagged("player", &format!("Launch Up z={z} detached={detached} velocity_z=120 ok={impulse}"));
}

unsafe fn player_char_hash() -> Option<u32> {
    if !native_exists(NAT_GET_PLAYER_INDEX) || !native_exists(NAT_VI_PLAYER_CHARACTER_HASH) {
        return None;
    }
    let idx = call_native(NAT_GET_PLAYER_INDEX, &[])?;
    let hash = call_native(NAT_VI_PLAYER_CHARACTER_HASH, &[idx[0] & 0xFFFF_FFFF])?;
    let hash = (hash[0] & 0xFFFF_FFFF) as u32;
    (hash != 0 && hash != u32::MAX).then_some(hash)
}

// Resolve the persistent-character outfit state for the current character.
// Static analysis: _GET/_SET_PERSCHAR_OUTFIT and their map (0x4FCD1C0 /
// RVA_PERSCHAR_MAP) are keyed by the character hash, not by a pun from the
// size-0xe0 character component (0x6AFD10) or the script entity handle.
// 0xD159C0 proves the key: it looks up the current character hash directly and
// falls back to matching a child character hash inside Q+0x48/Q+0x50.
unsafe fn resolve_perschar_by_char_hash(base: usize, char_hash: u32) -> Option<(u32, usize)> {
    let lookup_addr = FN_PERSCHAR_LOOKUP.load(Ordering::Acquire);
    if lookup_addr == 0 || char_hash == 0 || char_hash == u32::MAX {
        return None;
    }
    let lookup: PerscharLookupFn = core::mem::transmute(lookup_addr);
    let direct = lookup(char_hash);
    if plausible_ptr(direct) {
        return Some((char_hash, direct));
    }
    // Fallback when the player character hash is a child/variant hash: scan
    // the global key -> Q map for an entry whose Q child hash list contains it.
    let map_addr = base.checked_add(RVA_PERSCHAR_MAP)?;
    let buckets_n = safe_read::<u32>(map_addr)? as usize;
    if buckets_n == 0 || buckets_n > 4096 || buckets_n & (buckets_n - 1) != 0 {
        return None;
    }
    let buckets: usize = safe_read(map_addr + 8)?;
    if !plausible_ptr(buckets) {
        return None;
    }
    for b in 0..buckets_n {
        let bucket = buckets.checked_add(b.checked_mul(0x110)?)?;
        let tags = safe_read::<[u8; 16]>(bucket)?;
        for slot in 0..16usize {
            if tags[slot] & 0x80 != 0 {
                continue;
            }
            let entry = bucket + 0x10 + slot * 0x10;
            let key = safe_read::<u32>(entry)?;
            if key == 0 || key == u32::MAX {
                continue;
            }
            let q = safe_read::<usize>(entry + 8)?;
            if !plausible_ptr(q) {
                continue;
            }
            if key == char_hash && plausible_ptr(lookup(key)) {
                return Some((key, q));
            }
            let cnt = safe_read::<u16>(q + 0x50).unwrap_or(0) as usize;
            if cnt == 0 || cnt > 64 {
                continue;
            }
            let Some(list) = safe_read::<usize>(q + 0x48).filter(|&p| plausible_ptr(p)) else {
                continue;
            };
            for i in 0..cnt {
                if safe_read::<u32>(list + i * 4) == Some(char_hash) && plausible_ptr(lookup(key)) {
                    return Some((key, q));
                }
            }
        }
    }
    None
}

// Fingerprint of the ped's live figure component assets, used only as a
// before/after readback in the single action log line.
unsafe fn live_component_fingerprint(base: usize) -> u64 {
    let Some((ped, _)) = local_ped(base) else {
        return 0;
    };
    let Some(owner) = safe_read::<usize>(ped + 0x28).filter(|&p| plausible_ptr(p)) else {
        return 0;
    };
    let Some(data) = safe_read::<usize>(owner + 0x150).filter(|&p| plausible_ptr(p)) else {
        return 0;
    };
    let Some(count) = safe_read::<u32>(data + 0x1c).map(|n| n as usize) else {
        return 0;
    };
    if count == 0 || count > 64 {
        return 0;
    }
    let Some(assets) = safe_read::<usize>(data + 0x20).filter(|&p| plausible_ptr(p)) else {
        return 0;
    };
    const STRIDE: usize = 0x110;
    const CHUNK: usize = 8;
    let mut buf = [0u8; CHUNK * STRIDE];
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut i = 0usize;
    while i < count {
        let n = (count - i).min(CHUNK);
        if !safe_read_bytes(assets + i * STRIDE, &mut buf[..n * STRIDE]) {
            return 0;
        }
        for k in 0..n {
            let off = k * STRIDE + 0x10;
            let asset = u32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]]);
            hash ^= asset as u64;
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        i += n;
    }
    hash
}

struct OutfitIdsCache {
    model_info: usize,
    group_key: u32,
    count: usize,
    ids: [u32; MAX_OUTFITS],
    base_ids: [u32; MAX_OUTFITS],
    variant_ids: [[u32; 4]; MAX_OUTFITS],
}
static OUTFIT_IDS_CACHE: std::sync::Mutex<Option<OutfitIdsCache>> = std::sync::Mutex::new(None);

unsafe fn read_outfit_ids(
    base: usize,
    model_info: usize,
    out: &mut [u32; MAX_OUTFITS],
    out_base: &mut [u32; MAX_OUTFITS],
    out_variants: &mut [[u32; 4]; MAX_OUTFITS],
) -> Option<usize> {
    let key = safe_read::<u32>(model_info + OFF_MODEL_OUTFIT_GROUP)?;
    if key == 0 {
        return None;
    }
    if let Some(c) = OUTFIT_IDS_CACHE.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
        && c.model_info == model_info
        && c.group_key == key
    {
        *out = c.ids;
        *out_base = c.base_ids;
        *out_variants = c.variant_ids;
        return (c.count > 0).then_some(c.count);
    }
    let size = IMAGE_SIZE.load(Ordering::Acquire);
    if RVA_OUTFIT_TABLE.checked_add(8)? > size {
        return None;
    }
    let table: usize = safe_read(base + RVA_OUTFIT_TABLE)?;
    if !plausible_ptr(table) {
        return None;
    }
    let buckets_n = safe_read::<u32>(table)? as usize;
    if buckets_n == 0 || buckets_n > 0x100000 {
        return None;
    }
    let buckets: usize = safe_read(table + 8)?;
    if !plausible_ptr(buckets) {
        return None;
    }
    let mask = buckets_n - 1;
    let mut idx = (key as usize) & mask;
    let mut bucket = 0usize;
    let mut found = false;
    for _ in 0..buckets_n.min(4096) {
        let slot = buckets.checked_add(idx.checked_mul(24)?)?;
        let bkey = safe_read::<u32>(slot)?;
        if bkey == key {
            bucket = slot;
            found = true;
            break;
        }
        if bkey == 0 {
            break;
        }
        idx = (idx + 1) & mask;
    }
    if !found {
        return None;
    }
    let count = safe_read::<u32>(bucket + 0xc)? as usize;
    let entries: usize = safe_read(bucket + 0x10)?;
    if count == 0 || count > 4096 || !plausible_ptr(entries) {
        return None;
    }
    let mut n = 0usize;
    let mut chunk_buf = [0u8; 16 * 32];
    let mut i = 0usize;
    while i < count && n < MAX_OUTFITS {
        let batch = (count - i).min(16);
        let Some(chunk_addr) = entries.checked_add(i.checked_mul(32)?) else {
            break;
        };
        if !safe_read_bytes(chunk_addr, &mut chunk_buf[..batch * 32]) {
            break;
        }
        for k in 0..batch {
            let e = &chunk_buf[k * 32..(k + 1) * 32];
            let id = u32::from_le_bytes([e[0], e[1], e[2], e[3]]);
            // Match the outfit validator: any listed nonzero id is accepted.
            if id != 0 && !out[..n].contains(&id) && n < MAX_OUTFITS {
                out[n] = id;
                // Entry layout (static): +4 base/variation id used by the resolver,
                // +0xc count and +0x10 pointer to related variation ids.
                out_base[n] = u32::from_le_bytes([e[4], e[5], e[6], e[7]]);
                let cnt = u32::from_le_bytes([e[12], e[13], e[14], e[15]]) as usize;
                let ptr = usize::from_le_bytes([
                    e[16], e[17], e[18], e[19], e[20], e[21], e[22], e[23],
                ]);
                let mut vids = [0u32; 4];
                if cnt > 0 && cnt <= 256 && plausible_ptr(ptr) {
                    let take = cnt.min(4);
                    let mut vbuf = [0u8; 16];
                    if safe_read_bytes(ptr, &mut vbuf[..take * 4]) {
                        for (j, slot) in vids.iter_mut().enumerate().take(take) {
                            let v = u32::from_le_bytes([
                                vbuf[j * 4],
                                vbuf[j * 4 + 1],
                                vbuf[j * 4 + 2],
                                vbuf[j * 4 + 3],
                            ]);
                            if v != 0 && v != u32::MAX {
                                *slot = v;
                            }
                        }
                    }
                }
                out_variants[n] = vids;
                n += 1;
            }
        }
        i += batch;
    }
    if n > 0 {
        *OUTFIT_IDS_CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some(OutfitIdsCache {
            model_info,
            group_key: key,
            count: n,
            ids: *out,
            base_ids: *out_base,
            variant_ids: *out_variants,
        });
        Some(n)
    } else {
        None
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct PreSample {
    pub handle: u32,
    pub h_obj: usize,
    pub kits: u32,
    pub kit_fp: u64,
}

unsafe fn refresh_outfit_snapshot_with_sample(
    _me: [u64; 2],
    base: usize,
) -> (OutfitSnapshot, Option<PreSample>) {
    let mut snap = OutfitSnapshot::default();
    if !CAP_OUTFITS.load(Ordering::Acquire) {
        snap.reason = "outfit natives unavailable in this build";
        return (snap, None);
    }
    let Some((ped, _id)) = local_ped(base) else {
        snap.reason = "no player ped";
        return (snap, None);
    };
    // Character-bound rows (Tops/Bottoms/Shoes/Accessories) depend only on the
    // current character hash; read it before any optional probe so a missing
    // outfit key/list never hides them.
    let char_hash = player_char_hash().unwrap_or(0);
    snap.char_hash = char_hash;
    let pre = outfit_state_handle(ped).map(|(handle, obj)| {
        let (worn, kits, kit_fp) = read_worn_and_probe(obj);
        snap.worn = worn;
        PreSample {
            handle,
            h_obj: obj,
            kits,
            kit_fp,
        }
    });
    let Some(model_info) = safe_read::<usize>(ped + OFF_MODEL_INFO).filter(|&p| plausible_ptr(p)) else {
        snap.reason = "no ped model data";
        return (snap, pre);
    };
    let mut ids = [0u32; MAX_OUTFITS];
    let mut base_ids = [0u32; MAX_OUTFITS];
    let mut variant_ids = [[0u32; 4]; MAX_OUTFITS];
    let n = read_outfit_ids(base, model_info, &mut ids, &mut base_ids, &mut variant_ids).unwrap_or(0);
    let (key, q) = resolve_perschar_by_char_hash(base, char_hash).unwrap_or((0, 0));
    let current = if key != 0 {
        call_native(NAT_GET_PERSCHAR_OUTFIT, &[key as u64])
            .map(|v| v[0] as u32)
            .unwrap_or(0)
    } else {
        0
    };
    snap.count = n as u8;
    snap.ids = ids;
    snap.base_ids = base_ids;
    snap.variant_ids = variant_ids;
    snap.current_id = current;
    snap.handle = key;
    snap.perschar = q;
    snap.valid = n > 0;
    snap.reason = if char_hash == 0 {
        "no character hash"
    } else if key == 0 {
        "no perschar key for current character"
    } else if n == 0 {
        "no outfit list for current ped"
    } else {
        ""
    };
    (snap, pre)
}

unsafe fn refresh_outfit_snapshot(me: [u64; 2], base: usize) -> OutfitSnapshot {
    refresh_outfit_snapshot_with_sample(me, base).0
}

unsafe fn appearance_mgr(ped: usize) -> Option<usize> {
    let addr = FN_APPEARANCE_MGR.load(Ordering::Acquire);
    if addr == 0 || !plausible_ptr(ped) {
        return None;
    }
    let id = safe_read::<u32>(ped.wrapping_add(OFF_ENTITY_ID))?;
    let f: AppearanceMgrFn = core::mem::transmute(addr);
    let mgr = f(id);
    plausible_ptr(mgr).then_some(mgr)
}

/// Reads the ped's live MetaPed component list (the game's visible look):
/// count at mgr+0x160, blocks of 3 entries at mgr+0x168 + (i/3)*8, entry
/// (i%3)*0x28, entry+0 definition, definition+0x50 item, +0x54 category.
/// Packs each component as `category<<32 | item`.
pub(super) unsafe fn read_visible_components(ped: usize) -> Option<Vec<u64>> {
    let mgr = appearance_mgr(ped)?;
    let count = safe_read::<u32>(mgr.wrapping_add(0x160))? as usize;
    if count == 0 || count > 512 {
        return None;
    }
    let mut out = Vec::with_capacity(count.min(128));
    for i in 0..count {
        let Some(block) = safe_read::<usize>(mgr.wrapping_add(0x168 + (i / 3) * 8)) else {
            break;
        };
        if !plausible_ptr(block) {
            continue;
        }
        let Some(def) = safe_read::<usize>(block.wrapping_add((i % 3) * 0x28)) else {
            continue;
        };
        if !plausible_ptr(def) {
            continue;
        }
        let Some(item) = safe_read::<u32>(def.wrapping_add(0x50)) else {
            continue;
        };
        let Some(cat) = safe_read::<u32>(def.wrapping_add(0x54)) else {
            continue;
        };
        if item != 0 && item != u32::MAX {
            out.push((u64::from(cat) << 32) | u64::from(item));
        }
    }
    (!out.is_empty()).then_some(out)
}

/// Copies the ped's full live outfit into a temporary outfit collection and
/// reads its (kit, state) pair list. Unlike the character outfit handle, this
/// collection includes the shop/wardrobe clothing components as well as the
/// managed body/face/hair kits.
unsafe fn capture_full_outfit_pairs(ped_ref: [u64; 2]) -> Option<Vec<u64>> {
    if !CAP_OUTFIT_COLLECTION.load(Ordering::Acquire) {
        return None;
    }
    let out = call_native(NAT_REQUEST_OUTFIT_COLLECTION, &[])?;
    let handle = out[0] as u32;
    if handle == 0 || (handle & 0xFFFF) == 0xFFFF {
        return None;
    }
    let copied = call_native(
        NAT_COPY_PED_OUTFIT_TO_COLLECTION,
        &[ped_ref[0], ped_ref[1], handle as u64],
    )
    .map(|v| (v[0] & 0xFF) != 0)
    .unwrap_or(false);
    let pairs = if copied {
        let obj_addr = FN_HANDLE_OBJ.load(Ordering::Acquire);
        if obj_addr == 0 {
            None
        } else {
            let resolve: unsafe extern "C-unwind" fn(u32) -> usize =
                core::mem::transmute(obj_addr);
            let obj = resolve(handle);
            if plausible_ptr(obj) {
                worn_pairs(obj)
            } else {
                None
            }
        }
    } else {
        None
    };
    let _ = call_native(NAT_RELEASE_OUTFIT_COLLECTION, &[handle as u64]);
    pairs.filter(|p| !p.is_empty())
}

#[derive(Clone, Copy, Default)]
struct StoryCaptureGate {
    char_hash: u32,
    ped_id: u32,
    pair_fp: u64,
    live_fp: u64,
    samples: u8,
}

static STORY_CAPTURE_GATE: std::sync::Mutex<StoryCaptureGate> = std::sync::Mutex::new(StoryCaptureGate {
    char_hash: 0,
    ped_id: 0,
    pair_fp: 0,
    live_fp: 0,
    samples: 0,
});
// Two identical live-look samples after the game reports active gameplay
// before an automatic capture; an immediate capture right before a menu
// clothing change still requires the in-game gate but skips the warm-up.
const STORY_CAPTURE_STABLE_SAMPLES: u8 = 2;

fn story_capture_gate_reset() {
    let mut g = STORY_CAPTURE_GATE
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    *g = StoryCaptureGate::default();
}

fn story_capture_stable(char_hash: u32, ped_id: u32, pair_fp: u64, live_fp: u64) -> bool {
    let mut g = STORY_CAPTURE_GATE
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if g.char_hash == char_hash
        && g.ped_id == ped_id
        && g.pair_fp == pair_fp
        && g.live_fp == live_fp
    {
        g.samples = g.samples.saturating_add(1);
    } else {
        *g = StoryCaptureGate {
            char_hash,
            ped_id,
            pair_fp,
            live_fp,
            samples: 1,
        };
    }
    g.samples >= STORY_CAPTURE_STABLE_SAMPLES
}

/// Captures or refreshes the original-look baseline for a story character
/// (PERSCHAR id, which may be 0, plus full 64-bit worn kit pairs) only after
/// the game is in active gameplay and the loaded character look is stable.
/// A stale baseline loaded from INI is validated/refreshed on the first stable
/// in-game look before any menu clothing change is applied.
unsafe fn capture_story_baseline(
    snap: &OutfitSnapshot,
    base: usize,
    pre: Option<PreSample>,
    immediate: bool,
) -> bool {
    if !snap.valid
        || !matches!(snap.char_hash, CHAR_HASH_JASON | CHAR_HASH_LUCIA)
        || snap.handle == 0
        || snap.perschar == 0
    {
        return false;
    }
    if !crate::core::sound::is_ingame() {
        story_capture_gate_reset();
        return false;
    }
    let Some((ped, ped_id)) = local_ped(base) else {
        return false;
    };
    let h_obj = pre
        .and_then(|p| (p.h_obj != 0).then_some(p.h_obj))
        .or_else(|| outfit_state_handle(ped).map(|(_, obj)| obj));
    let Some(h_obj) = h_obj else {
        return false;
    };
    let Some(pairs) = worn_pairs(h_obj) else {
        return false;
    };
    if pairs.is_empty() {
        return false;
    }
    let pair_fp = story_outfit::pair_fp(&pairs);
    let live_fp = live_component_fingerprint(base);
    let ready = immediate || story_capture_stable(snap.char_hash, ped_id, pair_fp, live_fp);
    if !ready {
        return false;
    }
    let hair_active = hair::selected() != 0 || hair::busy();
    let menu_changed = story_outfit::menu_changed(snap.char_hash);
    // Only sample the full collection / visible component list when the
    // baseline needs one (first capture, unvalidated load, failed previous
    // sample) or right before a menu clothing change while the menu has not
    // changed this character yet (captures a game wardrobe edit made since
    // load). Idle validated ticks skip the collection copy.
    let want_sample = story_outfit::needs_live_sample(snap.char_hash, snap.current_id)
        || (immediate && !menu_changed);
    if !want_sample {
        return false;
    }
    let full = player_handle()
        .and_then(|h| capture_full_outfit_pairs(h))
        .unwrap_or_default();
    let visible = read_visible_components(ped).unwrap_or_default();
    let full_fp = story_outfit::pair_fp(&full);
    let visible_fp = story_outfit::visible_fp(&visible);
    let full_ids = full
        .iter()
        .map(|p| format!("{:08X}", *p as u32))
        .collect::<Vec<_>>()
        .join(",");
    let visible_ids = visible
        .iter()
        .map(|p| format!("{:08X}", *p as u32))
        .collect::<Vec<_>>()
        .join(",");
    let update = story_outfit::update_look(
        snap.char_hash,
        snap.current_id,
        &pairs,
        &full,
        &visible,
        true,
        hair_active,
        menu_changed,
    );
    match update {
        Some(story_outfit::BaselineUpdate::Captured) => {
            crate::log_tagged(
                "player",
                &format!(
                    "StoryOutfit capture char={} id=0x{:08X} current=0x{:08X} pairs={} pair_fp=0x{:016X} full_pairs={} full_fp=0x{:016X} visible={} visible_fp=0x{:016X} full_ids=[{full_ids}] visible_ids=[{visible_ids}]",
                    outfit_char_name(snap.char_hash),
                    snap.current_id,
                    snap.current_id,
                    pairs.len(),
                    pair_fp,
                    full.len(),
                    full_fp,
                    visible.len(),
                    visible_fp
                ),
            );
            true
        }
        Some(story_outfit::BaselineUpdate::Refreshed) => {
            crate::log_tagged(
                "player",
                &format!(
                    "StoryOutfit refresh char={} id=0x{:08X} current=0x{:08X} pairs={} pair_fp=0x{:016X} full_pairs={} full_fp=0x{:016X} visible={} visible_fp=0x{:016X} full_ids=[{full_ids}] visible_ids=[{visible_ids}] reason=stale_baseline",
                    outfit_char_name(snap.char_hash),
                    snap.current_id,
                    snap.current_id,
                    pairs.len(),
                    pair_fp,
                    full.len(),
                    full_fp,
                    visible.len(),
                    visible_fp
                ),
            );
            true
        }
        Some(story_outfit::BaselineUpdate::FullRefreshed) => {
            crate::log_tagged(
                "player",
                &format!(
                    "StoryOutfit refresh char={} id=0x{:08X} current=0x{:08X} pairs={} pair_fp=0x{:016X} full_pairs={} full_fp=0x{:016X} visible={} visible_fp=0x{:016X} full_ids=[{full_ids}] visible_ids=[{visible_ids}] reason=full_look_refresh",
                    outfit_char_name(snap.char_hash),
                    snap.current_id,
                    snap.current_id,
                    pairs.len(),
                    pair_fp,
                    full.len(),
                    full_fp,
                    visible.len(),
                    visible_fp
                ),
            );
            true
        }
        None => false,
    }
}

unsafe fn log_clothing_availability(snap: &OutfitSnapshot) {
    let rows = outfit_rows_for(snap, CAP_OUTFITS.load(Ordering::Acquire));
    if !CAP_OUTFITS.load(Ordering::Acquire) {
        crate::log_tagged(
            "player",
            "Clothing type=Outfits/Tops/Bottoms/Shoes/Accessories result=Not Available reason=outfit natives unavailable in this build",
        );
        return;
    }
    for kind in ClothingType::ALL {
        if !rows.kind_available(kind) {
            let reason = clothing_unavailable_reason(snap, true, kind);
            crate::log_tagged(
                "player",
                &format!(
                    "Clothing type={} char={} result=Not Available reason={}",
                    kind.label(),
                    outfit_char_name(snap.char_hash),
                    reason
                ),
            );
        }
    }
}

unsafe fn log_outfit_snapshot(snap: &OutfitSnapshot) {
    let old = {
        let mut slot = crate::core::perf::lock_timed(&OUTFIT_SNAP);
        let old = *slot;
        if old == *snap {
            return;
        }
        *slot = *snap;
        old
    };
    bump_outfit_snap_rev();
    if old.valid != snap.valid
        || old.char_hash != snap.char_hash
        || old.count != snap.count
        || old.current_id != snap.current_id
        || old.handle != snap.handle
        || old.perschar != snap.perschar
        || old.reason != snap.reason
    {
        crate::log_tagged(
            "player",
            &format!(
                "Outfits state char={} valid={} count={} current=0x{:08X} key=0x{:08X} Q=0x{:X} reason={}",
                outfit_char_name(snap.char_hash),
                snap.valid,
                snap.count,
                snap.current_id,
                snap.handle,
                snap.perschar,
                snap.reason
            ),
        );
        let old_rows = outfit_rows_for(&old, true);
        let new_rows = outfit_rows_for(snap, true);
        if old_rows != new_rows || old.reason != snap.reason {
            log_clothing_availability(snap);
        }
    }
}

// Resolve the local player's character outfit-state handle. Static chain used
// by the game itself (0x27C62F0 / 0x4C38E50): ped internal id -> 0x4E59150 ->
// +0x58 appearance state object -> [object] id + type 0x3DB5F65A -> 16-bit
// handle resolved through native 0x0E21C2761D0FB0EB (0x1143180), then verified
// through 0x2772490 (handle -> state object).
pub(super) unsafe fn outfit_state_handle(ped: usize) -> Option<(u32, usize)> {
    let state_addr = FN_PLAYER_STATE.load(Ordering::Acquire);
    let obj_addr = FN_HANDLE_OBJ.load(Ordering::Acquire);
    if state_addr == 0 || obj_addr == 0 || !plausible_ptr(ped) {
        return None;
    }
    let internal_id: u32 = safe_read(ped.wrapping_add(OFF_ENTITY_ID))?;
    let state_fn: unsafe extern "C-unwind" fn(u32) -> usize = core::mem::transmute(state_addr);
    let state = state_fn(internal_id);
    if !plausible_ptr(state) {
        return None;
    }
    let appearance: usize = safe_read(state.wrapping_add(OFF_STATE_APPEARANCE))?;
    if !plausible_ptr(appearance) {
        return None;
    }
    let object_key: u32 = safe_read(appearance)?;
    if object_key == 0 || object_key == u32::MAX {
        return None;
    }
    let out = call_native(
        NAT_GET_OUTFIT_HANDLE,
        &[object_key as u64, HANDLE_TYPE_OUTFIT as u64],
    )?;
    let handle = (out[0] & 0xFFFF_FFFF) as u32;
    if handle == 0 || (handle & 0xFFFF) == 0xFFFF {
        return None;
    }
    let obj_fn: unsafe extern "C-unwind" fn(u32) -> usize = core::mem::transmute(obj_addr);
    let h_obj = obj_fn(handle);
    if !plausible_ptr(h_obj) {
        return None;
    }
    Some((handle, h_obj))
}

// Bounded readback of the character outfit state: equipped kit pairs at
// +0x4C/+0x50 and outfit refs at +0x6C/+0x70.
unsafe fn outfit_state_probe(obj: usize) -> OutfitStateProbe {
    if !plausible_ptr(obj) {
        return OutfitStateProbe::default();
    }
    let kits = safe_read::<u32>(obj.wrapping_add(0x4c))
        .unwrap_or(0)
        .min(255) as usize;
    let refs = safe_read::<u32>(obj.wrapping_add(0x6c))
        .unwrap_or(0)
        .min(255) as usize;
    let kits_ptr = safe_read::<usize>(obj.wrapping_add(0x50)).unwrap_or(0);
    let mut kit_fp = 0xcbf2_9ce4_8422_2325u64;
    if kits > 0 && plausible_ptr(kits_ptr) {
        let mut raw = [0u8; 255 * 8];
        if safe_read_bytes(kits_ptr, &mut raw[..kits * 8]) {
            for chunk in raw[..kits * 8].chunks_exact(8) {
                let pair = u64::from_le_bytes(chunk.try_into().unwrap());
                kit_fp ^= pair;
                kit_fp = kit_fp.wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
    }
    OutfitStateProbe {
        kits: kits as u8,
        refs: refs as u8,
        kit_fp,
    }
}

/// Single batched read of the kit pairs at `obj+0x4c/+0x50` producing both
/// `OutfitSnapshot::worn` and `(kits, kit_fp)` for `outfit_watch`.
unsafe fn read_worn_and_probe(obj: usize) -> (Option<[u32; 255]>, u32, u64) {
    let mut kit_fp = 0xcbf2_9ce4_8422_2325u64;
    if !plausible_ptr(obj) {
        return (None, 0, kit_fp);
    }
    let Some(count_u32) = safe_read::<u32>(obj + 0x4c) else {
        return (None, 0, kit_fp);
    };
    let count = count_u32 as usize;
    let mut ids = [0u32; 255];
    if count == 0 {
        return (Some(ids), 0, kit_fp);
    }
    if count > 255 {
        return (None, 255, kit_fp);
    }
    let Some(pairs) = safe_read::<usize>(obj + 0x50).filter(|&v| plausible_ptr(v)) else {
        return (None, count as u32, kit_fp);
    };
    let mut raw = [0u8; 255 * 8];
    if !safe_read_bytes(pairs, &mut raw[..count * 8]) {
        return (None, count as u32, kit_fp);
    }
    for (i, chunk) in raw[..count * 8].chunks_exact(8).enumerate() {
        let pair = u64::from_le_bytes(chunk.try_into().unwrap());
        ids[i] = pair as u32;
        kit_fp ^= pair;
        kit_fp = kit_fp.wrapping_mul(0x0000_0100_0000_01b3);
    }
    (Some(ids), count as u32, kit_fp)
}

// Model-info key read by the outfit lookup: [model_info + 0x60] where
// model_info = [ped + 0x20]. This is the stable key 0xDDDF80/0xBF810 expect
// (the same object holds the outfit table key at +0x21C).
unsafe fn outfit_model_key(ped: usize) -> Option<u64> {
    let model_info = safe_read::<usize>(ped.wrapping_add(OFF_MODEL_INFO))?;
    if !plausible_ptr(model_info) {
        return None;
    }
    let key = safe_read::<u64>(model_info.wrapping_add(OFF_MODEL_KEY))?;
    (key != 0 && key != u64::MAX).then_some(key)
}

// Outfit state object flags at h_obj+0x7b/+0x7c/+0x7d, packed as bits 0..2.
// +0x7c (+bit1) is written by the commit routine (0x27743B0), +0x7d (+bit2)
// by the outfit apply routine (0x2773C10); 0x27782F0 only pushes a state whose
// both gate bytes are set.
pub fn outfit_flags_pack(bound: u8, committed: u8, applied: u8) -> u8 {
    u8::from(bound != 0) | (u8::from(committed != 0) << 1) | (u8::from(applied != 0) << 2)
}
pub fn outfit_push_ready(flags: u8) -> bool {
    flags & 0b110 == 0b110
}

unsafe fn outfit_state_flags(h_obj: usize) -> u8 {
    let read = |off: usize| safe_read::<u8>(h_obj.wrapping_add(off)).unwrap_or(0);
    outfit_flags_pack(
        read(OFF_OUTFIT_FLAG_BOUND),
        read(OFF_OUTFIT_FLAG_COMMITTED),
        read(OFF_OUTFIT_FLAG_APPLIED),
    )
}

/// All ModMenu pushes through DirectEquipItem mode 2 append a 160-byte entry
/// to the MetaPed appearance-layer array (+0x344/+0x348 via 0x3999740). That
/// entry is replayed by 0x39994C0 -> 0x27AA010 on every later look push, so a
/// stale layer keeps re-asserting old garments/hat/pieces over GTA's own
/// wardrobe edits — including custom outfits assembled from single pieces and
/// outfit-live push poll paths. Every push cleans its own tail entry right
/// after its components were applied so no stale ModMenu layer survives.
pub(super) fn outfit_push_cleans_layer(_kind: &str, _action: &str) -> bool {
    true
}

/// Whole-outfit applications start from the captured managed base handle kit
/// list so no previous outfit piece, extra, unknown artifact, prop or custom
/// garment can persist into the next outfit. Returns None when there is no
/// usable base baseline (caller falls back to the old catalog clear) or the
/// action is not a whole-outfit application.
pub(super) fn outfit_clean_reset_base(
    base_pairs: &[u64],
    kind: &str,
    action: &str,
) -> Option<Vec<u64>> {
    if kind != "Outfits" || action == "remove" || base_pairs.is_empty() {
        return None;
    }
    Some(base_pairs.to_vec())
}

/// Number of appearance-layer entries appended during a push (saturating).
pub(super) fn layer_entries_added(before: u32, after: u32) -> u32 {
    after.saturating_sub(before)
}

const OFF_META_LAYER1_COUNT: usize = 0x334;
const OFF_META_LAYER2_COUNT: usize = 0x344;
const OFF_META_LAYER2_PTR: usize = 0x348;
const META_LAYER_ENTRY_SIZE: usize = 0x160;
/// Stable prefix of a MetaPed appearance-layer entry: key/temp fields (0..0x14)
/// including the match id at +0x10. 0x39994C0 later refreshes +0x14/+0x18 and
/// the tint at +0x20, so those bytes are excluded from the fingerprint.
const LAYER_FP_PREFIX: usize = 0x14;

pub(super) fn layer_entry_fp(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &b in bytes.iter().take(LAYER_FP_PREFIX) {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

unsafe fn ped_meta_mgr(ped: usize) -> Option<usize> {
    let addr = FN_APPEARANCE_MGR.load(Ordering::Acquire);
    if addr == 0 || ped == 0 {
        return None;
    }
    let id = safe_read::<u32>(ped.wrapping_add(OFF_ENTITY_ID))?;
    let f: AppearanceMgrFn = core::mem::transmute(addr);
    let mgr = f(id);
    plausible_ptr(mgr).then_some(mgr)
}

unsafe fn appearance_layer_count(mgr: usize, count_off: usize) -> u32 {
    safe_read::<u32>(mgr.wrapping_add(count_off)).unwrap_or(0)
}

unsafe fn appearance_layer_ptr(mgr: usize, ptr_off: usize) -> Option<usize> {
    safe_read::<usize>(mgr.wrapping_add(ptr_off)).filter(|&p| plausible_ptr(p))
}

unsafe fn read_layer_entry(mgr: usize, count_off: usize, ptr_off: usize, index: u32) -> Option<[u8; META_LAYER_ENTRY_SIZE]> {
    let count = appearance_layer_count(mgr, count_off);
    if index >= count || count > 1024 {
        return None;
    }
    let ptr = appearance_layer_ptr(mgr, ptr_off)?;
    let mut buf = [0u8; META_LAYER_ENTRY_SIZE];
    let addr = ptr.checked_add((index as usize).checked_mul(META_LAYER_ENTRY_SIZE)?)?;
    safe_read_bytes(addr, &mut buf).then_some(buf)
}

/// Remove the appearance-layer entries appended by our own push right after the
/// composed look was applied: the new entries are the tail of the MetaPed
/// layer array (+0x344 count), so restoring the saved count drops only our
/// own tail entries. Returns (before, after, removed, first fingerprint).
pub(super) unsafe fn rollback_pushed_layers(ped: usize, before: u32) -> (u32, u32, u32, u64) {
    let Some(mgr) = ped_meta_mgr(ped) else {
        return (before, before, 0, 0);
    };
    let after = appearance_layer_count(mgr, OFF_META_LAYER2_COUNT);
    if after <= before || before > 4096 || after > 4096 {
        return (before, after, 0, 0);
    }
    if !plausible_ptr(mgr) {
        return (before, after, 0, 0);
    }
    let count_addr = mgr.wrapping_add(OFF_META_LAYER2_COUNT) as *mut u32;
    let removed = layer_entries_added(before, after);
    let fps = {
        let mut v = Vec::new();
        for i in before..after.min(before.saturating_add(16)) {
            if let Some(buf) = read_layer_entry(mgr, OFF_META_LAYER2_COUNT, OFF_META_LAYER2_PTR, i) {
                v.push(layer_entry_fp(&buf));
            }
        }
        v
    };
    let first_fp = fps.first().copied().unwrap_or(0);
    let old = safe_read::<u32>(mgr.wrapping_add(OFF_META_LAYER2_COUNT)).unwrap_or(after);
    if old == after {
        std::ptr::write_unaligned(count_addr, before);
        let readback = safe_read::<u32>(mgr.wrapping_add(OFF_META_LAYER2_COUNT)).unwrap_or(after);
        if readback != before {
            return (before, after, 0, first_fp);
        }
    }
    (before, after, removed, first_fp)
}

/// Compact diagnostics of the MetaPed appearance-layer array (+0x344): count
/// and the first entries' stable dwords, for the Outfit external log.
pub(super) unsafe fn outfit_appearance_layers_summary(ped: usize) -> String {
    let Some(mgr) = ped_meta_mgr(ped) else { return "mgr=none".to_string() };
    let cnt = appearance_layer_count(mgr, OFF_META_LAYER2_COUNT);
    let c1 = appearance_layer_count(mgr, OFF_META_LAYER1_COUNT);
    let mut out = format!("cnt={cnt} flat={c1}");
    for i in 0..cnt.min(8) {
        if let Some(buf) = read_layer_entry(mgr, OFF_META_LAYER2_COUNT, OFF_META_LAYER2_PTR, i) {
            let d = |o: usize| u32::from_le_bytes(buf[o..o + 4].try_into().unwrap());
            out.push_str(&format!(
                " |{i}:{:08X},{:08X},{:08X},{:08X},{:08X}",
                d(0),
                d(4),
                d(8),
                d(0xc),
                d(0x10)
            ));
        }
    }
    out
}

unsafe fn outfit_appearance_entries(ped: usize) -> u32 {
    let Some(mgr) = ped_meta_mgr(ped) else { return 0 };
    // Two appearance-entry arrays: +0x334 count / +0x338 ptr and
    // +0x344 count / +0x348 ptr (seen in 0x3999740).
    let a = safe_read::<u32>(mgr.wrapping_add(0x334)).unwrap_or(0);
    let b = safe_read::<u32>(mgr.wrapping_add(0x344)).unwrap_or(0);
    a.saturating_add(b)
}

// 1.0.2.1 .text starts at RVA 0x1000, raw offset 0x400. Validate
// against the mapped module's backing file, never live executable bytes.
unsafe fn player_file_fn(base: usize, size: usize, rva: usize, expected: &[u8]) -> usize {
    use std::os::windows::{ffi::OsStringExt, fs::FileExt};
    use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
    let mut path = [0u16; 4096];
    let len = GetModuleFileNameW(Some(HMODULE(base as _)), &mut path) as usize;
    if len == 0 || len >= path.len() || rva < 0x1000 || rva + expected.len() > size {
        return 0;
    }
    let Ok(file) = std::fs::File::open(std::ffi::OsString::from_wide(&path[..len])) else {
        return 0;
    };
    let mut bytes = vec![0; expected.len()];
    if file.seek_read(&mut bytes, (rva - 0xc00) as u64).ok() == Some(expected.len())
        && bytes == expected {
        base + rva
    } else {
        0
    }
}

#[repr(C)]
struct OutfitList {
    capacity: u32,
    count: u32,
    data: *const u32,
}

// Game ped look-record key setter (0x12E8B80) resolution chain used by the
// game's own equip-piece native 0x3EB8F90 and the DirectEquipItem job
// completion 0x27781A0: entity_from_id(ped+0x9c) -> [entity+0x48] handle ->
// object_from_handle(handle) -> store_key(obj, {item, pack, type}). Every game
// path that applies a type-3 composed look key records that key in this ped
// look record; our direct 0x19E4E60 mode-2 push bypassed it, so later game
// look rebuilds (ground hat/glasses pickup, wardrobe, re-dress) started from
// the stale original key and reverted the character to default clothing.
const RVA_LOOK_ENTITY_FROM_ID: usize = 0x00CD_D440;
const PROLOGUE_LOOK_ENTITY_FROM_ID: [u8; 16] = [
    0x89, 0xC8, 0x25, 0x00, 0x00, 0x3E, 0x00, 0x3D, 0x00, 0x00, 0x06, 0x00, 0x75, 0x23, 0x81, 0xE1,
];
const RVA_LOOK_OBJECT_FROM_HANDLE: usize = 0x013D_F910;
const PROLOGUE_LOOK_OBJECT_FROM_HANDLE: [u8; 16] = [
    0x81, 0xF9, 0xFF, 0xFF, 0x01, 0x00, 0x74, 0x43, 0x4C, 0x8B, 0x05, 0xD1, 0xCF, 0x60, 0x09, 0x89,
];
const RVA_LOOK_KEY_STORE: usize = 0x012E_8B80;
const PROLOGUE_LOOK_KEY_STORE: [u8; 16] = [
    0x8B, 0x42, 0x08, 0x89, 0x81, 0xC8, 0x00, 0x00, 0x00, 0x48, 0x8B, 0x02, 0x48, 0x89, 0x81, 0xC0,
];
const OFF_LOOK_RECORD_KEY: usize = 0xC0;
const OFF_LOOK_RECORD_KEY_HIGH: usize = 0xC8;

struct LookRecord {
    entity_from_id: unsafe extern "C-unwind" fn(u32) -> usize,
    object_from_handle: unsafe extern "C-unwind" fn(u32) -> usize,
    store_key: unsafe extern "C-unwind" fn(usize, &[u32; 3]),
}
static LOOK_RECORD: std::sync::OnceLock<LookRecord> = std::sync::OnceLock::new();

unsafe fn look_record_api(base: usize, size: usize) -> Option<LookRecord> {
    let checked = |rva, bytes: &[u8]| {
        let addr = player_file_fn(base, size, rva, bytes);
        (addr != 0).then_some(addr)
    };
    let entity_from_id = checked(RVA_LOOK_ENTITY_FROM_ID, &PROLOGUE_LOOK_ENTITY_FROM_ID)?;
    let object_from_handle = checked(
        RVA_LOOK_OBJECT_FROM_HANDLE,
        &PROLOGUE_LOOK_OBJECT_FROM_HANDLE,
    )?;
    let store_key = checked(RVA_LOOK_KEY_STORE, &PROLOGUE_LOOK_KEY_STORE)?;
    Some(LookRecord {
        entity_from_id: core::mem::transmute(entity_from_id),
        object_from_handle: core::mem::transmute(object_from_handle),
        store_key: core::mem::transmute(store_key),
    })
}

/// The game's own equip-piece native 0x3EB8F90 records a composed look key in
/// the ped's look record exactly when `(key[8] & 0x0e) == 2` (key type low
/// nibble 2 or 3; ModMenu's composed push keys end in 0x...03). Piece keys
/// (low nibble 1) and outfit-reference keys (low nibble 4) take other game
/// paths and are not written here.
pub(super) fn look_record_key_supported(key: &[u32; 3]) -> bool {
    key[0] != 0 && key[0] != u32::MAX && (key[2] & 0x0e) == 2
}

unsafe fn ped_look_record_for_ped(ped: usize) -> Option<usize> {
    let api = LOOK_RECORD.get()?;
    if !plausible_ptr(ped) {
        return None;
    }
    let id = safe_read::<u32>(ped.wrapping_add(OFF_ENTITY_ID))?;
    let entity = (api.entity_from_id)(id);
    if !plausible_ptr(entity) {
        return None;
    }
    let handle = safe_read::<u32>(entity.wrapping_add(0x48))?;
    let obj = (api.object_from_handle)(handle);
    plausible_ptr(obj).then_some(obj)
}

/// Record the currently applied composed look key in the ped's game look
/// record so GTA's own pickup/wardrobe/re-dress operations compose from this
/// custom look instead of the stale original clothing key.
pub(super) unsafe fn record_ped_look_key(ped: usize, key: &[u32; 3]) -> &'static str {
    if !look_record_key_supported(key) {
        return "unsupported_key";
    }
    let Some(api) = LOOK_RECORD.get() else { return "unavailable" };
    let Some(obj) = ped_look_record_for_ped(ped) else { return "no_record" };
    (api.store_key)(obj, key);
    // 0x12E8B80 stores qword [key+0] at obj+0xc0 and dword [key+8] at
    // obj+0xc8. Verify the readback so the action log cannot claim ok on a
    // blocked/stale lookup.
    let want_lo = u64::from(key[0]) | (u64::from(key[1]) << 32);
    let ok = safe_read::<u64>(obj.wrapping_add(OFF_LOOK_RECORD_KEY)) == Some(want_lo)
        && safe_read::<u32>(obj.wrapping_add(OFF_LOOK_RECORD_KEY_HIGH)) == Some(key[2]);
    if ok { "ok" } else { "readback_mismatch" }
}

struct OutfitLoad {
    // Same read-only cache lookup as the push at 0x277859A. Optional so
    // missing hair readback cannot disable ordinary clothing.
    resolved: Option<unsafe extern "C-unwind" fn(*mut [u32;3]) -> usize>,
    allocate: unsafe extern "C-unwind" fn(*mut u32, *mut u8, u8),
    release: unsafe extern "C-unwind" fn(u32),
    reference: unsafe extern "C-unwind" fn(*mut [u32; 3], u32, u32) -> usize,
    compose: unsafe extern "C-unwind" fn(u32, &OutfitList, &OutfitList, u8, u8, &[u64; 4], &[u64; 4]) -> u8,
    ready: unsafe extern "C-unwind" fn(u32) -> u8,
    push: unsafe extern "C-unwind" fn(usize, &[u32; 3], u8, usize, &[u64; 4], &[u64; 4]) -> u8,
}

static OUTFIT_LOAD: std::sync::OnceLock<OutfitLoad> = std::sync::OnceLock::new();

unsafe fn outfit_load_api(base: usize, size: usize) -> Option<OutfitLoad> {
    let checked = |rva, bytes: &[u8]| {
        let addr = player_file_fn(base, size, rva, bytes);
        (addr != 0).then_some(addr)
    };
    Some(OutfitLoad {
        resolved: checked(0x2778940, &[
            0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x30, 0x48, 0x8D, 0x74, 0x24, 0x28, 0x48, 0x89, 0xCA, 0x48,
        ]).map(|addr| core::mem::transmute(addr)),
        allocate: core::mem::transmute(checked(0x1AD8D40, &[
            0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x89, 0xCE, 0x48, 0x8D, 0x0D, 0x67, 0xCD, 0xDB,
        ])?),
        release: core::mem::transmute(checked(0x1AD8A70, &[
            0x56, 0x48, 0x83, 0xEC, 0x20, 0x89, 0xCE, 0x48, 0x8D, 0x0D, 0x3A, 0xD0, 0xDB, 0x05, 0xE8, 0xBD,
        ])?),
        reference: core::mem::transmute(checked(0x75E940, &[
            0x56, 0x48, 0x83, 0xEC, 0x20, 0x48, 0xB8, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03, 0xFF, 0x44,
        ])?),
        compose: core::mem::transmute(checked(0x2773C10, &[
            0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0xA8,
        ])?),
        ready: core::mem::transmute(checked(0x27A53E0, &[
            0x56, 0x48, 0x83, 0xEC, 0x20, 0x89, 0xCE, 0x48, 0x8D, 0x0D, 0xCA, 0x06, 0x0F, 0x05, 0xE8, 0x4D,
        ])?),
        push: core::mem::transmute(checked(0x19E4E60, &[
            0x56, 0x57, 0x53, 0x48, 0x81, 0xEC, 0x90, 0x00, 0x00, 0x00, 0x48, 0x8B, 0xB4, 0x24, 0xD8, 0x00,
        ])?),
    })
}

// 0x4C38B34 releases the destination after the task finishes. Keep it
// alive across readiness polls, including retries, but never own the source.
struct LoadedOutfit(u32);

impl Drop for LoadedOutfit {
    fn drop(&mut self) {
        if let Some(api) = OUTFIT_LOAD.get() {
            unsafe { (api.release)(self.0) };
        }
    }
}

pub(super) fn outfit_build_needs_ref(kind: &str, target_id: u32) -> bool {
    kind == "Outfits" && target_id != 0
}

/// Ordinary whole-outfit set/random pushes compose from the applied handle kit
/// list only (`refs.count = 0`); the explicit model-outfit reference is kept
/// only for restore_story nonzero targets. The reference-shaped 12-byte key
/// otherwise stays in the composed load handle and is submitted to the live
/// appearance manager, where it re-asserts the whole outfit (including its hat)
/// over GTA's own wardrobe appearance edits.
pub(super) fn outfit_push_needs_ref(action: &str, kind: &str, target_id: u32) -> bool {
    action == "restore_story" && outfit_build_needs_ref(kind, target_id)
}

unsafe fn outfit_build(p: &OutfitPending, api: &OutfitLoad) -> Option<LoadedOutfit> {
    // 0x4C38CAC..0x4C38E0B builds a 12-byte model/outfit reference
    // and passes separate one-element source and reference lists. A kit
    // is already in the source list and must never be treated as an outfit.
    let mut key = [0u32; 3];
    // Restore Story Outfit with a captured id 0 baseline is a kit-pair restore
    // (no outfit reference id); compose it from the source handle with an empty
    // reference list just like outfit_copy_start/hair restore. Ordinary whole
    // outfits also compose from the applied handle kit list only (refs.count=0)
    // so the pushed key carries no model-outfit reference.
    let whole = outfit_push_needs_ref(p.action, p.kind, p.target_id);
    if whole {
        let model = safe_read::<usize>(p.ped + OFF_MODEL_INFO).filter(|&v| plausible_ptr(v))?;
        let model_id = safe_read::<u32>(model + 0x5c)?;
        (api.reference)(&mut key, model_id, p.target_id);
        if key[0] == 0 {
            return None;
        }
    }
    let mut dest = 0xffff;
    let mut borrowed = 0;
    (api.allocate)(&mut dest, &mut borrowed, 0x1d);
    if borrowed != 0 || dest == p.outfit_handle || dest as u16 == 0xffff {
        return None;
    }
    let owned = LoadedOutfit(dest);
    let sources = OutfitList { capacity: 1, count: 1, data: &p.outfit_handle };
    let refs = OutfitList { capacity: 1, count: u32::from(whole), data: key.as_ptr() };
    let zero = [0u64; 4];
    ((api.compose)(dest, &sources, &refs, 0x1d, 1, &zero, &zero) != 0).then_some(owned)
}

unsafe fn outfit_push_live(base: usize, p: &mut OutfitPending) {
    let Some(api) = OUTFIT_LOAD.get() else { return };
    let resolve: unsafe extern "C-unwind" fn(u32) -> usize =
        core::mem::transmute(FN_HANDLE_OBJ.load(Ordering::Acquire));
    if resolve(p.outfit_handle) != p.h_obj {
        return;
    }
    if p.load_handle.is_none() || p.hair_pair != hair::selected() {
        p.load_ready = false;
        p.push_ok = false;
        p.hair_pair = hair::selected();
        p.push_flags_before = outfit_state_flags(p.h_obj);
        p.load_handle = outfit_build(p, api)
            .and_then(|dest| hair::with_selected(dest, p.h_obj, base, p.ped, p.hair_pair));
    }
    let Some(dest) = p.load_handle.as_ref() else { return };
    let obj = resolve(dest.0);
    if !plausible_ptr(obj) {
        return;
    }
    // Source flags 0x06 alone do not prove the appearance cache has
    // the new key. Poll like 0x4C38646, then copy the key as 0x2778AA0
    // does and submit it as in 0x4C38969 (mode 2, empty callbacks).
    p.push_flags_after = outfit_state_flags(obj);
    p.load_refs = outfit_refs_count(obj).unwrap_or(0).min(255) as u8;
    if !outfit_push_ready(p.push_flags_after) || (api.ready)(dest.0) == 0 {
        return;
    }
    if !hair::matches_selection(obj, base, p.ped, p.hair_pair) { return; }
    p.load_ready = true;
    let Some(key) = safe_read::<[u32; 3]>(obj) else { return };
    p.push_key0 = key[0];
    p.push_key1 = key[1];
    p.push_key2 = key[2];
    let zero = [0u64; 4];
    let layer_before =
        ped_meta_mgr(p.ped).and_then(|m| safe_read::<u32>(m.wrapping_add(OFF_META_LAYER2_COUNT)));
    p.cleanup_layer = true;
    p.push_ok = (api.push)(p.ped, &key, 2, 0, &zero, &zero) != 0;
    if p.push_ok {
        if let Some(before) = layer_before {
            let (b, after, removed, fp) = rollback_pushed_layers(p.ped, before);
            p.layer_before = b;
            p.layer_after = after;
            p.layer_removed = removed;
            p.layer_fp = fp;
        } else if let Some(m) = ped_meta_mgr(p.ped) {
            p.layer_after = appearance_layer_count(m, OFF_META_LAYER2_COUNT);
        }
        p.look_record = record_ped_look_key(p.ped, &key);
    }
}

/// Starts an appearance push of the current outfit state (used after the
/// armour vest kit is added or removed so the visible figure updates).
pub(super) unsafe fn outfit_live_push_start(
    base: usize,
    ped: usize,
    handle: u32,
    h_obj: usize,
) -> Option<u32> {
    let temp = LoadedOutfit(outfit_copy_start(handle, h_obj)?);
    let dest = hair::with_selected(temp, h_obj, base, ped, hair::selected())?;
    let id = dest.0;
    std::mem::forget(dest);
    Some(id)
}

unsafe fn outfit_copy_start(handle: u32, h_obj: usize) -> Option<u32> {
    let api = OUTFIT_LOAD.get()?;
    let resolve: unsafe extern "C-unwind" fn(u32) -> usize =
        core::mem::transmute(FN_HANDLE_OBJ.load(Ordering::Acquire));
    if handle == 0 || !plausible_ptr(h_obj) || resolve(handle) != h_obj {
        return None;
    }
    let mut dest = 0xffffu32;
    let mut borrowed = 0u8;
    (api.allocate)(&mut dest, &mut borrowed, 0x1d);
    if borrowed != 0 || dest == handle || dest as u16 == 0xffff {
        return None;
    }
    let sources = OutfitList { capacity: 1, count: 1, data: &handle };
    let zero_key = [0u32; 3];
    let refs = OutfitList { capacity: 1, count: 0, data: zero_key.as_ptr() };
    let zero = [0u64; 4];
    if (api.compose)(dest, &sources, &refs, 0x1d, 1, &zero, &zero) == 0 {
        (api.release)(dest);
        return None;
    }
    Some(dest)
}

/// 0 = still streaming, 1 = accepted by the game, 2 = failed.
pub(super) unsafe fn outfit_live_push_poll(ped: usize, dest: u32) -> u8 {
    let Some(api) = OUTFIT_LOAD.get() else { return 2 };
    let resolve: unsafe extern "C-unwind" fn(u32) -> usize =
        core::mem::transmute(FN_HANDLE_OBJ.load(Ordering::Acquire));
    let obj = resolve(dest);
    if !plausible_ptr(obj) {
        return 2;
    }
    if !outfit_push_ready(outfit_state_flags(obj)) || (api.ready)(dest) == 0 {
        return 0;
    }
    let Some(key) = safe_read::<[u32; 3]>(obj) else { return 2 };
    let zero = [0u64; 4];
    let layer_before =
        ped_meta_mgr(ped).and_then(|m| safe_read::<u32>(m.wrapping_add(OFF_META_LAYER2_COUNT)));
    let accepted = (api.push)(ped, &key, 2, 0, &zero, &zero) != 0;
    if accepted {
        if let Some(before) = layer_before {
            let _ = rollback_pushed_layers(ped, before);
        }
        let _ = record_ped_look_key(ped, &key);
        1
    } else {
        2
    }
}

pub(super) unsafe fn outfit_live_push_release(dest: u32) {
    if let Some(api) = OUTFIT_LOAD.get() {
        (api.release)(dest);
    }
}

pub(super) unsafe fn outfit_watch_rebase(base: usize) {
    outfit_watch::after_restore(base);
}

pub(super) fn active_npc_hair_pair() -> u64 {
    hair::selected()
}

/// Reads the live appearance resolver's 24-byte kit table (+0x114 count, +0x118 ptr):
/// +0 id, +4 own wear state, +8 resolved wear state, +0xc category hash.
/// Upstream of ClothingHider draw masking so hidden/Undressed garments stay present.
pub(super) unsafe fn read_resolved_outfit_rows(resolver: usize) -> Option<Vec<(u64, u32)>> {
    if !plausible_ptr(resolver) {
        return None;
    }
    let n = safe_read::<u32>(resolver.wrapping_add(0x114))? as usize;
    if !(1..=255).contains(&n) {
        return None;
    }
    let ptr = safe_read::<usize>(resolver.wrapping_add(0x118)).filter(|&p| plausible_ptr(p))?;
    let mut raw = vec![0u8; n * 24];
    if !safe_read_bytes(ptr, &mut raw)
        || safe_read::<usize>(resolver.wrapping_add(0x118))? != ptr
        || safe_read::<u32>(resolver.wrapping_add(0x114))? as usize != n
    {
        return None;
    }
    Some(
        raw.chunks_exact(24)
            .map(|row| {
                let id = u32::from_le_bytes(row[..4].try_into().unwrap());
                let own_wear = u32::from_le_bytes(row[4..8].try_into().unwrap());
                let resolved_wear = u32::from_le_bytes(row[8..12].try_into().unwrap());
                let cat = u32::from_le_bytes(row[12..16].try_into().unwrap());
                let wear = if own_wear != 0 {
                    own_wear
                } else {
                    resolved_wear
                };
                (u64::from(id) | (u64::from(wear) << 32), cat)
            })
            .collect(),
    )
}

#[test]
fn kit_readback_uses_id_not_wearing_state() {
    let kits = [0x1122_3344_5566_7788u64, 0x9988_7766_5544_3322];
    let mut obj = [0usize; 16];
    obj[9] = kits.len() << 32;
    obj[10] = kits.as_ptr() as usize;
    let addr = obj.as_ptr() as usize;
    unsafe {
        assert_eq!(equipped_kit(addr, 0x5544_3322), Some(0x5544_3322));
        assert_eq!(equipped_kit(addr, 0x1122_3344), None);
        assert_eq!(equipped_kit(0, 0x5544_3322), None);
    }
}

#[test]
fn kit_compaction_preserves_unrelated_slots_and_exact_removal() {
    let a = clothing_data::LUCIA_TOPS[0];
    let b = clothing_data::LUCIA_TOPS.iter().find(|i| i.id != a.id && i.category == a.category).unwrap();
    let shoe = clothing_data::LUCIA_SHOES[0];
    let mut kits = [a.id as u64, shoe.id as u64, b.id as u64];
    let mut obj = [0usize; 16];
    obj[9] = kits.len() << 32;
    obj[10] = kits.as_mut_ptr() as usize;
    let addr = obj.as_mut_ptr() as usize;
    unsafe {
        assert_eq!(remove_kits(addr, |id| id != b.id && clothing_data::kit_category(id) == Some(b.category)), 1);
        assert_eq!(&read_worn_kits(addr).unwrap()[..3], &[shoe.id, b.id, 0]);
        assert_eq!(remove_kits(addr, |id| id == a.id), 0);
        assert_eq!(remove_kits(addr, |id| id == b.id), 1);
        assert_eq!(&read_worn_kits(addr).unwrap()[..3], &[shoe.id, 0, 0]);
    }
}

#[test]
fn missing_flag_names_lists_only_false_capability_checks() {
    assert_eq!(
        missing_flag_names(&[
            ("outfit_lookup", true),
            ("get_perschar_outfit", false),
            ("equip_kit", false),
        ]),
        "get_perschar_outfit,equip_kit"
    );
    assert_eq!(missing_flag_names(&[("all_ok", true)]), "");
}

#[test]
fn restore_story_zero_baseline_composes_without_outfit_reference() {
    assert!(outfit_build_needs_ref("Outfits", 0x1234_ABCD));
    assert!(!outfit_build_needs_ref("Outfits", 0));
    assert!(!outfit_build_needs_ref("Tops", 0x1234_ABCD));
    // Ordinary whole outfits compose from the applied handle kit list only;
    // only restore_story nonzero keeps the explicit outfit reference.
    assert!(!outfit_push_needs_ref("set", "Outfits", 0x1234_ABCD));
    assert!(!outfit_push_needs_ref("random", "Outfits", 0x1234_ABCD));
    assert!(!outfit_push_needs_ref("remove", "Outfits", 0x1234_ABCD));
    assert!(outfit_push_needs_ref("restore_story", "Outfits", 0x1234_ABCD));
    assert!(!outfit_push_needs_ref("restore_story", "Outfits", 0));
    assert!(!outfit_push_needs_ref("set", "Tops", 0x1234_ABCD));
    assert!(!outfit_push_needs_ref("external", "Hats", 0x1234_ABCD));
}

#[test]
fn all_modmenu_pushes_clean_their_appearance_layer_entry() {
    // Every ModMenu push (ordinary outfit, restore, single garment, custom
    // outfit piece, remove, external restore) cleans the MetaPed appearance
    // layer entry created by the composed-key push so no stale ModMenu layer
    // can re-override GTA's own wardrobe edits (including hat-off on a custom
    // outfit made of individual pieces).
    for (kind, action) in [
        ("Outfits", "set"),
        ("Outfits", "random"),
        ("Outfits", "restore_story"),
        ("Outfits", "remove"),
        ("Hats", "set"),
        ("Hats", "remove"),
        ("Tops", "set"),
        ("Tops", "remove"),
        ("Bags", "set"),
        ("Masks", "set"),
        ("Hair", "set"),
        ("Hats", "external"),
    ] {
        assert!(outfit_push_cleans_layer(kind, action), "{kind}/{action}");
    }
    // Delta counting saturates and never underflows on a shrinking array.
    assert_eq!(layer_entries_added(5, 6), 1);
    assert_eq!(layer_entries_added(0, 2), 2);
    assert_eq!(layer_entries_added(6, 6), 0);
    assert_eq!(layer_entries_added(6, 4), 0);
    // Fingerprint uses the stable key/id prefix and ignores refreshed bytes.
    let mut a = [0u8; 0x160];
    a[0..4].copy_from_slice(&0x49C5_25E5u32.to_le_bytes());
    a[0x10..0x14].copy_from_slice(&7u32.to_le_bytes());
    let base = layer_entry_fp(&a);
    let mut b = a;
    b[0x14] ^= 0xFF; // refreshed field
    b[0x18] ^= 0xFF; // refreshed ECS handle
    b[0x20] ^= 0xFF; // refreshed tint
    assert_eq!(layer_entry_fp(&b), base);
    let mut c = a;
    c[0x10] ^= 1;
    assert_ne!(layer_entry_fp(&c), base);
}

#[test]
fn look_record_keys_match_game_composed_look_branch() {
    // Composed look keys produced by outfit compose (push_key2 ends ...03)
    // must be recorded in the ped look record.
    let composed = [0x2ECA_5F61, 0x91C2_B4B2, 0xFF0F_0403];
    assert!(look_record_key_supported(&composed));
    // The game's 0x3EB8F90 branch is `(key[8] & 0x0e) == 2`, so key type low
    // nibbles 2 and 3 both take the lookup-record write path.
    assert!(look_record_key_supported(&[0x1234_5678, 0x44E2_1C90, 0xFF0F_0002]));
    assert!(look_record_key_supported(&[0x1234_5678, 0x44E2_1C90, 0xFF0F_0003]));
    // Individual piece keys (type 1) and outfit-reference keys (type 4) use
    // the game's other paths and must not overwrite the composed look record.
    assert!(!look_record_key_supported(&[0x1234_5678, 0x44E2_1C90, 0xFF0F_0011]));
    assert!(!look_record_key_supported(&[0x1234_5678, 0x44E2_1C90, 0xFF03_0004]));
    assert!(!look_record_key_supported(&[0, 0x44E2_1C90, 0xFF0F_0403]));
    assert!(!look_record_key_supported(&[u32::MAX, 0x44E2_1C90, 0xFF0F_0403]));
    // Without an initialised game image the writer refuses safely.
    assert_eq!(
        unsafe { record_ped_look_key(0, &composed) },
        "unavailable"
    );
}

#[test]
fn whole_outfit_clean_reset_policy_selects_managed_base_for_outfit_actions() {
    let base = [0x1111_2222_3333_4444u64, 0x5555_6666_7777_8888];
    assert_eq!(
        outfit_clean_reset_base(&base, "Outfits", "set"),
        Some(base.to_vec())
    );
    assert_eq!(
        outfit_clean_reset_base(&base, "Outfits", "random"),
        Some(base.to_vec())
    );
    assert_eq!(
        outfit_clean_reset_base(&base, "Outfits", "restore_story"),
        Some(base.to_vec())
    );
    assert_eq!(outfit_clean_reset_base(&base, "Outfits", "remove"), None);
    assert_eq!(outfit_clean_reset_base(&base, "Tops", "set"), None);
    assert_eq!(outfit_clean_reset_base(&base, "Hats", "set"), None);
    assert_eq!(outfit_clean_reset_base(&[], "Outfits", "set"), None);
}

#[test]
fn whole_outfit_clean_reset_removes_non_catalog_extras_unknown_props_and_garments() {
    let base_a = 0x025F_155Au64 | (0x44E2_1C90u64 << 32);
    let base_b = 0x0A10_293Eu64 | (0x44E2_1C90u64 << 32);
    let base = [base_a, base_b];
    let garment = clothing_data::LUCIA_TOPS[0].id as u64;
    let non_catalog_extra = 0xAD72_FB7Eu64;
    let unknown_prop = 0x04FE_4273u64;
    let second_outfit_extra = 0x6E7F_7BAEu64;
    let mut kits = [base_a, base_b, garment, non_catalog_extra, unknown_prop];
    let mut obj = [0usize; 16];
    obj[9] = kits.len() << 32;
    obj[10] = kits.as_mut_ptr() as usize;
    let addr = obj.as_mut_ptr() as usize;
    unsafe {
        let report = restore_baseline_pairs_exact(1, addr, &base);
        assert!(report.exact);
        assert_eq!(worn_pairs(addr).unwrap(), base);
        assert!(report.extras_removed.contains(&(garment as u32)));
        assert!(report.extras_removed.contains(&0xAD72_FB7E));
        assert!(report.extras_removed.contains(&0x04FE_4273));
        // A later outfit appends more extras; the next clean reset removes all
        // of them and keeps only the managed base identity pairs.
        let mut kits2 = [base_a, base_b, second_outfit_extra, 0xC8C1_9DB6];
        let mut obj2 = [0usize; 16];
        obj2[9] = kits2.len() << 32;
        obj2[10] = kits2.as_mut_ptr() as usize;
        let addr2 = obj2.as_mut_ptr() as usize;
        let report2 = restore_baseline_pairs_exact(1, addr2, &base);
        assert!(report2.exact);
        assert_eq!(worn_pairs(addr2).unwrap(), base);
        assert!(report2.extras_removed.contains(&0x6E7F_7BAE));
        assert!(report2.extras_removed.contains(&0xC8C1_9DB6));
    }
}

#[test]
fn restore_story_request_refuses_without_outfit_capability_and_logs_reason() {
    assert!(!can_outfits());
    assert!(!request_outfit_restore_story());
    assert!(
        OUTFIT_CMD
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_none()
    );
}

#[test]
fn restore_story_outcome_and_perschar_pending_require_cleared_override() {
    assert!(restore_story_perschar_pending(0xA3EE_DA33, 0));
    assert!(restore_story_perschar_pending(0xA3EE_DA33, 2));
    assert!(!restore_story_perschar_pending(0xA3EE_DA33, 3));
    assert!(!restore_story_perschar_pending(0, 0));
    assert_eq!(restore_story_outcome("applied", true, true, 0), "applied");
    assert_eq!(
        restore_story_outcome("applied", true, false, 0),
        "pair_mismatch"
    );
    assert_eq!(
        restore_story_outcome("applied", true, true, 0xA3EE_DA33),
        "perschar_clear_failed"
    );
    assert_eq!(
        restore_story_outcome("applied", false, false, 0xA3EE_DA33),
        "applied"
    );
    assert_eq!(restore_story_outcome("timeout", true, true, 0), "timeout");
    // The v14 visible-look gate: exact handle pairs with wrong visible
    // components report visible_mismatch, never applied.
    assert_eq!(
        restore_story_look_outcome("applied", true, true, false, 0),
        "visible_mismatch"
    );
    assert_eq!(
        restore_story_look_outcome("applied", true, false, false, 0),
        "pair_mismatch"
    );
    assert_eq!(
        restore_story_look_outcome("applied", true, true, true, 0),
        "applied"
    );
    assert_eq!(
        restore_story_look_outcome("applied", true, true, true, 0xA3EE_DA33),
        "perschar_clear_failed"
    );
}

#[test]
fn restore_story_id_zero_allows_stale_immediate_readback_but_nonzero_requires_match() {
    // id 0: stale immediate getter value is accepted after SET 0 was called,
    // while a missing SET still reports set_failed.
    assert_eq!(restore_story_readback_reject(0, true, 0x1299_8F59), None);
    assert_eq!(restore_story_readback_reject(0, true, 0), None);
    assert_eq!(restore_story_readback_reject(0, false, 0), Some("set_failed"));
    assert_eq!(restore_story_readback_reject(0, false, 0x1299_8F59), Some("set_failed"));
    // Nonzero restore targets still require the immediate readback to match.
    assert_eq!(restore_story_readback_reject(0x1234_ABCD, true, 0x1234_ABCD), None);
    assert_eq!(
        restore_story_readback_reject(0x1234_ABCD, true, 0x1299_8F59),
        Some("readback_mismatch")
    );
    assert_eq!(restore_story_readback_reject(0x1234_ABCD, false, 0x1234_ABCD), Some("set_failed"));
    // Pending re-issue of SET 0 only while stale and bounded.
    assert!(!restore_story_reissue_set(1, 0, 0x1299_8F59));
    assert!(restore_story_reissue_set(2, 0, 0x1299_8F59));
    assert!(restore_story_reissue_set(14, 2, 0x1299_8F59));
    assert!(!restore_story_reissue_set(2, 3, 0x1299_8F59));
    assert!(!restore_story_reissue_set(2, 0, 0));
}

#[test]
fn ordinary_outfits_clear_prior_override_and_never_write_nonzero_perschar() {
    let outfit = 0xA3EE_DA33u32;
    let held = 0x1299_8F59u32;
    // Ordinary whole-outfit selection with no held override writes nothing.
    assert_eq!(
        outfit_perschar_plan("set", ClothingType::Outfits, outfit, 0),
        PerscharPlan::None
    );
    assert_eq!(
        outfit_perschar_plan("random", ClothingType::Outfits, outfit, 0),
        PerscharPlan::None
    );
    // A mission/story held override already present is cleared, not replaced.
    assert_eq!(
        outfit_perschar_plan("set", ClothingType::Outfits, outfit, held),
        PerscharPlan::Clear(held)
    );
    assert_eq!(
        outfit_perschar_plan("random", ClothingType::Outfits, outfit, held),
        PerscharPlan::Clear(held)
    );
    // Restore Story Outfit keeps its explicit SET path for nonzero baselines.
    assert_eq!(
        outfit_perschar_plan("restore_story", ClothingType::Outfits, held, 0),
        PerscharPlan::Set(held)
    );
    assert_eq!(
        outfit_perschar_plan("restore_story", ClothingType::Outfits, 0, outfit),
        PerscharPlan::Clear(outfit)
    );
    // Non-outfit pieces and removals never touch the held override.
    assert_eq!(
        outfit_perschar_plan("set", ClothingType::Hats, outfit, held),
        PerscharPlan::None
    );
    assert_eq!(
        outfit_perschar_plan("remove", ClothingType::Outfits, outfit, held),
        PerscharPlan::None
    );
    assert_eq!(
        outfit_perschar_plan("set", ClothingType::Outfits, outfit, outfit),
        PerscharPlan::Clear(outfit)
    );
}

#[test]
fn hat_readback_reports_hat_kit_or_dash() {
    let hat = clothing_data::LUCIA_HATS[0].id;
    let top = clothing_data::LUCIA_TOPS[0].id;
    assert_eq!(hat_readback(&[]), "-");
    assert_eq!(hat_readback(&[top]), "-");
    assert_eq!(hat_readback(&[top, hat]), format!("{hat:08X}"));
    assert_eq!(
        hat_readback(&[hat, clothing_data::LUCIA_HATS[1].id]),
        format!("{hat:08X}|{:08X}", clothing_data::LUCIA_HATS[1].id)
    );
}

#[test]
fn outfit_clear_removes_previous_outfit_and_single_edits_but_keeps_base() {
    let top = clothing_data::LUCIA_TOPS.iter().find(|i| i.sub == "Hoodies").unwrap().id;
    let bottom = clothing_data::LUCIA_BOTTOMS.iter().find(|i| i.sub == "Jeans").unwrap().id;
    let hat = clothing_data::LUCIA_HATS[0].id;
    let shoes = clothing_data::LUCIA_SHOES[0].id;
    let variant = 0xC102_D402u32; // variant target kit id from kit_plans (Tank Top)
    let base_a = 0x0BAD_F00Du64;
    let base_b = 0x00C0_FFEEu64;
    let seat = 0x44E2_1C90u64;
    let mut kits = [
        base_a | (0x1111_1111u64 << 32),
        top as u64 | (seat << 32),
        bottom as u64 | (seat << 32),
        hat as u64,
        base_b,
        shoes as u64,
        variant as u64,
    ];
    let mut obj = [0usize; 16];
    obj[9] = kits.len() << 32;
    obj[10] = kits.as_mut_ptr() as usize;
    let addr = obj.as_mut_ptr() as usize;
    unsafe {
        let removed = clear_outfit_kits(addr);
        assert_eq!(removed, vec![
            top as u64 | (seat << 32),
            bottom as u64 | (seat << 32),
            hat as u64,
            shoes as u64,
            variant as u64,
        ]);
        assert_eq!(&read_worn_kits(addr).unwrap()[..2], &[base_a as u32, base_b as u32]);
        let removed_ids: Vec<u32> = removed.iter().map(|&pair| pair as u32).collect();
        let slots = cleared_slots_summary(&removed_ids);
        for name in ["top", "bottom", "shoes", "hat"] {
            assert!(slots.contains(name), "{slots}");
        }
        // Identity base pairs survive and a second clear is a no-op.
        assert!(clear_outfit_kits(addr).is_empty());
        assert_eq!(&read_worn_kits(addr).unwrap()[..2], &[base_a as u32, base_b as u32]);
    }
}

#[test]
fn outfit_switch_clears_before_apply_and_reads_back_new_pieces_per_slot() {
    let base = 0x0BAD_F00Du64;
    let old_top = clothing_data::LUCIA_TOPS.iter().find(|i| i.sub == "Hoodies").unwrap().id;
    let old_bottom = clothing_data::LUCIA_BOTTOMS.iter().find(|i| i.sub == "Jeans").unwrap().id;
    let old_shoes = clothing_data::LUCIA_SHOES[0].id;
    let new_top = clothing_data::LUCIA_TOPS.iter().find(|i| i.sub == "T-Shirts").unwrap().id;
    let new_bottom = clothing_data::LUCIA_BOTTOMS.iter().find(|i| i.sub == "Shorts").unwrap().id;
    let mut kits = [
        base,
        old_top as u64 | (0x44E2_1C90u64 << 32),
        old_bottom as u64 | (0x44E2_1C90u64 << 32),
        old_shoes as u64,
        0,
        0,
        0,
        0,
    ];
    let mut obj = [0usize; 16];
    obj[9] = 4usize << 32;
    obj[10] = kits.as_mut_ptr() as usize;
    let addr = obj.as_mut_ptr() as usize;
    let storage = kits.as_mut_ptr();
    let obj_ptr = obj.as_mut_ptr();
    unsafe {
        // The apply closure runs after the clear: only the base body pair may
        // remain, then it simulates the new outfit appending its two pieces.
        let (cleared, applied) = clear_outfit_kits_then(addr, || {
            let worn = read_worn_kits(addr).unwrap();
            assert_eq!(&worn[..1], &[base as u32]);
            assert!(worn[1..4].iter().all(|&id| id == 0));
            storage.add(1).write(new_top as u64 | (0x44E2_1C90u64 << 32));
            storage.add(2).write(new_bottom as u64 | (0x44E2_1C90u64 << 32));
            *obj_ptr.add(9) = 3usize << 32;
            true
        });
        assert!(applied);
        let cleared_ids: Vec<u32> = cleared.iter().map(|&pair| pair as u32).collect();
        assert_eq!(cleared_ids, vec![old_top, old_bottom, old_shoes]);
        let worn = read_worn_kits(addr).unwrap();
        let worn_ids: Vec<u32> = worn.iter().copied().filter(|&id| id != 0).collect();
        assert_eq!(worn_ids, vec![base as u32, new_top, new_bottom]);
        let slots = cleared_slots_summary(&cleared_ids);
        assert_eq!(slots, "[top,bottom,shoes]");
        let readback = outfit_slot_readback(&worn_ids);
        assert!(readback.contains(&format!("top={new_top:08X}")), "{readback}");
        assert!(readback.contains(&format!("bottom={new_bottom:08X}")), "{readback}");
        assert!(readback.contains("shoes=-"), "{readback}");
        assert!(readback.contains("hat=-"), "{readback}");
        for old in [old_top, old_bottom, old_shoes] {
            assert!(!readback.contains(&format!("{old:08X}")), "{readback}");
        }
    }
}

unsafe fn read_worn_kits(obj: usize) -> Option<[u32; 255]> {
    if !plausible_ptr(obj) { return None; }
    let count = safe_read::<u32>(obj + 0x4c)? as usize;
    if count > 255 { return None; }
    let mut ids = [0; 255];
    if count > 0 {
        let pairs = safe_read::<usize>(obj + 0x50).filter(|&v| plausible_ptr(v))?;
        let mut raw = [0u8; 255 * 8];
        if !safe_read_bytes(pairs, &mut raw[..count * 8]) {
            return None;
        }
        for (i, chunk) in raw[..count * 8].chunks_exact(8).enumerate() {
            ids[i] = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
    }
    Some(ids)
}

unsafe fn equipped_kit(obj: usize, target: u32) -> Option<u32> {
    if !plausible_ptr(obj) { return None; }
    let count = safe_read::<u32>(obj + 0x4c)?.min(255) as usize;
    if count == 0 { return None; }
    let pairs = safe_read::<usize>(obj + 0x50).filter(|&v| plausible_ptr(v))?;
    let mut raw = [0u8; 255 * 8];
    if !safe_read_bytes(pairs, &mut raw[..count * 8]) {
        return None;
    }
    raw[..count * 8].chunks_exact(8).find_map(|chunk| {
        let id = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        (id == target).then_some(id)
    })
}

pub(super) unsafe fn worn_pairs(obj: usize) -> Option<Vec<u64>> {
    if !plausible_ptr(obj) {
        return None;
    }
    let count = safe_read::<u32>(obj + 0x4c)? as usize;
    if count == 0 || count > 255 {
        return None;
    }
    let ptr = safe_read::<usize>(obj + 0x50).filter(|&p| plausible_ptr(p))?;
    let mut raw = [0u8; 255 * 8];
    if !safe_read_bytes(ptr, &mut raw[..count * 8]) {
        return None;
    }
    Some(
        raw[..count * 8]
            .chunks_exact(8)
            .map(|c| u64::from_le_bytes(c.try_into().unwrap()))
            .collect(),
    )
}

pub(super) unsafe fn equipped_kit_state(obj: usize, target: u32) -> Option<u32> {
    if !plausible_ptr(obj) {
        return None;
    }
    let count = safe_read::<u32>(obj + 0x4c)?.min(255) as usize;
    if count == 0 {
        return None;
    }
    let pairs = safe_read::<usize>(obj + 0x50).filter(|&v| plausible_ptr(v))?;
    let mut raw = [0u8; 255 * 8];
    if !safe_read_bytes(pairs, &mut raw[..count * 8]) {
        return None;
    }
    raw[..count * 8].chunks_exact(8).find_map(|chunk| {
        let pair = u64::from_le_bytes(chunk.try_into().unwrap());
        ((pair as u32) == target).then_some((pair >> 32) as u32)
    })
}

// The live kit list is an append-only vector at h_obj+0x4c/+0x50 (0x1D8E120
// adds a pair or updates its state, but never drops an old style in the same
// slot). Collect the removed raw pairs while replacing worn kits of one
// category so the list stays bounded and the new item overrides the old one
// cleanly. None means the list could not be read safely.
pub(super) unsafe fn take_kits(obj: usize, mut matches: impl FnMut(u32) -> bool) -> Option<Vec<u64>> {
    take_kits_pairs(obj, |pair| matches(pair as u32))
}

// Pair-aware variant of `take_kits` for exact id|wear matching.
unsafe fn take_kits_pairs(obj: usize, mut matches: impl FnMut(u64) -> bool) -> Option<Vec<u64>> {
    if !plausible_ptr(obj) {
        return None;
    }
    let count = safe_read::<u32>(obj + 0x4c)? as usize;
    if count > 255 {
        return None;
    }
    if count == 0 {
        return Some(Vec::new());
    }
    let pairs = safe_read::<usize>(obj + 0x50).filter(|&v| plausible_ptr(v))?;
    // Read the complete list before modifying it so failed reads leave it intact.
    let mut original = [0u64; 255];
    for (i, pair) in original[..count].iter_mut().enumerate() {
        *pair = safe_read::<u64>(pairs.wrapping_add(i * 8))?;
    }
    let mut kept = 0usize;
    let mut removed = Vec::new();
    for (i, &pair) in original[..count].iter().enumerate() {
        if matches(pair) {
            removed.push(pair);
            continue;
        }
        if kept != i {
            std::ptr::write_unaligned(pairs.wrapping_add(kept * 8) as *mut u64, pair);
        }
        kept += 1;
    }
    if !removed.is_empty() {
        std::ptr::write_unaligned(obj.wrapping_add(0x4c) as *mut u32, kept as u32);
        for i in kept..count {
            std::ptr::write_unaligned(pairs.wrapping_add(i * 8) as *mut u64, 0u64);
        }
    }
    Some(removed)
}

unsafe fn remove_kits(obj: usize, matches: impl FnMut(u32) -> bool) -> usize {
    take_kits(obj, matches).map_or(0, |removed| removed.len())
}

/// Remove every catalog garment pair from the live outfit-state handle:
/// pieces of the previous outfit plus any single-slot wardrobe overrides.
/// Unknown/base body pairs stay in place. Returns the removed raw pairs in
/// their original order so a failed apply can put them back.
unsafe fn clear_outfit_kits(obj: usize) -> Vec<u64> {
    take_kits(obj, kit_is_garment).unwrap_or_default()
}

pub(super) unsafe fn outfit_refs_count(obj: usize) -> Option<u32> {
    if !plausible_ptr(obj) {
        return None;
    }
    let count = safe_read::<u32>(obj.wrapping_add(0x6c))?;
    (count <= 255).then_some(count)
}

pub(super) unsafe fn set_outfit_refs_count(obj: usize, count: u32) {
    if !plausible_ptr(obj) || count > 255 {
        return;
    }
    std::ptr::write_unaligned(obj.wrapping_add(0x6c) as *mut u32, count);
}

/// Drop the old outfit-reference list (+0x68 cap, +0x6c count, +0x70 ptr):
/// NAT_OUTFIT_APPLY replaces it for model-table outfits, while the global
/// fallback only adds kits, so a stale old reference must not survive.
pub(super) unsafe fn clear_outfit_refs(obj: usize) {
    if outfit_refs_count(obj).is_some() {
        set_outfit_refs_count(obj, 0);
    }
}

/// Whole-outfit order: clear all previous garment slots and out-of-date
/// outfit refs first, then run the outfit apply on the cleaned handle.
unsafe fn clear_outfit_kits_then<R>(obj: usize, apply: impl FnOnce() -> R) -> (Vec<u64>, R) {
    let cleared = clear_outfit_kits(obj);
    clear_outfit_refs(obj);
    let result = apply();
    (cleared, result)
}

/// Best-effort rollback when the apply native rejects the new outfit.
pub(super) unsafe fn restore_outfit_pairs(handle: u32, obj: usize, pairs: &[u64]) -> Vec<u32> {
    let mut restored = Vec::new();
    if handle == 0 || !plausible_ptr(obj) {
        return restored;
    }
    for &pair in pairs {
        let id = pair as u32;
        let want = (pair >> 32) as u32;
        if equipped_kit_state(obj, id) == Some(want) {
            continue;
        }
        let ok = call_native(NAT_EQUIP_KIT, &[handle as u64, pair]).is_some()
            && equipped_kit_state(obj, id) == Some(want);
        if ok {
            restored.push(id);
        }
    }
    restored
}

#[derive(Default)]
struct ExactBaselineRestore {
    cleared: Vec<u32>,
    restored: Vec<u32>,
    rolled_back: Vec<u32>,
    extras_removed: Vec<u32>,
    exact: bool,
}

/// Rebuild the live outfit handle to exactly the captured baseline list:
/// keep the longest already-correct leading baseline prefix untouched, remove
/// every non-baseline extra/unknown pair (including non-catalog outfit pieces
/// that `clear_outfit_kits` leaves alone), clear stale outfit refs, then equip
/// the remaining baseline suffix in order with their original wear states.
/// On any mismatch roll the full previous pair list back.
unsafe fn restore_baseline_pairs_exact(
    handle: u32,
    obj: usize,
    baseline: &[u64],
) -> ExactBaselineRestore {
    let mut out = ExactBaselineRestore::default();
    if handle == 0 || !plausible_ptr(obj) || baseline.is_empty() {
        return out;
    }
    let Some(old_pairs) = worn_pairs(obj) else {
        return out;
    };
    let old_refs = outfit_refs_count(obj);
    let before = story_outfit::pair_diff(&old_pairs, baseline);
    out.extras_removed = before.extras.iter().map(|&pair| pair as u32).collect();
    let keep = story_outfit::restore_keep_prefix(&old_pairs, baseline);
    let keep_pairs = &baseline[..keep];
    let mut kept_once: Vec<u64> = Vec::new();
    let Some(removed) = take_kits_pairs(obj, |pair| {
        if keep_pairs.contains(&pair) && !kept_once.contains(&pair) {
            kept_once.push(pair);
            false
        } else {
            true
        }
    }) else {
        return out;
    };
    out.cleared = removed.iter().map(|&pair| pair as u32).collect();
    clear_outfit_refs(obj);
    out.restored = restore_outfit_pairs(handle, obj, &baseline[keep..]);
    let final_pairs = worn_pairs(obj);
    out.exact = story_outfit::restore_pairs_exact(final_pairs.as_deref(), baseline)
        && outfit_refs_count(obj) == Some(0);
    if !out.exact {
        let _ = take_kits_pairs(obj, |_| true);
        out.rolled_back = restore_outfit_pairs(handle, obj, &old_pairs);
        if let Some(refs) = old_refs {
            set_outfit_refs_count(obj, refs);
        }
    }
    out
}

// Pure sequencer: a successful streaming request settles for a couple of
// ticks before the apply native runs; without a request apply runs at once.
pub fn outfit_request_settled(waited: u8, req_ok: bool) -> bool {
    !req_ok || waited >= OUTFIT_REQUEST_SETTLE_TICKS
}

// Decide whether to issue the handle apply this tick (first time, or after the
// request settle window). Successfully applied actions are never re-applied.
pub fn outfit_should_apply(waited: u8, req_ok: bool, applied: bool) -> bool {
    !applied && outfit_request_settled(waited, req_ok)
}

// Retry the apply only when the first apply native returned false and the
// bounded verify window still allows it.
pub fn outfit_should_retry_apply(waited: u8, applied: bool, apply_ok: bool) -> bool {
    applied && !apply_ok && (waited == 10 || waited == 20)
}

// Retry the outfit-state push at the same bounded checkpoints if the state
// was applied but the push was rejected (never after a successful push).
pub fn outfit_should_retry_push(waited: u8, applied: bool, apply_ok: bool, push_ok: bool) -> bool {
    applied && apply_ok && !push_ok && (waited == 10 || waited == 20)
}

// Immediate Restore Story Outfit readback gate. For id 0 the PERSCHAR getter
// can still return the previous mission outfit id in the same tick after
// `_SET_PERSCHAR_OUTFIT(handle, 0)`; that stale value is allowed through so
// the pending apply can clear kits/restore the captured original pairs and
// re-read later. A missing/failed set still reports set_failed, and nonzero
// restore targets still require the immediate readback to match.
pub fn restore_story_readback_reject(
    target_id: u32,
    set_called: bool,
    readback: u32,
) -> Option<&'static str> {
    if !set_called {
        Some("set_failed")
    } else if target_id != 0 && readback != target_id {
        Some("readback_mismatch")
    } else {
        None
    }
}

// Bounded re-issue of `_SET_PERSCHAR_OUTFIT(0)` from the pending tick while
// the getter still returns the stale nonzero mission outfit id.
pub fn restore_story_reissue_set(waited: u8, reissues: u8, readback_after: u32) -> bool {
    readback_after != 0 && reissues < 3 && matches!(waited, 2 | 6 | 14)
}

// Keep an id-0 restore pending until the PERSCHAR override readback clears or
// the bounded reissue budget is exhausted, so a persistent nonzero override is
// surfaced instead of hidden by an early ok=true.
pub fn restore_story_perschar_pending(perschar_after: u32, reissues: u8) -> bool {
    perschar_after != 0 && reissues < 3
}

// Explicit outcome for Restore Story Outfit id 0. Pair/ref/push failures are
// `pair_mismatch`; an exact restored look whose PERSCHAR override stays
// nonzero after the bounded clear attempts is `perschar_clear_failed`.
pub fn restore_story_outcome<'a>(
    result: &'a str,
    id0_restore: bool,
    pair_push_ok: bool,
    perschar_after: u32,
) -> &'a str {
    restore_story_look_outcome(result, id0_restore, pair_push_ok, true, perschar_after)
}

/// Same outcome ladder with the visible-look verification: a restored handle
/// whose pushed MetaPed components do not match the captured original look is
/// reported as `visible_mismatch`, never as success.
pub fn restore_story_look_outcome<'a>(
    result: &'a str,
    id0_restore: bool,
    pair_push_ok: bool,
    visible_ok: bool,
    perschar_after: u32,
) -> &'a str {
    if id0_restore && result == "applied" {
        if !pair_push_ok {
            "pair_mismatch"
        } else if !visible_ok {
            "visible_mismatch"
        } else if perschar_after != 0 {
            "perschar_clear_failed"
        } else {
            "applied"
        }
    } else {
        result
    }
}

/// What a whole-outfit action should do to the persistent-character
/// held/story outfit override before touching the live handle.
///
/// Ordinary ModMenu whole-outfit picks (set/random) must NOT write the outfit
/// id into this override: the game treats a nonzero PERSCHAR outfit as an
/// active mission/story held outfit that wins over the wardrobe and gets
/// re-dressed over normal wardrobe edits (Kerosene clears it the same way).
/// A previously held override is cleared only when one is present; restore
/// story keeps its explicit write path.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PerscharPlan {
    None,
    Clear(u32),
    Set(u32),
}

pub fn outfit_perschar_plan(
    action: &str,
    kind: ClothingType,
    target_id: u32,
    current_before: u32,
) -> PerscharPlan {
    if kind != ClothingType::Outfits || action == "remove" || action == "external" {
        return PerscharPlan::None;
    }
    match action {
        "restore_story" if target_id == 0 && current_before != 0 => {
            PerscharPlan::Clear(current_before)
        }
        "restore_story" => PerscharPlan::Set(target_id),
        "set" | "random" if current_before != 0 => PerscharPlan::Clear(current_before),
        "set" | "random" => PerscharPlan::None,
        _ => PerscharPlan::None,
    }
}

/// Clear the PERSCHAR held outfit override when it equals `current`.
/// Primary path uses `_CLEAR_PERSCHAR_OUTFIT(handle, current)`, which writes 0
/// to the held-outfit field only on a match and propagates to child objects.
/// Falls back to the legacy SET 0 when the clear native is unavailable or the
/// readback still shows a nonzero held outfit. Returns
/// `(clear_called, set_called, readback)`.
pub(super) unsafe fn clear_perschar_override(handle: u32, current: u32) -> (bool, bool, u32) {
    if handle == 0 || current == 0 {
        return (false, false, current);
    }
    let mut clear_called = false;
    let mut set_called = false;
    if CAP_PERSCHAR_CLEAR.load(Ordering::Acquire) {
        clear_called =
            call_native(NAT_CLEAR_PERSCHAR_OUTFIT, &[handle as u64, current as u64]).is_some();
    }
    let mut readback = perschar_outfit_readback(handle);
    if readback != 0 && readback != current && CAP_PERSCHAR_CLEAR.load(Ordering::Acquire) {
        // The override changed between the snapshot and this action: clear
        // the value actually held now (the native matches exact id).
        clear_called =
            call_native(NAT_CLEAR_PERSCHAR_OUTFIT, &[handle as u64, readback as u64]).is_some()
                || clear_called;
        readback = perschar_outfit_readback(handle);
    }
    if readback != 0 {
        // Keep the old SET 0 attempt as a fallback for builds/table states
        // where only SET is registered or the clear matched another value.
        set_called = call_native(NAT_SET_PERSCHAR_OUTFIT, &[handle as u64, 0]).is_some();
        readback = perschar_outfit_readback(handle);
    }
    (clear_called, set_called, readback)
}
unsafe fn perschar_outfit_readback(handle: u32) -> u32 {
    call_native(NAT_GET_PERSCHAR_OUTFIT, &[handle as u64])
        .map(|v| v[0] as u32)
        .unwrap_or(0)
}

// Request the outfit/kit assets through the script streaming native. The
// request id is stored into a stack slot owned by the caller for this call.
unsafe fn outfit_request_assets(target_id: u32, entity_key: u64) -> (bool, u64) {
    let mut request_id: u64 = 0;
    let out_ptr = &mut request_id as *mut u64 as u64;
    let ok = call_native(NAT_OUTFIT_REQUEST, &[target_id as u64, entity_key, out_ptr])
        .map(|v| (v[0] & 0xFF) != 0)
        .unwrap_or(false);
    (ok, request_id)
}

unsafe fn outfit_apply_native(
    handle: u32,
    kind: ClothingType,
    target_id: u32,
    entity_key: u64,
    wear: u32,
) -> Option<bool> {
    if kind == ClothingType::Outfits {
        // Handler 0x3E82870 -> 0x3EB94C0: validates the outfit id against the
        // ped outfit table, records the outfit ref and equips its kit list on
        // the character outfit handle.
        call_native(
            NAT_OUTFIT_APPLY,
            &[handle as u64, target_id as u64, entity_key],
        )
        .map(|v| (v[0] & 0xFF) != 0)
    } else {
        // Handler 0x3E82810 -> 0x3EB9560: equip one kit with a way-of-wearing
        // state. The upper word varies even within one slot.
        let packed = ((wear as u64) << 32) | target_id as u64;
        call_native(NAT_EQUIP_KIT, &[handle as u64, packed])
            .map(|v| (v[0] & 0xFF) != 0)
    }
}

fn outfit_hair_kept(selected: u64, push_ok: bool, hair_pair: u64, result: &str) -> bool {
    selected == 0 || result == "already_worn" || (push_ok && hair_pair == selected)
}

/// For an id-0 Restore Story Outfit pending action, wait until the live ped's
/// MetaPed component list matches the captured original visible look before
/// reporting success (or already_original, which pushed nothing).
unsafe fn restore_visible_ready(p: &OutfitPending) -> bool {
    if !(p.action == "restore_story" && p.target_id == 0) {
        return true;
    }
    if p.already_original || p.restore_visible.is_empty() {
        return true;
    }
    let cur = if p.ped != 0 {
        read_visible_components(p.ped).unwrap_or_default()
    } else {
        Vec::new()
    };
    story_outfit::visible_restore_ok(&cur, &p.restore_visible)
}

unsafe fn outfit_finish(p: &OutfitPending, live_after: u64, result: &str) -> bool {
    let hair_kept = outfit_hair_kept(hair::selected(), p.push_ok, p.hair_pair, result);
    if p.action == "external" {
        crate::log_tagged("player", &format!(
            "Outfit external source={} action=restore_once kit_fp_before=0x{:016X} {} readback_ok={} push_ok={} look_record={} hair_kept={hair_kept} result={result}",
            p.class, p.kit_fp_before, p.name, p.apply_ok, p.push_ok, p.look_record));
        return p.apply_ok && p.push_ok;
    }
    let changed = live_after != p.live_before;
    let after = outfit_state_probe(p.h_obj);
    let restore_pair_scope = p.action == "restore_story" && p.target_id == 0;
    let id0_restore = p.action == "restore_story" && p.target_id == 0;
    let final_pairs = if p.h_obj != 0 { worn_pairs(p.h_obj) } else { None };
    let final_pair_slice = final_pairs.as_deref();
    // Already-original restores did not rebuild the handle, so accept either
    // the merged target list or the untouched legacy baseline pair list.
    let expected_owned: Vec<u64> = if restore_pair_scope && p.already_original {
        let f = final_pair_slice.unwrap_or(&[]);
        if f == p.restore_pairs.as_slice() {
            p.restore_pairs.clone()
        } else if f == p.restore_baseline_pairs.as_slice() {
            p.restore_baseline_pairs.clone()
        } else {
            f.to_vec()
        }
    } else {
        Vec::new()
    };
    let expected_pairs: &[u64] = if restore_pair_scope {
        if p.already_original {
            &expected_owned
        } else {
            &p.restore_pairs
        }
    } else {
        &[]
    };
    let restore_diff = if restore_pair_scope {
        story_outfit::pair_diff(final_pair_slice.unwrap_or(&[]), expected_pairs)
    } else {
        story_outfit::RestoreDiff::default()
    };
    let pair_exact = !restore_pair_scope
        || story_outfit::restore_pairs_exact(final_pair_slice, expected_pairs);
    let missing_ids: Vec<u32> = restore_diff.missing.iter().map(|&pair| pair as u32).collect();
    let extras_remaining: Vec<u32> = restore_diff
        .extras
        .iter()
        .map(|&pair| pair as u32)
        .collect();
    let expected_pair_fp = if restore_pair_scope {
        story_outfit::pair_fp(expected_pairs)
    } else {
        0
    };
    let final_pair_fp = if restore_pair_scope {
        story_outfit::pair_fp(final_pair_slice.unwrap_or(&[]))
    } else {
        0
    };
    let log_visible_scope =
        restore_pair_scope || p.clean_reset == "base" || p.clean_reset == "fallback";
    let current_visible = if log_visible_scope && p.ped != 0 {
        read_visible_components(p.ped).unwrap_or_default()
    } else {
        Vec::new()
    };
    let visible_diff = if restore_pair_scope && !p.restore_visible.is_empty() {
        story_outfit::visible_diff(&current_visible, &p.restore_visible)
    } else {
        story_outfit::RestoreDiff::default()
    };
    let visible_ok =
        !restore_pair_scope || story_outfit::visible_restore_ok(&current_visible, &p.restore_visible);
    let visible_missing_ids: Vec<u32> = visible_diff.missing.iter().map(|&v| v as u32).collect();
    let visible_extra_ids: Vec<u32> = visible_diff.extras.iter().map(|&v| v as u32).collect();
    let visible_fp_expected = if restore_pair_scope {
        story_outfit::visible_fp(&p.restore_visible)
    } else {
        0
    };
    let visible_fp_current = if log_visible_scope {
        story_outfit::visible_fp(&current_visible)
    } else {
        0
    };
    let perschar_after = if p.action == "restore_story" && p.key_ok && p.handle != 0 {
        perschar_outfit_readback(p.handle)
    } else {
        p.perschar_after
    };
    let pair_ok_only = !restore_pair_scope
        || story_outfit::exact_restore_ok(
            final_pair_slice,
            expected_pairs,
            u32::from(after.refs),
            p.push_ok,
            0,
        );
    let look_ok = pair_ok_only && visible_ok;
    let restore_ok = p.action != "restore_story"
        || if p.target_id == 0 {
            look_ok && perschar_after == 0
        } else {
            p.readback == p.target_id
        };
    // Id 0 restore succeeds only with exact captured pairs, matching visible
    // MetaPed components, cleared refs, PERSCHAR cleared back to 0, and an
    // accepted live push. A persistent stale nonzero override, pair mismatch
    // or wrong visible look is reported as an explicit failure.
    let outcome =
        restore_story_look_outcome(result, id0_restore, pair_ok_only, visible_ok, perschar_after);
    let clear_failed = p.perschar_op == "clear" && !p.clear_ok;
    let ok = match result {
        "applied" if id0_restore => look_ok && perschar_after == 0,
        "applied" => changed && restore_ok,
        "already_worn" => true,
        _ => false,
    } && !clear_failed;
    let mut worn_ids = Vec::new();
    if p.h_obj != 0 {
        let worn = read_worn_kits(p.h_obj);
        if let Some(ids) = &worn {
            worn_ids.extend(ids.iter().copied().filter(|&id| id != 0));
        }
        let mut snap = crate::core::perf::lock_timed(&OUTFIT_SNAP);
        if snap.char_hash == p.char_hash && snap.worn != worn {
            snap.worn = worn;
            drop(snap);
            bump_outfit_snap_rev();
        }
    }
    let cleared_slots = cleared_slots_summary(&p.cleared);
    let slot_readback = outfit_slot_readback(&worn_ids);
    bump_outfit_action_rev();
    crate::log_tagged(
        "player",
        &format!(
            "Outfit action={} kind={} char={} id=0x{:08X} name=\"{}\" base=0x{:08X} current_before=0x{:08X} path={} key=0x{:08X} Q=0x{:X} key_ok={} perschar_op={} set_called={} clear_called={} clear_ok={} readback=0x{:08X} perschar_after=0x{:08X} outfit_handle=0x{:04X} h_obj=0x{:X} entity_key=0x{:X} key_src={} handle_ok={} req_ok={} req_id=0x{:X} applied={} apply_ok={} refresh={} load_handle=0x{:X} load_ready={} push_flags=0x{:02X}->0x{:02X} app_entries={}->{} kits_before={} kits_after={} kit_fp_before=0x{:016X} kit_fp_after=0x{:016X} refs_before={} refs_after={} refs_cleared={} clean_reset={} clean_base_pairs={} clean_exact={} clean_restored={:08X?} look_record={} layer_cleanup={} layer_before={} layer_after={} layer_removed={} layer_fp=0x{:016X} load_refs={} push_key=0x{:08X}/0x{:08X}/0x{:08X} push_ref={} live_before=0x{:016X} live_after=0x{:016X} live_changed={} waited_ticks={} retries={} class={} slot={} equip_id=0x{:08X} wear=0x{:08X} companions=[] conflicts_removed={:08X?} restored={:08X?} requeued={:08X?} cleared_slots={} cleared_kits={:08X?} rolled_back={:08X?} extras_removed={:08X?} extras_remaining={:08X?} expected_pairs={} final_pairs={} missing={:08X?} pair_exact={} pair_fp_expected=0x{:016X} final_pair_fp=0x{:016X} already_original={} restore_target_pairs={} visible_expected={} visible_current={} visible_exact={} visible_missing={:08X?} visible_extra={:08X?} visible_fp_expected=0x{:016X} visible_fp=0x{:016X} slot_readback={} hat_after={} story_saved=0x{:08X} hair_kept={hair_kept} result={outcome} ok={ok}",
            p.action,
            p.kind,
            outfit_char_name(p.char_hash),
            p.menu_id,
            p.name.replace('"', "'"),
            p.base,
            p.current_before,
            p.path,
            p.handle,
            p.perschar,
            p.key_ok,
            p.perschar_op,
            p.set_called,
            p.clear_called,
            p.clear_ok,
            p.readback,
            perschar_after,
            p.outfit_handle,
            p.h_obj,
            p.entity_key,
            p.key_src,
            p.outfit_handle != 0,
            p.req_ok,
            p.req_id,
            p.applied,
            p.apply_ok,
            if p.push_ok { "ok" } else { "err" },
            p.load_handle.as_ref().map_or(0xffff, |h| h.0),
            p.load_ready,
            p.push_flags_before,
            p.push_flags_after,
            p.app_entries_before,
            outfit_appearance_entries(p.ped),
            p.kits_before,
            after.kits,
            p.kit_fp_before,
            after.kit_fp,
            p.refs_before,
            after.refs,
            p.refs_cleared,
            p.clean_reset,
            p.clean_base_pairs,
            p.clean_exact,
            p.clean_restored,
            p.look_record,
            p.cleanup_layer,
            p.layer_before,
            p.layer_after,
            p.layer_removed,
            p.layer_fp,
            p.load_refs,
            p.push_key0,
            p.push_key1,
            p.push_key2,
            (p.push_key2 & 0x0F) == 4,
            p.live_before,
            live_after,
            changed,
            p.waited,
            p.retries,
            p.class,
            kit_slot_names(p.slot),
            p.target_id,
            p.wear,
            p.conflicts,
            p.restored,
            p.requeued,
            cleared_slots,
            p.cleared,
            p.rolled_back,
            p.extras_removed,
            extras_remaining,
            restore_diff.expected,
            restore_diff.actual,
            missing_ids,
            pair_exact,
            expected_pair_fp,
            final_pair_fp,
            p.already_original,
            p.restore_pairs.len(),
            p.restore_visible.len(),
            current_visible.len(),
            visible_ok,
            visible_missing_ids,
            visible_extra_ids,
            visible_fp_expected,
            visible_fp_current,
            slot_readback,
            hat_readback(&worn_ids),
            p.story_saved,
        ),
    );
    ok
}

unsafe fn outfit_apply(me: [u64; 2], base: usize, cmd: OutfitCommand) {
    let snap = refresh_outfit_snapshot(me, base);
    let n = (snap.count as usize).min(MAX_OUTFITS);
    // Validate/refresh the original look from the live in-game character
    // before any menu-induced clothing/outfit change.
    let _ = capture_story_baseline(&snap, base, None, true);
    let (action, kind, target_id) = match cmd {
        OutfitCommand::Random => {
            if !snap.valid || n == 0 {
                crate::log_tagged(
                    "player",
                    &format!(
                        "Outfit action=failed path=_3E3C457F9E0D201B+_SET_PERSCHAR_OUTFIT reason=no_outfit_list char={} valid={} count={} key=0x{:08X} Q=0x{:X} ok=false",
                        outfit_char_name(snap.char_hash),
                        snap.valid,
                        snap.count,
                        snap.handle,
                        snap.perschar
                    ),
                );
                log_outfit_snapshot(&snap);
                bump_outfit_action_rev();
                return;
            }
            let current = snap.ids[..n].iter().position(|&id| id == snap.current_id);
            let seed = GetTickCount64()
                ^ (TICK_COUNT.load(Ordering::Relaxed) as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            let idx = pick_random_index(n, seed, current);
            ("random", ClothingType::Outfits, snap.ids[idx])
        }
        OutfitCommand::RestoreStory { char_hash, id } => {
            let baseline = story_outfit::baseline(char_hash);
            let key_ok = snap.handle != 0 && snap.perschar != 0;
            let valid = baseline
                .as_ref()
                .is_some_and(|b| b.id == id && story_outfit::restore_plan(b).is_some());
            if snap.char_hash != char_hash || !valid || !key_ok {
                let reason = if snap.char_hash != char_hash {
                    "character_changed"
                } else if baseline.as_ref().is_none_or(|b| b.id != id) {
                    "story_outfit_changed"
                } else if !key_ok {
                    "no_perschar_key"
                } else {
                    "bad_target"
                };
                let saved = baseline.as_ref().map_or(0, |b| b.id);
                crate::log_tagged(
                    "player",
                    &format!(
                        "Outfit action=restore_story char={} kind={} id=0x{id:08X} path=validate result=skipped reason={reason} saved=0x{saved:08X} current_char={} key_ok={} ok=false",
                        outfit_char_name(char_hash),
                        ClothingType::Outfits.label(),
                        outfit_char_name(snap.char_hash),
                        key_ok
                    ),
                );
                log_outfit_snapshot(&snap);
                bump_outfit_action_rev();
                return;
            }
            ("restore_story", ClothingType::Outfits, id)
        }
        OutfitCommand::Set { char_hash, kind, id, remove } => {
            let valid_target = if kind == ClothingType::Outfits {
                snap.valid && n > 0 && snap.ids[..n].contains(&id)
            } else {
                matches!(snap.char_hash, CHAR_HASH_JASON | CHAR_HASH_LUCIA)
                    && clothing_items(snap.char_hash, kind)
                        .iter()
                        .any(|e| e.id == id)
            };
            if snap.char_hash != char_hash || !valid_target {
                crate::log_tagged(
                    "player",
                    &format!(
                        "Outfit action={} char={} kind={} id=0x{id:08X} path=validate result=skipped reason=character_or_list_changed (current_char={} count={}) ok=false",
                        if remove { "remove" } else { "set" },
                        outfit_char_name(char_hash),
                        kind.label(),
                        outfit_char_name(snap.char_hash),
                        n
                    ),
                );
                log_outfit_snapshot(&snap);
                bump_outfit_action_rev();
                return;
            }
            (if remove { "remove" } else { "set" }, kind, id)
        }
    };
    // From here on the menu owns a clothing change this session; never let a
    // later live look overwrite the captured original baseline.
    story_outfit::note_menu_change(snap.char_hash);
    // Remember the game's mission/story outfit override before our first
    // clothing change for this character (zero / our own written id skipped);
    // capture_story_baseline above usually already recorded full pairs.
    let story_saved = if action == "restore_story" {
        0
    } else {
        let _ = story_outfit::capture_before_change(snap.char_hash, snap.current_id);
        story_outfit::baseline(snap.char_hash).map_or(0, |b| b.id)
    };
    let restore_baseline_pairs: Vec<u64> = if action == "restore_story" && target_id == 0 {
        story_outfit::baseline(snap.char_hash)
            .map(|b| b.pairs)
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    // The character outfit handle only holds the managed base look; the
    // user's shop/wardrobe clothes live in the ped's MetaPed components.
    // Restore the full captured ped outfit collection pairs on the handle so
    // the composed push reproduces the real visible look.
    let restore_full_pairs: Vec<u64> = if action == "restore_story" && target_id == 0 {
        story_outfit::full_look(snap.char_hash).unwrap_or_default()
    } else {
        Vec::new()
    };
    let restore_pairs: Vec<u64> = if action == "restore_story" && target_id == 0 {
        story_outfit::merge_restore_pairs(&restore_baseline_pairs, &restore_full_pairs)
    } else {
        Vec::new()
    };
    let restore_visible: Vec<u64> = if action == "restore_story" && target_id == 0 {
        story_outfit::visible_look(snap.char_hash).unwrap_or_default()
    } else {
        Vec::new()
    };
    let name = if action == "restore_story" {
        if target_id == 0 {
            "Original Story Look".to_string()
        } else {
            format!("Story Outfit 0x{target_id:08X}")
        }
    } else {
        clothing_name_for(&snap, kind, target_id)
    };
    let base_id = if kind == ClothingType::Outfits {
        snap.ids[..n]
            .iter()
            .position(|&v| v == target_id)
            .and_then(|i| snap.base_ids.get(i).copied())
            .unwrap_or(0)
    } else {
        0
    };
    let (ped, ped_id) = local_ped(base).unwrap_or((0, 0));
    let model_key = if ped != 0 { outfit_model_key(ped) } else { None };
    let (entity_key, key_src) = match model_key {
        Some(key) => (key, "model_info+0x60"),
        None if ped != 0 => (ped as u64, "raw_ped_fallback"),
        None => (0, "none"),
    };
    let (outfit_handle, h_obj) = if ped != 0 {
        outfit_state_handle(ped).unwrap_or((0, 0))
    } else {
        (0, 0)
    };
    let menu_id = target_id;
    let (class, mut target_id, wear) = if kind == ClothingType::Outfits {
        ("outfit", menu_id, 0)
    } else {
        kit_plans::plan(snap.char_hash, menu_id)
    };
    // A previous build or the game can still be wearing the literal menu ID.
    if action == "remove" && equipped_kit(h_obj, menu_id).is_some() {
        target_id = menu_id;
    }
    let state_before = outfit_state_probe(h_obj);
    let live_before = live_component_fingerprint(base);
    let app_entries_before = outfit_appearance_entries(ped);
    let already_original = if action == "restore_story" && target_id == 0 && ped != 0 {
        let current_visible = read_visible_components(ped);
        let current_pairs = worn_pairs(h_obj).unwrap_or_default();
        story_outfit::restore_already_original(
            current_visible.as_deref(),
            &restore_visible,
            &current_pairs,
            &restore_baseline_pairs,
        )
    } else {
        false
    };
    let key_ok = snap.handle != 0 && snap.perschar != 0;
    let whole = kind == ClothingType::Outfits;
    if whole { outfit_watch::clear(); }
    let perschar_plan = if whole && key_ok {
        outfit_perschar_plan(action, kind, target_id, snap.current_id)
    } else {
        PerscharPlan::None
    };
    let mut perschar_op: &'static str = "none";
    let mut set_called = false;
    let mut clear_called = false;
    let mut readback = 0u32;
    if whole && key_ok {
        match perschar_plan {
            PerscharPlan::Set(id) => {
                perschar_op = "set";
                set_called = call_native(
                    NAT_SET_PERSCHAR_OUTFIT,
                    &[snap.handle as u64, id as u64],
                )
                .is_some();
                readback = perschar_outfit_readback(snap.handle);
            }
            PerscharPlan::Clear(cur) => {
                perschar_op = "clear";
                let (cc, sc, rb) = clear_perschar_override(snap.handle, cur);
                clear_called = cc;
                set_called = sc;
                readback = rb;
            }
            PerscharPlan::None => {
                // Ordinary whole outfits never write a nonzero held override.
                // Read the getter once for the log; no clear call is needed
                // when the override is already zero.
                if matches!(action, "set" | "random") && whole {
                    perschar_op = "clear";
                }
                readback = perschar_outfit_readback(snap.handle);
            }
        }
    }
    let clear_ok = perschar_op == "clear" && readback == 0;
    if whole && key_ok && perschar_op == "set" && set_called && readback == target_id {
        story_outfit::note_written(snap.char_hash, target_id);
    }
    let path = if action == "remove" {
        "remove_kit+_2773C10+_19E4E60"
    } else if action == "restore_story" && target_id == 0 {
        "_SET_PERSCHAR_OUTFIT(0)+clear_outfit_kits+restore_original_pairs+_19E4E60"
    } else if action == "restore_story" {
        "_3E3C457F9E0D201B+_SET_PERSCHAR_OUTFIT+_2773C10+_19E4E60"
    } else if whole {
        "_3E3C457F9E0D201B+_CLEAR_PERSCHAR_OUTFIT+clear_outfit_refs+_2773C10+_19E4E60"
    } else {
        "_702229C7017811F7+_2773C10+_19E4E60"
    };
    let handle_ok = outfit_handle != 0 && h_obj != 0;
    let restore_original = action == "restore_story" && target_id == 0;
    let (req_ok, req_id) = if handle_ok && action != "remove" && !restore_original {
        outfit_request_assets(target_id, entity_key)
    } else {
        (false, 0)
    };
    let cleanup_layer = outfit_push_cleans_layer(kind.label(), action);
    let mut pending = OutfitPending {
        menu_id,
        class,
        slot: if kind == ClothingType::Outfits { 0 } else { clothing_data::kit_slots(target_id) },
        wear,
        conflicts: Vec::new(),
        restored: Vec::new(),
        requeued: Vec::new(),
        removed: Vec::new(),
        cleared: Vec::new(),
        rolled_back: Vec::new(),
        story_saved,
        ped_id,
        ped,
        live_before,
        waited: 0,
        action,
        kind: kind.label(),
        name,
        char_hash: snap.char_hash,
        target_id,
        current_before: snap.current_id,
        handle: snap.handle,
        perschar: snap.perschar,
        base: base_id,
        key_ok,
        set_called,
        clear_called,
        clear_ok,
        perschar_op,
        readback,
        perschar_after: readback,
        refs_cleared: false,
        clean_reset: "none",
        clean_base_pairs: 0,
        clean_exact: false,
        clean_restored: Vec::new(),
        look_record: "none",
        cleanup_layer,
        layer_before: 0,
        layer_after: 0,
        layer_removed: 0,
        layer_fp: 0,
        load_refs: 0,
        push_key0: 0,
        push_key1: 0,
        push_key2: 0,
        perschar_reissues: 0,
        path,
        outfit_handle,
        h_obj,
        req_ok,
        req_id,
        applied: false,
        apply_ok: false,
        load_handle: None,
        load_ready: false,
        push_ok: false,
        hair_pair: 0,
        push_flags_before: 0,
        push_flags_after: 0,
        app_entries_before,
        key_src,
        entity_key,
        kits_before: state_before.kits,
        refs_before: state_before.refs,
        kit_fp_before: state_before.kit_fp,
        retries: 0,
        restore_pairs,
        restore_baseline_pairs,
        restore_visible,
        already_original,
        extras_removed: Vec::new(),
    };
    let already_worn = handle_ok
        && kind != ClothingType::Outfits
        && equipped_kit_state(h_obj, target_id) == Some(wear);
    if action == "restore_story" {
        if let Some(reason) =
            restore_story_readback_reject(target_id, set_called || clear_called, readback)
        {
            outfit_finish(&pending, live_before, reason);
            return;
        }
    }
    if action == "remove" && handle_ok {
        // Remove only this ID, even if the snapshot has since changed.
        pending.applied = true;
        pending.set_called = true;
        pending.apply_ok = remove_kits(h_obj, |id| id == target_id) > 0;
        pending.readback = equipped_kit(h_obj, target_id).unwrap_or(0);
        if !pending.apply_ok || pending.readback != 0 {
            outfit_finish(&pending, live_before, "remove_skipped");
            return;
        }
        outfit_watch::remember(&pending);
        outfit_push_live(base, &mut pending);
    } else if already_worn {
        // 0x1D8E120 returns false for an existing identical {kit,state} pair;
        // report it once instead of burning the verify window.
        outfit_finish(&pending, live_before, "already_worn");
        return;
    }
    if handle_ok && outfit_should_apply(0, req_ok, pending.applied) {
        outfit_apply_and_push(base, &mut pending, kind);
    }
    let live_after = live_component_fingerprint(base);
    let id0_restore = action == "restore_story" && target_id == 0;
    if pending.clean_reset == "failed" {
        outfit_finish(&pending, live_after, "clean_reset_failed");
    } else if !handle_ok {
        outfit_finish(&pending, live_after, "no_outfit_handle");
    } else if pending.push_ok
        && live_after != 0
        && (live_after != live_before || (id0_restore && pending.apply_ok))
        && restore_visible_ready(&pending)
        && !(id0_restore
            && restore_story_perschar_pending(pending.perschar_after, pending.perschar_reissues))
    {
        outfit_finish(&pending, live_after, "applied");
    } else {
        *crate::core::perf::lock_timed(&OUTFIT_PENDING) = Some(pending);
    }
    // Update the UI snapshot without emitting a second line for this action.
    let after = refresh_outfit_snapshot(me, base);
    {
        let mut slot = crate::core::perf::lock_timed(&OUTFIT_SNAP);
        if *slot != after {
            *slot = after;
            drop(slot);
            bump_outfit_snap_rev();
        }
    }
}

unsafe fn outfit_apply_and_push(base: usize, p: &mut OutfitPending, kind: ClothingType) {
    // Snapshot non-conflicting worn pairs (other body slots, e.g. a worn
    // bottom when putting on a hoodie) before the native touches the list.
    let protected: Vec<u64> = if kind != ClothingType::Outfits && p.action != "remove" {
        worn_pairs(p.h_obj)
            .map(|v| {
                v.into_iter()
                    .filter(|&pair| {
                        let id = pair as u32;
                        id != 0 && id != p.target_id && !kits_conflict(p.target_id, id)
                    })
                    .collect()
            })
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    p.applied = true;
    let whole_switch = kind == ClothingType::Outfits && p.action != "remove";
    let restore_original = p.action == "restore_story" && p.target_id == 0;
    let result = if restore_original {
        p.cleared.clear();
        p.restored.clear();
        p.rolled_back.clear();
        p.extras_removed.clear();
        if p.already_original {
            // The live ped already shows the captured original look: do not
            // rebuild the handle or push a compose (a compose from the
            // managed-only handle drops the shop/wardrobe clothing). Only
            // drop stale outfit refs so nothing can re-expand an old outfit.
            if outfit_refs_count(p.h_obj).unwrap_or(0) != 0 {
                clear_outfit_refs(p.h_obj);
                p.refs_cleared = true;
            }
            outfit_watch::clear();
            Some(true)
        } else {
            // Rebuild the live handle to exactly the captured target list
            // (handle baseline merged with the full ped outfit collection):
            // remove every non-target pair (including non-catalog/unknown
            // outfit extras), clear stale outfit refs and re-equip the missing
            // target suffix in captured order/wear states. Roll back to the old
            // list on mismatch.
            let desired = p.restore_pairs.clone();
            let report = restore_baseline_pairs_exact(p.outfit_handle, p.h_obj, &desired);
            p.cleared = report.cleared;
            p.restored = report.restored;
            p.rolled_back = report.rolled_back;
            p.extras_removed = report.extras_removed;
            outfit_watch::clear();
            Some(report.exact)
        }
    } else if whole_switch {
        p.cleared.clear();
        p.rolled_back.clear();
        p.restored.clear();
        p.extras_removed.clear();
        p.clean_restored.clear();
        p.clean_exact = false;
        // Global clean reset: return the persistent handle to the captured
        // managed base kit list before applying the next outfit so no
        // previously applied catalog garment, non-catalog extra, unknown
        // artifact or prop (e.g. outfit tanks/backpacks/masks) can survive or
        // bias the composed look.
        let old_pairs = worn_pairs(p.h_obj).unwrap_or_default();
        let base_pairs = story_outfit::baseline(p.char_hash)
            .map(|b| b.pairs)
            .unwrap_or_default();
        if let Some(desired) = outfit_clean_reset_base(&base_pairs, "Outfits", p.action) {
            p.clean_reset = "base";
            p.clean_base_pairs = desired.len();
            let report = restore_baseline_pairs_exact(p.outfit_handle, p.h_obj, &desired);
            p.cleared = report.cleared;
            p.clean_restored = report.restored;
            p.rolled_back = report.rolled_back;
            p.extras_removed = report.extras_removed;
            p.clean_exact = report.exact;
            outfit_watch::clear();
            if !report.exact {
                p.clean_reset = "failed";
                None
            } else {
                let result = outfit_apply_native(
                    p.outfit_handle,
                    kind,
                    p.target_id,
                    p.entity_key,
                    p.wear,
                );
                let ok = result.unwrap_or(false);
                if ok && p.action != "restore_story" {
                    // NAT_OUTFIT_APPLY records the outfit ref on the persistent
                    // handle; ordinary worn outfits must stay editable by GTA's
                    // own wardrobe without the ref re-expanding the outfit.
                    clear_outfit_refs(p.h_obj);
                    p.refs_cleared = true;
                }
                if !ok && !old_pairs.is_empty() {
                    let _ = take_kits_pairs(p.h_obj, |_| true);
                    p.rolled_back =
                        restore_outfit_pairs(p.outfit_handle, p.h_obj, &old_pairs);
                }
                result
            }
        } else {
            p.clean_reset = "fallback";
            let (cleared, result) = clear_outfit_kits_then(p.h_obj, || {
                outfit_apply_native(p.outfit_handle, kind, p.target_id, p.entity_key, p.wear)
            });
            p.cleared = cleared.iter().map(|&pair| pair as u32).collect();
            // The new whole outfit replaces our stored per-slot edit restore set.
            outfit_watch::clear();
            let ok = result.unwrap_or(false);
            if ok && p.action != "restore_story" {
                clear_outfit_refs(p.h_obj);
                p.refs_cleared = true;
            }
            if !ok && !cleared.is_empty() {
                p.rolled_back = restore_outfit_pairs(p.outfit_handle, p.h_obj, &cleared);
            }
            result
        }
    } else {
        outfit_apply_native(p.outfit_handle, kind, p.target_id, p.entity_key, p.wear)
    };
    p.apply_ok = result.unwrap_or(false);
    if kind == ClothingType::Outfits && p.key_ok && p.handle != 0 {
        p.perschar_after = perschar_outfit_readback(p.handle);
    }
    // Verify the exact pair before removing the old garment. A rejected
    // replacement must leave the previous slot intact.
    if kind != ClothingType::Outfits && p.apply_ok {
        p.apply_ok = equipped_kit_state(p.h_obj, p.target_id) == Some(p.wear);
    }
    if p.apply_ok && kind != ClothingType::Outfits {
        // One garment per body slot: replace by slot coverage (jeans vs
        // shorts vs skirts vs dress) and by exact category (jewellery etc.).
        let target = p.target_id;
        remove_kits(p.h_obj, |id| {
            let conflict = kits_conflict(target, id);
            if conflict {
                p.conflicts.push(id);
            }
            conflict
        });
        // A kit variant can also rewrite/remove another slot (a hoodie
        // changing the worn bottom). Put every protected pair back.
        for &pair in &protected {
            let id = pair as u32;
            let want = (pair >> 32) as u32;
            if equipped_kit_state(p.h_obj, id) == Some(want) {
                continue;
            }
            let ok = call_native(NAT_EQUIP_KIT, &[p.outfit_handle as u64, pair]).is_some()
                && equipped_kit_state(p.h_obj, id) == Some(want);
            if ok {
                p.restored.push(id);
            } else {
                p.apply_ok = false;
            }
        }
        // Putting on a top appends it after the worn bottom; re-append worn
        // bottoms so the bottom applies last in the appearance rebuild.
        let target_slots = clothing_data::kit_slots(target);
        if target_slots & clothing_data::SLOT_TOP != 0 && target_slots & clothing_data::SLOT_BOTTOM == 0 {
            for &pair in &protected {
                let id = pair as u32;
                let want = (pair >> 32) as u32;
                if clothing_data::kit_slots(id) & clothing_data::SLOT_BOTTOM == 0
                    || equipped_kit_state(p.h_obj, id) != Some(want)
                {
                    continue;
                }
                if remove_kits(p.h_obj, |x| x == id) == 1 {
                    let ok = call_native(NAT_EQUIP_KIT, &[p.outfit_handle as u64, pair]).is_some()
                        && equipped_kit_state(p.h_obj, id) == Some(want);
                    if ok {
                        p.requeued.push(id);
                    } else {
                        let _ = call_native(NAT_EQUIP_KIT, &[p.outfit_handle as u64, pair]);
                        p.apply_ok = false;
                    }
                }
            }
        }
    }
    if kind != ClothingType::Outfits {
        // The script wrapper 0x3E82810 uses the packed kit pair, not
        // SET_PERSCHAR_OUTFIT. Read the low 32 bits of each kit pair.
        p.set_called |= result.is_some();
        // Asset streaming can defer this apply past the command tick. Publish
        // the actual worn pairs immediately, before the next periodic refresh.
        let worn = read_worn_kits(p.h_obj);
        p.readback = worn.as_ref().filter(|ids| ids.contains(&p.target_id))
            .map_or(0, |_| p.target_id);
        let mut snap = crate::core::perf::lock_timed(&OUTFIT_SNAP);
        if snap.char_hash == p.char_hash && snap.worn != worn {
            snap.worn = worn;
            drop(snap);
            bump_outfit_snap_rev();
        }
    }
    if p.apply_ok {
        if kind != ClothingType::Outfits {
            outfit_watch::remember(p);
        } else if p.action != "restore_story" {
            // Observe later game-wardrobe edits (including hat removals) on an
            // ordinary applied outfit without ever restoring over them.
            outfit_watch::remember_observe(p);
        }
        if restore_original && p.already_original {
            // Nothing was pushed: the look already is the captured original.
            p.push_ok = true;
        } else {
            outfit_push_live(base, p);
        }
    }
}

unsafe fn outfit_pending_tick(_me: [u64; 2], base: usize) {
    let Some(mut p) = OUTFIT_PENDING
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
    else {
        return;
    };
    p.waited = p.waited.saturating_add(1);
    let ped_now = local_ped(base);
    let ped_id = ped_now.map(|(_, id)| id).unwrap_or(0);
    let live_after = live_component_fingerprint(base);
    if ped_id != p.ped_id || ped_now.map(|(ped, _)| ped) != Some(p.ped) || p.waited > OUTFIT_VERIFY_TICKS {
        let after = live_component_fingerprint(base);
        if p.action == "external" {
            outfit_watch::after_restore(base);
        }
        outfit_finish(&p, after, "timeout");
        return;
    }
    if p.action == "restore_story" && p.key_ok && p.handle != 0 {
        let rb = perschar_outfit_readback(p.handle);
        p.perschar_after = rb;
        if p.target_id == 0 && restore_story_reissue_set(p.waited, p.perschar_reissues, rb) {
            // Use the game's conditional held-outfit clear native with SET 0
            // fallback; a persistent legacy override may ignore bare SET 0.
            let (cc, sc, rb_after) = clear_perschar_override(p.handle, rb);
            p.clear_called |= cc;
            p.set_called |= sc;
            p.clear_ok = p.clear_called && rb_after == 0;
            // Count attempted bounded reissues even if the clear call fails, so
            // the pending tick cannot wait forever and reports the failure.
            p.perschar_reissues += 1;
            p.perschar_after = rb_after;
        }
    }
    if p.action == "external" {
        if p.apply_ok && !p.load_ready && p.load_handle.is_some() {
            outfit_push_live(base, &mut p);
        }
        if !p.apply_ok || p.load_ready || p.load_handle.is_none() {
            outfit_watch::after_restore(base);
            outfit_finish(&p, live_after, if p.push_ok { "submitted" } else { "failed" });
        } else {
            *OUTFIT_PENDING.lock().unwrap_or_else(|e| e.into_inner()) = Some(p);
        }
        return;
    }
    let id0_restore = p.action == "restore_story" && p.target_id == 0;
    if p.push_ok
        && live_after != 0
        && (live_after != p.live_before || (id0_restore && p.apply_ok))
        && restore_visible_ready(&p)
        && !(id0_restore && restore_story_perschar_pending(p.perschar_after, p.perschar_reissues))
    {
        outfit_finish(&p, live_after, "applied");
        return;
    }
    let kind = match p.kind {
        "Tops" => ClothingType::Tops,
        "Bottoms" => ClothingType::Bottoms,
        "Shoes" => ClothingType::Shoes,
        "Accessories" => ClothingType::Accessories,
        "Hats" => ClothingType::Hats,
        "Glasses" => ClothingType::Glasses,
        "Gloves" => ClothingType::Gloves,
        "Bags" => ClothingType::Bags,
        "Jewellery" => ClothingType::Jewellery,
        "Masks" => ClothingType::Masks,
        "Socks" => ClothingType::Socks,
        "Hair" => ClothingType::Hair,
        "Dresses" => ClothingType::Dresses,
        "Coveralls" => ClothingType::Coveralls,
        "Swimsuits" => ClothingType::Swimsuits,
        "Vests & Gilets" => ClothingType::Vests,
        "Body Armor" => ClothingType::BodyArmor,
        "Headphones" => ClothingType::Headphones,
        _ => ClothingType::Outfits,
    };
    if outfit_should_apply(p.waited, p.req_ok, p.applied) {
        outfit_apply_and_push(base, &mut p, kind);
    } else if outfit_should_retry_apply(p.waited, p.applied, p.apply_ok) {
        p.retries += 1;
        let (req, rid) = outfit_request_assets(p.target_id, p.entity_key);
        if req {
            p.req_ok = true;
            p.req_id = rid;
        }
        outfit_apply_and_push(base, &mut p, kind);
    }
    if p.clean_reset == "failed" {
        outfit_finish(&p, live_after, "clean_reset_failed");
        return;
    }
    if p.applied && !p.apply_ok && p.waited >= 21 {
        // The apply native rejected this id on every retry.
        if !matches!(p.action, "remove" | "restore_story") {
            block_outfit(p.char_hash, kind, p.menu_id);
        }
        outfit_finish(&p, live_after, "rejected");
        return;
    } else if p.load_handle.is_some() && !p.load_ready && p.waited < OUTFIT_VERIFY_TICKS {
        outfit_push_live(base, &mut p);
    } else if outfit_should_retry_push(p.waited, p.applied, p.apply_ok, p.push_ok) {
        p.retries += 1;
        outfit_push_live(base, &mut p);
    } else if p.load_handle.is_some() && outfit_should_repush(p.waited) {
        // Push was accepted but the live figure did not change yet (streaming
        // or a dropped appearance task): submit the same ready key again.
        p.retries += 1;
        outfit_push_live(base, &mut p);
    }
    if p.waited >= OUTFIT_VERIFY_TICKS {
        let after = live_component_fingerprint(base);
        if !matches!(p.action, "remove" | "restore_story") {
            block_outfit(p.char_hash, kind, p.menu_id);
        }
        // A pushed id-0 restore that still does not show the captured look
        // reports visible_mismatch/pair_mismatch rather than a bare timeout.
        let result = if id0_restore && p.push_ok && p.apply_ok {
            "applied"
        } else {
            "timeout"
        };
        outfit_finish(&p, after, result);
        return;
    }
    *OUTFIT_PENDING.lock().unwrap_or_else(|e| e.into_inner()) = Some(p);
}

unsafe fn outfit_tick(me: [u64; 2], base: usize, frame: u32) {
    hair::tick(me, base);
    if !CAP_OUTFITS.load(Ordering::Acquire) {
        return;
    }
    let t0 = std::time::Instant::now();
    let cmd = crate::core::perf::lock_timed(&OUTFIT_CMD).take();
    if let Some(cmd) = cmd {
        let old = crate::core::perf::lock_timed(&OUTFIT_PENDING).take();
        if let Some(p) = old {
            outfit_finish(&p, live_component_fingerprint(base), "superseded");
        }
        outfit_apply(me, base, cmd);
    } else {
        outfit_pending_tick(me, base);
    }
    let ped_id = local_ped(base).map(|(_, id)| id).unwrap_or(0);
    let ped_changed = OUTFIT_LAST_PED.swap(ped_id, Ordering::AcqRel) != ped_id;
    if ped_changed && cmd.is_none() { outfit_watch::clear(); }
    if cmd.is_none() && !ped_changed && frame % 10 != 0 {
        return;
    }
    let (snap, pre) = refresh_outfit_snapshot_with_sample(me, base);
    if cmd.is_none() && crate::core::perf::lock_timed(&OUTFIT_PENDING).is_none() {
        capture_story_baseline(&snap, base, pre, false);
    }
    log_outfit_snapshot(&snap);
    if cmd.is_none()
        && crate::core::perf::lock_timed(&OUTFIT_PENDING).is_none()
        && !hair::busy()
        && !crate::player_plus::armour_busy()
    {
        outfit_watch::check(base, &snap, pre);
    }
    crate::core::perf::record_outfit_tick(t0.elapsed().as_micros() as u64);
}

unsafe fn size_tick(base: usize) {
    if !CAP_SIZE.load(Ordering::Acquire) {
        return;
    }
    let Some((ped, id)) = local_ped(base) else {
        SIZE_LAST_PED.store(0, Ordering::Release);
        return;
    };
    let pct = normalize_size_pct(SIZE_PCT.load(Ordering::Acquire));
    let ped_changed = SIZE_LAST_PED.swap(id, Ordering::AcqRel) != id;
    let dirty = SIZE_DIRTY.swap(false, Ordering::AcqRel);
    let last = SIZE_LAST_APPLIED.load(Ordering::Acquire);
    if !dirty && last == pct && (!ped_changed || pct == 100) {
        return;
    }
    let comp_fn: unsafe extern "C-unwind" fn(u32) -> usize =
        core::mem::transmute(FN_SCALE_COMPONENT.load(Ordering::Acquire));
    let get_fn: unsafe extern "C-unwind" fn(usize) -> f32 =
        core::mem::transmute(FN_SCALE_GET.load(Ordering::Acquire));
    let set_fn: unsafe extern "C-unwind" fn(usize, f32) =
        core::mem::transmute(FN_SCALE_SET.load(Ordering::Acquire));
    let comp = comp_fn(id);
    if !plausible_ptr(comp) {
        SIZE_LAST_APPLIED.store(pct, Ordering::Release);
        crate::log_tagged("player", &format!(
            "Size action={} requested={pct}% ped=0x{ped:X} id=0x{id:X} path=PedScale.Set result=failed reason=no_component",
            if pct == 100 { "reset" } else if ped_changed { "reapply" } else { "set" }
        ));
        return;
    }
    let before = get_fn(comp);
    if (ped_changed || last == 100) && before.is_finite() && before > 0.0 {
        SIZE_NATURAL.store(before.to_bits(), Ordering::Release);
    }
    let natural = f32::from_bits(SIZE_NATURAL.load(Ordering::Acquire));
    let wanted = if pct == 100 && natural > 0.0 { natural } else { pct as f32 / 100.0 };
    set_fn(comp, wanted);
    let after = get_fn(comp);
    let ok = after.is_finite() && (after - wanted).abs() <= 0.02;
    SIZE_LAST_APPLIED.store(pct, Ordering::Release);
    crate::log_tagged("player", &format!(
        "Size action={} requested={pct}% ped=0x{ped:X} id=0x{id:X} path=PedScale.Set(0x{RVA_SCALE_SET:X}) before={before:.3} after={after:.3} ok={ok}",
        if pct == 100 { "reset" } else if ped_changed { "reapply" } else { "set" }
    ));
}

unsafe fn injured_flag(id: u32) -> Option<bool> {
    let addr = FN_PED_CONFIG_FLAGS.load(Ordering::Acquire);
    if addr == 0 {
        return None;
    }
    let f: PedConfigFlagsFn = core::mem::transmute(addr);
    let comp = f(id);
    if !plausible_ptr(comp) {
        return None;
    }
    let a = safe_read::<u32>(comp + 0x18)?;
    let b = safe_read::<u32>(comp + 0x30)?;
    Some((a & 0x8000) != 0 && (b & 0x8000) != 0)
}

unsafe fn stance_tick(me: [u64; 2], base: usize) {
    if !CAP_STANCE.load(Ordering::Acquire) {
        return;
    }
    let req = STANCE_REQ.swap(-1, Ordering::AcqRel);
    let idx = STANCE_IDX.load(Ordering::Acquire).min((STANCE_CHOICES.len() - 1) as u32) as usize;
    let Some((_ped, id)) = local_ped(base) else {
        STANCE_LAST_PED.store(0, Ordering::Release);
        return;
    };
    let ped_changed = STANCE_LAST_PED.swap(id, Ordering::AcqRel) != id;
    let applied = STANCE_APPLIED.load(Ordering::Acquire);
    if req < 0 && !ped_changed && applied == idx as u32 {
        return;
    }
    if req < 0 && ped_changed && idx == 0 {
        STANCE_APPLIED.store(0, Ordering::Release);
        return;
    }
    let drunk = idx == 1;
    let injured = idx == 2;
    let ok_drunk = call_native(
        NAT_SET_PED_DRUNKNESS,
        &[me[0], me[1], u64::from(drunk), fbits(if drunk { 1.0 } else { 0.0 })],
    )
    .is_some();
    let ok_injured = call_native(
        NAT_FAKE_SET_PED_LOCO_INJURED,
        &[me[0], me[1], u64::from(injured), fbits(if injured { 1.0 } else { 0.0 })],
    )
    .is_some();
    let drunk_readback = if native_exists(NAT_GET_PED_DRUNKNESS) {
        call_native(NAT_GET_PED_DRUNKNESS, &[me[0], me[1]])
            .map(|v| f32::from_bits(v[0] as u32))
            .filter(|v| v.is_finite())
            .map(|v| format!("{v:.2}"))
    } else {
        None
    };
    let injured_readback = injured_flag(id);
    STANCE_APPLIED.store(idx as u32, Ordering::Release);
    crate::log_tagged("player", &format!(
        "Stance action={} choice={} ped=0x{:X} id=0x{:X} path=_SET_PED_DRUNKNESS(0x{NAT_SET_PED_DRUNKNESS:016X})+_FAKE_SET_PED_LOCO_INJURED(0x{NAT_FAKE_SET_PED_LOCO_INJURED:016X}) called={ok_drunk}/{ok_injured} drunk_readback={} injured_flag={:?} ok={}",
        if idx == 0 { "reset" } else if ped_changed { "reapply" } else { "set" },
        STANCE_CHOICES[idx],
        local_ped(base).map(|(p, _)| p).unwrap_or(0),
        id,
        drunk_readback.as_deref().unwrap_or("NA"),
        injured_readback,
        ok_drunk && ok_injured
    ));
}

unsafe fn look_tick(me: [u64; 2], base: usize, frame: u32) {
    // A session-only custom ped model owns its native look; keep the
    // protagonist hair/outfit/body hooks off it so baselines and saved looks
    // stay intact until "Return to My Character".
    use crate::tabs::player::model_changer;
    if model_changer::changing_model() {
        crate::physique::suspend();
        return;
    }
    if model_changer::suppress_protagonist_hooks() {
        if let Some(model) = model_changer::active_model_id(me) {
            crate::physique::tick(me, local_ped(base), Some(model), |h, args| call_native(h, args));
        } else {
            crate::physique::suspend();
        }
        return;
    }
    size_tick(base);
    stance_tick(me, base);
    let local = local_ped(base);
    crate::physique::tick(me, local, None, |h, args| call_native(h, args));
    crate::body_pose::fiber_tick(local.map(|(ped, _)| ped), crate::physique::story_ped());
    outfit_tick(me, base, frame);
}

unsafe fn look_clear_ped() {
    SIZE_LAST_PED.store(0, Ordering::Release);
    STANCE_LAST_PED.store(0, Ordering::Release);
    crate::physique::clear_ped();
    OUTFIT_LAST_PED.store(0, Ordering::Release);
    let old = OUTFIT_PENDING.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(p) = old {
        outfit_finish(&p, p.live_before, "no_player");
    }
    let mut snap = crate::core::perf::lock_timed(&OUTFIT_SNAP);
    if snap.valid || snap.handle != 0 || snap.perschar != 0 {
        *snap = OutfitSnapshot::default();
        drop(snap);
        bump_outfit_snap_rev();
        bump_outfit_action_rev();
        crate::log_tagged("player", "Outfits state char=None valid=false count=0 current=0x00000000 key=0x00000000 Q=0x0");
    }
}

#[derive(Clone, Copy, Debug)]
enum SizeCamProbe {
    Clear,
    Hit(f32),
    Failed,
}

struct SizeCamRuntime {
    cam: i32,
    active: bool,
    current_factor: f32,
    last_tick_ms: u64,
    log: SizeCamLog,
    probe_failed_logged: bool,
    create_failed_logged: bool,
}

impl SizeCamRuntime {
    const fn new() -> Self {
        Self {
            cam: -1,
            active: false,
            current_factor: 1.0,
            last_tick_ms: 0,
            log: SizeCamLog::new(),
            probe_failed_logged: false,
            create_failed_logged: false,
        }
    }
}

static SIZE_CAM_RT: std::sync::Mutex<SizeCamRuntime> =
    std::sync::Mutex::new(SizeCamRuntime::new());

fn size_cam_byte(r: Option<[u64; 2]>) -> bool {
    r.is_some_and(|v| (v[0] & 0xFF) != 0)
}

fn size_cam_decode_vec3(v: [u64; 2]) -> Option<[f32; 3]> {
    let p = [
        f32::from_bits(v[0] as u32),
        f32::from_bits((v[0] >> 32) as u32),
        f32::from_bits(v[1] as u32),
    ];
    p.iter()
        .all(|x| x.is_finite() && x.abs() < 100_000.0)
        .then_some(p)
}

fn size_cam_dist(a: [f32; 3], b: [f32; 3]) -> f32 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    (dx * dx + dy * dy + dz * dz).sqrt()
}

unsafe fn size_cam_gameplay_pose() -> Option<([f32; 3], [f32; 3], f32)> {
    let pos = size_cam_decode_vec3(call_native(NAT_GET_GAMEPLAY_CAM_COORD, &[])?)?;
    let rot = size_cam_decode_vec3(call_native(NAT_GET_GAMEPLAY_CAM_ROT, &[2])?)?;
    let fov = call_native(NAT_GET_GAMEPLAY_CAM_FOV, &[])
        .map(|r| f32::from_bits(r[0] as u32))
        .filter(|v| v.is_finite() && *v > 1.0 && *v < 179.0)?;
    Some((pos, rot, fov))
}

/// One shape-test ray from `from` along `dir` up to `dist`, ignoring the player.
unsafe fn size_cam_probe(
    from: [f32; 3],
    dir: [f32; 3],
    dist: f32,
    ignore: [u64; 2],
) -> SizeCamProbe {
    if !(dist.is_finite() && dist > 0.0) {
        return SizeCamProbe::Failed;
    }
    let to = [
        from[0] + dir[0] * dist,
        from[1] + dir[1] * dist,
        from[2] + dir[2] * dist,
    ];
    let probe = [
        pack_f32(from[0], from[1]),
        fbits(from[2]),
        pack_f32(to[0], to[1]),
        fbits(to[2]),
        0xFFFF_FFFF,
        ignore[0],
        ignore[1],
        7,
    ];
    let Some(handle) = call_native(NAT_START_SHAPE_TEST, &probe) else {
        return SizeCamProbe::Failed;
    };
    #[repr(align(16))]
    struct AlignedU64([u64; 4]);
    #[repr(align(16))]
    struct AlignedF32([f32; 4]);
    let mut hit_flag = AlignedU64([0; 4]);
    let mut end = AlignedF32([0.0; 4]);
    let mut normal = AlignedF32([0.0; 4]);
    let mut entity = AlignedU64([0; 4]);
    let ask = [
        handle[0],
        hit_flag.0.as_mut_ptr() as u64,
        end.0.as_mut_ptr() as u64,
        normal.0.as_mut_ptr() as u64,
        entity.0.as_mut_ptr() as u64,
        0,
    ];
    let Some(status) = call_native(NAT_GET_SHAPE_TEST_RESULT, &ask) else {
        return SizeCamProbe::Failed;
    };
    if (status[0] as u32) != 2 {
        return SizeCamProbe::Failed;
    }
    if (hit_flag.0[0] & 0xFF) == 0 {
        return SizeCamProbe::Clear;
    }
    let ep = [end.0[0], end.0[1], end.0[2]];
    if !ep.iter().all(|v| v.is_finite()) {
        return SizeCamProbe::Failed;
    }
    let v = [ep[0] - from[0], ep[1] - from[1], ep[2] - from[2]];
    let t = v[0] * dir[0] + v[1] * dir[1] + v[2] * dir[2];
    if !t.is_finite() {
        return SizeCamProbe::Failed;
    }
    let off = [
        v[0] - t * dir[0],
        v[1] - t * dir[1],
        v[2] - t * dir[2],
    ];
    let miss = (off[0] * off[0] + off[1] * off[1] + off[2] * off[2]).sqrt();
    if miss > 0.75f32.max(t.abs() * 0.02) {
        return SizeCamProbe::Failed;
    }
    SizeCamProbe::Hit(t.clamp(0.0, dist))
}

unsafe fn size_cam_apply(cam: i32, pos: [f32; 3], rot: [f32; 3], fov: f32) {
    let cam = cam as u64;
    let _ = call_native(
        NAT_SET_CAM_COORD,
        &[cam, pack_f32(pos[0], pos[1]), fbits(pos[2]), 0],
    );
    let _ = call_native(
        NAT_SET_CAM_ROT,
        &[cam, pack_f32(rot[0], rot[1]), fbits(rot[2]), 2, 0],
    );
    let _ = call_native(NAT_SET_CAM_FOV, &[cam, fbits(fov)]);
}

unsafe fn size_cam_release(rt: &mut SizeCamRuntime) {
    if rt.cam >= 0 {
        let cam = rt.cam as u64;
        let _ = call_native(NAT_RENDER_SCRIPT_CAMS, &[0, 0, 0, 1, 0, 0]);
        let _ = call_native(NAT_SET_CAM_ACTIVE, &[cam, 0]);
        let _ = call_native(NAT_DESTROY_CAM, &[cam, 0]);
    }
    rt.cam = -1;
    rt.active = false;
    rt.current_factor = 1.0;
    rt.last_tick_ms = 0;
    rt.probe_failed_logged = false;
    rt.create_failed_logged = false;
}

unsafe fn size_cam_release_with_reason(rt: &mut SizeCamRuntime, reason: &str) {
    if rt.active || rt.cam >= 0 {
        size_cam_release(rt);
    }
    if let Some(line) = rt.log.update(None, reason, SIZE_CAM_PATH) {
        crate::log(line);
    }
}

/// Per-fiber-tick Body Size camera state machine: starts, follows, and releases the
/// scripted camera; logs only on transitions/failures (never per tick).
unsafe fn size_cam_tick(me: Option<[u64; 2]>, base: usize, _frame: u32) {
    let pct = normalize_size_pct(SIZE_PCT.load(Ordering::Acquire));
    let mut rt = SIZE_CAM_RT.lock().unwrap_or_else(|e| e.into_inner());

    if rt.cam >= 0
        && !size_cam_byte(call_native(NAT_DOES_CAM_EXIST, &[rt.cam as u64]))
    {
        rt.cam = -1;
        rt.active = false;
        rt.current_factor = 1.0;
        rt.last_tick_ms = 0;
        if let Some(line) = rt.log.update(None, "camera_lost", SIZE_CAM_PATH) {
            crate::log(line);
        }
    }

    let mut input = SizeCamInputs {
        pct,
        no_player: true,
        ..Default::default()
    };
    if let Some(m) = me {
        let exists = size_cam_byte(call_native(NAT_DOES_ENTITY_EXIST, &[m[0], m[1]]));
        input.no_player = !exists;
        if exists {
            input.first_person = crate::first_person::first_person_view_active(base)
                || size_cam_byte(call_native(NAT_IS_FIRST_PERSON_CAMERA, &[1, 0, 0]))
                || size_cam_byte(call_native(NAT_IS_FULL_FIRST_PERSON, &[]))
                || size_cam_byte(call_native(NAT_IS_FIRST_PERSON_AIM_CAM, &[]));
            input.in_vehicle = size_cam_byte(call_native(
                NAT_IS_PED_IN_ANY_VEHICLE,
                &[m[0], m[1], 0, 0, 0],
            ));
            input.dead = size_cam_byte(call_native(
                NAT_IS_PED_DEAD_OR_DYING,
                &[m[0], m[1], 1],
            )) || size_cam_byte(call_native(NAT_IS_ENTITY_DEAD, &[m[0], m[1]]))
                || size_cam_byte(call_native(NAT_IS_PED_RAGDOLL, &[m[0], m[1]]));
            input.cutscene = size_cam_byte(call_native(NAT_IS_CINEMATIC_CAM_RENDERING, &[]))
                || size_cam_byte(call_native(NAT_IS_CINEMATIC_IDLE_CAM_RENDERING, &[]))
                || size_cam_byte(call_native(NAT_IS_CUTSCENE_PLAYING, &[]));
            input.faded = size_cam_byte(call_native(NAT_IS_SCREEN_FADED_OUT, &[]))
                || size_cam_byte(call_native(NAT_IS_SCREEN_FADING_IN, &[]))
                || size_cam_byte(call_native(NAT_IS_SCREEN_FADING_OUT, &[]));
            input.player_switch =
                size_cam_byte(call_native(NAT_IS_PLAYER_SWITCH_IN_PROGRESS, &[]));
        }
    }
    input.freecam = crate::freecam::config::active_target();
    input.noclip = CLIPPING.load(Ordering::Acquire);
    input.gore_cam = crate::gore::scripted_cam_active();
    input.gameplay_cam_off =
        !rt.active && !size_cam_byte(call_native(NAT_IS_GAMEPLAY_CAM_RENDERING, &[]));

    let now = GetTickCount64();
    let dt = if rt.active && rt.last_tick_ms != 0 {
        now.saturating_sub(rt.last_tick_ms).min(250) as f32 / 1000.0
    } else {
        0.0
    };
    let blocker = size_cam_blocker_reason(input);
    match size_cam_step(rt.active, rt.current_factor, pct, blocker, dt) {
        SizeCamDecision::Idle => {
            size_cam_release_with_reason(&mut rt, "idle");
            rt.last_tick_ms = 0;
            return;
        }
        SizeCamDecision::Release(reason) => {
            size_cam_release_with_reason(&mut rt, reason);
            return;
        }
        SizeCamDecision::Apply {
            factor: smoothed,
            target,
            settling_off,
        } => {
            let Some(m) = me.filter(|_| !input.no_player) else {
                size_cam_release_with_reason(&mut rt, "no_player");
                return;
            };
            let Some((cam_pos, cam_rot, fov)) = size_cam_gameplay_pose() else {
                size_cam_release_with_reason(&mut rt, "pose_unavailable");
                return;
            };
            let Some(ped_pos) = call_native(NAT_GET_ENTITY_COORDS, &[m[0], m[1], 0])
                .and_then(size_cam_decode_vec3)
            else {
                size_cam_release_with_reason(&mut rt, "pose_unavailable");
                return;
            };
            let target_pos = [
                ped_pos[0],
                ped_pos[1],
                ped_pos[2] + SIZE_CAM_TARGET_Z,
            ];
            let base_dist = size_cam_dist(cam_pos, target_pos);
            if !(base_dist.is_finite()
                && base_dist > SIZE_CAM_MIN_BASE_DIST
                && base_dist < SIZE_CAM_MAX_BASE_DIST)
            {
                size_cam_release_with_reason(&mut rt, "pose_unavailable");
                return;
            }
            let fwd = size_cam_forward(cam_rot);
            let final_pos = if (smoothed - 1.0).abs() <= 0.005 {
                cam_pos
            } else {
                let desired = size_cam_desired_pos(cam_pos, fwd, base_dist, smoothed);
                let delta = [
                    desired[0] - target_pos[0],
                    desired[1] - target_pos[1],
                    desired[2] - target_pos[2],
                ];
                let desired_dist =
                    (delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2]).sqrt();
                if !(desired_dist.is_finite() && desired_dist > 0.05) {
                    cam_pos
                } else {
                    let dir_to_cam = [
                        delta[0] / desired_dist,
                        delta[1] / desired_dist,
                        delta[2] / desired_dist,
                    ];
                    let hit = match size_cam_probe(target_pos, dir_to_cam, desired_dist, m) {
                        SizeCamProbe::Clear => None,
                        SizeCamProbe::Hit(h) => Some(h),
                        SizeCamProbe::Failed => {
                            if !rt.probe_failed_logged {
                                rt.probe_failed_logged = true;
                                crate::log(size_cam_failure_log_line(
                                    target,
                                    SIZE_CAM_PATH,
                                    "probe_failed",
                                ));
                            }
                            None
                        }
                    };
                    let final_dist = size_cam_clamp_distance(desired_dist, hit);
                    [
                        target_pos[0] + dir_to_cam[0] * final_dist,
                        target_pos[1] + dir_to_cam[1] * final_dist,
                        target_pos[2] + dir_to_cam[2] * final_dist,
                    ]
                }
            };
            if !final_pos.iter().all(|v| v.is_finite()) {
                size_cam_release_with_reason(&mut rt, "pose_unavailable");
                return;
            }

            if rt.cam < 0 {
                let cam = call_native(NAT_CREATE_CAMERA, &[u64::from(SIZE_CAM_KIND), 0])
                    .map_or(-1, |r| r[0] as i32);
                let exists = cam >= 0
                    && size_cam_byte(call_native(NAT_DOES_CAM_EXIST, &[cam as u64]));
                if !exists {
                    if cam >= 0 {
                        let _ = call_native(NAT_DESTROY_CAM, &[cam as u64, 0]);
                    }
                    if !rt.create_failed_logged {
                        rt.create_failed_logged = true;
                        crate::log(size_cam_failure_log_line(
                            target,
                            SIZE_CAM_PATH,
                            "create_cam_failed",
                        ));
                    }
                    return;
                }
                rt.cam = cam;
                rt.probe_failed_logged = false;
                rt.create_failed_logged = false;
            }
            rt.active = true;
            rt.current_factor = smoothed;
            rt.last_tick_ms = now;
            size_cam_apply(rt.cam, final_pos, cam_rot, fov);
            let _ = call_native(NAT_SET_CAM_ACTIVE, &[rt.cam as u64, 1]);
            let _ = call_native(NAT_RENDER_SCRIPT_CAMS, &[1, 0, 0, 1, 0, 0]);
            if !settling_off {
                if let Some(line) = rt.log.update(Some(target), "", SIZE_CAM_PATH) {
                    crate::log(line);
                }
            }
        }
    }
}

/// DllMain process detach: release any Body Size scripted camera so the game's
/// own gameplay camera renders again if the module is unloaded while active.
pub unsafe fn shutdown() {
    surf::tick(None, 0);
    let mut rt = SIZE_CAM_RT.lock().unwrap_or_else(|e| e.into_inner());
    if rt.active || rt.cam >= 0 || rt.log.is_active() {
        size_cam_release(&mut rt);
        if let Some(line) = rt.log.update(None, "unload", SIZE_CAM_PATH) {
            crate::log(line);
        }
    }
}

/// Takes the controls off the player while the freecam needs it, and gives back only what it took:
/// a cutscene or mission that already holds the player keeps doing so.
unsafe fn freecam_hold_tick(frame: u32) {
    static HELD: AtomicBool = AtomicBool::new(false);
    let want = crate::freecam::holds_player();
    let held = HELD.load(Ordering::Acquire);
    if want == held && !(want && frame % HELD_REFRESH_TICKS == 0) {
        return;
    }
    if want && !held {
        let on = native_exists(NAT_SET_PLAYER_CONTROL)
            && native_exists(NAT_IS_PLAYER_CONTROL_ON)
            && call_native(NAT_IS_PLAYER_CONTROL_ON, &[0]).is_some_and(|v| v[0] & 0xff != 0);
        if !on {
            return;
        }
    }
    let ok = call_native(NAT_SET_PLAYER_CONTROL, &[0, u64::from(!want), 0]).is_some();
    if ok {
        HELD.store(want, Ordering::Release);
    }
    if want != held {
        crate::log_tagged("player", &format!("Freecam holds the player: on={want} native_ok={ok}"));
    }
}

unsafe fn held_features_tick(me: [u64; 2], frame: u32, base: usize) {
    let refresh = frame % HELD_REFRESH_TICKS == 0;

    // Protections (Invincible covers all protection bits while on).
    if CAP_PROOFS.load(Ordering::Acquire) {
        let desired = if invincible() || CLIPPING.load(Ordering::Acquire)
            || LANDING.load(Ordering::Acquire) > 0 {
            PROOF_ALL
        } else {
            PROT_BITS.load(Ordering::Acquire) & PROOF_ALL
        } as i32;
        let prev = APPLIED_PROOFS.load(Ordering::Acquire);
        if prev != desired || (desired != 0 && refresh) {
            if call_native(
                NAT_SET_ENTITY_PROOFS,
                &[me[0], me[1], desired as u64, 0],
            )
            .is_some()
            {
                APPLIED_PROOFS.store(desired, Ordering::Release);
            }
        }
    }

    // Reapply only the supported native range on eligible ticks. Sample
    // before reapplying so a reset between ticks is visible in the log.
    if can_run_speed() {
        static LAST_REQUEST: AtomicU32 = AtomicU32::new(1000);
        let milli = run_speed();
        let changed = LAST_REQUEST.swap(milli, Ordering::AcqRel) != milli;
        let pending_release = APPLIED_RATE.load(Ordering::Acquire) != 0;
        if milli > 1000 || changed || pending_release {
            let id = local_ped(base).map(|(_, id)| id).unwrap_or(0);
            let stable = LAST_COMPONENT_PED_ID.swap(id, Ordering::AcqRel) == id && id != 0;
            let eligible = stable && !clipping() && !freeze_self()
                && call_native(NAT_ON_FOOT, &me).map(|v| v[0] & 255 != 0) == Some(true);
            let now = GetTickCount64();
            if changed || !stable {
                reset_run_boost();
            }
            let sample = eligible && (changed || milli == 1000 || now.saturating_sub(
                RUN_BOOST_STATE.lock().unwrap_or_else(|e| e.into_inner()).last_diag_ms
            ) >= 1000);
            let read = || validate_movement_component(id).map(|(_, rate, flag)| (rate, flag));
            let before = if sample { read() } else { None };
            let mut native_ok = None;
            let mut clear_ok = None;
            if eligible && (milli > 1000 || pending_release) {
                let rate = milli as f32 / 1000.0;
                let ok = call_native(NAT_SET_PED_MOVE_RATE_OVERRIDE,
                    &[me[0], me[1], fbits(rate)]).is_some();
                native_ok = Some(ok);
                if milli == 1000 && CAP_CLEAR_MOVE_RATE.load(Ordering::Acquire) {
                    clear_ok = Some(call_native(NAT_CLEAR_MOVE_RATE_OVERRIDE, &me).is_some());
                }
                if ok {
                    APPLIED_RATE.store(if milli == 1000 { 0 } else { milli }, Ordering::Release);
                }
            }
            let after = if sample { read() } else { None };
            if changed || (pending_release && milli == 1000 && native_ok == Some(true)) {
                crate::log_tagged("player", &format!(
                    "Run Speed x{:.2} method=native eligible={eligible} native_ok={native_ok:?} clear_ok={clear_ok:?} before={before:?} immediate={after:?}",
                    milli as f32 / 1000.0));
            }
            if milli > 1000 {
                run_speed_diag(me, milli, now, native_ok, before, after);
            }
        }
    }

    // Unlimited breath.
    if CAP_BREATH.load(Ordering::Acquire) {
        let desired = UNLIMITED_BREATH.load(Ordering::Acquire);
        let prev = APPLIED_BREATH.load(Ordering::Acquire);
        if desired != prev || (desired && refresh) {
            let secs = if desired { 100000.0f32 } else { 10.0f32 };
            let ok = call_native(
                NAT_SET_PED_MAX_TIME_UNDERWATER,
                &[me[0], me[1], fbits(secs)],
            )
            .is_some();
            if ok {
                APPLIED_BREATH.store(desired, Ordering::Release);
            }
            if desired != prev {
                crate::log_tagged(
                    "player",
                    &format!("Unlimited Breath applied: on={desired} seconds={secs} native_ok={ok}"),
                );
            }
        }
    }

    // Compose NoClip with the user's independent freeze switch.
    if CAP_FREEZE.load(Ordering::Acquire) {
        let desired = CLIPPING.load(Ordering::Acquire) || FREEZE_SELF.load(Ordering::Acquire);
        let prev = APPLIED_FREEZE.load(Ordering::Acquire);
        if desired != prev || (desired && refresh) {
            let v = u64::from(desired);
            let ok = call_native(NAT_FREEZE_ENTITY_POSITION, &[me[0], me[1], v]).is_some();
            if ok {
                APPLIED_FREEZE.store(desired, Ordering::Release);
            }
            if desired != prev {
                crate::log_tagged(
                    "player",
                    &format!("Freeze Yourself applied: on={desired} native_ok={ok}"),
                );
            }
        }
    }

    // Opacity: four real levels, 100 % resets alpha. One log line per change.
    if CAP_ALPHA.load(Ordering::Acquire) {
        let pct = OPACITY.load(Ordering::Acquire).min(100);
        let level = opacity_level_index(pct);
        let target_alpha = OPACITY_LEVEL_ALPHA[level];
        let desired = if target_alpha >= 255 { ALPHA_RESET } else { target_alpha };
        let prev = APPLIED_ALPHA.load(Ordering::Acquire);
        if desired != prev || (desired != ALPHA_RESET && refresh) {
            let ok = if desired == ALPHA_RESET {
                call_native(NAT_RESET_ENTITY_ALPHA, &[me[0], me[1]]).is_some()
            } else {
                call_native(NAT_SET_ENTITY_ALPHA, &[me[0], me[1], desired as u64, 0]).is_some()
            };
            if ok {
                APPLIED_ALPHA.store(desired, Ordering::Release);
            }
            if OPACITY_LOGGED.swap(desired, Ordering::AcqRel) != desired {
                let readback = if CAP_ALPHA_GET.load(Ordering::Acquire) {
                    call_native(NAT_GET_ENTITY_ALPHA, &[me[0], me[1]])
                        .map(|v| (v[0] & 0xFF) as u32)
                } else {
                    None
                };
                let rb = match readback {
                    Some(v) => format!("{v}"),
                    None => "none".to_string(),
                };
                crate::log_tagged(
                    "player",
                    &format!(
                        "Opacity value={pct}% alpha={target_alpha} level={}/{} result={} readback={rb}",
                        level + 1,
                        OPACITY_LEVEL_COUNT,
                        if ok { "ok" } else { "failed" }
                    ),
                );
            }
        }
    }

    // Unlimited special ability: charge both ability kinds.
    if SPECIAL_ABILITY.load(Ordering::Acquire) && CAP_SPECIAL.load(Ordering::Acquire) {
        for kind in 0u64..2u64 {
            let _ = call_native(
                NAT_CHARGE_SPECIAL_ABILITY,
                &[me[0], me[1], kind, fbits(1.0), 0, 0],
            );
        }
    }
}

/// Runs once per game frame inside ViceHook's SEH-guarded script fiber.
/// Zero Drop values, zero panics.
pub unsafe fn tick(base: usize) {
    if !NATIVES_PROBED.load(Ordering::Acquire) {
        probe_natives();
    }

    let frame = TICK_COUNT.fetch_add(1, Ordering::Relaxed);
    let me = player_handle();

    // 1. Invincible (apply on toggle change, and refresh periodically while active).
    if let Some(me) = me
        && CAP_INVINCIBLE.load(Ordering::Acquire)
        && !CLIPPING.load(Ordering::Acquire) && LANDING.load(Ordering::Acquire) == 0
    {
        let inv_on = INVINCIBLE.load(Ordering::Acquire);
        let inv_dirty = INVINCIBLE_DIRTY.swap(false, Ordering::AcqRel);
        if inv_dirty || (inv_on && frame % INVINCIBLE_REFRESH_TICKS == 0) {
            let _ = call_native(
                NAT_SET_ENTITY_INVINCIBLE,
                &[me[0], me[1], u64::from(inv_on)],
            );
        }
    }

    // 2. Restore Vitals (one-shot health + stamina + special ability, readback logged).
    if VITALS_REQ.swap(false, Ordering::AcqRel) && can_vitals() {
        let report = restore_vitals(base);
        crate::log_tagged("player", &restore_log_line(&report));
    }

    // 2b. Keep Vitals Full: fill Health once on toggle ON (logged with its
    // readback), apply the consumable stamina/focus buff entries and fill both
    // bars; later ticks maintain only the buffs and Energy/Focus. Toggle OFF
    // releases only buff entries this feature added and logs the readback.
    if KEEP_VITALS.load(Ordering::Acquire) {
        if can_vitals() {
            let toggled_on = KEEP_VITALS_PENDING_ON.swap(false, Ordering::AcqRel);
            if toggled_on {
                keep_vitals_toggle_on(base);
            }
            if toggled_on || frame % KEEP_VITALS_CHECK_TICKS == 0 {
                keep_vitals_tick(base);
            }
        }
    } else if KEEP_VITALS_PENDING_OFF.swap(false, Ordering::AcqRel) {
        keep_vitals_toggle_off(base);
    }

    // 3. Never Wanted hold (native prevention + prompt clear) and Wanted Level.
    never_wanted_hold_tick(me, base, frame);
    if CAP_WANTED.load(Ordering::Acquire) {
        let req = if !APPLIED_NO_POLICE.load(Ordering::Acquire) && me.is_some() {
            WANTED_REQ.swap(-1, Ordering::AcqRel)
        } else { -1 };
        let no_pol = NO_POLICE.load(Ordering::Acquire);
        let no_pol_dirty = NO_POLICE_DIRTY.swap(false, Ordering::AcqRel);

        if req > 0 && !no_pol {
            apply_wanted(base, req, true);
        }
        if no_pol {
            // Clear every fiber tick (~8 times a second), not once per slow poll.
            if let Some(me) = me
                && CAP_CLEAR_WANTED_NAT.load(Ordering::Acquire)
            {
                let _ = call_native(NAT_CLEAR_PLAYER_WANTED_LEVEL, &[me[0], me[1]]);
            }
            if let Some((_ped, id)) = local_ped(base) {
                let level = read_wanted_state(id);
                let heat = read_heat_level(id);
                let combined = level.max(heat);
                if combined >= 0 {
                    WANTED_LIVE.store(combined.clamp(0, 6), Ordering::Release);
                }
                if level > 0 || heat > 0 || no_pol_dirty {
                    apply_wanted(base, 0, true);
                    let (l2, h2) = match local_ped(base) {
                        Some((_, id2)) => (read_wanted_state(id2), read_heat_level(id2)),
                        None => (-1, -1),
                    };
                    wanted_log_rate_limited(format!(
                        "Never Wanted cleared wanted level (was level={level} heat={heat}; now level={l2} heat={h2})"
                    ));
                }
            } else if no_pol_dirty {
                wanted_log_rate_limited(
                    "Never Wanted: no player ped/wanted state read yet (clear requested)".to_string(),
                );
            }
        } else if req == 0 {
            apply_wanted(base, 0, true);
        } else if (HOLD_SIX.load(Ordering::Acquire) || frame % WANTED_POLL_TICKS == 0)
            && let Some((_ped, id)) = local_ped(base)
        {
            let level = read_wanted_state(id);
            let heat = read_heat_level(id);
            let combined = level.max(heat);
            if combined == 5 && HOLD_SIX.load(Ordering::Acquire) && !no_police() {
                apply_wanted(base, 6, !LOGGED_SIX.swap(true, Ordering::AcqRel));
            } else if combined >= 0 {
                let old = WANTED_LIVE.swap(combined.clamp(0, 6), Ordering::AcqRel);
                if old != combined {
                    wanted_log_rate_limited(format!("wanted: poll level={level} heat={heat} combined={combined}"));
                }
            }
        }
    }

    // 4. Extra Player native features (all calls via ViceHook natives).
    if me.is_none() && CLIPPING.load(Ordering::Acquire) {
        CLIPPING.store(false, Ordering::Release);
    }
    crate::wallet::tick(me, base, frame);
    if let Some(me) = me {
        movement_tick(me);
        crate::player_plus::jump_tick(me, frame);
        freecam_hold_tick(frame);
        held_features_tick(me, frame, base);
        crate::player_plus::armour_tick(me, base, frame);
        crate::player_plus::ignore_tick(me, base, frame);

        if UNLIMITED_STAMINA.load(Ordering::Acquire) && CAP_STAMINA.load(Ordering::Acquire) {
            let ok = call_native(NAT_CHANGE_PED_STAMINA, &[me[0], me[1], fbits(100.0)]).is_some();
            log_apply(
                &LOG_STAMINA,
                5000,
                format!("Unlimited Stamina applied: stamina=100 native_ok={ok}"),
            );
        }
        launch_tick(me);
        if CLEAN_REQ.swap(false, Ordering::AcqRel) && CAP_CLEAN.load(Ordering::Acquire) {
            for hash in [
                NAT_CLEAR_PED_BLOOD_DAMAGE,
                NAT_CLEAR_PED_WETNESS,
                NAT_CLEAR_PED_ENV_DIRT,
            ] {
                let _ = call_native(hash, &[me[0], me[1]]);
            }
        }
        look_tick(me, base, frame);
    } else {
        // Only release held/pending extra-player state when no local ped exists;
        // with a live ped this call used to clear the armour command every tick.
        crate::player_plus::idle_tick();
        look_clear_ped();
    }
    surf::tick(me, frame);
    size_cam_tick(me, base, frame);
}
