//! Safe session-only protagonist switcher (Jason <-> Lucia) for GTA VI 1.0.2.1.
//!
//! Native ids / approach per VISE (MIT) and Kerosene (MIT): uses the synchronous
//! Path A native `PLAYER::_CHANGE_PLAYER_TO_PED` (`0x0AB768C90340657C`) against
//! the live partner / persistent-character ped (zero scrThread TLS handle
//! allocation risk; never spawns arbitrary NPCs or calls `_CHANGE_PLAYER_PERSCHAR_ASYNC`).
//!
//! Safety guarantees for story saves (LMB/VODKA):
//! - Session-only: never persisted in `ModMenu.ini` and never auto-triggered on load.
//! - Refuses during active saves (`MISC::_IS_SAVE_IN_PROGRESS`), active switches
//!   (`STREAMING::IS_PLAYER_SWITCH_IN_PROGRESS` / `_GET_PLAYER_CHARACTER_SWAP_ACTIVE`),
//!   cutscenes (`ANIMSCENE::_IS_CUTSCENE_PLAYING`), faded screens (`CAMERA::IS_SCREEN_FADED_OUT`),
//!   active missions (1.0.2.1 data flag `g_bMissionFlag` @ RVA `0x09E40E38`, gated by PE
//!   image size + timestamp without reading `.text`), vehicles (`PED::IS_PED_IN_ANY_VEHICLE`),
//!   dead player/target peds, non-protagonist peds, or unready/unspawned targets.
//! - If the partner ped is more than 10 m away, brings it to the player's spot first
//!   and waits `BRING_SETTLE_TICKS` before calling `_CHANGE_PLAYER_TO_PED` (never
//!   relocating on the same tick as the handover).
//! - Readback after every switch verifies `GET_PLAYER_CHARACTER_HASH(0)` and
//!   `PLAYER_PED_ID()`, emitting one concise log line per action.

use crate::player::{call_native, native_exists, native_ready, safe_read};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, AtomicUsize, Ordering};

// Protagonist PersChar info hashes (joaat32("player_jason") / joaat32("player_lucia")).
pub(crate) const PERSCHAR_JASON: u32 = 0x072B_3FF4;
pub(crate) const PERSCHAR_LUCIA: u32 = 0xD058_819F;

// Build 1.0.2.1 PE metadata & data RVAs (verified statically in game_scarlett_master.exe).
const BUILD_1021_IMAGE_SIZE: usize = 0x0B06_D000;
const BUILD_1021_TIMESTAMP: u32 = 0x6AF7_83D4;
const RVA_MISSION_FLAG: usize = 0x09E4_0E38;
const RVA_SWITCH_IN_PROGRESS: usize = 0x0A95_15A0;

// Verified 1.0.2.1 native hashes (all checked against VISE profiles/natives.1.0.2.1.json).
pub(crate) const NAT_PLAYER_PED_ID: u64 = 0x6471_F11F_F69D_8A77;
pub(crate) const NAT_GET_PLAYER_CHARACTER_HASH: u64 = 0x6BB6_83FC_651C_CE47;
pub(crate) const NAT_GET_PARTNER_PLAYER_CHARACTER_HASH: u64 = 0xD619_914E_19AA_62DD;
pub(crate) const NAT_GET_PARTNER_PED: u64 = 0xDA47_D31E_9BE2_9968;
pub(crate) const NAT_CHANGE_PLAYER_TO_PED: u64 = 0x0AB7_68C9_0340_657C;
pub(crate) const NAT_GET_PLAYER_CHARACTER_SWAP_ACTIVE: u64 = 0xDDDB_538E_4C47_4272;
pub(crate) const NAT_IS_PROTAGONIST_PED_READY_FOR_SWITCH: u64 = 0x317F_C193_43F9_1A7B;
pub(crate) const NAT_QUERY_PERSCHAR_INDEX_FROM_HASH: u64 = 0xCFF4_391A_EED2_20A9;
pub(crate) const NAT_PERSCHAR_GET_INDEX_FROM_PED: u64 = 0xC2AF_EF69_CD5E_1C47;
pub(crate) const NAT_GET_PERSCHAR_PED_INDEX: u64 = 0x9351_E011_CE38_F58E;
pub(crate) const NAT_PERSCHAR_GET_INFO_HASH: u64 = 0xE14D_40F7_F7B2_B95D;
pub(crate) const NAT_IS_PERSCHAR_ENTITY_READY: u64 = 0xCD06_4290_5E05_5F22;
pub(crate) const NAT_DOES_ENTITY_EXIST: u64 = 0xD1F0_E988_2BD4_2914;
pub(crate) const NAT_IS_ENTITY_DEAD: u64 = 0x18AF_B445_82A4_E077;
pub(crate) const NAT_GET_ENTITY_COORDS: u64 = 0x6C66_0BB2_5792_A0F9;
pub(crate) const NAT_GET_ENTITY_HEADING: u64 = 0x91D0_AAF8_3DCF_226A;
pub(crate) const NAT_SET_ENTITY_COORDS_NO_OFFSET: u64 = 0x53E2_5C7A_DC65_CCAE;
pub(crate) const NAT_SET_ENTITY_HEADING: u64 = 0xBA3B_9AE4_30D4_63F9;
pub(crate) const NAT_FREEZE_ENTITY_POSITION: u64 = 0x294E_68AB_8261_0485;
pub(crate) const NAT_SET_ENTITY_COLLISION: u64 = 0xF6BA_C473_0990_7DF6;
pub(crate) const NAT_SET_ENTITY_VISIBLE: u64 = 0x37B2_7ED0_E86B_4B03;
pub(crate) const NAT_CLEAR_PED_TASKS_IMMEDIATELY: u64 = 0x834C_DF67_555C_B075;
pub(crate) const NAT_IS_PED_IN_ANY_VEHICLE: u64 = 0xE2DA_35F4_6685_4298;
pub(crate) const NAT_IS_PLAYER_SWITCH_IN_PROGRESS: u64 = 0xAD68_86E2_12DF_34E0;
pub(crate) const NAT_IS_CUTSCENE_PLAYING: u64 = 0x5729_0336_25ED_A6F2;
pub(crate) const NAT_IS_SCREEN_FADED_OUT: u64 = 0x20D0_07B8_0AB8_D37F;
pub(crate) const NAT_IS_SAVE_IN_PROGRESS: u64 = 0xF5B0_5E48_C919_637E;

