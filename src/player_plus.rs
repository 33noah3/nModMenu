//! Extra Player features: Armour Vest, Everyone Ignores You, Super Jump with
//! adjustable height and Explosive Landing.
//!
//! Approach per Kerosene (MIT) for which natives are used and how the game
//! behaves (armour profile + vest kit, both entity and player-index ignore
//! forms, take-off speed + in-air force correction, landing blast at the
//! ped's origin minus one metre). The implementation, state machines and
//! logging are our own.

use std::collections::BTreeSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use crate::player::{
    active_npc_hair_pair, call_native, clear_outfit_refs, equipped_kit_state, local_ped,
    native_exists, native_ready, outfit_live_push_poll, outfit_live_push_release,
    outfit_live_push_start, outfit_refs_count, outfit_state_handle, outfit_watch_rebase,
    plausible_ptr, read_resolved_outfit_rows, restore_outfit_pairs, safe_read,
    set_outfit_refs_count, take_kits, worn_pairs,
};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetTickCount64() -> u64;
}

// Native hashes (game build 1.0.2.1).
const NAT_IS_PED_MALE: u64 = 0x8B77_45B9_9260_A055;
const NAT_GET_PED_VITAL: u64 = 0x8A0D_0444_46E8_FB87;
const NAT_GET_PED_VITAL_MAX: u64 = 0x9B2B_5774_6024_69A3;
const NAT_SET_PED_VITAL: u64 = 0xC335_7AF4_A6E5_DEC9;
const NAT_ARMOUR_PROFILE: u64 = 0x3A50_3835_85BB_93AA;
const NAT_EQUIP_KIT: u64 = 0x7022_29C7_0178_11F7;

const NAT_SET_EVERYONE_IGNORE_PLAYER: u64 = 0x76DA_47AD_CB9C_F589;
const NAT_GET_PLAYER_INDEX: u64 = 0x26A8_372B_B81C_7A4F;
const NAT_DOES_ENTITY_EXIST: u64 = 0xD1F0_E988_2BD4_2914;
const NAT_IS_ENTITY_A_PED: u64 = 0xD225_B15A_307E_896E;
const NAT_IS_PED_A_PLAYER: u64 = 0x7393_4974_EDAC_B3CB;
const NAT_GET_ENTITY_COORDS: u64 = 0x6C66_0BB2_5792_A0F9;
const NAT_GET_PED_NEARBY_PEDS: u64 = 0x8173_B594_DC07_0A03;
const NAT_IS_PED_IN_COMBAT: u64 = 0x9959_D871_B7A6_0E03;
const NAT_REMOVE_TARGET: u64 = 0xC273_5C01_B8F8_163D;
const NAT_CLEAR_PED_TASKS: u64 = 0xE950_0D32_1E10_C3ED;
const NAT_CLEAR_PED_TASKS_IMMEDIATELY: u64 = 0x834C_DF67_555C_B075;

const NAT_IS_PED_JUMPING: u64 = 0xFF5F_4068_3125_43A6;
const NAT_IS_PED_ON_FOOT: u64 = 0x4C80_A64D_FE01_1982;
const NAT_IS_PED_SWIMMING: u64 = 0xED6A_4B3D_621C_D89C;
const NAT_IS_PED_CLIMBING: u64 = 0xB740_19DC_AC17_34B0;
const NAT_IS_PED_RAGDOLL: u64 = 0xA7E3_A4AA_B81B_1688;
const NAT_IS_PED_DEAD_OR_DYING: u64 = 0x7736_AFC7_CCE8_2124;
const NAT_IS_PED_FALLING: u64 = 0x0E3B_205C_046D_5EFD;
const NAT_IS_ENTITY_IN_AIR: u64 = 0xB68D_FF49_7791_C813;
const NAT_GET_ENTITY_SPEED_VECTOR: u64 = 0x95BE_623A_0D24_F67E;
const NAT_APPLY_FORCE_TO_ENTITY: u64 = 0xCCC0_F63B_0EA1_70A2;
const NAT_ADD_EXPLOSION: u64 = 0x6256_DACF_8290_A709;
const NAT_GET_GROUND_Z_NORMAL: u64 = 0x9CE6_1954_D5D6_3565;
const NAT_SET_ENTITY_VELOCITY: u64 = 0x9169_2E90_E366_4484;
const NAT_SET_ENTITY_INVINCIBLE: u64 = 0x3BD9_0347_5A3C_78C9;
const NAT_SET_ENTITY_CAN_BE_DAMAGED: u64 = 0x46F1_79E0_F2F9_2ADD;
const NAT_SET_PED_CAN_RAGDOLL: u64 = 0xA95A_B1D5_4ED7_C88F;
const NAT_SET_PED_CAN_RAGDOLL_FROM_PLAYER_IMPACT: u64 = 0x16F5_45DA_2066_C11A;
const NAT_SET_RAGDOLL_BLOCKING_FLAGS: u64 = 0x988D_727B_D996_A138;
const NAT_CLEAR_RAGDOLL_BLOCKING_FLAGS: u64 = 0x302F_F5B4_2792_EFE0;

// joaat("standard_player_armour")
const PROFILE_STANDARD_PLAYER_ARMOUR: u32 = 0xA15C_4005;
const ARMOUR_VEST_MALE: u32 = 0x63EE_BFA8;
const ARMOUR_VEST_FEMALE: u32 = 0xAA9D_ECEF;
const KIT_STATE_BASE: u32 = 0x44E2_1C90;
const BODY_ARMOUR_IDS: [u32; 12] = [
    0x63EE_BFA8, 0xAA9D_ECEF, 0x2A43_4C52, 0x4F08_B5C2, 0xCF6B_169F, 0xA517_41F8,
    0x3CB0_712C, 0x5C53_5057, 0x9250_1C6A, 0x39FC_8BAA, 0xE11D_3A03, 0x03FC_7FC1,
];
const VITAL_ARMOUR: u64 = 1;
const PROFILE_WAIT_MS: u64 = 750;
const VEST_WAIT_MS: u64 = 15_000;
const PUSH_WAIT_MS: u64 = 3_000;
const REMOVE_WAIT_MS: u64 = 3_000;
const VERIFY_WAIT_MS: u64 = 800;
const ARMOUR_DEBOUNCE_MS: u64 = 500;
const ARMOUR_REFRESH_TICKS: u32 = 12;
const CAT_HAIR: u32 = 0x864B_03AE;

static CAP_ARMOUR: AtomicBool = AtomicBool::new(false);
static CAP_IGNORE: AtomicBool = AtomicBool::new(false);
static CAP_STOP_FIGHT: AtomicBool = AtomicBool::new(false);
static CAP_JUMP: AtomicBool = AtomicBool::new(false);
static IMAGE_SIZE: AtomicUsize = AtomicUsize::new(0);

static JUMP_HEIGHT: AtomicU32 = AtomicU32::new(5);
static EXPLOSIVE_LANDING: AtomicBool = AtomicBool::new(false);
static EVERYONE_IGNORES: AtomicBool = AtomicBool::new(false);

static ARMOUR_CUR_BITS: AtomicU32 = AtomicU32::new(0);
static ARMOUR_MAX_BITS: AtomicU32 = AtomicU32::new(0);

pub fn can_armour() -> bool {
    CAP_ARMOUR.load(Ordering::Acquire)
}
pub fn can_ignore() -> bool {
    CAP_IGNORE.load(Ordering::Acquire)
}
pub fn can_jump() -> bool {
    CAP_JUMP.load(Ordering::Acquire)
}

pub fn jump_height() -> u32 {
    JUMP_HEIGHT.load(Ordering::Acquire).clamp(2, 50)
}
pub fn set_jump_height(metres: u32) {
    let v = metres.clamp(2, 50);
    let old = JUMP_HEIGHT.swap(v, Ordering::AcqRel);
    if old != v {
        crate::log_tagged("player", &format!("Jump Height set to {v} m"));
    }
}
pub fn explosive_landing() -> bool {
    EXPLOSIVE_LANDING.load(Ordering::Acquire)
}
pub fn set_explosive_landing(on: bool) {
    let old = EXPLOSIVE_LANDING.swap(on, Ordering::AcqRel);
    if old != on {
        crate::log_tagged(
            "player",
            &format!("Explosive Landing toggled {}", if on { "ON" } else { "OFF" }),
        );
    }
}
pub fn everyone_ignores() -> bool {
    EVERYONE_IGNORES.load(Ordering::Acquire)
}
pub fn set_everyone_ignores(on: bool) {
    // The script fiber logs the applied/failed line once when the change is
    // sent to the game (one line per toggle action).
    EVERYONE_IGNORES.store(on, Ordering::Release);
}

pub fn armour_readback() -> (f32, f32) {
    (
        f32::from_bits(ARMOUR_CUR_BITS.load(Ordering::Acquire)),
        f32::from_bits(ARMOUR_MAX_BITS.load(Ordering::Acquire)),
    )
}

pub fn armour_text() -> String {
    if !can_armour() {
        return "-".into();
    }
    let (cur, max) = armour_readback();
    if max <= 0.5 || !max.is_finite() || !cur.is_finite() {
        "0 / 0".into()
    } else {
        format!("{cur:.0} / {max:.0}")
    }
}

/// Called from `player::init` after the native table is probed.
pub unsafe fn init(image_size: usize) {
    IMAGE_SIZE.store(image_size, Ordering::Release);
    let ready = native_ready();
    let has = |h: u64| ready && native_exists(h);
    let armour = has(NAT_IS_PED_MALE)
        && has(NAT_GET_PED_VITAL)
        && has(NAT_GET_PED_VITAL_MAX)
        && has(NAT_SET_PED_VITAL)
        && has(NAT_ARMOUR_PROFILE);
    let ignore = has(NAT_SET_EVERYONE_IGNORE_PLAYER) && has(NAT_GET_PLAYER_INDEX);
    let stop_fight = has(NAT_DOES_ENTITY_EXIST)
        && has(NAT_IS_ENTITY_A_PED)
        && has(NAT_IS_PED_A_PLAYER)
        && has(NAT_GET_ENTITY_COORDS)
        && has(NAT_GET_PED_NEARBY_PEDS)
        && has(NAT_IS_PED_IN_COMBAT)
        && has(NAT_REMOVE_TARGET)
        && has(NAT_CLEAR_PED_TASKS);
    let jump = has(NAT_IS_PED_JUMPING)
        && has(NAT_IS_PED_ON_FOOT)
        && has(NAT_IS_PED_SWIMMING)
        && has(NAT_IS_PED_CLIMBING)
        && has(NAT_IS_PED_RAGDOLL)
        && has(NAT_IS_PED_DEAD_OR_DYING)
        && has(NAT_IS_PED_FALLING)
        && has(NAT_IS_ENTITY_IN_AIR)
        && has(NAT_GET_ENTITY_SPEED_VECTOR)
        && has(NAT_APPLY_FORCE_TO_ENTITY)
        && has(NAT_ADD_EXPLOSION)
        && has(NAT_GET_GROUND_Z_NORMAL)
        && has(NAT_SET_ENTITY_VELOCITY)
        && has(NAT_SET_ENTITY_INVINCIBLE)
        && has(NAT_SET_ENTITY_CAN_BE_DAMAGED)
        && has(NAT_SET_PED_CAN_RAGDOLL)
        && has(NAT_SET_PED_CAN_RAGDOLL_FROM_PLAYER_IMPACT)
        && has(NAT_SET_RAGDOLL_BLOCKING_FLAGS)
        && has(NAT_CLEAR_RAGDOLL_BLOCKING_FLAGS)
        && has(NAT_CLEAR_PED_TASKS_IMMEDIATELY);
    CAP_ARMOUR.store(armour, Ordering::Release);
    CAP_IGNORE.store(ignore, Ordering::Release);
    CAP_STOP_FIGHT.store(stop_fight, Ordering::Release);
    CAP_JUMP.store(jump, Ordering::Release);
    crate::log_tagged(
        "player",
        &format!(
            "player: extra init armour={armour} ignore={ignore} stop_fight={stop_fight} jump={jump} image_size=0x{image_size:X}"
        ),
    );
    if !armour {
        crate::log_tagged(
            "player",
            "player: Armour Vest unavailable: required armour/vital natives are missing in this game build",
        );
    }
    if !ignore {
        crate::log_tagged(
            "player",
            "player: Everyone Ignores You unavailable: ignore/player-index native is missing in this game build",
        );
    }
    if !jump {
        crate::log_tagged(
            "player",
            "player: Super Jump unavailable: required jump/flight natives are missing in this game build",
        );
    }
}