const CAP_STATUS: u32 = 1 << 0;
const CAP_SWITCH: u32 = 1 << 1;
const CAP_PARTNER: u32 = 1 << 2;
const CAP_PERSCHAR_LOOKUP: u32 = 1 << 3;
const CAP_PERSCHAR_FROM_PED: u32 = 1 << 4;
const CAP_SWAP_ACTIVE: u32 = 1 << 5;
const CAP_STREAMING_SWITCH: u32 = 1 << 6;
const CAP_VEHICLE: u32 = 1 << 7;
const CAP_CUTSCENE: u32 = 1 << 8;
const CAP_FADE: u32 = 1 << 9;
const CAP_SAVE: u32 = 1 << 10;
const CAP_RELOCATE: u32 = 1 << 11;

const POLL_INTERVAL_TICKS: u32 = 10;
const BRING_DISTANCE_M: f32 = 10.0;
const BRING_SETTLE_TICKS: u32 = 3;
const BRING_MAX_TICKS: u32 = 12;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Target {
    Partner = 1,
    Jason = 2,
    Lucia = 3,
}

impl Target {
    pub(crate) fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::Partner),
            2 => Some(Self::Jason),
            3 => Some(Self::Lucia),
            _ => None,
        }
    }

    pub(crate) const fn code(self) -> u8 {
        self as u8
    }

    pub(crate) const fn log_name(self) -> &'static str {
        match self {
            Self::Partner => "partner",
            Self::Jason => "jason",
            Self::Lucia => "lucia",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PartnerState {
    Unknown = 0,
    Ready = 1,
    NotReady = 2,
    NotSpawned = 3,
}

impl PartnerState {
    pub(crate) fn from_code(code: u8) -> Self {
        match code {
            1 => Self::Ready,
            2 => Self::NotReady,
            3 => Self::NotSpawned,
            _ => Self::Unknown,
        }
    }

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Unknown => "Unknown",
            Self::Ready => "Ready",
            Self::NotReady => "Not Ready",
            Self::NotSpawned => "Not Spawned",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) struct SafetySnapshot {
    pub save_in_progress: bool,
    pub switch_in_progress: bool,
    pub cutscene_active: bool,
    pub screen_faded_out: bool,
    pub mission_active: bool,
    pub in_vehicle: bool,
    pub player_exists: bool,
    pub player_dead: bool,
}

/// Pure safety predicate evaluated before any protagonist switch.
/// Returns `Some(reason)` when switching must be refused to protect story/runtime state.
pub(crate) fn refusal_reason(s: SafetySnapshot) -> Option<&'static str> {
    if s.save_in_progress {
        Some("save_in_progress")
    } else if s.switch_in_progress {
        Some("switch_in_progress")
    } else if s.cutscene_active {
        Some("cutscene_active")
    } else if s.screen_faded_out {
        Some("screen_faded_out")
    } else if s.mission_active {
        Some("mission_active")
    } else if !s.player_exists {
        Some("no_player_ped")
    } else if s.player_dead {
        Some("player_dead")
    } else if s.in_vehicle {
        Some("in_vehicle")
    } else {
        None
    }
}

pub(crate) const fn protagonist_name(hash: u32) -> &'static str {
    match hash {
        PERSCHAR_JASON => "Jason",
        PERSCHAR_LUCIA => "Lucia",
        _ => "Unknown",
    }
}

pub(crate) const fn is_protagonist_hash(hash: u32) -> bool {
    hash == PERSCHAR_JASON || hash == PERSCHAR_LUCIA
}

/// Resolves a requested target (`Partner`, `Jason`, or `Lucia`) against the
/// current protagonist and partner hashes.
pub(crate) fn resolve_target_hash(target: Target, current: u32, partner: u32) -> Option<u32> {
    match target {
        Target::Jason => Some(PERSCHAR_JASON),
        Target::Lucia => Some(PERSCHAR_LUCIA),
        Target::Partner => {
            if is_protagonist_hash(partner) && partner != current {
                Some(partner)
            } else if current == PERSCHAR_JASON {
                Some(PERSCHAR_LUCIA)
            } else if current == PERSCHAR_LUCIA {
                Some(PERSCHAR_JASON)
            } else {
                None
            }
        }
    }
}

pub(crate) fn needs_pre_bring(cur_pos: [f32; 3], target_pos: Option<[f32; 3]>) -> bool {
    let Some(tp) = target_pos else {
        return true;
    };
    if !cur_pos.iter().all(|v| v.is_finite()) || !tp.iter().all(|v| v.is_finite()) {
        return true;
    }
    let dx = tp[0] - cur_pos[0];
    let dy = tp[1] - cur_pos[1];
    let dz = tp[2] - cur_pos[2];
    (dx * dx + dy * dy + dz * dz).sqrt() > BRING_DISTANCE_M
}

pub(crate) fn format_switch_log(
    target_hash: u32,
    before_hash: u32,
    after_hash: Option<u32>,
    ped_match: Option<bool>,
    result: &str,
    reason: Option<&str>,
) -> String {
    let target_name = protagonist_name(target_hash);
    let mut s = format!(
        "player: protagonist_switch target={target_name}(0x{target_hash:08X}) before={}(0x{before_hash:08X})",
        protagonist_name(before_hash)
    );
    if let Some(after) = after_hash {
        s.push_str(&format!(" after={}(0x{after:08X})", protagonist_name(after)));
    }
    if let Some(pm) = ped_match {
        s.push_str(&format!(" ped_match={pm}"));
    }
    s.push_str(&format!(" session_only=true result={result}"));
    if let Some(r) = reason {
        s.push_str(&format!(" reason={r}"));
    }
    s
}

#[derive(Clone, Copy, Debug)]
struct PendingBring {
    target_hash: u32,
    before_hash: u32,
    target_ped: [u64; 2],
    dest_pos: [f32; 3],
    dest_heading: f32,
    ticks: u32,
}

#[derive(Clone, Copy, Debug)]
struct PendingVerify {
    target_hash: u32,
    before_hash: u32,
    target_ped: [u64; 2],
}

static CAP_MASK: AtomicU32 = AtomicU32::new(0);
static BUILD_1021: AtomicBool = AtomicBool::new(false);
static GAME_BASE: AtomicUsize = AtomicUsize::new(0);
static PENDING_TARGET: AtomicU8 = AtomicU8::new(0);
static REFRESH_REQ: AtomicBool = AtomicBool::new(false);
static CURRENT_HASH: AtomicU32 = AtomicU32::new(0);
static PARTNER_STATE: AtomicU8 = AtomicU8::new(PartnerState::Unknown as u8);
static FRAME: AtomicU32 = AtomicU32::new(0);

static PENDING_BRING: Mutex<Option<PendingBring>> = Mutex::new(None);
static PENDING_VERIFY: Mutex<Option<PendingVerify>> = Mutex::new(None);

/// Checks PE header `TimeDateStamp` only (never reads or hashes `.text` in memory).
unsafe fn is_build_1021(base: usize, image_size: usize) -> bool {
    if base == 0 || image_size != BUILD_1021_IMAGE_SIZE {
        return false;
    }
    let Some(mz): Option<u16> = safe_read(base) else {
        return false;
    };
    if mz != 0x5A4D {
        return false;
    }
    let Some(pe_off): Option<u32> = safe_read(base.wrapping_add(0x3C)) else {
        return false;
    };
    let pe = pe_off as usize;
    if pe > 0x1000 || pe + 12 > image_size {
        return false;
    }
    let Some(sig): Option<u32> = safe_read(base.wrapping_add(pe)) else {
        return false;
    };
    let Some(stamp): Option<u32> = safe_read(base.wrapping_add(pe + 8)) else {
        return false;
    };
    sig == 0x0000_4550 && stamp == BUILD_1021_TIMESTAMP
}