// ---- small helpers -------------------------------------------------------------

#[inline]
fn fbits(v: f32) -> u64 {
    v.to_bits() as u64
}
#[inline]
fn pack_f32(a: f32, b: f32) -> u64 {
    fbits(a) | (fbits(b) << 32)
}
fn decode_vec(raw: [u64; 2]) -> Option<[f32; 3]> {
    let x = f32::from_bits(raw[0] as u32);
    let y = f32::from_bits((raw[0] >> 32) as u32);
    let z = f32::from_bits(raw[1] as u32);
    let ok = [x, y, z].iter().all(|v| v.is_finite() && v.abs() < 100_000.0);
    ok.then_some([x, y, z])
}
unsafe fn native_bool(hash: u64, args: &[u64]) -> Option<bool> {
    call_native(hash, args).map(|o| (o[0] & 0xFF) != 0)
}
unsafe fn speed_vec(me: [u64; 2]) -> Option<[f32; 3]> {
    decode_vec(call_native(NAT_GET_ENTITY_SPEED_VECTOR, &[me[0], me[1], 0])?)
}
unsafe fn coords(me: [u64; 2]) -> Option<[f32; 3]> {
    decode_vec(call_native(NAT_GET_ENTITY_COORDS, &[me[0], me[1], 0])?)
}
unsafe fn set_velocity(me: [u64; 2], v: [f32; 3]) {
    let _ = call_native(
        NAT_SET_ENTITY_VELOCITY,
        &[me[0], me[1], pack_f32(v[0], v[1]), fbits(v[2])],
    );
}
fn valid_vital(v: f32) -> bool {
    v.is_finite() && (0.0..=1_000_000.0).contains(&v)
}

// ---- Armour Vest ---------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ArmourCmd {
    Give,
    Remove,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ComponentSnap {
    outfit_ptr: usize,
    items: Vec<(u32, u32)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct LiveSyncPlan {
    needs_rebuild: bool,
    rebuild_pairs: Vec<u64>,
    protected: Vec<u64>,
    live_had_vest: bool,
}

enum ArmourPhase {
    Idle,
    Profile {
        ped: usize,
        me: [u64; 2],
        until: u64,
        before: (f32, f32),
        before_snap: Option<ComponentSnap>,
    },
    Vest {
        ped: usize,
        me: [u64; 2],
        until: u64,
        vest: u32,
        rebuilt: bool,
        push: Option<u32>,
        push_until: u64,
        push_ok: Option<bool>,
        verify_until: Option<u64>,
        before: (f32, f32),
        before_snap: Option<ComponentSnap>,
    },
    Remove {
        ped: usize,
        me: [u64; 2],
        until: u64,
        rebuilt: bool,
        push: Option<u32>,
        push_ok: bool,
        verify_until: Option<u64>,
        removed: usize,
        before: (f32, f32),
        before_snap: Option<ComponentSnap>,
    },
}

struct ArmourInner {
    phase: ArmourPhase,
    pending: Option<ArmourCmd>,
    last_request_ms: u64,
}

static ARMOUR: Mutex<ArmourInner> = Mutex::new(ArmourInner {
    phase: ArmourPhase::Idle,
    pending: None,
    last_request_ms: 0,
});
static ARMOUR_BUSY: AtomicBool = AtomicBool::new(false);

pub(crate) fn armour_busy() -> bool {
    ARMOUR_BUSY.load(Ordering::Acquire)
}

fn armour_reject_reason(
    in_flight: bool,
    has_pending: bool,
    now_ms: u64,
    last_request_ms: u64,
) -> Option<&'static str> {
    if in_flight || has_pending {
        Some("busy")
    } else if last_request_ms != 0
        && now_ms.saturating_sub(last_request_ms) < ARMOUR_DEBOUNCE_MS
    {
        Some("debounce")
    } else {
        None
    }
}

fn accept_armour_request(
    in_flight: bool,
    has_pending: bool,
    now_ms: u64,
    last_request_ms: u64,
) -> bool {
    armour_reject_reason(in_flight, has_pending, now_ms, last_request_ms).is_none()
}

fn enqueue_armour_cmd(cmd: ArmourCmd, now_ms: u64) -> bool {
    armour_enqueue_result(cmd, now_ms).is_ok()
}

fn armour_enqueue_result(cmd: ArmourCmd, now_ms: u64) -> Result<(), &'static str> {
    let mut g = ARMOUR.lock().unwrap_or_else(|e| e.into_inner());
    let in_flight = !matches!(g.phase, ArmourPhase::Idle);
    if let Some(reason) =
        armour_reject_reason(in_flight, g.pending.is_some(), now_ms, g.last_request_ms)
    {
        return Err(reason);
    }
    g.pending = Some(cmd);
    g.last_request_ms = now_ms;
    ARMOUR_BUSY.store(true, Ordering::Release);
    Ok(())
}

fn log_armour_action(action: &str, path: &str, result: &str) {
    crate::log_tagged(
        "player",
        &format!(
            "player: Armour vest outfit_kept=false changed=[] action={action} path={path} {result} readback=-"
        ),
    );
}

fn request_armour(cmd: ArmourCmd, action: &str, path: &str) -> bool {
    if !can_armour() {
        log_armour_action(action, path, "result=failed reason=unavailable");
        return false;
    }
    match armour_enqueue_result(cmd, unsafe { GetTickCount64() }) {
        Ok(()) => true,
        Err(reason) => {
            log_armour_action(action, path, &format!("result=failed reason={reason}"));
            false
        }
    }
}

pub fn request_armour_give() -> bool {
    request_armour(ArmourCmd::Give, "armour_vest", "request")
}

pub fn request_armour_remove() -> bool {
    request_armour(ArmourCmd::Remove, "remove_armour_vest", "request")
}

unsafe fn capture_components(base: usize, ped: usize) -> Option<ComponentSnap> {
    let snap = crate::clothing::metadata::scan(base, ped)?;
    let items = snap
        .items
        .iter()
        .filter(|i| i.asset != 0 && i.asset != u32::MAX)
        .map(|i| (i.asset, i.category))
        .collect();
    Some(ComponentSnap {
        outfit_ptr: snap.outfit,
        items,
    })
}

fn same_pair_multiset(a: &[u64], b: &[u64]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut sa = a.to_vec();
    let mut sb = b.to_vec();
    sa.sort_unstable();
    sb.sort_unstable();
    sa == sb
}

fn is_hair_pair(pair: u64, cat: Option<u32>, active_npc_hair: u64) -> bool {
    use crate::tabs::player::clothing_data;
    let id = pair as u32;
    (active_npc_hair != 0 && id == active_npc_hair as u32)
        || cat == Some(CAT_HAIR)
        || matches!(id, 0xb54c_9127 | 0x359a_836e)
        || clothing_data::kit_category(id) == Some(CAT_HAIR)
        || (clothing_data::kit_slots(id) & clothing_data::SLOT_HAIR) != 0
}

fn is_tracked_garment(asset: u32, category: u32) -> bool {
    use crate::tabs::player::clothing_data;
    clothing_data::kit_slots(asset) != 0
        || clothing_data::kit_category(asset).is_some()
        || crate::clothing::config::SWITCHES
            .iter()
            .any(|&(_, cat, _)| cat == category)
}

unsafe fn read_h_obj_rows(base: usize, ped: usize, h_obj: usize) -> Vec<(u64, u32)> {
    worn_pairs(h_obj)
        .unwrap_or_default()
        .into_iter()
        .map(|p| {
            let id = p as u32;
            let cat = crate::tabs::player::clothing_data::kit_category(id)
                .or_else(|| crate::clothing::metadata::kit_category(base, ped, id))
                .unwrap_or(0);
            (p, cat)
        })
        .collect()
}

/// Plans whether `h_obj` (the persistent outfit state handle) must be synced
/// from the ped's live appearance resolver (`resolver + 0x114/+0x118`) before
/// adding or removing the armour vest.
///
/// On fresh story saves, `h_obj` holds stale default kits (e.g. Lucia's
/// Hoodie 02 `0x1BE2FD88` + Cargo Pants 03 `0x5D8591E7`), while the resolver
/// holds the actually rendered story outfit. Rebuilding from the resolver
/// preserves every worn garment (including items hidden by Undress).
fn plan_live_outfit_sync(
    h_obj_rows: &[(u64, u32)],
    live_resolved: Option<&[(u64, u32)]>,
    before_items: Option<&[(u32, u32)]>,
    active_npc_hair: u64,
    exclude_ids: &[u32],
) -> LiveSyncPlan {
    let h_obj_protected: Vec<u64> = h_obj_rows
        .iter()
        .filter_map(|&(p, _)| {
            let id = p as u32;
            (id != 0 && !exclude_ids.contains(&id)).then_some(p)
        })
        .collect();
    let Some(rows) = live_resolved.filter(|r| !r.is_empty()) else {
        return LiveSyncPlan {
            needs_rebuild: false,
            rebuild_pairs: Vec::new(),
            protected: h_obj_protected,
            live_had_vest: false,
        };
    };
    let live_had_vest = rows
        .iter()
        .any(|&(p, _)| exclude_ids.contains(&(p as u32)));

    // Fail closed if any rendered garment cannot be resolved unambiguously in
    // the resolver table (never infer a wear state or drop a rendered piece).
    if let Some(items) = before_items {
        for &(asset, cat) in items {
            if asset == 0
                || asset == u32::MAX
                || exclude_ids.contains(&asset)
                || is_hair_pair(u64::from(asset), (cat != 0).then_some(cat), active_npc_hair)
                || !is_tracked_garment(asset, cat)
            {
                continue;
            }
            let mut matching = rows
                .iter()
                .filter(|&&(p, _)| p as u32 == asset)
                .map(|&(p, _)| p);
            let Some(first) = matching.next() else {
                return LiveSyncPlan {
                    needs_rebuild: false,
                    rebuild_pairs: Vec::new(),
                    protected: h_obj_protected,
                    live_had_vest,
                };
            };
            if matching.any(|p| p != first) {
                return LiveSyncPlan {
                    needs_rebuild: false,
                    rebuild_pairs: Vec::new(),
                    protected: h_obj_protected,
                    live_had_vest,
                };
            }
        }
    }

    let live_clothes: Vec<u64> = rows
        .iter()
        .filter_map(|&(p, cat)| {
            let id = p as u32;
            (id != 0
                && !exclude_ids.contains(&id)
                && !is_hair_pair(p, (cat != 0).then_some(cat), active_npc_hair))
            .then_some(p)
        })
        .collect();
    if live_clothes.is_empty() {
        return LiveSyncPlan {
            needs_rebuild: false,
            rebuild_pairs: Vec::new(),
            protected: h_obj_protected,
            live_had_vest,
        };
    }

    let h_obj_clothes: Vec<u64> = h_obj_rows
        .iter()
        .filter_map(|&(p, cat)| {
            let id = p as u32;
            let resolved_cat = (cat != 0)
                .then_some(cat)
                .or_else(|| rows.iter().find(|&&(rp, rc)| rp as u32 == id && rc != 0).map(|&(_, rc)| rc));
            (id != 0
                && !exclude_ids.contains(&id)
                && !is_hair_pair(p, resolved_cat, active_npc_hair))
            .then_some(p)
        })
        .collect();
    if same_pair_multiset(&live_clothes, &h_obj_clothes) {
        return LiveSyncPlan {
            needs_rebuild: false,
            rebuild_pairs: Vec::new(),
            protected: h_obj_protected,
            live_had_vest,
        };
    }

    let mut rebuild_pairs: Vec<u64> = rows
        .iter()
        .filter_map(|&(p, _)| {
            let id = p as u32;
            if id == 0 || exclude_ids.contains(&id) {
                return None;
            }
            if active_npc_hair != 0 && id == active_npc_hair as u32 {
                return None;
            }
            Some(p)
        })
        .collect();
    if active_npc_hair != 0 {
        for &(p, cat) in h_obj_rows {
            let id = p as u32;
            if id != 0
                && id != active_npc_hair as u32
                && !exclude_ids.contains(&id)
                && is_hair_pair(p, (cat != 0).then_some(cat), 0)
                && !rebuild_pairs.contains(&p)
            {
                rebuild_pairs.push(p);
            }
        }
    }
    LiveSyncPlan {
        needs_rebuild: true,
        protected: rebuild_pairs.clone(),
        rebuild_pairs,
        live_had_vest,
    }
}