pub(crate) unsafe fn init(base: usize, image_size: usize) {
    let ready = native_ready();
    let has = |h: u64| ready && native_exists(h);
    let mut caps = 0u32;

    let has_ped = has(NAT_PLAYER_PED_ID);
    let has_char_hash = has(NAT_GET_PLAYER_CHARACTER_HASH);
    let has_exist = has(NAT_DOES_ENTITY_EXIST);
    let has_dead = has(NAT_IS_ENTITY_DEAD);
    let has_ready = has(NAT_IS_PROTAGONIST_PED_READY_FOR_SWITCH);
    let has_change = has(NAT_CHANGE_PLAYER_TO_PED);

    if has_ped && has_char_hash {
        caps |= CAP_STATUS;
    }
    if has(NAT_GET_PARTNER_PLAYER_CHARACTER_HASH) && has(NAT_GET_PARTNER_PED) {
        caps |= CAP_PARTNER;
    }
    if has(NAT_QUERY_PERSCHAR_INDEX_FROM_HASH)
        && has(NAT_GET_PERSCHAR_PED_INDEX)
        && has(NAT_IS_PERSCHAR_ENTITY_READY)
    {
        caps |= CAP_PERSCHAR_LOOKUP;
    }
    if has(NAT_PERSCHAR_GET_INDEX_FROM_PED) && has(NAT_PERSCHAR_GET_INFO_HASH) {
        caps |= CAP_PERSCHAR_FROM_PED;
    }
    if has_ped
        && has_char_hash
        && has_exist
        && has_dead
        && has_ready
        && has_change
        && (caps & (CAP_PARTNER | CAP_PERSCHAR_LOOKUP) != 0)
    {
        caps |= CAP_SWITCH;
    }
    if has(NAT_GET_PLAYER_CHARACTER_SWAP_ACTIVE) {
        caps |= CAP_SWAP_ACTIVE;
    }
    if has(NAT_IS_PLAYER_SWITCH_IN_PROGRESS) {
        caps |= CAP_STREAMING_SWITCH;
    }
    if has(NAT_IS_PED_IN_ANY_VEHICLE) {
        caps |= CAP_VEHICLE;
    }
    if has(NAT_IS_CUTSCENE_PLAYING) {
        caps |= CAP_CUTSCENE;
    }
    if has(NAT_IS_SCREEN_FADED_OUT) {
        caps |= CAP_FADE;
    }
    if has(NAT_IS_SAVE_IN_PROGRESS) {
        caps |= CAP_SAVE;
    }
    if has(NAT_GET_ENTITY_COORDS)
        && has(NAT_GET_ENTITY_HEADING)
        && has(NAT_SET_ENTITY_COORDS_NO_OFFSET)
        && has(NAT_SET_ENTITY_HEADING)
        && has(NAT_FREEZE_ENTITY_POSITION)
        && has(NAT_SET_ENTITY_COLLISION)
        && has(NAT_SET_ENTITY_VISIBLE)
        && has(NAT_CLEAR_PED_TASKS_IMMEDIATELY)
    {
        caps |= CAP_RELOCATE;
    }

    let b1021 = is_build_1021(base, image_size);
    BUILD_1021.store(b1021, Ordering::Release);
    GAME_BASE.store(base, Ordering::Release);
    CAP_MASK.store(caps, Ordering::Release);

    crate::log(format!(
        "player: protagonist init status={} switch={} partner={} perschar={} vehicle_guard={} cutscene_guard={} save_guard={} mission_flag_1021={} result={}",
        caps & CAP_STATUS != 0,
        caps & CAP_SWITCH != 0,
        caps & CAP_PARTNER != 0,
        caps & CAP_PERSCHAR_LOOKUP != 0,
        caps & CAP_VEHICLE != 0,
        caps & CAP_CUTSCENE != 0,
        caps & CAP_SAVE != 0,
        b1021,
        if caps & CAP_SWITCH != 0 { "ok" } else { "unavailable" },
    ));
}

pub(crate) fn can_status() -> bool {
    CAP_MASK.load(Ordering::Acquire) & CAP_STATUS != 0
}

pub(crate) fn can_switch() -> bool {
    CAP_MASK.load(Ordering::Acquire) & CAP_SWITCH != 0
}

pub(crate) fn current_label() -> &'static str {
    protagonist_name(CURRENT_HASH.load(Ordering::Acquire))
}

pub(crate) fn partner_label() -> &'static str {
    PartnerState::from_code(PARTNER_STATE.load(Ordering::Acquire)).label()
}

/// UI thread: queues a session-only protagonist switch for the next script fiber tick.
pub(crate) fn request_switch(target: Target) -> bool {
    if !can_switch() {
        crate::log(format!(
            "player: protagonist_switch target={} session_only=true result=refused reason=native_unavailable",
            target.log_name()
        ));
        return false;
    }
    PENDING_TARGET.store(target.code(), Ordering::Release);
    true
}

/// UI thread: queues an immediate readback of protagonist & safety status.
pub(crate) fn request_refresh() -> bool {
    if !can_status() {
        return false;
    }
    REFRESH_REQ.store(true, Ordering::Release);
    true
}

#[inline]
fn handle_valid(h: [u64; 2]) -> bool {
    h[0] != 0 || h[1] != 0
}

#[inline]
fn pack_f32(a: f32, b: f32) -> u64 {
    (a.to_bits() as u64) | ((b.to_bits() as u64) << 32)
}

#[inline]
fn unpack_f32(word: u64, hi: bool) -> f32 {
    f32::from_bits(if hi { (word >> 32) as u32 } else { word as u32 })
}

unsafe fn call_bool(hash: u64, args: &[u64]) -> bool {
    call_native(hash, args).is_some_and(|v| v[0] & 0xFF != 0)
}

unsafe fn player_ped() -> Option<[u64; 2]> {
    let out = call_native(NAT_PLAYER_PED_ID, &[])?;
    handle_valid(out).then_some(out)
}

unsafe fn entity_coords(e: [u64; 2]) -> Option<[f32; 3]> {
    let v = call_native(NAT_GET_ENTITY_COORDS, &[e[0], e[1], 1])?;
    let pos = [
        unpack_f32(v[0], false),
        unpack_f32(v[0], true),
        unpack_f32(v[1], false),
    ];
    pos.iter().all(|n| n.is_finite()).then_some(pos)
}