unsafe fn sync_h_obj_to_live(
    handle: u32,
    h_obj: usize,
    plan: &LiveSyncPlan,
) -> Result<bool, &'static str> {
    if !plan.needs_rebuild {
        return Ok(false);
    }
    let old_pairs = worn_pairs(h_obj).unwrap_or_default();
    let old_refs = outfit_refs_count(h_obj);
    let rollback = |old_pairs: &[u64], old_refs: Option<u32>| {
        let _ = take_kits(h_obj, |_| true);
        let _ = restore_outfit_pairs(handle, h_obj, old_pairs);
        if let Some(count) = old_refs {
            set_outfit_refs_count(h_obj, count);
        }
    };
    if take_kits(h_obj, |_| true).is_none() {
        return Err("sync_clear_failed");
    }
    clear_outfit_refs(h_obj);
    for &pair in &plan.rebuild_pairs {
        if call_native(NAT_EQUIP_KIT, &[u64::from(handle), pair]).is_none() {
            rollback(&old_pairs, old_refs);
            return Err("sync_equip_failed");
        }
    }
    for &pair in &plan.rebuild_pairs {
        let id = pair as u32;
        let want = (pair >> 32) as u32;
        if equipped_kit_state(h_obj, id) != Some(want) {
            rollback(&old_pairs, old_refs);
            return Err("sync_verify_failed");
        }
    }
    Ok(true)
}

unsafe fn restore_protected_pairs(handle: u32, h_obj: usize, protected: &[u64]) {
    for &pair in protected {
        let id = pair as u32;
        let want = (pair >> 32) as u32;
        if equipped_kit_state(h_obj, id) == Some(want) {
            continue;
        }
        let _ = call_native(NAT_EQUIP_KIT, &[u64::from(handle), pair]);
    }
}

fn component_slot_name(asset: u32, category: u32) -> String {
    let cat_name = crate::clothing::config::name(category);
    if cat_name != "unknown" {
        return cat_name.to_string();
    }
    let slots = crate::tabs::player::clothing_data::kit_slots(asset);
    if slots != 0 {
        let mut parts = Vec::new();
        if slots & crate::tabs::player::clothing_data::SLOT_TOP != 0 {
            parts.push("top");
        }
        if slots & crate::tabs::player::clothing_data::SLOT_BOTTOM != 0 {
            parts.push("bottom");
        }
        if slots & crate::tabs::player::clothing_data::SLOT_SHOES != 0 {
            parts.push("shoes");
        }
        if slots & crate::tabs::player::clothing_data::SLOT_HAT != 0 {
            parts.push("hat");
        }
        if slots & crate::tabs::player::clothing_data::SLOT_GLASSES != 0 {
            parts.push("glasses");
        }
        if slots & crate::tabs::player::clothing_data::SLOT_HAIR != 0 {
            parts.push("hair");
        }
        if !parts.is_empty() {
            return parts.join("+");
        }
    }
    if category != 0 {
        format!("0x{category:08X}")
    } else {
        format!("0x{asset:08X}")
    }
}

/// Compares rendered component lists before and after an armour vest change,
/// ignoring the armour vest IDs themselves and ignoring component reordering.
fn compare_outfit_components(
    before: Option<&[(u32, u32)]>,
    after: Option<&[(u32, u32)]>,
) -> (bool, Vec<String>) {
    let (Some(before), Some(after)) = (before, after) else {
        return (false, vec!["scan_unavailable".to_string()]);
    };
    let mut a: Vec<(u32, u32)> = before
        .iter()
        .copied()
        .filter(|&(asset, _)| asset != 0 && asset != u32::MAX && !BODY_ARMOUR_IDS.contains(&asset))
        .collect();
    let mut b: Vec<(u32, u32)> = after
        .iter()
        .copied()
        .filter(|&(asset, _)| asset != 0 && asset != u32::MAX && !BODY_ARMOUR_IDS.contains(&asset))
        .collect();
    a.sort_unstable();
    b.sort_unstable();
    let mut changed = BTreeSet::new();
    let (mut i, mut j) = (0usize, 0usize);
    while i < a.len() && j < b.len() {
        if a[i] == b[j] {
            i += 1;
            j += 1;
        } else if a[i] < b[j] {
            changed.insert(component_slot_name(a[i].0, a[i].1));
            i += 1;
        } else {
            changed.insert(component_slot_name(b[j].0, b[j].1));
            j += 1;
        }
    }
    while i < a.len() {
        changed.insert(component_slot_name(a[i].0, a[i].1));
        i += 1;
    }
    while j < b.len() {
        changed.insert(component_slot_name(b[j].0, b[j].1));
        j += 1;
    }
    let slots: Vec<String> = changed.into_iter().collect();
    (slots.is_empty(), slots)
}

fn format_outfit_verdict(kept: bool, changed: &[String]) -> String {
    format!("outfit_kept={kept} changed=[{}]", changed.join(","))
}

fn live_vest_settled(
    after: Option<&ComponentSnap>,
    before_outfit_ptr: usize,
    expect_vest: Option<u32>,
) -> bool {
    let Some(after) = after else {
        return false;
    };
    let outfit_rebuilt = before_outfit_ptr != 0
        && after.outfit_ptr != 0
        && after.outfit_ptr != before_outfit_ptr;
    match expect_vest {
        Some(vest) => after.items.iter().any(|&(a, _)| a == vest) || outfit_rebuilt,
        None => {
            let still_has_vest = after
                .items
                .iter()
                .any(|&(a, _)| BODY_ARMOUR_IDS.contains(&a));
            !still_has_vest && (before_outfit_ptr == 0 || after.outfit_ptr == 0 || outfit_rebuilt)
        }
    }
}

unsafe fn read_armour_vitals(me: [u64; 2]) -> (f32, f32) {
    let cur = call_native(NAT_GET_PED_VITAL, &[me[0], me[1], VITAL_ARMOUR])
        .map(|o| f32::from_bits(o[0] as u32))
        .filter(|v| valid_vital(*v))
        .unwrap_or(0.0);
    let max = call_native(NAT_GET_PED_VITAL_MAX, &[me[0], me[1], VITAL_ARMOUR])
        .map(|o| f32::from_bits(o[0] as u32))
        .filter(|v| valid_vital(*v))
        .unwrap_or(0.0);
    (cur, max)
}

fn store_armour_readback(cur: f32, max: f32) {
    ARMOUR_CUR_BITS.store(cur.max(0.0).to_bits(), Ordering::Release);
    ARMOUR_MAX_BITS.store(max.max(0.0).to_bits(), Ordering::Release);
}

/// Preview/screenshot fixture only (offline preview process).
pub fn preview_armour(cur: f32, max: f32) {
    CAP_ARMOUR.store(true, Ordering::Release);
    store_armour_readback(cur, max);
}

unsafe fn armour_profile(me: [u64; 2]) {
    let _ = call_native(
        NAT_ARMOUR_PROFILE,
        &[me[0], me[1], u64::from(PROFILE_STANDARD_PLAYER_ARMOUR)],
    );
}

unsafe fn fill_vitals(me: [u64; 2]) {
    for vital in 0u64..6u64 {
        if let Some(o) = call_native(NAT_GET_PED_VITAL_MAX, &[me[0], me[1], vital]) {
            let max = f32::from_bits(o[0] as u32);
            if valid_vital(max) && max > 0.0 {
                let _ = call_native(NAT_SET_PED_VITAL, &[me[0], me[1], fbits(max), vital]);
            }
        }
    }
}

unsafe fn armour_log(line: &str) {
    crate::log_tagged("player", &format!("player: Armour vest {line}"));
}

fn profile_done(max: f32, now: u64, until: u64) -> bool {
    max > 0.5 || now >= until
}

/// Syncs the persistent outfit state with the live worn outfit, equips the
/// protagonist's visible armour vest kit, restores every protected garment and
/// starts the live outfit push. Logs one failed line and returns Idle only when
/// the vest could not be installed; success is logged by the Vest phase.
unsafe fn install_vest(
    me: [u64; 2],
    base: usize,
    ped: usize,
    before: (f32, f32),
    before_snap: Option<ComponentSnap>,
) -> ArmourPhase {
    let now = GetTickCount64();
    let male = native_bool(NAT_IS_PED_MALE, &[me[0], me[1]]).unwrap_or(true);
    let vest = if male { ARMOUR_VEST_MALE } else { ARMOUR_VEST_FEMALE };
    let Some((handle, h_obj)) = outfit_state_handle(ped) else {
        let (cur, max) = read_armour_vitals(me);
        store_armour_readback(cur, max);
        let after_snap = capture_components(base, ped);
        let (kept, changed) = compare_outfit_components(
            before_snap.as_ref().map(|s| s.items.as_slice()),
            after_snap.as_ref().map(|s| s.items.as_slice()),
        );
        let verdict = format_outfit_verdict(kept, &changed);
        armour_log(&format!(
            "{verdict} action=armour_vest path=kit vest=0x{vest:08X} result=failed reason=no_outfit_handle before={:.0}/{:.0} readback={cur:.0}/{max:.0}",
            before.0, before.1
        ));
        return ArmourPhase::Idle;
    };
    let live_now = capture_components(base, ped);
    let pre_vest_snap = before_snap.or_else(|| live_now.clone());
    let sync_snap = live_now.as_ref().or(pre_vest_snap.as_ref());
    let h_obj_rows = read_h_obj_rows(base, ped, h_obj);
    let live_resolved = sync_snap.and_then(|s| read_resolved_outfit_rows(s.outfit_ptr));
    let plan = plan_live_outfit_sync(
        &h_obj_rows,
        live_resolved.as_deref(),
        sync_snap.map(|s| s.items.as_slice()),
        active_npc_hair_pair(),
        &BODY_ARMOUR_IDS,
    );
    let rebuilt = match sync_h_obj_to_live(handle, h_obj, &plan) {
        Ok(did) => did,
        Err(reason) => {
            let (cur, max) = read_armour_vitals(me);
            store_armour_readback(cur, max);
            let after_snap = capture_components(base, ped);
            let (kept, changed) = compare_outfit_components(
                pre_vest_snap.as_ref().map(|s| s.items.as_slice()),
                after_snap.as_ref().map(|s| s.items.as_slice()),
            );
            let verdict = format_outfit_verdict(kept, &changed);
            armour_log(&format!(
                "{verdict} action=armour_vest path=kit vest=0x{vest:08X} rebuilt=false result=failed reason={reason} before={:.0}/{:.0} readback={cur:.0}/{max:.0}",
                before.0, before.1
            ));
            return ArmourPhase::Idle;
        }
    };
    let mut invoked = false;
    for wear in [KIT_STATE_BASE, 0u32] {
        let pair = ((u64::from(wear)) << 32) | u64::from(vest);
        let ok = call_native(NAT_EQUIP_KIT, &[u64::from(handle), pair]).is_some();
        if ok {
            invoked = true;
            if equipped_kit_state(h_obj, vest).is_some() {
                break;
            }
        }
    }
    if !invoked {
        let (cur, max) = read_armour_vitals(me);
        store_armour_readback(cur, max);
        let after_snap = capture_components(base, ped);
        let (kept, changed) = compare_outfit_components(
            pre_vest_snap.as_ref().map(|s| s.items.as_slice()),
            after_snap.as_ref().map(|s| s.items.as_slice()),
        );
        let verdict = format_outfit_verdict(kept, &changed);
        armour_log(&format!(
            "{verdict} action=armour_vest path=kit vest=0x{vest:08X} rebuilt={rebuilt} result=failed reason=kit_refused before={:.0}/{:.0} readback={cur:.0}/{max:.0}",
            before.0, before.1
        ));
        return ArmourPhase::Idle;
    }
    restore_protected_pairs(handle, h_obj, &plan.protected);
    let push = outfit_live_push_start(base, ped, handle, h_obj);
    let (c2, m2) = read_armour_vitals(me);
    store_armour_readback(c2, m2);
    if m2 > 0.5 {
        fill_vitals(me);
    }
    let vest_before_snap = match (pre_vest_snap, live_now) {
        (Some(mut snap), Some(now_snap)) => {
            snap.outfit_ptr = now_snap.outfit_ptr;
            Some(snap)
        }
        (Some(snap), None) => Some(snap),
        (None, now_snap) => now_snap,
    };
    ArmourPhase::Vest {
        ped,
        me,
        until: now.saturating_add(VEST_WAIT_MS),
        vest,
        rebuilt,
        push,
        push_until: now.saturating_add(PUSH_WAIT_MS),
        push_ok: if push.is_none() { Some(false) } else { None },
        verify_until: None,
        before,
        before_snap: vest_before_snap,
    }
}

unsafe fn start_give(me: [u64; 2], base: usize) -> ArmourPhase {
    let Some((ped, _)) = local_ped(base) else {
        armour_log("outfit_kept=false changed=[no_player] action=armour_vest path=profile result=no_player readback=-");
        return ArmourPhase::Idle;
    };
    let before_snap = capture_components(base, ped);
    let (cur, max) = read_armour_vitals(me);
    store_armour_readback(cur, max);
    armour_profile(me);
    if max > 0.5 {
        fill_vitals(me);
        return install_vest(me, base, ped, (cur, max), before_snap);
    }
    ArmourPhase::Profile {
        ped,
        me,
        until: GetTickCount64().saturating_add(PROFILE_WAIT_MS),
        before: (cur, max),
        before_snap,
    }
}

unsafe fn start_remove(me: [u64; 2], base: usize) -> ArmourPhase {
    let Some((ped, _)) = local_ped(base) else {
        armour_log("outfit_kept=false changed=[no_player] action=remove_armour_vest path=kit result=no_player readback=-");
        return ArmourPhase::Idle;
    };
    let before_snap = capture_components(base, ped);
    let (cur, max) = read_armour_vitals(me);
    let mut removed = 0usize;
    let mut rebuilt = false;
    let mut push = None;
    if let Some((handle, h_obj)) = outfit_state_handle(ped) {
        let h_obj_rows = read_h_obj_rows(base, ped, h_obj);
        let live_resolved = before_snap
            .as_ref()
            .and_then(|s| read_resolved_outfit_rows(s.outfit_ptr));
        let plan = plan_live_outfit_sync(
            &h_obj_rows,
            live_resolved.as_deref(),
            before_snap.as_ref().map(|s| s.items.as_slice()),
            active_npc_hair_pair(),
            &BODY_ARMOUR_IDS,
        );
        if plan.needs_rebuild {
            match sync_h_obj_to_live(handle, h_obj, &plan) {
                Ok(did) => {
                    rebuilt = did;
                    if plan.live_had_vest {
                        removed = 1;
                    }
                }
                Err(reason) => {
                    let _ = call_native(NAT_SET_PED_VITAL, &[me[0], me[1], fbits(0.0), VITAL_ARMOUR]);
                    let (c2, m2) = read_armour_vitals(me);
                    store_armour_readback(c2, m2);
                    let after_snap = capture_components(base, ped);
                    let (kept, changed) = compare_outfit_components(
                        before_snap.as_ref().map(|s| s.items.as_slice()),
                        after_snap.as_ref().map(|s| s.items.as_slice()),
                    );
                    let verdict = format_outfit_verdict(kept, &changed);
                    armour_log(&format!(
                        "{verdict} action=remove_armour_vest path=kit removed=0 rebuilt=false result=failed reason={reason} before={cur:.0}/{max:.0} readback={c2:.0}/{m2:.0}"
                    ));
                    return ArmourPhase::Idle;
                }
            }
        } else if let Some(list) = take_kits(h_obj, |id| BODY_ARMOUR_IDS.contains(&id)) {
            removed = list.len();
        }
        if removed > 0 {
            push = outfit_live_push_start(base, ped, handle, h_obj);
        }
    }
    let _ = call_native(NAT_SET_PED_VITAL, &[me[0], me[1], fbits(0.0), VITAL_ARMOUR]);
    if push.is_none() {
        let (c2, m2) = read_armour_vitals(me);
        store_armour_readback(c2, m2);
        let after_snap = capture_components(base, ped);
        let (kept, changed) = compare_outfit_components(
            before_snap.as_ref().map(|s| s.items.as_slice()),
            after_snap.as_ref().map(|s| s.items.as_slice()),
        );
        let verdict = format_outfit_verdict(kept, &changed);
        armour_log(&format!(
            "{verdict} action=remove_armour_vest path=kit removed={removed} rebuilt={rebuilt} before={cur:.0}/{max:.0} readback={c2:.0}/{m2:.0} visible_push=false result=ok"
        ));
        return ArmourPhase::Idle;
    }
    ArmourPhase::Remove {
        ped,
        me,
        until: GetTickCount64().saturating_add(REMOVE_WAIT_MS),
        rebuilt,
        push,
        push_ok: false,
        verify_until: None,
        removed,
        before: (cur, max),
        before_snap,
    }
}