unsafe fn entity_heading(e: [u64; 2]) -> f32 {
    call_native(NAT_GET_ENTITY_HEADING, &[e[0], e[1]])
        .map(|v| unpack_f32(v[0], false))
        .filter(|h| h.is_finite())
        .unwrap_or(0.0)
}

unsafe fn current_character_hash(caps: u32, ped: Option<[u64; 2]>) -> u32 {
    let mut hash = call_native(NAT_GET_PLAYER_CHARACTER_HASH, &[0])
        .map(|v| v[0] as u32)
        .unwrap_or(0);
    if !is_protagonist_hash(hash) && (caps & CAP_PERSCHAR_FROM_PED != 0) {
        if let Some(p) = ped {
            if let Some(pc) = call_native(NAT_PERSCHAR_GET_INDEX_FROM_PED, &[p[0], p[1]]) {
                if handle_valid(pc) {
                    let info = call_native(NAT_PERSCHAR_GET_INFO_HASH, &[pc[0], pc[1]])
                        .map(|v| v[0] as u32)
                        .unwrap_or(0);
                    if is_protagonist_hash(info) {
                        hash = info;
                    }
                }
            }
        }
    }
    hash
}

unsafe fn partner_character_hash(caps: u32) -> u32 {
    if caps & CAP_PARTNER == 0 {
        return 0;
    }
    call_native(NAT_GET_PARTNER_PLAYER_CHARACTER_HASH, &[])
        .map(|v| v[0] as u32)
        .unwrap_or(0)
}

/// Path A read-only lookup for a protagonist's already-spawned ped.
unsafe fn lookup_target_ped(caps: u32, target_hash: u32, partner_hash: u32) -> Option<[u64; 2]> {
    if caps & CAP_PARTNER != 0 && partner_hash == target_hash {
        if let Some(ped) = call_native(NAT_GET_PARTNER_PED, &[]) {
            if handle_valid(ped) {
                return Some(ped);
            }
        }
    }
    if caps & CAP_PERSCHAR_LOOKUP != 0
        && call_bool(NAT_IS_PERSCHAR_ENTITY_READY, &[u64::from(target_hash)])
    {
        if let Some(pc) = call_native(NAT_QUERY_PERSCHAR_INDEX_FROM_HASH, &[u64::from(target_hash)])
        {
            if handle_valid(pc) {
                if let Some(ped) = call_native(NAT_GET_PERSCHAR_PED_INDEX, &[pc[0], pc[1]]) {
                    if handle_valid(ped) {
                        return Some(ped);
                    }
                }
            }
        }
    }
    None
}

unsafe fn read_safety(caps: u32, me: Option<[u64; 2]>) -> SafetySnapshot {
    let base = GAME_BASE.load(Ordering::Acquire);
    let b1021 = BUILD_1021.load(Ordering::Acquire);
    let mission_active = if b1021 && base != 0 {
        safe_read::<u8>(base.wrapping_add(RVA_MISSION_FLAG)).unwrap_or(0) != 0
    } else {
        false
    };
    let mem_switch = if b1021 && base != 0 {
        safe_read::<u8>(base.wrapping_add(RVA_SWITCH_IN_PROGRESS)).unwrap_or(0) != 0
    } else {
        false
    };
    let swap_active = (caps & CAP_SWAP_ACTIVE != 0)
        && call_bool(NAT_GET_PLAYER_CHARACTER_SWAP_ACTIVE, &[]);
    let streaming_switch = (caps & CAP_STREAMING_SWITCH != 0)
        && call_bool(NAT_IS_PLAYER_SWITCH_IN_PROGRESS, &[]);
    let cutscene_active =
        (caps & CAP_CUTSCENE != 0) && call_bool(NAT_IS_CUTSCENE_PLAYING, &[]);
    let screen_faded_out =
        (caps & CAP_FADE != 0) && call_bool(NAT_IS_SCREEN_FADED_OUT, &[]);
    let save_in_progress =
        (caps & CAP_SAVE != 0) && call_bool(NAT_IS_SAVE_IN_PROGRESS, &[]);

    let player_exists = me.is_some_and(|p| call_bool(NAT_DOES_ENTITY_EXIST, &[p[0], p[1]]));
    let player_dead =
        player_exists && me.is_some_and(|p| call_bool(NAT_IS_ENTITY_DEAD, &[p[0], p[1]]));
    let in_vehicle = player_exists
        && (caps & CAP_VEHICLE != 0)
        && me.is_some_and(|p| call_bool(NAT_IS_PED_IN_ANY_VEHICLE, &[p[0], p[1], 0, 0, 0]));

    SafetySnapshot {
        save_in_progress,
        switch_in_progress: mem_switch || swap_active || streaming_switch,
        cutscene_active,
        screen_faded_out,
        mission_active,
        in_vehicle,
        player_exists,
        player_dead,
    }
}

unsafe fn sample_status(caps: u32, log_it: bool) {
    let me = player_ped();
    let cur = current_character_hash(caps, me);
    let partner_hash = partner_character_hash(caps);
    let target_partner = resolve_target_hash(Target::Partner, cur, partner_hash).unwrap_or(0);
    let pstate = if target_partner == 0 {
        PartnerState::Unknown
    } else if let Some(pped) = lookup_target_ped(caps, target_partner, partner_hash) {
        let exists = call_bool(NAT_DOES_ENTITY_EXIST, &[pped[0], pped[1]]);
        let dead = exists && call_bool(NAT_IS_ENTITY_DEAD, &[pped[0], pped[1]]);
        if !exists || dead {
            PartnerState::NotSpawned
        } else if call_bool(NAT_IS_PROTAGONIST_PED_READY_FOR_SWITCH, &[pped[0], pped[1]]) {
            PartnerState::Ready
        } else {
            PartnerState::NotReady
        }
    } else {
        PartnerState::NotSpawned
    };
    CURRENT_HASH.store(cur, Ordering::Release);
    PARTNER_STATE.store(pstate as u8, Ordering::Release);

    if log_it {
        let safety = read_safety(caps, me);
        crate::log(format!(
            "player: protagonist_status active={}(0x{cur:08X}) partner={}(0x{target_partner:08X}) partner_state={} mission={} cutscene={} vehicle={} fade={} save={} switch={} result=ok",
            protagonist_name(cur),
            protagonist_name(target_partner),
            pstate.label(),
            safety.mission_active,
            safety.cutscene_active,
            safety.in_vehicle,
            safety.screen_faded_out,
            safety.save_in_progress,
            safety.switch_in_progress,
        ));
    }
}

unsafe fn relocate_target_ped(ped: [u64; 2], dest: [f32; 3], heading: f32) {
    let _ = call_native(NAT_FREEZE_ENTITY_POSITION, &[ped[0], ped[1], 0]);
    let _ = call_native(NAT_SET_ENTITY_COLLISION, &[ped[0], ped[1], 1, 1, 0]);
    let _ = call_native(NAT_SET_ENTITY_VISIBLE, &[ped[0], ped[1], 1]);
    let _ = call_native(NAT_CLEAR_PED_TASKS_IMMEDIATELY, &[ped[0], ped[1], 0, 0]);
    let _ = call_native(
        NAT_SET_ENTITY_COORDS_NO_OFFSET,
        &[
            ped[0],
            ped[1],
            pack_f32(dest[0], dest[1]),
            (dest[2] + 0.05).to_bits() as u64,
            0,
            0,
            0,
            0,
        ],
    );
    let _ = call_native(NAT_SET_ENTITY_HEADING, &[ped[0], ped[1], heading.to_bits() as u64]);
}

unsafe fn invoke_swap(target_hash: u32, before_hash: u32, target_ped: [u64; 2]) {
    // Exact 6-cell ABI for PLAYER::_CHANGE_PLAYER_TO_PED (0x0AB768C90340657C):
    // playerIndex=0, Ped (2 cells), bKeepTasks=0, p3=0, p4=0.
    let swapped = call_bool(
        NAT_CHANGE_PLAYER_TO_PED,
        &[0, target_ped[0], target_ped[1], 0, 0, 0],
    );
    if !swapped {
        crate::log(format_switch_log(
            target_hash,
            before_hash,
            None,
            None,
            "failed",
            Some("declined_by_game"),
        ));
        return;
    }
    *PENDING_VERIFY.lock().unwrap_or_else(|e| e.into_inner()) = Some(PendingVerify {
        target_hash,
        before_hash,
        target_ped,
    });
}