/// Runs on the script fiber once per frame.
pub unsafe fn armour_tick(me: [u64; 2], base: usize, frame: u32) {
    if !can_armour() {
        return;
    }
    if frame % ARMOUR_REFRESH_TICKS == 0 {
        let (cur, max) = read_armour_vitals(me);
        store_armour_readback(cur, max);
    }
    let (phase, cmd) = {
        let mut g = ARMOUR.lock().unwrap_or_else(|e| e.into_inner());
        let phase = std::mem::replace(&mut g.phase, ArmourPhase::Idle);
        let cmd = if matches!(phase, ArmourPhase::Idle) {
            g.pending.take()
        } else {
            None
        };
        (phase, cmd)
    };
    let now = GetTickCount64();
    let next = match phase {
        ArmourPhase::Idle => match cmd {
            Some(ArmourCmd::Give) => start_give(me, base),
            Some(ArmourCmd::Remove) => start_remove(me, base),
            None => ArmourPhase::Idle,
        },
        ArmourPhase::Profile {
            ped,
            me: pme,
            until,
            before,
            before_snap,
        } => {
            let same_ped = local_ped(base).map(|(p, _)| p) == Some(ped) && pme == me;
            if !same_ped {
                armour_log(&format!(
                    "outfit_kept=false changed=[player_changed] action=armour_vest path=profile result=cancelled reason=player_changed before={:.0}/{:.0} readback=-",
                    before.0, before.1
                ));
                ArmourPhase::Idle
            } else {
                let (cur, max) = read_armour_vitals(me);
                if profile_done(max, now, until) {
                    if max > 0.5 {
                        fill_vitals(me);
                    } else {
                        store_armour_readback(cur, max);
                    }
                    // Even when the armour profile already reports capacity,
                    // Apply must still equip the visible vest kit.
                    install_vest(me, base, ped, before, before_snap)
                } else {
                    ArmourPhase::Profile {
                        ped,
                        me,
                        until,
                        before,
                        before_snap,
                    }
                }
            }
        }
        ArmourPhase::Vest {
            ped,
            me: pme,
            until,
            vest,
            rebuilt,
            mut push,
            push_until,
            mut push_ok,
            mut verify_until,
            before,
            before_snap,
        } => {
            let same_ped = local_ped(base).map(|(p, _)| p) == Some(ped) && pme == me;
            if !same_ped {
                if let Some(dest) = push.take() {
                    outfit_live_push_release(dest);
                }
                armour_log(&format!(
                    "outfit_kept=false changed=[player_changed] action=armour_vest path=kit vest=0x{vest:08X} rebuilt={rebuilt} result=cancelled reason=player_changed before={:.0}/{:.0} readback=-",
                    before.0, before.1
                ));
                ArmourPhase::Idle
            } else {
                if let Some(dest) = push {
                    match outfit_live_push_poll(ped, dest) {
                        1 => {
                            outfit_live_push_release(dest);
                            push = None;
                            push_ok = Some(true);
                            verify_until = Some(now.saturating_add(VERIFY_WAIT_MS));
                        }
                        2 => {
                            outfit_live_push_release(dest);
                            push = None;
                            push_ok = Some(false);
                        }
                        _ => {
                            if now >= push_until {
                                outfit_live_push_release(dest);
                                push = None;
                                push_ok = Some(false);
                            }
                        }
                    }
                }
                let (cur, max) = read_armour_vitals(me);
                if max > 0.5 {
                    if cur < max - 0.5 {
                        fill_vitals(me);
                    }
                    let (c2, m2) = read_armour_vitals(me);
                    store_armour_readback(c2, m2);
                    if push.is_none() {
                        let after_snap = capture_components(base, ped);
                        let before_ptr = before_snap.as_ref().map_or(0, |s| s.outfit_ptr);
                        let settled = push_ok != Some(true)
                            || live_vest_settled(after_snap.as_ref(), before_ptr, Some(vest))
                            || verify_until.is_none_or(|t| now >= t);
                        if settled {
                            if push_ok == Some(true) {
                                outfit_watch_rebase(base);
                            }
                            let (kept, changed) = compare_outfit_components(
                                before_snap.as_ref().map(|s| s.items.as_slice()),
                                after_snap.as_ref().map(|s| s.items.as_slice()),
                            );
                            let verdict = format_outfit_verdict(kept, &changed);
                            let result = if push_ok == Some(true) {
                                "result=ok"
                            } else {
                                "result=failed reason=visible_push_failed"
                            };
                            armour_log(&format!(
                                "{verdict} action=armour_vest path=kit vest=0x{vest:08X} rebuilt={rebuilt} {result} before={:.0}/{:.0} readback={c2:.0}/{m2:.0} visible_push={}",
                                before.0,
                                before.1,
                                push_ok.unwrap_or(false)
                            ));
                            ArmourPhase::Idle
                        } else {
                            ArmourPhase::Vest {
                                ped,
                                me,
                                until,
                                vest,
                                rebuilt,
                                push,
                                push_until,
                                push_ok,
                                verify_until,
                                before,
                                before_snap,
                            }
                        }
                    } else {
                        ArmourPhase::Vest {
                            ped,
                            me,
                            until,
                            vest,
                            rebuilt,
                            push,
                            push_until,
                            push_ok,
                            verify_until,
                            before,
                            before_snap,
                        }
                    }
                } else if now >= until {
                    if let Some(dest) = push.take() {
                        outfit_live_push_release(dest);
                    }
                    store_armour_readback(cur, max);
                    let after_snap = capture_components(base, ped);
                    let (kept, changed) = compare_outfit_components(
                        before_snap.as_ref().map(|s| s.items.as_slice()),
                        after_snap.as_ref().map(|s| s.items.as_slice()),
                    );
                    let verdict = format_outfit_verdict(kept, &changed);
                    armour_log(&format!(
                        "{verdict} action=armour_vest path=kit vest=0x{vest:08X} rebuilt={rebuilt} result=failed reason=no_armour_readback before={:.0}/{:.0} readback={cur:.0}/{max:.0} visible_push={}",
                        before.0,
                        before.1,
                        push_ok.unwrap_or(false)
                    ));
                    ArmourPhase::Idle
                } else {
                    ArmourPhase::Vest {
                        ped,
                        me,
                        until,
                        vest,
                        rebuilt,
                        push,
                        push_until,
                        push_ok,
                        verify_until,
                        before,
                        before_snap,
                    }
                }
            }
        }
        ArmourPhase::Remove {
            ped,
            me: pme,
            until,
            rebuilt,
            mut push,
            mut push_ok,
            mut verify_until,
            removed,
            before,
            before_snap,
        } => {
            let same_ped = local_ped(base).map(|(p, _)| p) == Some(ped) && pme == me;
            if !same_ped {
                if let Some(dest) = push.take() {
                    outfit_live_push_release(dest);
                }
                armour_log(&format!(
                    "outfit_kept=false changed=[player_changed] action=remove_armour_vest path=kit removed={removed} rebuilt={rebuilt} result=cancelled reason=player_changed before={:.0}/{:.0} readback=-",
                    before.0, before.1
                ));
                ArmourPhase::Idle
            } else {
                if let Some(dest) = push {
                    match outfit_live_push_poll(ped, dest) {
                        1 => {
                            outfit_live_push_release(dest);
                            push = None;
                            push_ok = true;
                            verify_until = Some(now.saturating_add(VERIFY_WAIT_MS));
                        }
                        2 => {
                            outfit_live_push_release(dest);
                            push = None;
                        }
                        _ => {
                            if now >= until {
                                outfit_live_push_release(dest);
                                push = None;
                            }
                        }
                    }
                }
                if push.is_none() {
                    let after_snap = capture_components(base, ped);
                    let before_ptr = before_snap.as_ref().map_or(0, |s| s.outfit_ptr);
                    let settled = !push_ok
                        || live_vest_settled(after_snap.as_ref(), before_ptr, None)
                        || verify_until.is_none_or(|t| now >= t);
                    if settled {
                        if push_ok {
                            outfit_watch_rebase(base);
                        }
                        let (c2, m2) = read_armour_vitals(me);
                        store_armour_readback(c2, m2);
                        let (kept, changed) = compare_outfit_components(
                            before_snap.as_ref().map(|s| s.items.as_slice()),
                            after_snap.as_ref().map(|s| s.items.as_slice()),
                        );
                        let verdict = format_outfit_verdict(kept, &changed);
                        armour_log(&format!(
                            "{verdict} action=remove_armour_vest path=kit removed={removed} rebuilt={rebuilt} before={:.0}/{:.0} readback={c2:.0}/{m2:.0} visible_push={push_ok} result=ok",
                            before.0, before.1
                        ));
                        ArmourPhase::Idle
                    } else {
                        ArmourPhase::Remove {
                            ped,
                            me,
                            until,
                            rebuilt,
                            push,
                            push_ok,
                            verify_until,
                            removed,
                            before,
                            before_snap,
                        }
                    }
                } else {
                    ArmourPhase::Remove {
                        ped,
                        me,
                        until,
                        rebuilt,
                        push,
                        push_ok,
                        verify_until,
                        removed,
                        before,
                        before_snap,
                    }
                }
            }
        }
    };
    store_phase(next);
}

fn store_phase(phase: ArmourPhase) {
    let mut g = ARMOUR.lock().unwrap_or_else(|e| e.into_inner());
    let busy = !matches!(phase, ArmourPhase::Idle) || g.pending.is_some();
    g.phase = phase;
    ARMOUR_BUSY.store(busy, Ordering::Release);
}

// ---- Everyone Ignores You ------------------------------------------------------

static IGNORE_APPLIED: AtomicBool = AtomicBool::new(false);
static IGNORE_SCAN_MS: AtomicU64 = AtomicU64::new(0);
static IGNORE_STOP_LOGGED: AtomicBool = AtomicBool::new(false);
static IGNORE_FAIL_LOGGED: AtomicBool = AtomicBool::new(false);

unsafe fn stop_nearby_fights(me: [u64; 2]) {
    if !CAP_STOP_FIGHT.load(Ordering::Acquire) {
        return;
    }
    let Some(center) = coords(me) else {
        return;
    };
    let mut buf = [0u64; 8];
    if call_native(
        NAT_GET_PED_NEARBY_PEDS,
        &[me[0], me[1], buf.as_mut_ptr() as u64, u64::MAX],
    )
    .is_none()
    {
        return;
    }
    let arr = buf[0] as usize;
    if !plausible_ptr(arr) {
        return;
    }
    let count = safe_read::<u64>(arr.wrapping_add(0x10)).unwrap_or(0);
    if count == 0 || count > 512 {
        return;
    }
    let mut stopped = 0usize;
    for i in 0..count {
        if stopped >= 48 {
            break;
        }
        let idx = arr.wrapping_add(0x28 + (i as usize) * 16);
        let Some(a) = safe_read::<u64>(idx) else {
            break;
        };
        let Some(b) = safe_read::<u64>(idx.wrapping_add(8)) else {
            break;
        };
        if a == 0 && b == 0 {
            continue;
        }
        let ped = [a, b];
        if ped == me {
            continue;
        }
        if !native_bool(NAT_DOES_ENTITY_EXIST, &ped).unwrap_or(false) {
            continue;
        }
        if native_bool(NAT_IS_PED_A_PLAYER, &ped).unwrap_or(true) {
            continue;
        }
        if !native_bool(NAT_IS_ENTITY_A_PED, &ped).unwrap_or(false) {
            continue;
        }
        let Some(pos) = coords(ped) else { continue };
        let dx = pos[0] - center[0];
        let dy = pos[1] - center[1];
        let dz = pos[2] - center[2];
        if dx * dx + dy * dy + dz * dz > 120.0 * 120.0 {
            continue;
        }
        if !native_bool(NAT_IS_PED_IN_COMBAT, &[ped[0], ped[1], me[0], me[1]]).unwrap_or(false) {
            continue;
        }
        let _ = call_native(NAT_REMOVE_TARGET, &[ped[0], ped[1], me[0], me[1]]);
        let _ = call_native(NAT_CLEAR_PED_TASKS, &[ped[0], ped[1], 0, 0]);
        stopped += 1;
    }
    if stopped > 0 && !IGNORE_STOP_LOGGED.swap(true, Ordering::AcqRel) {
        crate::log_tagged(
            "player",
            &format!(
                "player: Everyone Ignores You: {stopped} ped(s) fighting you were told to stop (logged once a session)"
            ),
        );
    }
}

/// Runs on the script fiber once per frame.
pub unsafe fn ignore_tick(me: [u64; 2], _base: usize, frame: u32) {
    if !can_ignore() {
        return;
    }
    let desired = everyone_ignores();
    let applied = IGNORE_APPLIED.load(Ordering::Acquire);
    let mut changed_now = false;
    if desired != applied || (desired && frame % 4 == 0) {
        let ped_ok = call_native(
            NAT_SET_EVERYONE_IGNORE_PLAYER,
            &[me[0], me[1], u64::from(desired)],
        )
        .is_some();
        let index_ok = call_native(NAT_GET_PLAYER_INDEX, &[])
            .map(|idx| (idx[0] as u32) as u64)
            .map(|idx| {
                call_native(
                    NAT_SET_EVERYONE_IGNORE_PLAYER,
                    &[idx, u64::from(desired)],
                )
                .is_some()
            })
            .unwrap_or(false);
        if desired != applied {
            if ped_ok || index_ok {
                IGNORE_APPLIED.store(desired, Ordering::Release);
                IGNORE_FAIL_LOGGED.store(false, Ordering::Release);
                crate::log_tagged(
                    "player",
                    &format!(
                        "player: Everyone Ignores You applied: on={desired} ped_ok={ped_ok} index_ok={index_ok}"
                    ),
                );
                changed_now = true;
            } else if !IGNORE_FAIL_LOGGED.swap(true, Ordering::AcqRel) {
                crate::log_tagged(
                    "player",
                    &format!(
                        "player: Everyone Ignores You failed: on={desired} ped_ok={ped_ok} index_ok={index_ok}"
                    ),
                );
            }
        }
    }
    if desired && IGNORE_APPLIED.load(Ordering::Acquire) {
        let now = GetTickCount64();
        let last = IGNORE_SCAN_MS.load(Ordering::Acquire);
        if changed_now || now.saturating_sub(last) >= 500 {
            IGNORE_SCAN_MS.store(now, Ordering::Release);
            stop_nearby_fights(me);
        }
    }
}

// ---- Super Jump + Explosive Landing -----------------------------------------------

const GRAVITY: f32 = 9.81;
const LIFT_TIME: f32 = 0.12;
const SAFE_FALL: f32 = 15.0;
const LAND_SPEED: f32 = 12.0;
const PUSH_P: f32 = 0.8;
const PUSH_I_GROUND: f32 = 4.0;
const PUSH_I_UP: f32 = 2.0;
const PUSH_MAX: f32 = 20.0;
const RAGDOLL_BLOCK: u64 = 0x0003_EFFF; // all causes except allow-block-dead-ped

struct Jump {
    ped: [u64; 2],
    active: bool,
    lifted: bool,
    in_air: f32,
    landed: f32,
    flight: f32,
    up: f32,
    hx: f32,
    hy: f32,
    carry: bool,
    blocked: u8,
    last_pos: [f32; 3],
    top_z: f32,
    ix: f32,
    iy: f32,
    iz: f32,
    prev_v: [f32; 3],
    have_prev_v: bool,
    touched: bool,
    ready_again: bool,
    blasted: bool,
}