unsafe fn handle_switch_request(caps: u32, target: Target) {
    if caps & CAP_SWITCH == 0 {
        crate::log(format!(
            "player: protagonist_switch target={} session_only=true result=refused reason=native_unavailable",
            target.log_name()
        ));
        return;
    }
    if PENDING_BRING.lock().unwrap_or_else(|e| e.into_inner()).is_some()
        || PENDING_VERIFY.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    {
        crate::log(format!(
            "player: protagonist_switch target={} session_only=true result=refused reason=switch_in_progress",
            target.log_name()
        ));
        return;
    }

    let me = player_ped();
    let cur = current_character_hash(caps, me);
    let partner = partner_character_hash(caps);
    let Some(target_hash) = resolve_target_hash(target, cur, partner) else {
        crate::log(format_switch_log(
            0,
            cur,
            None,
            None,
            "refused",
            Some("not_a_protagonist"),
        ));
        return;
    };

    if !is_protagonist_hash(cur) {
        crate::log(format_switch_log(
            target_hash,
            cur,
            None,
            None,
            "refused",
            Some("not_a_protagonist"),
        ));
        return;
    }
    if cur == target_hash {
        crate::log(format_switch_log(
            target_hash,
            cur,
            Some(cur),
            Some(true),
            "noop",
            Some("already_active"),
        ));
        return;
    }

    let safety = read_safety(caps, me);
    if let Some(reason) = refusal_reason(safety) {
        crate::log(format_switch_log(
            target_hash,
            cur,
            None,
            None,
            "refused",
            Some(reason),
        ));
        return;
    }

    let Some(target_ped) = lookup_target_ped(caps, target_hash, partner) else {
        crate::log(format_switch_log(
            target_hash,
            cur,
            None,
            None,
            "refused",
            Some("target_not_spawned"),
        ));
        return;
    };
    if !call_bool(NAT_DOES_ENTITY_EXIST, &[target_ped[0], target_ped[1]]) {
        crate::log(format_switch_log(
            target_hash,
            cur,
            None,
            None,
            "refused",
            Some("target_not_spawned"),
        ));
        return;
    }
    if call_bool(NAT_IS_ENTITY_DEAD, &[target_ped[0], target_ped[1]]) {
        crate::log(format_switch_log(
            target_hash,
            cur,
            None,
            None,
            "refused",
            Some("target_dead"),
        ));
        return;
    }
    if !call_bool(
        NAT_IS_PROTAGONIST_PED_READY_FOR_SWITCH,
        &[target_ped[0], target_ped[1]],
    ) {
        crate::log(format_switch_log(
            target_hash,
            cur,
            None,
            None,
            "refused",
            Some("target_not_ready"),
        ));
        return;
    }

    if caps & CAP_RELOCATE != 0 {
        if let Some(me_ped) = me {
            if let Some(cur_pos) = entity_coords(me_ped) {
                let target_pos = entity_coords(target_ped);
                if needs_pre_bring(cur_pos, target_pos) {
                    let hdg = entity_heading(me_ped);
                    relocate_target_ped(target_ped, cur_pos, hdg);
                    *PENDING_BRING.lock().unwrap_or_else(|e| e.into_inner()) = Some(PendingBring {
                        target_hash,
                        before_hash: cur,
                        target_ped,
                        dest_pos: cur_pos,
                        dest_heading: hdg,
                        ticks: 0,
                    });
                    return;
                }
            }
        }
    }

    invoke_swap(target_hash, cur, target_ped);
}

unsafe fn advance_bring(caps: u32) {
    let mut guard = PENDING_BRING.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut st) = *guard else {
        return;
    };
    st.ticks += 1;

    if !call_bool(NAT_DOES_ENTITY_EXIST, &[st.target_ped[0], st.target_ped[1]])
        || call_bool(NAT_IS_ENTITY_DEAD, &[st.target_ped[0], st.target_ped[1]])
    {
        *guard = None;
        drop(guard);
        crate::log(format_switch_log(
            st.target_hash,
            st.before_hash,
            None,
            None,
            "aborted",
            Some("target_lost_during_bring"),
        ));
        return;
    }

    let pos = entity_coords(st.target_ped);
    let far = needs_pre_bring(st.dest_pos, pos);
    if st.ticks < BRING_SETTLE_TICKS || (far && st.ticks < BRING_MAX_TICKS) {
        if far && st.ticks % 2 == 0 && (caps & CAP_RELOCATE != 0) {
            relocate_target_ped(st.target_ped, st.dest_pos, st.dest_heading);
        }
        *guard = Some(st);
        return;
    }

    *guard = None;
    drop(guard);

    let me = player_ped();
    let safety = read_safety(caps, me);
    if let Some(reason) = refusal_reason(safety) {
        crate::log(format_switch_log(
            st.target_hash,
            st.before_hash,
            None,
            None,
            "aborted",
            Some(reason),
        ));
        return;
    }
    if !call_bool(
        NAT_IS_PROTAGONIST_PED_READY_FOR_SWITCH,
        &[st.target_ped[0], st.target_ped[1]],
    ) {
        crate::log(format_switch_log(
            st.target_hash,
            st.before_hash,
            None,
            None,
            "aborted",
            Some("target_not_ready"),
        ));
        return;
    }

    invoke_swap(st.target_hash, st.before_hash, st.target_ped);
}

unsafe fn advance_verify(caps: u32) {
    let pending = PENDING_VERIFY.lock().unwrap_or_else(|e| e.into_inner()).take();
    let Some(v) = pending else {
        return;
    };
    let me = player_ped();
    let after = current_character_hash(caps, me);
    let ped_match = me.is_some_and(|p| p == v.target_ped);
    let ok = after == v.target_hash || ped_match;
    sample_status(caps, false);
    crate::log(format_switch_log(
        v.target_hash,
        v.before_hash,
        Some(after),
        Some(ped_match),
        if ok { "ok" } else { "unconfirmed" },
        if ok { None } else { Some("readback_mismatch") },
    ));
}