impl Jump {
    const fn new() -> Self {
        Self {
            ped: [0; 2],
            active: false,
            lifted: false,
            in_air: 0.0,
            landed: 0.0,
            flight: 0.0,
            up: 0.0,
            hx: 0.0,
            hy: 0.0,
            carry: false,
            blocked: 0,
            last_pos: [0.0; 3],
            top_z: 0.0,
            ix: 0.0,
            iy: 0.0,
            iz: 0.0,
            prev_v: [0.0; 3],
            have_prev_v: false,
            touched: false,
            ready_again: false,
            blasted: false,
        }
    }
}

static JUMP: Mutex<Jump> = Mutex::new(Jump::new());
static JUMP_LAST_MS: AtomicU64 = AtomicU64::new(0);

#[repr(C, align(16))]
struct Aligned4([f32; 4]);

unsafe fn ground_z_at(x: f32, y: f32) -> Option<f32> {
    let mut found = Aligned4([0.0; 4]);
    let mut normal = Aligned4([0.0; 4]);
    let ok = call_native(
        NAT_GET_GROUND_Z_NORMAL,
        &[
            pack_f32(x, y),
            fbits(1000.0),
            found.0.as_mut_ptr() as u64,
            normal.0.as_mut_ptr() as u64,
        ],
    )
    .map(|o| (o[0] & 0xFF) != 0)
    .unwrap_or(false);
    if ok && found.0[0].is_finite() && found.0[0].abs() < 100_000.0 {
        Some(found.0[0])
    } else {
        None
    }
}

pub(crate) static JUMP_PROTECTED: AtomicBool = AtomicBool::new(false);

unsafe fn jump_protect_on(me: [u64; 2]) {
    let _ = call_native(NAT_SET_ENTITY_INVINCIBLE, &[me[0], me[1], 1]);
    let _ = call_native(NAT_SET_ENTITY_CAN_BE_DAMAGED, &[me[0], me[1], 0]);
    JUMP_PROTECTED.store(true, Ordering::Release);
    let _ = call_native(
        NAT_SET_PED_CAN_RAGDOLL_FROM_PLAYER_IMPACT,
        &[me[0], me[1], 0],
    );
    let _ = call_native(NAT_SET_RAGDOLL_BLOCKING_FLAGS, &[me[0], me[1], RAGDOLL_BLOCK]);
}

unsafe fn jump_protect_off(me: [u64; 2]) {
    if !crate::player::invincible() {
        let _ = call_native(NAT_SET_ENTITY_INVINCIBLE, &[me[0], me[1], 0]);
        let _ = call_native(NAT_SET_ENTITY_CAN_BE_DAMAGED, &[me[0], me[1], 1]);
    }
    JUMP_PROTECTED.store(false, Ordering::Release);
    // Only Super Jump owns the impact override and blocking mask.
    let _ = call_native(
        NAT_SET_PED_CAN_RAGDOLL_FROM_PLAYER_IMPACT,
        &[me[0], me[1], 1],
    );
    let _ = call_native(
        NAT_CLEAR_RAGDOLL_BLOCKING_FLAGS,
        &[me[0], me[1], RAGDOLL_BLOCK],
    );
}

unsafe fn jump_end(j: &mut Jump) {
    if j.active {
        jump_protect_off(j.ped);
    }
    j.active = false;
    j.lifted = false;
    j.have_prev_v = false;
}

unsafe fn jump_taken_over(me: [u64; 2]) -> bool {
    if crate::player::noclip() || crate::player::freeze_self() {
        return true;
    }
    if native_bool(NAT_IS_PED_DEAD_OR_DYING, &[me[0], me[1], 1]).unwrap_or(false) {
        return true;
    }
    if !native_bool(NAT_IS_PED_ON_FOOT, &me).unwrap_or(true) {
        return true;
    }
    if native_bool(NAT_IS_PED_SWIMMING, &me).unwrap_or(false)
        || native_bool(NAT_IS_PED_CLIMBING, &me).unwrap_or(false)
        || native_bool(NAT_IS_PED_RAGDOLL, &me).unwrap_or(false)
    {
        return true;
    }
    false
}

unsafe fn landing_explosion(at: [f32; 3], height: f32) {
    let h = height.clamp(2.0, 50.0);
    let feet = at[2] - 1.0;
    let scale = 0.5 + h / 10.0;
    let shake = (0.5 + h / 20.0).min(3.0);
    let _ = call_native(
        NAT_ADD_EXPLOSION,
        &[
            pack_f32(at[0], at[1]),
            fbits(feet),
            0,
            fbits(scale),
            1,
            0,
            fbits(shake),
        ],
    );
    let ring = if h >= 8.0 {
        (3 + (h / 10.0) as i32).clamp(3, 8)
    } else {
        0
    };
    let radius = 1.5 + h * 0.12;
    for i in 0..ring {
        let angle = std::f32::consts::TAU * (i as f32) / (ring as f32);
        let x = at[0] + radius * angle.cos();
        let y = at[1] + radius * angle.sin();
        let z = match ground_z_at(x, y) {
            Some(gz) if gz > feet - 3.0 && gz < feet + 1.5 => gz,
            _ => feet,
        };
        let _ = call_native(
            NAT_ADD_EXPLOSION,
            &[
                pack_f32(x, y),
                fbits(z),
                0,
                fbits(scale * 0.6),
                0,
                0,
                fbits(0.0),
            ],
        );
    }
    crate::log_tagged(
        "player",
        &format!(
            "player: Explosive Landing path=ADD_EXPLOSION height={h:.0}m blasts={} scale={scale:.1} ring={ring} radius={radius:.1}m result=ok",
            1 + ring
        ),
    );
}

// Pure-ish helper for tests: does a blast fire for this landing drop?
pub fn explosive_landing_fires(drop: f32, already_blasted: bool, enabled: bool) -> bool {
    enabled && !already_blasted && drop >= 1.5
}

fn clamp_push(v: f32) -> f32 {
    v.clamp(-PUSH_MAX, PUSH_MAX)
}