/// Called once per ViceHook script fiber tick.
pub(crate) fn tick() {
    let caps = CAP_MASK.load(Ordering::Acquire);
    if caps == 0 {
        return;
    }
    let frame = FRAME.fetch_add(1, Ordering::Relaxed);
    unsafe {
        advance_verify(caps);
        advance_bring(caps);
        let req = PENDING_TARGET.swap(0, Ordering::AcqRel);
        if let Some(target) = Target::from_code(req) {
            handle_switch_request(caps, target);
        }
        let force_refresh = REFRESH_REQ.swap(false, Ordering::AcqRel);
        if force_refresh || frame % POLL_INTERVAL_TICKS == 0 {
            sample_status(caps, force_refresh);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_hashes_and_protagonist_ids_match_1021_db() {
        assert_eq!(PERSCHAR_JASON, 0x072B3FF4);
        assert_eq!(PERSCHAR_LUCIA, 0xD058819F);
        assert_eq!(NAT_CHANGE_PLAYER_TO_PED, 0x0AB768C90340657C);
        assert_eq!(NAT_GET_PLAYER_CHARACTER_HASH, 0x6BB683FC651CCE47);
        assert_eq!(NAT_GET_PARTNER_PLAYER_CHARACTER_HASH, 0xD619914E19AA62DD);
        assert_eq!(NAT_GET_PARTNER_PED, 0xDA47D31E9BE29968);
        assert_eq!(NAT_GET_PLAYER_CHARACTER_SWAP_ACTIVE, 0xDDDB538E4C474272);
        assert_eq!(NAT_IS_PROTAGONIST_PED_READY_FOR_SWITCH, 0x317FC19343F91A7B);
        assert_eq!(NAT_IS_PED_IN_ANY_VEHICLE, 0xE2DA35F466854298);
        assert_eq!(NAT_IS_PLAYER_SWITCH_IN_PROGRESS, 0xAD6886E212DF34E0);
        assert_eq!(NAT_IS_CUTSCENE_PLAYING, 0x5729033625EDA6F2);
        assert_eq!(NAT_IS_SCREEN_FADED_OUT, 0x20D007B80AB8D37F);
        assert_eq!(NAT_IS_SAVE_IN_PROGRESS, 0xF5B05E48C919637E);
        assert_eq!(RVA_MISSION_FLAG, 0x09E40E38);
    }

    #[test]
    fn safety_refusal_prioritizes_save_switch_cutscene_mission_and_vehicle() {
        let clean = SafetySnapshot {
            player_exists: true,
            ..Default::default()
        };
        assert_eq!(refusal_reason(clean), None);

        let cases = [
            (
                SafetySnapshot { save_in_progress: true, ..clean },
                "save_in_progress",
            ),
            (
                SafetySnapshot { switch_in_progress: true, ..clean },
                "switch_in_progress",
            ),
            (
                SafetySnapshot { cutscene_active: true, ..clean },
                "cutscene_active",
            ),
            (
                SafetySnapshot { screen_faded_out: true, ..clean },
                "screen_faded_out",
            ),
            (
                SafetySnapshot { mission_active: true, ..clean },
                "mission_active",
            ),
            (
                SafetySnapshot { player_exists: false, ..clean },
                "no_player_ped",
            ),
            (
                SafetySnapshot { player_dead: true, ..clean },
                "player_dead",
            ),
            (
                SafetySnapshot { in_vehicle: true, ..clean },
                "in_vehicle",
            ),
        ];
        for (snap, expected) in cases {
            assert_eq!(refusal_reason(snap), Some(expected));
        }
    }

    #[test]
    fn target_resolution_and_pre_bring_distance_work() {
        assert_eq!(
            resolve_target_hash(Target::Partner, PERSCHAR_LUCIA, PERSCHAR_JASON),
            Some(PERSCHAR_JASON)
        );
        assert_eq!(
            resolve_target_hash(Target::Partner, PERSCHAR_JASON, 0),
            Some(PERSCHAR_LUCIA)
        );
        assert_eq!(resolve_target_hash(Target::Partner, 0, 0), None);
        assert_eq!(
            resolve_target_hash(Target::Jason, PERSCHAR_LUCIA, 0),
            Some(PERSCHAR_JASON)
        );
        assert_eq!(
            resolve_target_hash(Target::Lucia, PERSCHAR_JASON, 0),
            Some(PERSCHAR_LUCIA)
        );

        assert!(!needs_pre_bring([0.0, 0.0, 0.0], Some([5.0, 0.0, 0.0])));
        assert!(needs_pre_bring([0.0, 0.0, 0.0], Some([11.0, 0.0, 0.0])));
        assert!(needs_pre_bring([0.0, 0.0, 0.0], None));
        assert!(needs_pre_bring([0.0, 0.0, 0.0], Some([f32::NAN, 0.0, 0.0])));
    }

    #[test]
    fn switch_log_is_single_line_with_readback_and_session_only_flag() {
        let ok = format_switch_log(
            PERSCHAR_JASON,
            PERSCHAR_LUCIA,
            Some(PERSCHAR_JASON),
            Some(true),
            "ok",
            None,
        );
        assert_eq!(ok.lines().count(), 1);
        assert!(ok.contains("target=Jason(0x072B3FF4)"));
        assert!(ok.contains("before=Lucia(0xD058819F)"));
        assert!(ok.contains("after=Jason(0x072B3FF4)"));
        assert!(ok.contains("ped_match=true"));
        assert!(ok.contains("session_only=true result=ok"));

        let refused = format_switch_log(
            PERSCHAR_JASON,
            PERSCHAR_LUCIA,
            None,
            None,
            "refused",
            Some("in_vehicle"),
        );
        assert_eq!(refused.lines().count(), 1);
        assert!(refused.contains("result=refused reason=in_vehicle"));
    }
}