/// Runs on the script fiber once per frame while a player ped exists.
pub unsafe fn jump_tick(me: [u64; 2], _frame: u32) {
    if !can_jump() {
        let mut j = JUMP.lock().unwrap_or_else(|e| e.into_inner());
        if j.active {
            jump_protect_off(j.ped);
            *j = Jump::new();
        }
        return;
    }
    let now = GetTickCount64();
    let last = JUMP_LAST_MS.swap(now, Ordering::AcqRel);
    let dt = if last == 0 {
        0.0
    } else {
        ((now.saturating_sub(last)) as f32 / 1000.0).clamp(0.0, 0.1)
    };
    let mut j = JUMP.lock().unwrap_or_else(|e| e.into_inner());
    if j.ped != me {
        if j.active {
            jump_protect_off(j.ped);
        }
        *j = Jump::new();
        j.ped = me;
    }
    let on = crate::player::super_jump();
    if !on {
        if j.active {
            jump_end(&mut j);
        }
        return;
    }
    if j.active && jump_taken_over(me) {
        jump_end(&mut j);
        return;
    }
    if !j.active {
        if !native_bool(NAT_IS_PED_JUMPING, &me).unwrap_or(false) {
            return;
        }
        if crate::player::noclip() || crate::player::freeze_self() {
            return;
        }
        if !native_bool(NAT_IS_PED_ON_FOOT, &me).unwrap_or(true)
            || native_bool(NAT_IS_PED_SWIMMING, &me).unwrap_or(false)
            || native_bool(NAT_IS_PED_CLIMBING, &me).unwrap_or(false)
            || native_bool(NAT_IS_PED_RAGDOLL, &me).unwrap_or(false)
        {
            return;
        }
        let h = jump_height() as f32;
        let up = (2.0 * GRAVITY * h.max(1.0)).sqrt();
        *j = Jump::new();
        j.ped = me;
        j.active = true;
        j.top_z = coords(me).map(|c| c[2]).unwrap_or(0.0);
        j.last_pos = coords(me).unwrap_or([0.0; 3]);
        if let Some(v) = speed_vec(me) {
            j.hx = v[0];
            j.hy = v[1];
        }
        jump_protect_on(me);
        crate::log_tagged(
            "player",
            &format!(
                "player: Super Jump start height={h:.0}m up={up:.1} path=velocity+push result=ok"
            ),
        );
        return;
    }
    jump_protect_on(me);
    if !j.lifted {
        let air = native_bool(NAT_IS_ENTITY_IN_AIR, &me).unwrap_or(false)
            || native_bool(NAT_IS_PED_FALLING, &me).unwrap_or(false);
        if !air {
            if !native_bool(NAT_IS_PED_JUMPING, &me).unwrap_or(false) {
                jump_end(&mut j);
            }
            return;
        }
        j.in_air += dt;
        let h = jump_height() as f32;
        let up = (2.0 * GRAVITY * h.max(1.0)).sqrt();
        if let Some(v) = speed_vec(me) {
            if v[2] < up {
                set_velocity(me, [v[0], v[1], up]);
            }
            if v[0].hypot(v[1]) > j.hx.hypot(j.hy) {
                j.hx = v[0];
                j.hy = v[1];
            }
        }
        if j.in_air >= LIFT_TIME {
            j.lifted = true;
            j.up = up;
            j.flight = 0.0;
            j.ix = 0.0;
            j.iy = 0.0;
            j.iz = 0.0;
            j.have_prev_v = false;
            j.carry = j.hx.hypot(j.hy) > 0.5;
        }
        return;
    }
    let Some(at) = coords(me) else {
        jump_end(&mut j);
        return;
    };
    let air = native_bool(NAT_IS_ENTITY_IN_AIR, &me).unwrap_or(false)
        || native_bool(NAT_IS_PED_FALLING, &me).unwrap_or(false);
    if air && !j.touched {
        j.landed = 0.0;
        j.top_z = j.top_z.max(at[2]);
        let Some(v) = speed_vec(me) else {
            return;
        };
        j.flight += dt;
        if j.carry {
            let want = j.hx.hypot(j.hy) * dt;
            let moved = (at[0] - j.last_pos[0]).hypot(at[1] - j.last_pos[1]);
            j.blocked = if want > 0.02 && moved < want / 3.0 {
                j.blocked.saturating_add(1)
            } else {
                0
            };
            if j.blocked >= 6 {
                j.carry = false;
                j.blocked = 0;
            }
        }
        let m = if j.have_prev_v {
            [
                0.5 * (v[0] + j.prev_v[0]),
                0.5 * (v[1] + j.prev_v[1]),
                0.5 * (v[2] + j.prev_v[2]),
            ]
        } else {
            v
        };
        j.prev_v = v;
        j.have_prev_v = true;
        let ex = if j.carry { j.hx - m[0] } else { 0.0 };
        let ey = if j.carry { j.hy - m[1] } else { 0.0 };
        let ez = if v[2] < -SAFE_FALL {
            0.0
        } else {
            (j.up - GRAVITY * j.flight) - m[2]
        };
        j.ix = if j.carry { clamp_push(j.ix + ex * dt) } else { 0.0 };
        j.iy = if j.carry { clamp_push(j.iy + ey * dt) } else { 0.0 };
        j.iz = clamp_push(j.iz + ez * dt);
        let fx = clamp_push(PUSH_P * ex + PUSH_I_GROUND * j.ix);
        let fy = clamp_push(PUSH_P * ey + PUSH_I_GROUND * j.iy);
        let fz = clamp_push(PUSH_P * ez + PUSH_I_UP * j.iz);
        let _ = call_native(
            NAT_APPLY_FORCE_TO_ENTITY,
            &[
                me[0],
                me[1],
                1,
                pack_f32(fx, fy),
                fbits(fz),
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
        if v[2] < -SAFE_FALL && let Some(gz) = ground_z_at(at[0], at[1]) {
            if at[2] - gz < 4.0f32.max(-v[2] * 0.25) && at[2] > gz - 1.0 {
                set_velocity(me, [v[0], v[1], -LAND_SPEED]);
            }
        }
        j.last_pos = at;
        return;
    }
    j.last_pos = at;
    if air {
        return;
    }
    j.touched = true;
    let jumping_now = native_bool(NAT_IS_PED_JUMPING, &me).unwrap_or(false);
    if !jumping_now {
        j.ready_again = true;
    } else if j.ready_again {
        // A new jump started within the landing second: reuse the state.
        let h = jump_height() as f32;
        let up = (2.0 * GRAVITY * h.max(1.0)).sqrt();
        j.lifted = false;
        j.in_air = 0.0;
        j.landed = 0.0;
        j.flight = 0.0;
        j.ix = 0.0;
        j.iy = 0.0;
        j.iz = 0.0;
        j.have_prev_v = false;
        j.touched = false;
        j.ready_again = false;
        j.blasted = false;
        j.blocked = 0;
        j.top_z = at[2];
        j.last_pos = at;
        if let Some(v) = speed_vec(me) {
            j.hx = v[0];
            j.hy = v[1];
        }
        crate::log_tagged(
            "player",
            &format!(
                "player: Super Jump start height={h:.0}m up={up:.1} path=velocity+push result=ok"
            ),
        );
        return;
    }
    let enabled = explosive_landing();
    if explosive_landing_fires(j.top_z - at[2], j.blasted, enabled) && j.landed == 0.0 {
        j.blasted = true;
        landing_explosion(at, jump_height() as f32);
    }
    if j.landed == 0.0 && j.top_z - at[2] >= 3.5 {
        let _ = call_native(NAT_CLEAR_PED_TASKS_IMMEDIATELY, &[me[0], me[1], 0, 0]);
        set_velocity(me, [0.0, 0.0, 0.0]);
        j.top_z = at[2];
    }
    j.landed += dt;
    if j.landed >= 1.0 {
        jump_end(&mut j);
    }
}

/// No player ped this frame: release any jump protection or active armour
/// phase and log at most one terminal line for the interrupted action.
pub unsafe fn idle_tick() {
    let mut j = JUMP.lock().unwrap_or_else(|e| e.into_inner());
    if j.active {
        jump_protect_off(j.ped);
        *j = Jump::new();
    }
    drop(j);
    let (old, pending) = {
        let mut g = ARMOUR.lock().unwrap_or_else(|e| e.into_inner());
        ARMOUR_BUSY.store(false, Ordering::Release);
        let phase = std::mem::replace(&mut g.phase, ArmourPhase::Idle);
        let pending = g.pending.take();
        (phase, pending)
    };
    match old {
        ArmourPhase::Idle => {}
        ArmourPhase::Profile { before, .. } => {
            armour_log(&format!(
                "outfit_kept=false changed=[player_changed] action=armour_vest path=profile result=cancelled reason=player_changed before={:.0}/{:.0} readback=-",
                before.0, before.1
            ));
        }
        ArmourPhase::Vest { push, vest, rebuilt, before, .. } => {
            if let Some(dest) = push {
                outfit_live_push_release(dest);
            }
            armour_log(&format!(
                "outfit_kept=false changed=[player_changed] action=armour_vest path=kit vest=0x{vest:08X} rebuilt={rebuilt} result=cancelled reason=player_changed before={:.0}/{:.0} readback=-",
                before.0, before.1
            ));
        }
        ArmourPhase::Remove { push, removed, rebuilt, before, .. } => {
            if let Some(dest) = push {
                outfit_live_push_release(dest);
            }
            armour_log(&format!(
                "outfit_kept=false changed=[player_changed] action=remove_armour_vest path=kit removed={removed} rebuilt={rebuilt} result=cancelled reason=player_changed before={:.0}/{:.0} readback=-",
                before.0, before.1
            ));
        }
    }
    if let Some(cmd) = pending {
        match cmd {
            ArmourCmd::Give => armour_log(
                "outfit_kept=false changed=[no_player] action=armour_vest path=profile result=failed reason=no_player readback=-",
            ),
            ArmourCmd::Remove => armour_log(
                "outfit_kept=false changed=[no_player] action=remove_armour_vest path=kit result=failed reason=no_player readback=-",
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explosive_landing_threshold_and_toggle() {
        assert!(!explosive_landing_fires(0.0, false, true));
        assert!(!explosive_landing_fires(1.49, false, true));
        assert!(explosive_landing_fires(1.5, false, true));
        assert!(explosive_landing_fires(12.0, false, true));
        assert!(!explosive_landing_fires(12.0, true, true));
        assert!(!explosive_landing_fires(12.0, false, false));
    }

    #[test]
    fn settings_clamp_and_store() {
        set_jump_height(1);
        assert_eq!(jump_height(), 2);
        set_jump_height(99);
        assert_eq!(jump_height(), 50);
        set_jump_height(12);
        assert_eq!(jump_height(), 12);
        set_jump_height(5);
        let was = explosive_landing();
        set_explosive_landing(true);
        assert!(explosive_landing());
        set_explosive_landing(was);
        let was = everyone_ignores();
        set_everyone_ignores(true);
        assert!(everyone_ignores());
        set_everyone_ignores(was);
    }

    #[test]
    fn push_clamp_is_symmetric() {
        assert_eq!(clamp_push(100.0), PUSH_MAX);
        assert_eq!(clamp_push(-100.0), -PUSH_MAX);
        assert_eq!(clamp_push(3.5), 3.5);
    }

    #[test]
    fn vector_pack_and_decode_roundtrip() {
        let p = pack_f32(1.5, -2.25);
        assert_eq!(f32::from_bits(p as u32), 1.5);
        assert_eq!(f32::from_bits((p >> 32) as u32), -2.25);
        let d = decode_vec([p, fbits(3.0)]).unwrap();
        assert_eq!(d, [1.5, -2.25, 3.0]);
        assert!(decode_vec([pack_f32(f32::NAN, 0.0), 0]).is_none());
    }

    #[test]
    fn armour_readback_formats_without_translatable_words() {
        // Before any game readback: capability false in the test process, "-".
        if !can_armour() {
            assert_eq!(armour_text(), "-");
        }
        store_armour_readback(150.0, 150.0);
        // Formatting helper does not depend on capability.
        assert_eq!(format!("{:.0} / {:.0}", 150.0f32, 150.0f32), "150 / 150");
    }

    static TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn armour_request_debounce_and_in_flight_guard() {
        // First request when idle is accepted.
        assert!(accept_armour_request(false, false, 1_000, 0));
        // Rapid repeats within debounce window are rejected even when idle.
        assert!(!accept_armour_request(false, false, 1_000, 1_000));
        assert!(!accept_armour_request(false, false, 1_026, 1_000));
        assert!(!accept_armour_request(false, false, 1_499, 1_000));
        // Once debounce expires and state is idle with no pending cmd, accepted.
        assert!(accept_armour_request(false, false, 1_500, 1_000));
        // In-flight or pending request always rejects overlapping requests.
        assert!(!accept_armour_request(true, false, 10_000, 1_000));
        assert!(!accept_armour_request(false, true, 10_000, 1_000));
        assert_eq!(armour_reject_reason(true, false, 10_000, 1_000), Some("busy"));
        assert_eq!(armour_reject_reason(false, true, 10_000, 1_000), Some("busy"));
        assert_eq!(armour_reject_reason(false, false, 1_499, 1_000), Some("debounce"));
        assert_eq!(armour_reject_reason(false, false, 1_500, 1_000), None);
    }

    #[test]
    fn profile_done_always_leads_to_vest_install() {
        // Still waiting for the armour profile.
        assert!(!profile_done(0.0, 100, 200));
        // Profile already reports capacity: Apply must still install the vest kit.
        assert!(profile_done(150.0, 100, 200));
        // Timeout also proceeds to the kit install path.
        assert!(profile_done(0.0, 200, 200));
    }

    #[test]
    fn idle_tick_clears_pending_armour_once_without_player() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        {
            let mut g = ARMOUR.lock().unwrap_or_else(|e| e.into_inner());
            g.phase = ArmourPhase::Idle;
            g.pending = None;
            g.last_request_ms = 0;
            ARMOUR_BUSY.store(false, Ordering::Release);
        }
        assert!(enqueue_armour_cmd(ArmourCmd::Give, 5_000));
        assert!(armour_busy());
        unsafe { idle_tick() };
        assert!(!armour_busy());
        {
            let g = ARMOUR.lock().unwrap_or_else(|e| e.into_inner());
            assert!(g.pending.is_none());
            assert!(matches!(g.phase, ArmourPhase::Idle));
        }
        // A second idle tick has nothing left to clear or log.
        unsafe { idle_tick() };
        assert!(!armour_busy());
        let mut g = ARMOUR.lock().unwrap_or_else(|e| e.into_inner());
        g.last_request_ms = 0;
    }

    #[test]
    fn enqueue_armour_cmd_deduplicates_burst_and_tracks_busy() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // Reset global armour state for deterministic unit testing.
        {
            let mut g = ARMOUR.lock().unwrap_or_else(|e| e.into_inner());
            g.phase = ArmourPhase::Idle;
            g.pending = None;
            g.last_request_ms = 0;
            ARMOUR_BUSY.store(false, Ordering::Release);
        }
        assert!(!armour_busy());
        assert!(enqueue_armour_cmd(ArmourCmd::Give, 5_000));
        assert!(armour_busy());
        // Duplicate burst while pending is rejected.
        assert!(!enqueue_armour_cmd(ArmourCmd::Give, 5_010));
        assert!(!enqueue_armour_cmd(ArmourCmd::Remove, 5_600));
        // Simulate tick taking pending and finishing cleanly back to Idle.
        {
            let mut g = ARMOUR.lock().unwrap_or_else(|e| e.into_inner());
            assert_eq!(g.pending.take(), Some(ArmourCmd::Give));
        }
        store_phase(ArmourPhase::Idle);
        assert!(!armour_busy());
        // Still inside debounce window (5_200 - 5_000 < 500): rejected.
        assert!(!enqueue_armour_cmd(ArmourCmd::Give, 5_200));
        // Past debounce window: accepted again.
        assert!(enqueue_armour_cmd(ArmourCmd::Remove, 5_500));
        // Clean up global state.
        {
            let mut g = ARMOUR.lock().unwrap_or_else(|e| e.into_inner());
            g.phase = ArmourPhase::Idle;
            g.pending = None;
            g.last_request_ms = 0;
            ARMOUR_BUSY.store(false, Ordering::Release);
        }
    }

    #[test]
    fn live_sync_rebuilds_stale_default_hoodie_and_pants_from_story_outfit() {
        // Reproduces VODKA pid=2888: stale h_obj holds Lucia's default Hoodie 02
        // (0x1BE2FD88) + Cargo Pants 03 (0x5D8591E7), while the live appearance
        // resolver holds her story Skirt + TankTop + Shoes + Undies + accessories.
        let wear = (KIT_STATE_BASE as u64) << 32;
        let stale_hoodie = wear | 0x1BE2_FD88;
        let stale_pants = wear | 0x5D85_91E7;
        let head = wear | 0x144E_6EE3;
        let hair = wear | 0x8F1E_A0DA;
        let h_obj_rows = vec![
            (head, 0x378A_D10C),
            (hair, CAT_HAIR),
            (stale_hoodie, 0x70D4_BE6A),
            (stale_pants, 0x1D4C_528A),
        ];

        let undies = wear | 0x4110_2F7B;
        let shoes = wear | 0x8FC8_B43F;
        let skirt = wear | 0xDF70_9AA2;
        let piercings = wear | 0x2B39_3269;
        let bracelets = wear | 0xB0E8_2355;
        let tank_top = wear | 0x2E25_3F6E;
        let live_resolved = vec![
            (undies, 0x768B_C00A),
            (head, 0x378A_D10C),
            (hair, CAT_HAIR),
            (shoes, 0xD7C6_BADD),
            (skirt, 0xA0E3_AB7F),
            (piercings, 0x1B2A_E76C),
            (bracelets, 0xE42F_A6F7),
            (tank_top, 0x3F50_F104),
        ];
        let before_items: Vec<(u32, u32)> = live_resolved
            .iter()
            .map(|&(p, c)| (p as u32, c))
            .collect();

        let plan = plan_live_outfit_sync(
            &h_obj_rows,
            Some(&live_resolved),
            Some(&before_items),
            0,
            &BODY_ARMOUR_IDS,
        );
        assert!(plan.needs_rebuild);
        assert!(!plan.live_had_vest);
        assert_eq!(
            plan.rebuild_pairs,
            vec![undies, head, hair, shoes, skirt, piercings, bracelets, tank_top]
        );
        assert!(!plan.rebuild_pairs.contains(&stale_hoodie));
        assert!(!plan.rebuild_pairs.contains(&stale_pants));
    }

    #[test]
    fn live_sync_skips_rebuild_when_h_obj_already_matches_live_clothes() {
        let wear = (KIT_STATE_BASE as u64) << 32;
        let pants = wear | 0x5D85_91E7;
        let tank_top = wear | 0x2E25_3F6E;
        let hair = wear | 0x8F1E_A0DA;
        let h_obj_rows = vec![
            (tank_top, 0x3F50_F104),
            (pants, 0x1D4C_528A),
            (hair, CAT_HAIR),
        ];
        // Reordered in resolver — multiset matches so no rebuild is needed.
        let live_resolved = vec![
            (pants, 0x1D4C_528A),
            (hair, CAT_HAIR),
            (tank_top, 0x3F50_F104),
        ];
        let before_items: Vec<(u32, u32)> = live_resolved
            .iter()
            .map(|&(p, c)| (p as u32, c))
            .collect();
        let plan = plan_live_outfit_sync(
            &h_obj_rows,
            Some(&live_resolved),
            Some(&before_items),
            0,
            &BODY_ARMOUR_IDS,
        );
        assert!(!plan.needs_rebuild);
        assert_eq!(plan.protected, vec![tank_top, pants, hair]);
    }

    #[test]
    fn live_sync_keeps_stock_hair_in_h_obj_when_custom_npc_hair_is_active() {
        let wear = (KIT_STATE_BASE as u64) << 32;
        let stock_hair = wear | 0x8F1E_A0DA;
        let npc_hair = wear | 0x0DF7_9DEC;
        let stale_hoodie = wear | 0x1BE2_FD88;
        let tank_top = wear | 0x2E25_3F6E;
        let skirt = wear | 0xDF70_9AA2;

        let h_obj_rows = vec![(stock_hair, CAT_HAIR), (stale_hoodie, 0x70D4_BE6A)];
        let live_resolved = vec![
            (npc_hair, 0),
            (tank_top, 0x3F50_F104),
            (skirt, 0xA0E3_AB7F),
        ];
        let before_items = vec![
            (npc_hair as u32, 0),
            (tank_top as u32, 0x3F50_F104),
            (skirt as u32, 0xA0E3_AB7F),
        ];
        let plan = plan_live_outfit_sync(
            &h_obj_rows,
            Some(&live_resolved),
            Some(&before_items),
            npc_hair,
            &BODY_ARMOUR_IDS,
        );
        assert!(plan.needs_rebuild);
        assert!(!plan.rebuild_pairs.contains(&npc_hair));
        assert!(plan.rebuild_pairs.contains(&stock_hair));
        assert!(plan.rebuild_pairs.contains(&tank_top));
        assert!(plan.rebuild_pairs.contains(&skirt));
    }

    #[test]
    fn live_sync_strips_vest_and_flags_live_had_vest_on_remove() {
        let wear = (KIT_STATE_BASE as u64) << 32;
        let vest = wear | ARMOUR_VEST_FEMALE as u64;
        let skirt = wear | 0xDF70_9AA2;
        let stale_hoodie = wear | 0x1BE2_FD88;
        let live_resolved = vec![(vest, 0xF8BB_65BE), (skirt, 0xA0E3_AB7F)];
        let before_items = vec![(ARMOUR_VEST_FEMALE, 0xF8BB_65BE), (0xDF70_9AA2, 0xA0E3_AB7F)];
        let plan = plan_live_outfit_sync(
            &[(stale_hoodie, 0x70D4_BE6A)],
            Some(&live_resolved),
            Some(&before_items),
            0,
            &BODY_ARMOUR_IDS,
        );
        assert!(plan.needs_rebuild);
        assert!(plan.live_had_vest);
        assert_eq!(plan.rebuild_pairs, vec![skirt]);
    }

    #[test]
    fn live_sync_fails_closed_when_rendered_garment_missing_or_ambiguous() {
        let wear_a = (KIT_STATE_BASE as u64) << 32;
        let wear_b = 0x1234_5678u64 << 32;
        let skirt_id = 0xDF70_9AA2u32;
        let stale_hoodie = wear_a | 0x1BE2_FD88;
        let before_items = vec![(skirt_id, 0xA0E3_AB7F)];
        // Missing from resolver -> fail closed.
        let plan_missing = plan_live_outfit_sync(
            &[(stale_hoodie, 0x70D4_BE6A)],
            Some(&[(wear_a | 0x144E_6EE3, 0x378A_D10C)]),
            Some(&before_items),
            0,
            &BODY_ARMOUR_IDS,
        );
        assert!(!plan_missing.needs_rebuild);
        // Conflicting wear states in resolver -> fail closed.
        let plan_conflict = plan_live_outfit_sync(
            &[(stale_hoodie, 0x70D4_BE6A)],
            Some(&[
                (wear_a | skirt_id as u64, 0xA0E3_AB7F),
                (wear_b | skirt_id as u64, 0xA0E3_AB7F),
            ]),
            Some(&before_items),
            0,
            &BODY_ARMOUR_IDS,
        );
        assert!(!plan_conflict.needs_rebuild);
    }

    #[test]
    fn compare_outfit_components_allows_only_vest_change_and_reports_reset_slots() {
        let story_before = vec![
            (0x4110_2F7B, 0x768B_C00A), // Undies
            (0x8F1E_A0DA, CAT_HAIR),    // hair
            (0x8FC8_B43F, 0xD7C6_BADD), // Shoes
            (0xDF70_9AA2, 0xA0E3_AB7F), // Skirts
            (0x2B39_3269, 0x1B2A_E76C), // Piercings
            (0xB0E8_2355, 0xE42F_A6F7), // Bracelets
            (0x2E25_3F6E, 0x3F50_F104), // TankTops
        ];
        // Good case: vest added, components reordered, every garment kept.
        let mut good_after = story_before.clone();
        good_after.reverse();
        good_after.push((ARMOUR_VEST_FEMALE, 0xF8BB_65BE));
        let (kept, changed) = compare_outfit_components(Some(&story_before), Some(&good_after));
        assert!(kept, "unexpected changed slots: {changed:?}");
        assert!(changed.is_empty());
        assert_eq!(
            format_outfit_verdict(kept, &changed),
            "outfit_kept=true changed=[]"
        );

        // Good remove case: vest removed, every garment kept.
        let (kept_rm, changed_rm) =
            compare_outfit_components(Some(&good_after), Some(&story_before));
        assert!(kept_rm);
        assert!(changed_rm.is_empty());

        // Regression case (exact VODKA pid=2888 reset): replaced with Hoodie 02 + Cargo Pants 03.
        let broken_after = vec![
            (0x8F1E_A0DA, CAT_HAIR),
            (ARMOUR_VEST_FEMALE, 0xF8BB_65BE),
            (0x1BE2_FD88, 0x70D4_BE6A), // Hoodie 02 -> top
            (0x5D85_91E7, 0x1D4C_528A), // Cargo Pants 03 -> Pants
        ];
        let (kept_bad, changed_bad) =
            compare_outfit_components(Some(&story_before), Some(&broken_after));
        assert!(!kept_bad);
        assert_eq!(
            changed_bad,
            vec![
                "Bracelets",
                "Pants",
                "Piercings",
                "Shoes",
                "Skirts",
                "TankTops",
                "Undies",
                "top",
            ]
        );

        // Unavailable scan fails closed.
        let (kept_none, changed_none) = compare_outfit_components(Some(&story_before), None);
        assert!(!kept_none);
        assert_eq!(changed_none, vec!["scan_unavailable"]);
    }

    #[test]
    fn live_vest_settled_waits_for_vest_appearance_or_outfit_ptr_change() {
        let before_ptr = 0x1000usize;
        let unchanged = ComponentSnap {
            outfit_ptr: before_ptr,
            items: vec![(0xDF70_9AA2, 0xA0E3_AB7F)],
        };
        assert!(!live_vest_settled(Some(&unchanged), before_ptr, Some(ARMOUR_VEST_FEMALE)));
        let with_vest = ComponentSnap {
            outfit_ptr: before_ptr,
            items: vec![
                (0xDF70_9AA2, 0xA0E3_AB7F),
                (ARMOUR_VEST_FEMALE, 0xF8BB_65BE),
            ],
        };
        assert!(live_vest_settled(Some(&with_vest), before_ptr, Some(ARMOUR_VEST_FEMALE)));
        // On remove: still has vest -> not settled; vest gone + new outfit ptr -> settled.
        assert!(!live_vest_settled(Some(&with_vest), before_ptr, None));
        let removed_rebuilt = ComponentSnap {
            outfit_ptr: 0x2000usize,
            items: vec![(0xDF70_9AA2, 0xA0E3_AB7F)],
        };
        assert!(live_vest_settled(Some(&removed_rebuilt), before_ptr, None));
        assert!(!live_vest_settled(None, before_ptr, Some(ARMOUR_VEST_FEMALE)));
    }

    #[test]
    fn resolved_outfit_rows_reader_handles_stride_and_bounds() {
        let mut resolver = [0usize; 40];
        let addr = resolver.as_mut_ptr() as usize;
        let rows = [
            [0x2E25_3F6Eu32, KIT_STATE_BASE, 0x1111_2222, 0x3F50_F104, 0, 0],
            [0xDF70_9AA2u32, 0, 0x3333_4444, 0xA0E3_AB7F, 0, 0],
        ];
        unsafe {
            assert!(read_resolved_outfit_rows(addr).is_none());
            std::ptr::write((addr + 0x114) as *mut u32, 2);
            std::ptr::write((addr + 0x118) as *mut usize, rows.as_ptr() as usize);
            assert_eq!(
                read_resolved_outfit_rows(addr),
                Some(vec![
                    ((u64::from(KIT_STATE_BASE) << 32) | 0x2E25_3F6E, 0x3F50_F104),
                    ((0x3333_4444u64 << 32) | 0xDF70_9AA2, 0xA0E3_AB7F),
                ])
            );
            std::ptr::write((addr + 0x114) as *mut u32, 256);
            assert!(read_resolved_outfit_rows(addr).is_none());
        }
    }
}
