//! Gore and kill-cam service (Weapons > Gore).
//!
//! Detection compares each human ped's health across script-fiber visits, classifies
//! the damage source, reads the game's last damage bone, and asks the game's own
//! CDismembermentMgr to remove the hit part. The manager call, request layout, limb
//! bits, bone hashes, ped pool layout and the injury natives follow the approach per
//! OverkillVI research (facts only; GPL-3.0 reference, no code copied). The request
//! layout and limb bits originally come from bbc-mods/QuicksilverVI research (facts
//! only). Native hashes and handler argument shapes were looked up in the verified
//! GTA VI 1.0.2.1 native list, approach per VISE (MIT).
//!
//! Phase 1 only: pure reads, native calls and the verified dismemberment routine on
//! the script fiber. No game code or time-scale memory is written. The kill cam uses
//! SET_TIME_SCALE and scripted-camera natives only.
use crate::log;
use std::{
    ffi::c_void,
    fs::File,
    os::windows::{ffi::OsStringExt, fs::FileExt},
    path::Path,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};
use windows::{
    Win32::{
        Foundation::HMODULE,
        System::{
            LibraryLoader::{GetModuleFileNameW, GetProcAddress},
            Threading::GetCurrentProcess,
        },
    },
    core::s,
};

// ------------------------------------------------------------------ settings

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(u8)]
pub enum KillCam {
    #[default]
    Off = 0,
    SlowMotion = 1,
    Cinematic = 2,
}

impl KillCam {
    pub const LABELS: [&'static str; 3] = ["Off", "Slow Motion", "Cinematic"];

    pub fn token(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::SlowMotion => "slow_motion",
            Self::Cinematic => "cinematic",
        }
    }

    fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "0" | "off" => Some(Self::Off),
            "1" | "slow" | "slow_motion" | "slow motion" => Some(Self::SlowMotion),
            "2" | "cinematic" => Some(Self::Cinematic),
            _ => None,
        }
    }
}

pub const THRESHOLD_MIN: u8 = 10;
pub const THRESHOLD_MAX: u8 = 100;
pub const THRESHOLD_STEP: u8 = 5;
pub const SURVIVE_MIN: u8 = 0;
pub const SURVIVE_MAX: u8 = 100;
pub const SURVIVE_STEP: u8 = 10;
pub const SLOWMO_MIN: u8 = 5;
pub const SLOWMO_MAX: u8 = 50;
pub const SLOWMO_STEP: u8 = 5;
pub const COOLDOWN_MIN: u8 = 0;
pub const COOLDOWN_MAX: u8 = 10;
pub const COOLDOWN_STEP: u8 = 1;
pub const GUNSHOT_CHANCE_MIN: u8 = 0;
pub const GUNSHOT_CHANCE_MAX: u8 = 100;
pub const GUNSHOT_CHANCE_STEP: u8 = 5;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Config {
    pub enabled: bool,
    pub explosions: bool,
    pub vehicles: bool,
    pub gunshots: bool,
    pub gunshot_chance_pct: u8,
    pub full_limbs: bool,
    pub post_mortem: bool,
    pub threshold_pct: u8,
    pub survive_hand_foot_pct: u8,
    pub protect_story: bool,
    pub blood_pools: bool,
    pub kill_cam: KillCam,
    pub slowmo_pct: u8,
    pub cooldown_secs: u8,
}

impl Config {
    pub const DEFAULT: Self = Self {
        enabled: false,
        explosions: true,
        vehicles: true,
        gunshots: true,
        // The fixed chance returned by the verified gunshot roll call. 0 keeps the game's
        // own random bullet gore off while our threshold scan owns the cuts.
        gunshot_chance_pct: 0,
        full_limbs: true,
        post_mortem: true,
        threshold_pct: 50,
        survive_hand_foot_pct: 100,
        protect_story: true,
        blood_pools: true,
        kill_cam: KillCam::Off,
        slowmo_pct: 15,
        cooldown_secs: 2,
    };
}

impl Default for Config {
    fn default() -> Self {
        Self::DEFAULT
    }
}

pub const INI_SECTION: &str = "Weapons";
pub const INI_KEYS: [&str; 14] = [
    "GoreEnabled",
    "GoreExplosions",
    "GoreVehicles",
    "GoreGunshots",
    "GoreGunshotChance",
    "GoreFullLimbs",
    "GorePostMortem",
    "GoreDamageThreshold",
    "GoreSurviveHandFoot",
    "GoreProtectStory",
    "GoreBloodPools",
    "GoreKillCam",
    "GoreKillCamSpeed",
    "GoreKillCamCooldown",
];

fn snap_u8(value: f64, min: u8, max: u8, step: u8) -> u8 {
    if !value.is_finite() {
        return min;
    }
    let step = f64::from(step.max(1));
    let snapped = ((value - f64::from(min)) / step).round() * step + f64::from(min);
    snapped.clamp(f64::from(min), f64::from(max)).round() as u8
}

fn parse_bool(raw: &str) -> Option<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" | "on" | "1" => Some(true),
        "false" | "off" | "0" => Some(false),
        _ => None,
    }
}

/// Parses one [Weapons] INI pair into the gore settings. Unknown keys are ignored
/// and invalid values keep the current value (fail-safe defaults).
pub fn parse_ini_value(cfg: &mut Config, key: &str, raw: &str) -> bool {
    let key_lc = key.trim().to_ascii_lowercase();
    let raw = raw.trim();
    match key_lc.as_str() {
        "goreenabled" => parse_bool(raw).map(|v| cfg.enabled = v).is_some(),
        "goreexplosions" => parse_bool(raw).map(|v| cfg.explosions = v).is_some(),
        "gorevehicles" => parse_bool(raw).map(|v| cfg.vehicles = v).is_some(),
        "goregunshots" => parse_bool(raw).map(|v| cfg.gunshots = v).is_some(),
        "goregunshotchance" => raw
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .map(|v| {
                cfg.gunshot_chance_pct = snap_u8(
                    v,
                    GUNSHOT_CHANCE_MIN,
                    GUNSHOT_CHANCE_MAX,
                    GUNSHOT_CHANCE_STEP,
                )
            })
            .is_some(),
        "gorefulllimbs" => parse_bool(raw).map(|v| cfg.full_limbs = v).is_some(),
        "gorepostmortem" => parse_bool(raw).map(|v| cfg.post_mortem = v).is_some(),
        "goredamagethreshold" => raw
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .map(|v| {
                cfg.threshold_pct = snap_u8(v, THRESHOLD_MIN, THRESHOLD_MAX, THRESHOLD_STEP)
            })
            .is_some(),
        "goresurvivehandfoot" => raw
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .map(|v| {
                cfg.survive_hand_foot_pct = snap_u8(v, SURVIVE_MIN, SURVIVE_MAX, SURVIVE_STEP)
            })
            .is_some(),
        "goreprotectstory" => parse_bool(raw).map(|v| cfg.protect_story = v).is_some(),
        "gorebloodpools" => parse_bool(raw).map(|v| cfg.blood_pools = v).is_some(),
        "gorekillcam" => KillCam::parse(raw).map(|v| cfg.kill_cam = v).is_some(),
        "gorekillcamspeed" => raw
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .map(|v| cfg.slowmo_pct = snap_u8(v, SLOWMO_MIN, SLOWMO_MAX, SLOWMO_STEP))
            .is_some(),
        "gorekillcamcooldown" => raw
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .map(|v| cfg.cooldown_secs = snap_u8(v, COOLDOWN_MIN, COOLDOWN_MAX, COOLDOWN_STEP))
            .is_some(),
        _ => false,
    }
}

fn bool_text(v: bool) -> &'static str {
    if v { "true" } else { "false" }
}

/// Writes all gore keys to [Weapons] (used by Reset and by dirty saves).
pub fn patch_ini(cfg: &Config, s: &mut String) {
    let values = [
        ("GoreEnabled", bool_text(cfg.enabled).to_string()),
        ("GoreExplosions", bool_text(cfg.explosions).to_string()),
        ("GoreVehicles", bool_text(cfg.vehicles).to_string()),
        ("GoreGunshots", bool_text(cfg.gunshots).to_string()),
        ("GoreGunshotChance", cfg.gunshot_chance_pct.to_string()),
        ("GoreFullLimbs", bool_text(cfg.full_limbs).to_string()),
        ("GorePostMortem", bool_text(cfg.post_mortem).to_string()),
        ("GoreDamageThreshold", cfg.threshold_pct.to_string()),
        ("GoreSurviveHandFoot", cfg.survive_hand_foot_pct.to_string()),
        ("GoreProtectStory", bool_text(cfg.protect_story).to_string()),
        ("GoreBloodPools", bool_text(cfg.blood_pools).to_string()),
        ("GoreKillCam", (cfg.kill_cam as u8).to_string()),
        ("GoreKillCamSpeed", cfg.slowmo_pct.to_string()),
        ("GoreKillCamCooldown", cfg.cooldown_secs.to_string()),
    ];
    for (key, value) in values {
        crate::ini::patch(s, INI_SECTION, key, &value);
    }
}

/// Loads the gore settings from ModMenu.ini like the other Weapons options.
pub fn load_ini(path: &Path) -> Config {
    let mut cfg = Config::DEFAULT;
    for key in INI_KEYS {
        if let Ok(Some(raw)) = crate::ini::read_key(path, INI_SECTION, key) {
            parse_ini_value(&mut cfg, key, &raw);
        }
    }
    cfg
}

/// Menu-side settings handoff to the fiber; read on every tick.
static CONFIG: Mutex<Config> = Mutex::new(Config::DEFAULT);

pub fn set_config(cfg: Config) {
    *CONFIG.lock().unwrap_or_else(|e| e.into_inner()) = cfg;
}

pub fn current_config() -> Config {
    *CONFIG.lock().unwrap_or_else(|e| e.into_inner())
}

// ------------------------------------------------------------------ pure gore rules

pub const INVALID_PED: u32 = 0x1FFFF;
pub const LIMB_HEAD: i32 = 0;
pub const LIMB_L_HAND: i32 = 3;
pub const LIMB_L_FOREARM: i32 = 4;
pub const LIMB_L_UPPER_ARM: i32 = 5;
pub const LIMB_R_HAND: i32 = 6;
pub const LIMB_R_FOREARM: i32 = 7;
pub const LIMB_R_UPPER_ARM: i32 = 8;
pub const LIMB_L_FOOT: i32 = 9;
pub const LIMB_L_CALF: i32 = 10;
pub const LIMB_L_THIGH: i32 = 11;
pub const LIMB_R_FOOT: i32 = 12;
pub const LIMB_R_CALF: i32 = 13;
pub const LIMB_R_THIGH: i32 = 14;
pub const LIMB_TORSO: i32 = -1;

/// Whole-body burst mask: head, both upper arms, both thighs (CDismembermentMgr limb bits,
/// facts from bbc-mods/QuicksilverVI via OverkillVI research).
pub const BURST_MASK: u64 = (1 << LIMB_HEAD)
    | (1 << LIMB_L_UPPER_ARM)
    | (1 << LIMB_R_UPPER_ARM)
    | (1 << LIMB_L_THIGH)
    | (1 << LIMB_R_THIGH);
pub const HEAD_MASK: u64 = 1 << LIMB_HEAD;
pub const SMALL_MASK: u64 = (1 << LIMB_L_HAND)
    | (1 << LIMB_R_HAND)
    | (1 << LIMB_L_FOOT)
    | (1 << LIMB_R_FOOT);

pub const EXPLOSION_RADIUS: f32 = 8.0;
pub const BURST_RADIUS: f32 = 3.0;
pub const BLEEDOUT_SECS: f32 = 15.0;
pub const SURVIVE_BLEEDOUT_SECS: f32 = 3600.0;
pub const DEAD_SKIP_SECS: f32 = 10.0;
pub const SPAWN_GRACE_SECS: f64 = 3.0;
pub const KILLCAM_HOLD_SECS: f32 = 1.5;
pub const KILLCAM_RECOVER_SECS: f32 = 0.25;
pub const KILLCAM_FLY_MS: u32 = 700;
pub const FREEZE_SCALE: f32 = 0.01;
pub const MIN_VALID_HIT_SHARE: f32 = 0.05;

/// GTA joaat32 with ASCII lowercasing (the hash form GTA VI uses for bone names).
pub const fn joaat32(s: &str) -> u32 {
    let bytes = s.as_bytes();
    let mut hash: u32 = 0;
    let mut i = 0;
    while i < bytes.len() {
        let mut b = bytes[i];
        if b >= b'A' && b <= b'Z' {
            b += 32;
        }
        hash = hash.wrapping_add(b as u32);
        hash = hash.wrapping_add(hash.wrapping_shl(10));
        hash ^= hash >> 6;
        i += 1;
    }
    hash = hash.wrapping_add(hash.wrapping_shl(3));
    hash ^= hash >> 11;
    hash.wrapping_add(hash.wrapping_shl(15))
}

pub const BONE_SKEL_HEAD: u32 = joaat32("SKEL_Head");

// Hit bone -> limb bit index (-1 torso). Bone names/hashes approach per OverkillVI research.
pub const BONES: &[(u32, i32, &str)] = &[
    (joaat32("SKEL_Head"), LIMB_HEAD, "head"),
    (joaat32("SKEL_Neck_1"), LIMB_HEAD, "neck"),
    (joaat32("SKEL_Neck0"), LIMB_HEAD, "neck"),
    (joaat32("SKEL_Neck1"), LIMB_HEAD, "neck"),
    (joaat32("SKEL_L_Hand"), LIMB_L_HAND, "left hand"),
    (joaat32("SKEL_R_Hand"), LIMB_R_HAND, "right hand"),
    (joaat32("SKEL_L_Forearm"), LIMB_L_FOREARM, "left forearm"),
    (joaat32("SKEL_R_Forearm"), LIMB_R_FOREARM, "right forearm"),
    (joaat32("RB_L_ForeArmRoll"), LIMB_L_FOREARM, "left forearm"),
    (joaat32("RB_R_ForeArmRoll"), LIMB_R_FOREARM, "right forearm"),
    (joaat32("SKEL_L_UpperArm"), LIMB_L_UPPER_ARM, "left upper arm"),
    (joaat32("SKEL_R_UpperArm"), LIMB_R_UPPER_ARM, "right upper arm"),
    (joaat32("RB_L_ArmRoll"), LIMB_L_UPPER_ARM, "left upper arm"),
    (joaat32("RB_R_ArmRoll"), LIMB_R_UPPER_ARM, "right upper arm"),
    (joaat32("SKEL_L_Clavicle"), LIMB_L_UPPER_ARM, "left shoulder"),
    (joaat32("SKEL_R_Clavicle"), LIMB_R_UPPER_ARM, "right shoulder"),
    (joaat32("SKEL_L_Foot"), LIMB_L_FOOT, "left foot"),
    (joaat32("SKEL_R_Foot"), LIMB_R_FOOT, "right foot"),
    (joaat32("SKEL_L_Toe0"), LIMB_L_FOOT, "left foot"),
    (joaat32("SKEL_R_Toe0"), LIMB_R_FOOT, "right foot"),
    (joaat32("SKEL_L_Calf"), LIMB_L_CALF, "left calf"),
    (joaat32("SKEL_R_Calf"), LIMB_R_CALF, "right calf"),
    (joaat32("SKEL_L_Thigh"), LIMB_L_THIGH, "left thigh"),
    (joaat32("SKEL_R_Thigh"), LIMB_R_THIGH, "right thigh"),
    (joaat32("RB_L_ThighRoll"), LIMB_L_THIGH, "left thigh"),
    (joaat32("RB_R_ThighRoll"), LIMB_R_THIGH, "right thigh"),
    (joaat32("SKEL_ROOT"), LIMB_TORSO, "root"),
    (joaat32("SKEL_Pelvis"), LIMB_TORSO, "pelvis"),
    (joaat32("SKEL_Spine_Root"), LIMB_TORSO, "torso"),
    (joaat32("SKEL_Spine0"), LIMB_TORSO, "torso"),
    (joaat32("SKEL_Spine1"), LIMB_TORSO, "torso"),
    (joaat32("SKEL_Spine2"), LIMB_TORSO, "chest"),
    (joaat32("SKEL_Spine3"), LIMB_TORSO, "chest"),
];

// Reference bones for hits on unlisted bones (fingers, toes, face): nearest one wins.
pub const NEAREST_BONES: &[(u32, i32)] = &[
    (joaat32("SKEL_Head"), LIMB_HEAD),
    (joaat32("SKEL_L_Hand"), LIMB_L_HAND),
    (joaat32("SKEL_R_Hand"), LIMB_R_HAND),
    (joaat32("SKEL_L_Forearm"), LIMB_L_FOREARM),
    (joaat32("SKEL_R_Forearm"), LIMB_R_FOREARM),
    (joaat32("SKEL_L_UpperArm"), LIMB_L_UPPER_ARM),
    (joaat32("SKEL_R_UpperArm"), LIMB_R_UPPER_ARM),
    (joaat32("SKEL_L_Foot"), LIMB_L_FOOT),
    (joaat32("SKEL_R_Foot"), LIMB_R_FOOT),
    (joaat32("SKEL_L_Calf"), LIMB_L_CALF),
    (joaat32("SKEL_R_Calf"), LIMB_R_CALF),
    (joaat32("SKEL_L_Thigh"), LIMB_L_THIGH),
    (joaat32("SKEL_R_Thigh"), LIMB_R_THIGH),
    (joaat32("SKEL_Spine2"), LIMB_TORSO),
    (joaat32("SKEL_Pelvis"), LIMB_TORSO),
    (joaat32("SKEL_Spine0"), LIMB_TORSO),
];

pub fn part_of_bone(bone: u32) -> Option<i32> {
    BONES.iter().find(|&&(h, _, _)| h == bone).map(|&(_, limb, _)| limb)
}

pub fn limb_token(limb: i32) -> &'static str {
    match limb {
        LIMB_HEAD => "head",
        LIMB_L_HAND => "left-hand",
        LIMB_L_FOREARM => "left-forearm",
        LIMB_L_UPPER_ARM => "left-arm",
        LIMB_R_HAND => "right-hand",
        LIMB_R_FOREARM => "right-forearm",
        LIMB_R_UPPER_ARM => "right-arm",
        LIMB_L_FOOT => "left-foot",
        LIMB_L_CALF => "left-calf",
        LIMB_L_THIGH => "left-leg",
        LIMB_R_FOOT => "right-foot",
        LIMB_R_CALF => "right-calf",
        LIMB_R_THIGH => "right-leg",
        _ => "torso",
    }
}

pub fn describe_limbs(limbs: u64) -> String {
    if limbs == BURST_MASK {
        return "whole-body".to_string();
    }
    if limbs.count_ones() == 1 {
        let bit = limbs.trailing_zeros() as i32;
        return limb_token(bit).to_string();
    }
    let mut out = String::new();
    for bit in 0..64u32 {
        if limbs & (1u64 << bit) != 0 {
            if !out.is_empty() {
                out.push('+');
            }
            out.push_str(limb_token(bit as i32));
        }
    }
    if out.is_empty() { "none".to_string() } else { out }
}

pub fn parts_count(limbs: u64) -> usize {
    limbs.count_ones() as usize
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cause {
    Explosion,
    Vehicle,
    Gunshot,
}

impl Cause {
    pub fn token(self) -> &'static str {
        match self {
            Self::Explosion => "explosion",
            Self::Vehicle => "vehicle",
            Self::Gunshot => "gunshot",
        }
    }
}

/// Damage source classification. Vehicle damage wins over a nearby blast, an explosion
/// within range wins over ped/object damage, everything else that hurt the ped is a gunshot
/// (gunshot-family damage; no game code patch required).
pub fn classify(by_vehicle: bool, explosion_near: bool, by_ped: bool, by_object: bool) -> Option<Cause> {
    if by_vehicle {
        Some(Cause::Vehicle)
    } else if explosion_near {
        Some(Cause::Explosion)
    } else if by_ped || by_object {
        Some(Cause::Gunshot)
    } else {
        None
    }
}

pub fn cause_allowed(cfg: &Config, cause: Cause) -> bool {
    match cause {
        Cause::Explosion => cfg.explosions,
        Cause::Vehicle => cfg.vehicles,
        Cause::Gunshot => cfg.gunshots,
    }
}

/// True when the health lost since the previous visit clears the damage threshold.
pub fn drop_clears_threshold(drop: i32, max_health: i32, threshold_pct: u8) -> bool {
    if drop <= 0 {
        return false;
    }
    let max_health = i64::from(max_health.max(1));
    let drop = i64::from(drop);
    let threshold = i64::from(threshold_pct.clamp(THRESHOLD_MIN, THRESHOLD_MAX));
    drop * 100 >= max_health * threshold
}

#[derive(Clone, Copy, Debug, Default)]
pub struct PedFlags {
    pub is_player: bool,
    pub is_human: bool,
    pub can_be_damaged: bool,
    pub is_story: bool,
    pub is_partner: bool,
    pub in_player_group: bool,
    pub dead_for_secs: f32,
}

/// Never-touch rules: player and non-human peds are always skipped; invulnerable/mission
/// peds and peds dead for long are always skipped; partner, group and story characters
/// are skipped while the protect switch is on.
pub fn protected(cfg: &Config, p: &PedFlags) -> bool {
    if p.is_player || !p.is_human || !p.can_be_damaged {
        return true;
    }
    if p.dead_for_secs >= DEAD_SKIP_SECS {
        return true;
    }
    cfg.protect_story && (p.is_story || p.is_partner || p.in_player_group)
}

/// A lost hand or foot can be survived; head, burst and larger limbs never survive.
pub fn survives_hand_foot(cfg: &Config, limbs: u64, roll: f32) -> bool {
    if limbs == 0 || limbs & !SMALL_MASK != 0 {
        return false;
    }
    roll * 100.0 < f32::from(cfg.survive_hand_foot_pct)
}

/// Limb mask the game's dismemberment manager should cut for this hit.
pub fn planned_limbs(cause: Cause, bone_limb: Option<i32>, direct_blast: bool) -> u64 {
    if cause == Cause::Explosion && direct_blast {
        BURST_MASK
    } else {
        match bone_limb {
            Some(limb) if limb >= 0 && limb < 64 => 1u64 << limb,
            _ => 0,
        }
    }
}

pub fn remaining_limbs(wanted: u64, already_cut: u64) -> u64 {
    wanted & !already_cut
}

/// 0..1 pseudo-random source for survivability rolls, spread and blood pools.
#[derive(Clone, Copy)]
struct Rng(u32);

impl Rng {
    const fn new(seed: u32) -> Self {
        Self(seed)
    }
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        ((self.0 >> 8) & 0xFFFF) as f32 / 65535.0
    }
}

// ------------------------------------------------------------------ game ABI (GTA VI 1.0.2.1)

// Direct game function RVAs (1.0.2.1), each checked against the file image before use.
// Approach and RVAs per OverkillVI research (facts only); the dismemberment request
// layout and limb bits come from bbc-mods/QuicksilverVI research (facts only).
const RVA_MANAGER: usize = 0x0AB5_6D88;
const RVA_PED_POOL: usize = 0x0ABB_6918;
const RVA_CTOR: usize = 0x01BF_C6F0;
const RVA_EXECUTE: usize = 0x033A_8E00;
const RVA_MASK_HELPER: usize = 0x01B7_7B50;
const RVA_FORCE_SITE: usize = 0x033A_8EDD;
const RVA_ENTITY_TO_HANDLE: usize = 0x01FB_BAC0;
const RVA_SCRIPT_SCALE: usize = 0x06DD_88F4;

const CTOR_PROLOGUE: &[u8] = &[
    0x56, 0x48, 0x83, 0xEC, 0x20, 0xC4, 0xE2, 0x79, 0x18, 0x05, 0xE2, 0xD8, 0x55, 0x04, 0xC4, 0xE2,
];
const EXECUTE_PROLOGUE: &[u8] = &[
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0xE8,
];
const MASK_HELPER_PROLOGUE: &[u8] = &[
    0xB8, 0x01, 0x00, 0x00, 0x00, 0xC4, 0xE2, 0xE9, 0xF7, 0xC0, 0xC1, 0xEA, 0x06, 0x48, 0x09, 0x44,
    0xD1, 0x60, 0xC3,
];
const FORCE_SITE_PROLOGUE: &[u8] = &[0x80, 0x7D, 0x6E, 0x00, 0x75, 0x51, 0x4C, 0x89];
const ENTITY_TO_HANDLE_PROLOGUE: &[u8] = &[
    0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0xC5, 0xF8, 0x57, 0xC0, 0x44, 0x89, 0xC3, 0x48, 0x89,
    0xD6, 0x48, 0x89, 0xCF,
];

const FILE_CHECK_SITES: &[(usize, &[u8])] = &[
    (RVA_CTOR, CTOR_PROLOGUE),
    (RVA_EXECUTE, EXECUTE_PROLOGUE),
    (RVA_MASK_HELPER, MASK_HELPER_PROLOGUE),
    (RVA_FORCE_SITE, FORCE_SITE_PROLOGUE),
    (RVA_ENTITY_TO_HANDLE, ENTITY_TO_HANDLE_PROLOGUE),
];

// ------------------------------------------------------------------ phase-2 code patches (approved)
//
// Each code site is checked against the FILE IMAGE bytes before it is ever applied (never
// hashed or verified in memory). On a mismatch only that patch is skipped (one log line)
// and the rest keep working. RVAs and original bytes are facts from OverkillVI research.

const RVA_GUNSHOT_CHANCE: usize = 0x026D_8970;
const ORIG_GUNSHOT_CHANCE: [u8; 8] = [0xD6, 0xE8, 0xEA, 0x64, 0x3F, 0xFF, 0x48, 0x8B];
const RVA_FULL_LIMBS: usize = 0x026D_8BD8;
const ORIG_FULL_LIMBS: [u8; 8] = [0x00, 0x48, 0x23, 0x51, 0x60, 0xE8, 0x6E, 0x5F];
const RVA_POST_MORTEM: usize = 0x033A_B0F8;
const ORIG_POST_MORTEM: [u8; 8] = [0x27, 0x00, 0x00, 0x7F, 0xC7, 0x48, 0x89, 0xF1];
const RVA_SMOOTH0: usize = 0x0222_607D;
const ORIG_SMOOTH0: [u8; 8] = [0xC5, 0xFA, 0x10, 0x0D, 0xDB, 0x15, 0x62, 0x04];
const RVA_SMOOTH1: usize = 0x0222_609C;
const ORIG_SMOOTH1: [u8; 8] = [0xC5, 0xFA, 0x10, 0x1D, 0xBC, 0x15, 0x62, 0x04];
// Data byte (not .text): cannot be verified against the file image; read/logged at apply.
const RVA_SCALE_LOCK: usize = 0x098F_8278;

const PATCH_COUNT: usize = 5;
const PATCH_GUNSHOT_CHANCE: usize = 0;
const PATCH_FULL_LIMBS: usize = 1;
const PATCH_POST_MORTEM: usize = 2;
const PATCH_SMOOTH_SLOWMO: usize = 3;
const PATCH_SCALE_LOCK: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PatchKind {
    GunshotChance,
    FullLimbs,
    PostMortem,
    SmoothSlowMo,
    TimeScaleLock,
}

impl PatchKind {
    pub const ALL: [Self; PATCH_COUNT] = [
        Self::GunshotChance,
        Self::FullLimbs,
        Self::PostMortem,
        Self::SmoothSlowMo,
        Self::TimeScaleLock,
    ];

    pub fn index(self) -> usize {
        match self {
            Self::GunshotChance => PATCH_GUNSHOT_CHANCE,
            Self::FullLimbs => PATCH_FULL_LIMBS,
            Self::PostMortem => PATCH_POST_MORTEM,
            Self::SmoothSlowMo => PATCH_SMOOTH_SLOWMO,
            Self::TimeScaleLock => PATCH_SCALE_LOCK,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::GunshotChance => "gunshot_chance",
            Self::FullLimbs => "full_limbs",
            Self::PostMortem => "post_mortem",
            Self::SmoothSlowMo => "smooth_slowmo",
            Self::TimeScaleLock => "time_scale_lock",
        }
    }

    pub fn rva(self) -> usize {
        match self {
            Self::GunshotChance => RVA_GUNSHOT_CHANCE,
            Self::FullLimbs => RVA_FULL_LIMBS,
            Self::PostMortem => RVA_POST_MORTEM,
            Self::SmoothSlowMo => RVA_SMOOTH0,
            Self::TimeScaleLock => RVA_SCALE_LOCK,
        }
    }
}

/// Pure patch state machine: which patches should be active for a config and kill-cam phase.
/// Master switch gates every patch; Gunshots gates gunshot_chance; Full Limbs and
/// Post-Mortem Cuts gate their own switch; smooth slow-motion and the time-scale lock
/// byte apply only while a kill cam is active.
pub fn desired_patches(cfg: &Config, kill_cam_active: bool) -> [bool; PATCH_COUNT] {
    let master = cfg.enabled;
    let cam = master && kill_cam_active && cfg.kill_cam != KillCam::Off;
    [
        master && cfg.gunshots,
        master && cfg.full_limbs,
        master && cfg.post_mortem,
        cam,
        cam,
    ]
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PatchAction {
    Apply,
    Restore,
    None,
}

pub fn patch_actions(
    applied: [bool; PATCH_COUNT],
    desired: [bool; PATCH_COUNT],
    verified: [bool; PATCH_COUNT],
) -> [PatchAction; PATCH_COUNT] {
    core::array::from_fn(|i| {
        if desired[i] && !applied[i] {
            if verified[i] { PatchAction::Apply } else { PatchAction::None }
        } else if !desired[i] && applied[i] {
            PatchAction::Restore
        } else {
            PatchAction::None
        }
    })
}

/// Bytes written over the gunshot-roll call site: same `call rel32` instruction with
/// the relative target pointing at our own small stub. `site_addr` is the absolute
/// address of the patched 8-byte site (base + RVA).
fn patched_gunshot_bytes(orig: [u8; 8], site_addr: usize, stub_addr: usize) -> Option<[u8; 8]> {
    let next_instruction = site_addr.checked_add(6)?; // site+1 is E8, call length 5
    let rel = (stub_addr as isize).checked_sub(next_instruction as isize)?;
    let rel = i32::try_from(rel).ok()?;
    let mut out = orig;
    out[1] = 0xE8;
    out[2..6].copy_from_slice(&rel.to_le_bytes());
    Some(out)
}

/// Our own stub: mov eax, imm32 (float bits) ; movd xmm0, eax ; ret.
/// Returns the float chance in xmm0 to the game's call site.
fn gunshot_stub_code(chance_pct: u8) -> [u8; 10] {
    let chance = f32::from(chance_pct.min(100)) / 100.0;
    let bits = chance.to_bits().to_le_bytes();
    [
        0xB8,
        bits[0],
        bits[1],
        bits[2],
        bits[3],
        0x66,
        0x0F,
        0x6E,
        0xC0,
        0xC3,
    ]
}

fn patched_full_limbs_bytes(orig: [u8; 8]) -> [u8; 8] {
    let mut out = orig;
    out[2] = 0x8B; // and rdx,[rcx+60h] -> mov rdx,[rcx+60h]
    out
}

fn patched_post_mortem_bytes(orig: [u8; 8]) -> [u8; 8] {
    let mut out = orig;
    out[3] = 0x90; // jg rel8 -> nop
    out[4] = 0x90;
    out
}

fn patched_smooth_bytes(orig: [u8; 8], site_addr: usize, value_addr: usize) -> Option<[u8; 8]> {
    let next_instruction = site_addr.checked_add(8)?;
    let disp = (value_addr as isize).checked_sub(next_instruction as isize)?;
    let disp = i32::try_from(disp).ok()?;
    let mut out = orig;
    out[4..8].copy_from_slice(&disp.to_le_bytes());
    Some(out)
}

// Original bytes are kept in memory for the lifetime of the DLL: slots 0..4 are one per
// patch, slot 5 keeps the second smooth slow-motion site.
const ORIGINAL_SLOTS: usize = 6;
const ORIGINAL_SMOOTH1_SLOT: usize = 5;

#[derive(Clone, Copy)]
struct PatchState {
    verified: [bool; PATCH_COUNT],
    applied: [bool; PATCH_COUNT],
    failed: [bool; PATCH_COUNT],
    original: [[u8; 8]; ORIGINAL_SLOTS],
    lock_original: u8,
    stub_addr: usize,
    stub_chance_bits: u32,
    smooth_page: usize,
}

impl PatchState {
    const fn new() -> Self {
        Self {
            verified: [false; PATCH_COUNT],
            applied: [false; PATCH_COUNT],
            failed: [false; PATCH_COUNT],
            original: [[0u8; 8]; ORIGINAL_SLOTS],
            lock_original: 0,
            stub_addr: 0,
            stub_chance_bits: 0,
            smooth_page: 0,
        }
    }
}

fn patch_log_line(name: &str, rva: usize, result: &str, reason: &str, extra: &str) -> String {
    format!("gore: patch={name} rva=0x{rva:X} result={result} reason={reason}{extra}")
}

fn patch_log(name: &str, rva: usize, result: &str, reason: &str, extra: &str) {
    log(patch_log_line(name, rva, result, reason, extra));
}

fn log_patch(kind: PatchKind, result: &str, reason: &str, extra: &str) {
    patch_log(kind.name(), kind.rva(), result, reason, extra);
}

#[repr(C, align(16))]
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
struct NativeHandle {
    lo: u64,
    hi: u64,
}

impl NativeHandle {
    fn valid(self) -> bool {
        self.lo != 0 || self.hi != 0
    }
    fn matches(self, other: Self) -> bool {
        self.lo == other.lo && self.hi == other.hi
    }
    fn from_raw(raw: [u64; 2]) -> Self {
        Self { lo: raw[0], hi: raw[1] }
    }
}

type NativeInitFn = unsafe extern "C-unwind" fn(u64);
type NativePush64Fn = unsafe extern "C-unwind" fn(u64);
type NativeCallFn = unsafe extern "C-unwind" fn() -> *mut u64;
type NativeExistsFn = unsafe extern "C-unwind" fn(u64) -> u8;

// Native hashes and handler argument shapes looked up in the verified 1.0.2.1 native
// list, approach per VISE (MIT); OverkillVI research also calls these natives.
const NAT_PLAYER_PED_ID: u64 = 0x6471_F11F_F69D_8A77;
const NAT_IS_PED_HUMAN: u64 = 0x566D_8862_467F_F9E2;
const NAT_GET_ENTITY_HEALTH: u64 = 0x158C_3F08_7DC9_7878;
const NAT_GET_ENTITY_MAX_HEALTH: u64 = 0x92E8_F3C3_EA28_A89F;
const NAT_SET_ENTITY_HEALTH: u64 = 0x7420_54EA_53D8_9812;
const NAT_GET_ENTITY_COORDS: u64 = 0x6C66_0BB2_5792_A0F9;
const NAT_GET_ENTITY_HEIGHT_ABOVE_GROUND: u64 = 0x5F70_9C16_F2C4_A451;
const NAT_GET_ENTITY_CAN_BE_DAMAGED: u64 = 0x0D0F_FA02_8A20_618C;
const NAT_GET_PED_LAST_DAMAGE_BONE: u64 = 0x4261_5B63_28A6_9F09;
const NAT_GET_ENTITY_BONE_INDEX_BY_NAME: u64 = 0x3893_EDB1_4535_7016;
const NAT_GET_WORLD_POSITION_OF_ENTITY_BONE: u64 = 0xCB97_E35A_7D30_5AF1;
const NAT_HAS_ENTITY_BEEN_DAMAGED_BY_ANY_PED: u64 = 0xD2AD_2781_66CB_163B;
const NAT_HAS_ENTITY_BEEN_DAMAGED_BY_ANY_VEHICLE: u64 = 0x219A_3BDC_96A2_83D9;
const NAT_HAS_ENTITY_BEEN_DAMAGED_BY_ANY_OBJECT: u64 = 0x7F32_DC59_8C44_89C7;
const NAT_CLEAR_ENTITY_LAST_DAMAGE_ENTITY: u64 = 0xB231_02F0_44E6_5382;
const NAT_IS_EXPLOSION_IN_SPHERE: u64 = 0x27D3_446F_29D2_27B9;
const NAT_DOES_ENTITY_EXIST: u64 = 0xD1F0_E988_2BD4_2914;
const NAT_IS_PED_DEAD_OR_DYING: u64 = 0x7736_AFC7_CCE8_2124;
const NAT_HAS_ENTITY_BEEN_DAMAGED_BY_ENTITY: u64 = 0xEEBC_5379_8491_8413;
const NAT_GET_PERSCHAR_INDEX_FROM_PED: u64 = 0xC2AF_EF69_CD5E_1C47;
const NAT_GET_PARTNER_PED: u64 = 0xDA47_D31E_9BE2_9968;
const NAT_GET_PED_GROUP_INDEX: u64 = 0x4B18_598A_0E9D_1ECC;
const NAT_SET_PED_DIES_WHEN_INJURED: u64 = 0x3AF3_ADE1_3DC2_D490;
const NAT_SET_PED_MIN_INJURY_LEVEL: u64 = 0xD428_4D0D_B6C6_2766;
const NAT_SET_PED_BLEEDOUT_TIME: u64 = 0xF7BC_525D_02CE_A2CF;
const NAT_FAKE_SET_PED_LOCO_INJURED: u64 = 0xA716_7B7E_74C3_4F7E;
const NAT_ADD_BLOOD_POOLS_FOR_PED: u64 = 0x0C14_16C0_2031_7316;
const NAT_ADD_BLOOD_POOL_AT_COORDS: u64 = 0x59FE_B2B0_05D1_3387;
const NAT_GET_IS_LOADING_SCREEN_ACTIVE: u64 = 0x6F9A_64F3_8E2B_40A7;
const NAT_IS_SCREEN_FADED_OUT: u64 = 0x20D0_07B8_0AB8_D37F;
const NAT_SET_TIME_SCALE: u64 = 0xAF7A_B7A9_697D_509F;
const NAT_GET_FINAL_RENDERED_CAM_COORD: u64 = 0x13D4_BE90_ACAD_1FDA;
const NAT_GET_FINAL_RENDERED_CAM_FOV: u64 = 0xE1AF_7095_FB50_8868;
const NAT_CREATE_CAMERA_WITH_PARAMS: u64 = 0xD81D_29F4_6746_6460;
const NAT_POINT_CAM_AT_ENTITY: u64 = 0xF8B2_C59E_03D7_9819;
const NAT_SET_CAM_ACTIVE_WITH_INTERP: u64 = 0x783E_5370_74EA_51D6;
const NAT_RENDER_SCRIPT_CAMS: u64 = 0x1B6B_D1B0_CCD7_EE98;
const NAT_SET_CAM_ACTIVE: u64 = 0x9EC7_FF37_78D6_A435;
const NAT_DESTROY_CAM: u64 = 0x2802_AEBA_B198_1F49;

const REQUIRED_NATIVES: &[u64] = &[
    NAT_PLAYER_PED_ID,
    NAT_IS_PED_HUMAN,
    NAT_GET_ENTITY_HEALTH,
    NAT_GET_ENTITY_MAX_HEALTH,
    NAT_SET_ENTITY_HEALTH,
    NAT_GET_ENTITY_COORDS,
    NAT_GET_ENTITY_HEIGHT_ABOVE_GROUND,
    NAT_GET_ENTITY_CAN_BE_DAMAGED,
    NAT_GET_PED_LAST_DAMAGE_BONE,
    NAT_GET_ENTITY_BONE_INDEX_BY_NAME,
    NAT_GET_WORLD_POSITION_OF_ENTITY_BONE,
    NAT_HAS_ENTITY_BEEN_DAMAGED_BY_ANY_PED,
    NAT_HAS_ENTITY_BEEN_DAMAGED_BY_ANY_VEHICLE,
    NAT_HAS_ENTITY_BEEN_DAMAGED_BY_ANY_OBJECT,
    NAT_CLEAR_ENTITY_LAST_DAMAGE_ENTITY,
    NAT_IS_EXPLOSION_IN_SPHERE,
    NAT_DOES_ENTITY_EXIST,
    NAT_IS_PED_DEAD_OR_DYING,
    NAT_HAS_ENTITY_BEEN_DAMAGED_BY_ENTITY,
    NAT_GET_PERSCHAR_INDEX_FROM_PED,
    NAT_GET_PARTNER_PED,
    NAT_GET_PED_GROUP_INDEX,
    NAT_SET_PED_DIES_WHEN_INJURED,
    NAT_SET_PED_MIN_INJURY_LEVEL,
    NAT_SET_PED_BLEEDOUT_TIME,
    NAT_FAKE_SET_PED_LOCO_INJURED,
    NAT_ADD_BLOOD_POOLS_FOR_PED,
    NAT_ADD_BLOOD_POOL_AT_COORDS,
    NAT_GET_IS_LOADING_SCREEN_ACTIVE,
    NAT_IS_SCREEN_FADED_OUT,
    NAT_SET_TIME_SCALE,
    NAT_GET_FINAL_RENDERED_CAM_COORD,
    NAT_GET_FINAL_RENDERED_CAM_FOV,
    NAT_CREATE_CAMERA_WITH_PARAMS,
    NAT_POINT_CAM_AT_ENTITY,
    NAT_SET_CAM_ACTIVE_WITH_INTERP,
    NAT_RENDER_SCRIPT_CAMS,
    NAT_SET_CAM_ACTIVE,
    NAT_DESTROY_CAM,
];

static NAT_INIT: AtomicUsize = AtomicUsize::new(0);
static NAT_PUSH: AtomicUsize = AtomicUsize::new(0);
static NAT_CALL: AtomicUsize = AtomicUsize::new(0);
static NAT_EXISTS: AtomicUsize = AtomicUsize::new(0);
static FN_CTOR: AtomicUsize = AtomicUsize::new(0);
static FN_EXECUTE: AtomicUsize = AtomicUsize::new(0);
static FN_ENTITY_TO_HANDLE: AtomicUsize = AtomicUsize::new(0);
static GAME_BASE: AtomicUsize = AtomicUsize::new(0);
static AVAILABLE: AtomicBool = AtomicBool::new(false);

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
    fn VirtualProtect(
        addr: *mut c_void,
        len: usize,
        new_protect: u32,
        old_protect: *mut u32,
    ) -> i32;
    fn VirtualAlloc(
        addr: *mut c_void,
        len: usize,
        allocation_type: u32,
        protect: u32,
    ) -> *mut c_void;
    fn VirtualFree(addr: *mut c_void, len: usize, free_type: u32) -> i32;
    fn FlushInstructionCache(process: *mut c_void, addr: *const c_void, len: usize) -> i32;
}

fn plausible_ptr(p: usize) -> bool {
    p >= 0x10000 && ((p - 0x10000) >> 16) < 0x7FFF_FFFF
}

unsafe fn safe_read<T: Copy>(addr: usize) -> Option<T> {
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
    ok.then(|| out.assume_init())
}

/// Verifies a `.text` RVA against the mapped module's backing file on disk, never
/// against live executable code in memory (`.text` file offset = RVA - 0xC00).
fn verify_file_sig(base: usize, image_size: usize, rva: usize, expected: &[u8]) -> bool {
    const TEXT_RVA_START: usize = 4096;
    const TEXT_FILE_DELTA: usize = 0xC00;
    if rva < TEXT_RVA_START
        || rva.checked_add(expected.len()).is_none_or(|end| end > image_size)
    {
        return false;
    }
    let file_off = (rva - TEXT_FILE_DELTA) as u64;
    let mut path = [0u16; 4096];
    let len = unsafe { GetModuleFileNameW(Some(HMODULE(base as _)), &mut path) } as usize;
    if len == 0 || len >= path.len() {
        return false;
    }
    let Ok(file) = File::open(std::ffi::OsString::from_wide(&path[..len])) else {
        return false;
    };
    let mut bytes = vec![0u8; expected.len()];
    file.seek_read(&mut bytes, file_off).ok() == Some(expected.len()) && bytes == expected
}

// CDismembermentMgr request (0x80 bytes, limbs at +0x60, force at +0x6E). Layout facts
// from bbc-mods/QuicksilverVI via OverkillVI research; no code copied.
#[repr(C, align(16))]
struct DismemberRequest {
    victim: u32,
    attacker: u32,
    other: u32,
    reserved: u32,
    impulse: [f32; 4],
    spin: [f32; 4],
    private_fields: [u8; 0x30],
    limbs: u64,
    effect: u32,
    effects: u8,
    partial: u8,
    force: u8,
    padding: u8,
    tail: [u8; 0x10],
}

type CtorFn = unsafe extern "C" fn(*mut DismemberRequest);
type ExecuteFn = unsafe extern "C" fn(usize, *mut DismemberRequest) -> u8;
type EntityToHandleFn = unsafe extern "C" fn(*mut c_void, *mut NativeHandle, i32);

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
    for &arg in args {
        push_fn(arg);
    }
    let ret = call_fn();
    if ret.is_null() {
        return None;
    }
    Some([*ret, *ret.add(1)])
}

unsafe fn native_bool(hash: u64, args: &[u64]) -> bool {
    call_native(hash, args).is_some_and(|r| (r[0] & 0xFF) != 0)
}

unsafe fn native_i32(hash: u64, args: &[u64]) -> i32 {
    call_native(hash, args).map_or(0, |r| r[0] as i32)
}

unsafe fn void_native(hash: u64, args: &[u64]) {
    let _ = call_native(hash, args);
}

#[inline]
fn fbits(v: f32) -> u64 {
    v.to_bits() as u64
}

#[inline]
fn pack_f32(a: f32, b: f32) -> u64 {
    fbits(a) | (fbits(b) << 32)
}

unsafe fn decode_vec(raw: [u64; 2]) -> Option<[f32; 3]> {
    let x = f32::from_bits(raw[0] as u32);
    let y = f32::from_bits((raw[0] >> 32) as u32);
    let z = f32::from_bits(raw[1] as u32);
    (x.is_finite() && y.is_finite() && z.is_finite()).then_some([x, y, z])
}

unsafe fn entity_coords(h: NativeHandle) -> Option<[f32; 3]> {
    decode_vec(call_native(NAT_GET_ENTITY_COORDS, &[h.lo, h.hi, 0])?)
}

unsafe fn player_handle() -> Option<NativeHandle> {
    let h = NativeHandle::from_raw(call_native(NAT_PLAYER_PED_ID, &[])?);
    h.valid().then_some(h)
}

unsafe fn to_handle(ent: *mut c_void) -> Option<NativeHandle> {
    let addr = FN_ENTITY_TO_HANDLE.load(Ordering::Acquire);
    if addr == 0 {
        return None;
    }
    let f: EntityToHandleFn = core::mem::transmute(addr);
    let mut h = NativeHandle::default();
    f(ent, &mut h, 2);
    h.valid().then_some(h)
}

unsafe fn read_script_scale(base: usize) -> Option<f32> {
    let v: f32 = safe_read(base.checked_add(RVA_SCRIPT_SCALE)?)?;
    (v.is_finite() && v > 0.0).then_some(v)
}

// ------------------------------------------------------------------ direct dismemberment call

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum CutResult {
    Accepted,
    Rejected,
    Unavailable,
}

impl CutResult {
    fn token(self) -> &'static str {
        match self {
            Self::Accepted => "accepted",
            Self::Rejected => "rejected",
            Self::Unavailable => "unavailable",
        }
    }
}

unsafe fn submit_cut(
    base: usize,
    victim_pool_id: u32,
    attacker_pool_id: u32,
    limbs: u64,
    up: f32,
    spin: f32,
) -> CutResult {
    if !AVAILABLE.load(Ordering::Acquire) {
        return CutResult::Unavailable;
    }
    let Some(manager) = safe_read::<usize>(base + RVA_MANAGER) else {
        return CutResult::Unavailable;
    };
    if !plausible_ptr(manager) {
        return CutResult::Unavailable;
    }
    let ctor_addr = FN_CTOR.load(Ordering::Acquire);
    let execute_addr = FN_EXECUTE.load(Ordering::Acquire);
    if ctor_addr == 0 || execute_addr == 0 {
        return CutResult::Unavailable;
    }
    let ctor: CtorFn = core::mem::transmute(ctor_addr);
    let execute: ExecuteFn = core::mem::transmute(execute_addr);
    let mut request: DismemberRequest = core::mem::zeroed();
    ctor(&mut request);
    request.victim = victim_pool_id;
    request.attacker = attacker_pool_id;
    request.other = INVALID_PED;
    request.impulse = [0.0, 0.0, up, 0.0];
    request.spin = [spin, -spin, spin * 0.5, 0.0];
    request.limbs = limbs;
    request.effects = 1;
    request.partial = 0;
    request.force = 1;
    if execute(manager, &mut request) != 0 {
        CutResult::Accepted
    } else {
        CutResult::Rejected
    }
}

// ------------------------------------------------------------------ hit bone

unsafe fn bone_world_pos(h: NativeHandle, bone_hash: u32) -> Option<[f32; 3]> {
    let index = call_native(NAT_GET_ENTITY_BONE_INDEX_BY_NAME, &[h.lo, h.hi, bone_hash as u64])?[0]
        as i32;
    if index < 0 {
        return None;
    }
    let raw = call_native(
        NAT_GET_WORLD_POSITION_OF_ENTITY_BONE,
        &[h.lo, h.hi, index as u32 as u64],
    )?;
    decode_vec(raw)
}

unsafe fn nearest_bone_limb(h: NativeHandle, hit_bone: u32) -> Option<i32> {
    let hit = bone_world_pos(h, hit_bone)?;
    let mut best: Option<i32> = None;
    let mut best_d = f32::MAX;
    for &(bone, limb) in NEAREST_BONES {
        let Some(at) = bone_world_pos(h, bone) else {
            continue;
        };
        let dx = at[0] - hit[0];
        let dy = at[1] - hit[1];
        let dz = at[2] - hit[2];
        let d = dx * dx + dy * dy + dz * dz;
        if d < best_d {
            best_d = d;
            best = Some(limb);
        }
    }
    best
}

#[repr(C, align(16))]
struct BoneOut(u32);

unsafe fn hit_limb(h: NativeHandle) -> Option<i32> {
    let mut bone = BoneOut(0);
    let ok = call_native(
        NAT_GET_PED_LAST_DAMAGE_BONE,
        &[h.lo, h.hi, core::ptr::addr_of_mut!(bone) as u64],
    )
    .is_some_and(|r| (r[0] & 0xFF) != 0);
    if !ok {
        return None;
    }
    let bone = core::ptr::read_volatile(core::ptr::addr_of!(bone.0));
    if bone == 0 {
        return None;
    }
    if let Some(limb) = part_of_bone(bone) {
        return Some(limb);
    }
    nearest_bone_limb(h, bone)
}

// ------------------------------------------------------------------ ped pool and protection

struct PoolInfo {
    storage: usize,
    flags: usize,
    stride: usize,
    capacity: usize,
    live_mask: u32,
}

unsafe fn read_pool(base: usize) -> Option<PoolInfo> {
    let pool = safe_read::<usize>(base + RVA_PED_POOL)?;
    if !plausible_ptr(pool) {
        return None;
    }
    let storage = safe_read::<usize>(pool)?;
    let stride = safe_read::<u32>(pool + 8)? as usize;
    let capacity = safe_read::<u32>(pool + 12)? as usize;
    let flags = safe_read::<usize>(pool + 0x28)?;
    let live_mask = safe_read::<u32>(pool + 0x30)?;
    if !plausible_ptr(storage)
        || !plausible_ptr(flags)
        || stride == 0
        || stride > 0x10000
        || capacity == 0
        || capacity > 0x20000
        || live_mask == 0
    {
        return None;
    }
    Some(PoolInfo { storage, flags, stride, capacity, live_mask })
}

unsafe fn pool_id(pool: &PoolInfo, index: usize) -> Option<u32> {
    if index >= pool.capacity {
        return None;
    }
    let entry_addr = pool.flags.checked_add(index.checked_mul(4)?)?;
    let entry = safe_read::<u32>(entry_addr)?;
    if entry & pool.live_mask != pool.live_mask {
        return None;
    }
    let id = (index as u32) | (entry & 0x07FE_0000);
    (id != INVALID_PED).then_some(id)
}

unsafe fn ped_protected(cfg: &Config, h: NativeHandle, player: NativeHandle, dead_for: f32) -> bool {
    if !native_bool(NAT_GET_ENTITY_CAN_BE_DAMAGED, &[h.lo, h.hi]) {
        return true;
    }
    let mut flags = PedFlags {
        is_player: false,
        is_human: true,
        can_be_damaged: true,
        is_story: false,
        is_partner: false,
        in_player_group: false,
        dead_for_secs: dead_for,
    };
    if !cfg.protect_story {
        return protected(cfg, &flags);
    }
    if let Some(r) = call_native(NAT_GET_PERSCHAR_INDEX_FROM_PED, &[h.lo, h.hi]) {
        flags.is_story = r[0] != 0 || r[1] != 0;
    }
    if let Some(r) = call_native(NAT_GET_PARTNER_PED, &[]) {
        let partner = NativeHandle::from_raw(r);
        flags.is_partner = partner.valid() && partner.matches(h);
    }
    if let (Some(pg), Some(hg)) = (
        call_native(NAT_GET_PED_GROUP_INDEX, &[player.lo, player.hi]),
        call_native(NAT_GET_PED_GROUP_INDEX, &[h.lo, h.hi]),
    ) {
        let pg = NativeHandle::from_raw(pg);
        let hg = NativeHandle::from_raw(hg);
        flags.in_player_group = pg.valid() && pg.matches(hg);
    }
    protected(cfg, &flags)
}

// ------------------------------------------------------------------ runtime state (fiber only)

const MAX_SCAN_SLOTS: usize = 512;
const MAX_LIVE_CHECKS: usize = 96;
const MAX_CUTS_PER_TICK: usize = 4;
const MAX_BLEEDERS: usize = 32;
const MAX_PENDING_KILLS: usize = 16;
const MAX_BLOOD_POOLS: usize = 6;

#[derive(Clone, Copy, Default)]
struct Slot {
    id: u32,
    handle: NativeHandle,
    health: i32,
    max_health: i32,
    cut: u64,
    seen_at: f64,
    dead_at: f64,
    skip: bool,
}

#[derive(Clone, Copy)]
struct PendingKill {
    handle: NativeHandle,
    due: f64,
}

#[derive(Clone, Copy)]
struct Bleeder {
    handle: NativeHandle,
    from: i32,
    start: f64,
    next_state: f64,
    next_pool: f64,
    survive: bool,
}

#[derive(Clone, Copy)]
struct CamState {
    active: bool,
    style: KillCam,
    started: f64,
    next_allowed: f64,
    cam_start: i32,
    cam_end: i32,
    scale_set: bool,
    last_scale: f32,
    released: bool,
}

impl CamState {
    const fn new() -> Self {
        Self {
            active: false,
            style: KillCam::Off,
            started: 0.0,
            next_allowed: 0.0,
            cam_start: 0,
            cam_end: 0,
            scale_set: false,
            last_scale: 1.0,
            released: false,
        }
    }
}

struct Runtime {
    enabled: bool,
    settle_until: f64,
    cursor: usize,
    slots: Vec<Slot>,
    player_pool_id: u32,
    rng: Rng,
    pending_kills: Vec<PendingKill>,
    bleeders: Vec<Bleeder>,
    cam: CamState,
    patches: PatchState,
    scale_logged: bool,
}

impl Runtime {
    const fn new() -> Self {
        Self {
            enabled: false,
            settle_until: 0.0,
            cursor: 0,
            slots: Vec::new(),
            player_pool_id: 0,
            rng: Rng::new(0x51A7_6E11),
            pending_kills: Vec::new(),
            bleeders: Vec::new(),
            cam: CamState::new(),
            patches: PatchState::new(),
            scale_logged: false,
        }
    }
}

static RUNTIME: Mutex<Runtime> = Mutex::new(Runtime::new());

fn now_secs() -> f64 {
    unsafe { GetTickCount64() as f64 / 1000.0 }
}

// ------------------------------------------------------------------ patch writer / state machine

unsafe fn write_bytes(addr: usize, bytes: &[u8]) -> bool {
    if addr < 0x10000 || bytes.is_empty() || addr.checked_add(bytes.len()).is_none() {
        return false;
    }
    let mut old = 0u32;
    if VirtualProtect(addr as *mut c_void, bytes.len(), 0x40, &mut old) == 0 {
        return false;
    }
    core::ptr::copy_nonoverlapping(bytes.as_ptr(), addr as *mut u8, bytes.len());
    let mut ignored = 0u32;
    let _ = VirtualProtect(addr as *mut c_void, bytes.len(), old, &mut ignored);
    let _ = FlushInstructionCache(
        GetCurrentProcess().0 as *mut c_void,
        addr as *const c_void,
        bytes.len(),
    );
    true
}

// Our stub/value pages stay allocated for the process lifetime: freeing them while another
// game thread could still read them is not worth the 4 KB (shortcut: tiny one-time leak).
unsafe fn alloc_near(site: usize, len: usize) -> Option<usize> {
    const GRAN: usize = 0x10000;
    let mut delta = GRAN;
    while delta < 0x7000_0000 {
        for sign in [1isize, -1isize] {
            let hint = if sign > 0 {
                site.wrapping_add(delta)
            } else {
                site.wrapping_sub(delta)
            };
            let hint = hint & !(GRAN - 1);
            if hint < 0x10000 {
                continue;
            }
            let mem = VirtualAlloc(hint as *mut c_void, len, 0x3000, 0x40);
            if mem.is_null() {
                continue;
            }
            let addr = mem as usize;
            let d = addr as isize - site as isize;
            if d > i32::MIN as isize / 2 && d < i32::MAX as isize / 2 {
                return Some(addr);
            }
            let _ = VirtualFree(mem, 0, 0x8000);
        }
        delta += GRAN * 16;
    }
    None
}

fn gunshot_chance_bits(pct: u8) -> u32 {
    (f32::from(pct.min(100)) / 100.0).to_bits()
}

unsafe fn update_gunshot_stub(rt: &mut Runtime, cfg: &Config) -> bool {
    let stub = rt.patches.stub_addr;
    if stub == 0 {
        return true;
    }
    let bits = gunshot_chance_bits(cfg.gunshot_chance_pct);
    if bits == rt.patches.stub_chance_bits {
        return true;
    }
    let code = gunshot_stub_code(cfg.gunshot_chance_pct);
    if !write_bytes(stub.wrapping_add(1), &code[1..5]) {
        return false;
    }
    rt.patches.stub_chance_bits = bits;
    true
}

fn mark_patch_failed(rt: &mut Runtime, kind: PatchKind, reason: &str) {
    rt.patches.failed[kind.index()] = true;
    log_patch(kind, "skipped", reason, "");
}

unsafe fn apply_patch(
    rt: &mut Runtime,
    kind: PatchKind,
    cfg: &Config,
    base: usize,
    reason: &str,
) -> bool {
    let i = kind.index();
    if rt.patches.applied[i] {
        return true;
    }
    if !rt.patches.verified[i] || rt.patches.failed[i] {
        return false;
    }
    match kind {
        PatchKind::GunshotChance => {
            let site = base.wrapping_add(RVA_GUNSHOT_CHANCE);
            if rt.patches.stub_addr == 0 {
                let Some(stub) = alloc_near(site, 64) else {
                    mark_patch_failed(rt, kind, "alloc_failed");
                    return false;
                };
                let code = gunshot_stub_code(cfg.gunshot_chance_pct);
                if !write_bytes(stub, &code) {
                    mark_patch_failed(rt, kind, "write_failed");
                    return false;
                }
                rt.patches.stub_addr = stub;
                rt.patches.stub_chance_bits = gunshot_chance_bits(cfg.gunshot_chance_pct);
            } else if !update_gunshot_stub(rt, cfg) {
                mark_patch_failed(rt, kind, "stub_write_failed");
                return false;
            }
            let Some(patched) = patched_gunshot_bytes(
                rt.patches.original[i],
                site,
                rt.patches.stub_addr,
            ) else {
                mark_patch_failed(rt, kind, "range_failed");
                return false;
            };
            if !write_bytes(site, &patched) {
                mark_patch_failed(rt, kind, "write_failed");
                return false;
            }
        }
        PatchKind::FullLimbs => {
            let patched = patched_full_limbs_bytes(rt.patches.original[i]);
            if !write_bytes(base.wrapping_add(RVA_FULL_LIMBS), &patched) {
                mark_patch_failed(rt, kind, "write_failed");
                return false;
            }
        }
        PatchKind::PostMortem => {
            let patched = patched_post_mortem_bytes(rt.patches.original[i]);
            if !write_bytes(base.wrapping_add(RVA_POST_MORTEM), &patched) {
                mark_patch_failed(rt, kind, "write_failed");
                return false;
            }
        }
        PatchKind::SmoothSlowMo => {
            let site0 = base.wrapping_add(RVA_SMOOTH0);
            let site1 = base.wrapping_add(RVA_SMOOTH1);
            if rt.patches.smooth_page == 0 {
                let Some(page) = alloc_near(site0, 0x1000) else {
                    mark_patch_failed(rt, kind, "alloc_failed");
                    return false;
                };
                let tiny = 1e-9f32.to_le_bytes();
                if !write_bytes(page, &tiny) {
                    mark_patch_failed(rt, kind, "write_failed");
                    return false;
                }
                rt.patches.smooth_page = page;
            }
            let page = rt.patches.smooth_page;
            let Some(b0) = patched_smooth_bytes(rt.patches.original[i], site0, page) else {
                mark_patch_failed(rt, kind, "range_failed");
                return false;
            };
            let Some(b1) = patched_smooth_bytes(
                rt.patches.original[ORIGINAL_SMOOTH1_SLOT],
                site1,
                page,
            ) else {
                mark_patch_failed(rt, kind, "range_failed");
                return false;
            };
            if !write_bytes(site0, &b0) {
                mark_patch_failed(rt, kind, "write_failed");
                return false;
            }
            if !write_bytes(site1, &b1) {
                let _ = write_bytes(site0, &rt.patches.original[i]);
                mark_patch_failed(rt, kind, "write_failed");
                return false;
            }
        }
        PatchKind::TimeScaleLock => {
            let addr = base.wrapping_add(RVA_SCALE_LOCK);
            let Some(orig) = safe_read::<u8>(addr) else {
                mark_patch_failed(rt, kind, "runtime_byte_unreadable");
                return false;
            };
            rt.patches.lock_original = orig;
            if !write_bytes(addr, &[0u8]) {
                mark_patch_failed(rt, kind, "write_failed");
                return false;
            }
            rt.patches.applied[i] = true;
            log_patch(
                kind,
                "applied",
                reason,
                &format!(" original=0x{orig:02X}"),
            );
            return true;
        }
    }
    rt.patches.applied[i] = true;
    log_patch(kind, "applied", reason, "");
    true
}

unsafe fn restore_patch(rt: &mut Runtime, kind: PatchKind, base: usize, reason: &str) -> bool {
    let i = kind.index();
    if !rt.patches.applied[i] {
        return true;
    }
    let ok = match kind {
        PatchKind::GunshotChance => {
            write_bytes(base.wrapping_add(RVA_GUNSHOT_CHANCE), &rt.patches.original[i])
        }
        PatchKind::FullLimbs => {
            write_bytes(base.wrapping_add(RVA_FULL_LIMBS), &rt.patches.original[i])
        }
        PatchKind::PostMortem => {
            write_bytes(base.wrapping_add(RVA_POST_MORTEM), &rt.patches.original[i])
        }
        PatchKind::SmoothSlowMo => {
            let a = write_bytes(base.wrapping_add(RVA_SMOOTH0), &rt.patches.original[i]);
            let b = write_bytes(
                base.wrapping_add(RVA_SMOOTH1),
                &rt.patches.original[ORIGINAL_SMOOTH1_SLOT],
            );
            a && b
        }
        PatchKind::TimeScaleLock => {
            write_bytes(base.wrapping_add(RVA_SCALE_LOCK), &[rt.patches.lock_original])
        }
    };
    if ok {
        rt.patches.applied[i] = false;
        if kind == PatchKind::TimeScaleLock {
            log_patch(
                kind,
                "restored",
                reason,
                &format!(" original=0x{:02X}", rt.patches.lock_original),
            );
        } else {
            log_patch(kind, "restored", reason, "");
        }
        true
    } else {
        rt.patches.failed[i] = true;
        log_patch(kind, "skipped", "restore_failed", "");
        false
    }
}

unsafe fn sync_setting_patches(rt: &mut Runtime, cfg: &Config, base: usize) {
    let desired = desired_patches(cfg, false);
    let restore_reason = if cfg.enabled { "setting_off" } else { "master_off" };
    for i in 0..PATCH_SMOOTH_SLOWMO {
        let applied = rt.patches.applied;
        let verified = rt.patches.verified;
        match patch_actions(applied, desired, verified)[i] {
            PatchAction::Apply => {
                apply_patch(rt, PatchKind::ALL[i], cfg, base, "setting_on");
            }
            PatchAction::Restore => {
                restore_patch(rt, PatchKind::ALL[i], base, restore_reason);
            }
            PatchAction::None => {}
        }
    }
    if rt.patches.applied[PATCH_GUNSHOT_CHANCE]
        && !rt.patches.failed[PATCH_GUNSHOT_CHANCE]
        && !update_gunshot_stub(rt, cfg)
    {
        mark_patch_failed(rt, PatchKind::GunshotChance, "stub_write_failed");
    }
}

unsafe fn apply_killcam_patches(rt: &mut Runtime, cfg: &Config, base: usize) {
    for kind in [PatchKind::SmoothSlowMo, PatchKind::TimeScaleLock] {
        let i = kind.index();
        if !rt.patches.applied[i] {
            apply_patch(rt, kind, cfg, base, "kill_cam");
        }
    }
}

unsafe fn restore_killcam_patches(rt: &mut Runtime, base: usize, reason: &str) {
    for kind in [PatchKind::SmoothSlowMo, PatchKind::TimeScaleLock] {
        if rt.patches.applied[kind.index()] {
            restore_patch(rt, kind, base, reason);
        }
    }
}

unsafe fn restore_all_patches(rt: &mut Runtime, base: usize, reason: &str) {
    for kind in PatchKind::ALL {
        if rt.patches.applied[kind.index()] {
            restore_patch(rt, kind, base, reason);
        }
    }
}

// ------------------------------------------------------------------ init / shutdown

/// Verifies the direct-call prologues against the file image and resolves the
/// ViceHook native exports. Called once when ViceHook attaches (sound::init).
pub unsafe fn init(vh: HMODULE, base: usize, image_size: usize) {
    let init_fn = GetProcAddress(vh, s!("nativeInit")).map(|f| f as usize).unwrap_or(0);
    let push_fn = GetProcAddress(vh, s!("nativePush64")).map(|f| f as usize).unwrap_or(0);
    let call_fn = GetProcAddress(vh, s!("nativeCall")).map(|f| f as usize).unwrap_or(0);
    let exists_fn = GetProcAddress(vh, s!("nativeExists")).map(|f| f as usize).unwrap_or(0);
    if init_fn == 0 || push_fn == 0 || call_fn == 0 {
        log("gore: unavailable reason=vicehook_natives_missing (disabled)");
        return;
    }
    NAT_INIT.store(init_fn, Ordering::Release);
    NAT_PUSH.store(push_fn, Ordering::Release);
    NAT_CALL.store(call_fn, Ordering::Release);
    NAT_EXISTS.store(exists_fn, Ordering::Release);
    if exists_fn != 0 {
        let exists: NativeExistsFn = core::mem::transmute(exists_fn);
        for &hash in REQUIRED_NATIVES {
            if exists(hash) == 0 {
                log(format!(
                    "gore: unavailable reason=native_missing hash=0x{hash:016X} (disabled)"
                ));
                return;
            }
        }
    }
    if base == 0 || image_size <= RVA_PED_POOL + 8 {
        log("gore: unavailable reason=image_range (disabled)");
        return;
    }
    for &(rva, sig) in FILE_CHECK_SITES {
        if !verify_file_sig(base, image_size, rva, sig) {
            log(format!(
                "gore: unavailable reason=file_signature_mismatch rva=0x{rva:X} (disabled)"
            ));
            return;
        }
    }
    FN_CTOR.store(base.wrapping_add(RVA_CTOR), Ordering::Release);
    FN_EXECUTE.store(base.wrapping_add(RVA_EXECUTE), Ordering::Release);
    FN_ENTITY_TO_HANDLE.store(base.wrapping_add(RVA_ENTITY_TO_HANDLE), Ordering::Release);
    GAME_BASE.store(base, Ordering::Release);

    // Phase-2 patch sites are verified independently against the file image: a mismatch
    // skips only that patch with one log line and leaves the other patches working.
    let mut patches = PatchState::new();
    let settings_sites = [
        (
            PatchKind::GunshotChance,
            RVA_GUNSHOT_CHANCE,
            ORIG_GUNSHOT_CHANCE,
        ),
        (PatchKind::FullLimbs, RVA_FULL_LIMBS, ORIG_FULL_LIMBS),
        (PatchKind::PostMortem, RVA_POST_MORTEM, ORIG_POST_MORTEM),
    ];
    for (kind, rva, orig) in settings_sites {
        if verify_file_sig(base, image_size, rva, &orig) {
            let i = kind.index();
            patches.verified[i] = true;
            patches.original[i] = orig;
        } else {
            log_patch(kind, "skipped", "file_image_mismatch", "");
        }
    }
    let smooth0_ok = verify_file_sig(base, image_size, RVA_SMOOTH0, &ORIG_SMOOTH0);
    let smooth1_ok = verify_file_sig(base, image_size, RVA_SMOOTH1, &ORIG_SMOOTH1);
    if smooth0_ok && smooth1_ok {
        patches.verified[PATCH_SMOOTH_SLOWMO] = true;
        patches.original[PATCH_SMOOTH_SLOWMO] = ORIG_SMOOTH0;
        patches.original[ORIGINAL_SMOOTH1_SLOT] = ORIG_SMOOTH1;
    } else {
        let bad_rva = if !smooth0_ok { RVA_SMOOTH0 } else { RVA_SMOOTH1 };
        patch_log(
            PatchKind::SmoothSlowMo.name(),
            bad_rva,
            "skipped",
            "file_image_mismatch",
            "",
        );
    }
    // The time-scale lock byte is a runtime data byte (not .text), so it is not checked
    // against the file image; apply_patch reads and logs its current value.
    if RVA_SCALE_LOCK < image_size {
        patches.verified[PATCH_SCALE_LOCK] = true;
    } else {
        log_patch(PatchKind::TimeScaleLock, "skipped", "image_range", "");
    }
    {
        let mut rt = RUNTIME.lock().unwrap_or_else(|e| e.into_inner());
        rt.patches = patches;
        rt.cam = CamState::new();
    }

    AVAILABLE.store(true, Ordering::Release);
    log(format!(
        "gore: ready path=file_image prologues=ok natives=ok patches=verified base=0x{base:X}"
    ));
}

/// True while the gore kill cam owns a scripted camera (Body Size camera yields).
pub fn scripted_cam_active() -> bool {
    let rt = RUNTIME.lock().unwrap_or_else(|e| e.into_inner());
    rt.cam.active || rt.cam.cam_start != 0 || rt.cam.cam_end != 0
}

/// Restores time scale, camera and every applied code patch on DLL unload.
pub fn shutdown() {
    let mut rt = RUNTIME.lock().unwrap_or_else(|e| e.into_inner());
    let base = {
        let stored = GAME_BASE.load(Ordering::Acquire);
        if stored != 0 {
            stored
        } else {
            crate::sound::game_base()
        }
    };
    if rt.cam.active || rt.cam.scale_set || rt.cam.cam_start != 0 || rt.cam.cam_end != 0 {
        unsafe {
            release_cams(&mut rt, base);
            if rt.cam.scale_set {
                void_native(NAT_SET_TIME_SCALE, &[fbits(1.0)]);
            }
        }
        log("gore: shutdown restored camera=off time_scale=1.0 result=ok");
    }
    rt.cam = CamState::new();
    rt.bleeders.clear();
    rt.pending_kills.clear();
    rt.slots.clear();
    if base != 0 && AVAILABLE.load(Ordering::Acquire) {
        unsafe {
            restore_all_patches(&mut rt, base, "shutdown");
        }
    }
    AVAILABLE.store(false, Ordering::Release);
}

// ------------------------------------------------------------------ camera / time scale

unsafe fn set_scale(rt: &mut Runtime, v: f32) {
    void_native(NAT_SET_TIME_SCALE, &[fbits(v)]);
    rt.cam.last_scale = v;
    rt.cam.scale_set = true;
}

unsafe fn create_cam(kind: u32, pos: [f32; 3], fov: f32, active: bool) -> i32 {
    call_native(
        NAT_CREATE_CAMERA_WITH_PARAMS,
        &[
            u64::from(kind),
            pack_f32(pos[0], pos[1]),
            fbits(pos[2]),
            pack_f32(0.0, 0.0),
            fbits(0.0),
            fbits(fov),
            u64::from(active),
            2,
        ],
    )
    .map_or(0, |r| r[0] as i32)
}

unsafe fn point_cam(cam: i32, target: NativeHandle, offset: [f32; 3]) {
    void_native(
        NAT_POINT_CAM_AT_ENTITY,
        &[
            u64::from(cam as u32),
            target.lo,
            target.hi,
            pack_f32(offset[0], offset[1]),
            fbits(offset[2]),
            1,
        ],
    );
}

unsafe fn render_script_cams(on: bool, ease: bool, ease_ms: u32) {
    void_native(
        NAT_RENDER_SCRIPT_CAMS,
        &[u64::from(on), u64::from(ease), u64::from(ease_ms), 1, 0, 0],
    );
}

unsafe fn cam_active_with_interp(to: i32, from: i32, ms: u32) {
    void_native(
        NAT_SET_CAM_ACTIVE_WITH_INTERP,
        &[u64::from(to as u32), u64::from(from as u32), u64::from(ms), 1, 1],
    );
}

unsafe fn destroy_cam(cam: i32) {
    if cam == 0 {
        return;
    }
    void_native(NAT_SET_CAM_ACTIVE, &[u64::from(cam as u32), 0]);
    void_native(NAT_DESTROY_CAM, &[u64::from(cam as u32), 0]);
}

unsafe fn release_cams(rt: &mut Runtime, _base: usize) {
    if rt.cam.cam_start != 0 || rt.cam.cam_end != 0 {
        render_script_cams(false, true, 300);
        let start = rt.cam.cam_start;
        let end = rt.cam.cam_end;
        destroy_cam(start);
        destroy_cam(end);
        rt.cam.cam_start = 0;
        rt.cam.cam_end = 0;
    }
    rt.cam.released = true;
}

unsafe fn stop_kill_cam(
    rt: &mut Runtime,
    base: usize,
    now: f64,
    cfg: &Config,
    restore: bool,
    patch_reason: &str,
) {
    release_cams(rt, base);
    if restore && rt.cam.scale_set {
        void_native(NAT_SET_TIME_SCALE, &[fbits(1.0)]);
    }
    restore_killcam_patches(rt, base, patch_reason);
    rt.cam.active = false;
    rt.cam.style = KillCam::Off;
    rt.cam.scale_set = false;
    rt.cam.released = false;
    rt.cam.next_allowed = now + f64::from(cfg.cooldown_secs);
}

unsafe fn current_view() -> ([f32; 3], f32) {
    let pos = call_native(NAT_GET_FINAL_RENDERED_CAM_COORD, &[]).and_then(|r| decode_vec(r));
    let fov = call_native(NAT_GET_FINAL_RENDERED_CAM_FOV, &[])
        .map(|r| f32::from_bits(r[0] as u32))
        .filter(|v| v.is_finite() && *v > 0.5 && *v < 130.0);
    (pos.unwrap_or([0.0, 0.0, 0.0]), fov.unwrap_or(50.0))
}

unsafe fn try_start_kill_cam(
    rt: &mut Runtime,
    cfg: &Config,
    base: usize,
    now: f64,
    victim: NativeHandle,
    victim_pos: [f32; 3],
) {
    if cfg.kill_cam == KillCam::Off || rt.cam.active || now < rt.cam.next_allowed {
        return;
    }
    let Some(scale) = read_script_scale(base) else {
        if !rt.scale_logged {
            rt.scale_logged = true;
            log("gore: kill_cam unavailable reason=scale_unreadable");
        }
        return;
    };
    if !(0.99..=1.01).contains(&scale) {
        return;
    }
    if !native_bool(NAT_DOES_ENTITY_EXIST, &[victim.lo, victim.hi]) {
        return;
    }
    let Some(player) = player_handle() else {
        return;
    };
    let player_pos = entity_coords(player).unwrap_or(victim_pos);
    let head = bone_world_pos(victim, BONE_SKEL_HEAD)
        .unwrap_or([victim_pos[0], victim_pos[1], victim_pos[2] + 0.6]);
    let (mut start_pos, start_fov) = current_view();
    if start_pos == [0.0, 0.0, 0.0] {
        start_pos = [player_pos[0], player_pos[1], player_pos[2] + 1.5];
    }
    let dx = player_pos[0] - head[0];
    let dy = player_pos[1] - head[1];
    let len = (dx * dx + dy * dy).sqrt();
    let (ux, uy) = if len < 0.1 { (1.0, 0.0) } else { (dx / len, dy / len) };
    let side = if rt.rng.next() < 0.5 { 1.0 } else { -1.0 };
    let angle = uy.atan2(ux) + side * 0.45;
    let style = cfg.kill_cam;
    let (dist, end_fov, interp_ms) = match style {
        KillCam::SlowMotion => (2.8f32, 38.0f32, (KILLCAM_HOLD_SECS * 1000.0) as u32),
        KillCam::Cinematic => (1.9f32, 40.0f32, KILLCAM_FLY_MS),
        KillCam::Off => return,
    };
    let end_pos = [
        head[0] + angle.cos() * dist,
        head[1] + angle.sin() * dist,
        head[2] + 0.1,
    ];
    let kind = joaat32("DEFAULT_SCRIPTED_CAMERA");
    let cam_start = create_cam(kind, start_pos, start_fov, true);
    let cam_end = create_cam(kind, end_pos, end_fov, false);
    if cam_start <= 0 || cam_end <= 0 {
        destroy_cam(cam_start);
        destroy_cam(cam_end);
        log("gore: kill_cam start result=camera_failed");
        rt.cam.next_allowed = now + f64::from(cfg.cooldown_secs);
        return;
    }
    let aim = [0.0, 0.0, 0.25];
    point_cam(cam_start, victim, aim);
    point_cam(cam_end, victim, aim);
    render_script_cams(true, false, 0);
    cam_active_with_interp(cam_end, cam_start, interp_ms);
    let slow = f32::from(cfg.slowmo_pct.clamp(SLOWMO_MIN, SLOWMO_MAX)) / 100.0;
    let initial_scale = if style == KillCam::Cinematic { FREEZE_SCALE } else { slow };
    // Smooth slow-motion and the time-scale lock byte are active only for the kill cam.
    apply_killcam_patches(rt, cfg, base);
    set_scale(rt, initial_scale);
    let next_allowed = rt.cam.next_allowed;
    rt.cam = CamState {
        active: true,
        style,
        started: now,
        next_allowed,
        cam_start,
        cam_end,
        scale_set: true,
        last_scale: initial_scale,
        released: false,
    };
    log(format!(
        "gore: kill_cam start style={} speed={}% victim=0x{:08X}",
        style.token(),
        cfg.slowmo_pct,
        victim.lo
    ));
}

unsafe fn killcam_tick(rt: &mut Runtime, cfg: &Config, base: usize, now: f64) {
    if !rt.cam.active {
        return;
    }
    let scale_now = read_script_scale(base);
    if scale_now.is_none_or(|s| (s - rt.cam.last_scale).abs() > 0.02) {
        stop_kill_cam(rt, base, now, cfg, false, "external_change");
        log("gore: kill_cam end reason=external result=left_speed");
        return;
    }
    let elapsed = (now - rt.cam.started) as f32;
    let slow = f32::from(cfg.slowmo_pct.clamp(SLOWMO_MIN, SLOWMO_MAX)) / 100.0;
    let freeze = if rt.cam.style == KillCam::Cinematic {
        KILLCAM_FLY_MS as f32 / 1000.0
    } else {
        0.0
    };
    let hold = KILLCAM_HOLD_SECS;
    let recover = KILLCAM_RECOVER_SECS;
    if elapsed < freeze {
        if (rt.cam.last_scale - FREEZE_SCALE).abs() > 0.001 {
            set_scale(rt, FREEZE_SCALE);
        }
    } else if elapsed < freeze + hold {
        if (rt.cam.last_scale - slow).abs() > 0.001 {
            set_scale(rt, slow);
        }
    } else if elapsed < freeze + hold + recover {
        if !rt.cam.released {
            release_cams(rt, base);
        }
        let k = ((elapsed - freeze - hold) / recover).clamp(0.0, 1.0);
        let ease = k * k * (3.0 - 2.0 * k);
        let scale = slow + (1.0 - slow) * ease;
        if (rt.cam.last_scale - scale).abs() > 0.001 {
            set_scale(rt, scale);
        }
    } else {
        stop_kill_cam(rt, base, now, cfg, true, "kill_cam_end");
        log("gore: kill_cam end reason=done result=restored");
    }
}

// ------------------------------------------------------------------ aftermath: blood, dying, bleed-out

unsafe fn set_health(h: NativeHandle, health: i32) {
    let hp = (health.max(0) as u32) as u64;
    void_native(
        NAT_SET_ENTITY_HEALTH,
        &[h.lo, h.hi, hp, 0, 0, 0, 0],
    );
}

unsafe fn enter_dying(h: NativeHandle, survive: bool) {
    void_native(NAT_SET_PED_DIES_WHEN_INJURED, &[h.lo, h.hi, 0]);
    void_native(NAT_SET_PED_MIN_INJURY_LEVEL, &[h.lo, h.hi, 5]);
    let secs = if survive { SURVIVE_BLEEDOUT_SECS } else { BLEEDOUT_SECS };
    void_native(NAT_SET_PED_BLEEDOUT_TIME, &[h.lo, h.hi, fbits(secs)]);
    void_native(NAT_FAKE_SET_PED_LOCO_INJURED, &[h.lo, h.hi, 1, fbits(1.0)]);
}

unsafe fn spill_blood(rt: &mut Runtime, h: NativeHandle, coords: [f32; 3], whole: bool, parts: usize) {
    void_native(NAT_ADD_BLOOD_POOLS_FOR_PED, &[h.lo, h.hi]);
    let height = call_native(
        NAT_GET_ENTITY_HEIGHT_ABOVE_GROUND,
        &[h.lo, h.hi, 0],
    )
    .map(|r| f32::from_bits(r[0] as u32))
    .filter(|v| v.is_finite() && *v >= 0.0)
    .unwrap_or(0.0);
    let floor = [coords[0], coords[1], coords[2] - height.min(5.0)];
    let pools = if whole {
        MAX_BLOOD_POOLS
    } else {
        (1 + parts).clamp(1, MAX_BLOOD_POOLS - 2)
    };
    let spread = if whole { 1.4 } else { 0.8 };
    for _ in 0..pools {
        let a = rt.rng.next() * std::f32::consts::TAU;
        let r = spread * rt.rng.next().sqrt();
        let p = [
            floor[0] + a.cos() * r,
            floor[1] + a.sin() * r,
            floor[2],
        ];
        void_native(
            NAT_ADD_BLOOD_POOL_AT_COORDS,
            &[pack_f32(p[0], p[1]), fbits(p[2])],
        );
    }
}

unsafe fn spill_single_pool(rt: &mut Runtime, h: NativeHandle) {
    let Some(at) = entity_coords(h) else { return };
    let height = call_native(NAT_GET_ENTITY_HEIGHT_ABOVE_GROUND, &[h.lo, h.hi, 0])
        .map(|r| f32::from_bits(r[0] as u32))
        .filter(|v| v.is_finite() && *v >= 0.0)
        .unwrap_or(0.0);
    let a = rt.rng.next() * std::f32::consts::TAU;
    let r = 0.5 * rt.rng.next();
    let p = [
        at[0] + a.cos() * r,
        at[1] + a.sin() * r,
        at[2] - height.min(5.0),
    ];
    void_native(
        NAT_ADD_BLOOD_POOL_AT_COORDS,
        &[pack_f32(p[0], p[1]), fbits(p[2])],
    );
}

unsafe fn start_bleeding(
    rt: &mut Runtime,
    now: f64,
    h: NativeHandle,
    from_health: i32,
    survive: bool,
) {
    if rt.bleeders.iter().any(|b| b.handle.matches(h)) {
        return;
    }
    if rt.bleeders.len() >= MAX_BLEEDERS {
        if !survive {
            set_health(h, 0);
        }
        return;
    }
    enter_dying(h, survive);
    rt.bleeders.push(Bleeder {
        handle: h,
        from: from_health.max(2),
        start: now,
        next_state: now + 1.0,
        next_pool: now + 2.0,
        survive,
    });
}

unsafe fn aftermath_tick(rt: &mut Runtime, cfg: &Config, now: f64) {
    // Kills queued by a fatal cut wait one tick for the dismemberment request to land.
    let mut i = 0;
    while i < rt.pending_kills.len() {
        let p = rt.pending_kills[i];
        if now >= p.due {
            if native_bool(NAT_DOES_ENTITY_EXIST, &[p.handle.lo, p.handle.hi])
                && !native_bool(NAT_IS_PED_DEAD_OR_DYING, &[p.handle.lo, p.handle.hi, 1])
            {
                set_health(p.handle, 0);
            }
            rt.pending_kills.swap_remove(i);
        } else {
            i += 1;
        }
    }
    let mut i = 0;
    while i < rt.bleeders.len() {
        let mut b = rt.bleeders[i];
        let exists = native_bool(NAT_DOES_ENTITY_EXIST, &[b.handle.lo, b.handle.hi]);
        let dead = !exists
            || native_bool(NAT_IS_PED_DEAD_OR_DYING, &[b.handle.lo, b.handle.hi, 1]);
        if dead {
            rt.bleeders.swap_remove(i);
            continue;
        }
        if b.survive {
            if now >= b.next_state {
                enter_dying(b.handle, true);
                b.next_state = now + 1.0;
            }
            let keep = b.from.max(60);
            let hp = native_i32(NAT_GET_ENTITY_HEALTH, &[b.handle.lo, b.handle.hi]);
            if hp < keep {
                set_health(b.handle, keep);
            }
        } else {
            let t = (now - b.start) as f32 / BLEEDOUT_SECS;
            if t >= 1.0 {
                set_health(b.handle, 0);
                rt.bleeders.swap_remove(i);
                continue;
            }
            if now >= b.next_state {
                enter_dying(b.handle, false);
                b.next_state = now + 1.0;
            }
            let hp = native_i32(NAT_GET_ENTITY_HEALTH, &[b.handle.lo, b.handle.hi]);
            let want = ((b.from as f32) * (1.0 - t)).max(1.0) as i32;
            if want < hp {
                set_health(b.handle, want);
            }
            if cfg.blood_pools && now >= b.next_pool {
                b.next_pool = now + 2.0;
                spill_single_pool(rt, b.handle);
            }
        }
        rt.bleeders[i] = b;
        i += 1;
    }
}

// ------------------------------------------------------------------ detection scan

fn log_cut(ped_id: u32, limbs: u64, cause: Cause, result: CutResult) {
    log(format!(
        "gore: cut ped=0x{ped_id:08X} part={} cause={} result={}",
        describe_limbs(limbs),
        cause.token(),
        result.token()
    ));
}

unsafe fn scan_tick(rt: &mut Runtime, cfg: &Config, base: usize, now: f64) {
    let Some(player) = player_handle() else {
        return;
    };
    if native_bool(NAT_GET_IS_LOADING_SCREEN_ACTIVE, &[])
        || native_bool(NAT_IS_SCREEN_FADED_OUT, &[])
        || native_bool(NAT_IS_PED_DEAD_OR_DYING, &[player.lo, player.hi, 1])
    {
        rt.settle_until = now + SPAWN_GRACE_SECS;
    }
    let settling = now < rt.settle_until;
    let Some(pool) = read_pool(base) else {
        return;
    };
    let cap = pool.capacity;
    if rt.slots.len() != cap {
        rt.slots.clear();
        rt.slots.resize(cap, Slot::default());
        rt.cursor = 0;
    }
    if cap == 0 {
        return;
    }
    let start = rt.cursor % cap;
    let mut visited = 0usize;
    let mut live_checks = MAX_LIVE_CHECKS;
    let mut cuts_left = MAX_CUTS_PER_TICK;
    while visited < MAX_SCAN_SLOTS && visited < cap {
        let idx = (start + visited) % cap;
        visited += 1;
        let mut slot = rt.slots[idx];
        let Some(ped_id) = pool_id(&pool, idx) else {
            if slot.id != 0 {
                rt.slots[idx] = Slot::default();
            }
            continue;
        };
        let ent_addr = match pool.storage.checked_add(idx.checked_mul(pool.stride).unwrap_or(usize::MAX)) {
            Some(a) if plausible_ptr(a) => a,
            _ => continue,
        };
        if slot.id != ped_id {
            let handle = to_handle(ent_addr as *mut c_void);
            let mut fresh = Slot {
                id: ped_id,
                seen_at: now,
                ..Slot::default()
            };
            match handle {
                None => fresh.skip = true,
                Some(h) => {
                    fresh.handle = h;
                    if h.matches(player) {
                        fresh.skip = true;
                        rt.player_pool_id = ped_id;
                    } else if !native_bool(NAT_IS_PED_HUMAN, &[h.lo, h.hi]) {
                        fresh.skip = true;
                    } else {
                        fresh.health =
                            native_i32(NAT_GET_ENTITY_HEALTH, &[h.lo, h.hi]);
                        fresh.max_health =
                            native_i32(NAT_GET_ENTITY_MAX_HEALTH, &[h.lo, h.hi, 0]);
                        if fresh.health <= 0 {
                            fresh.dead_at = now;
                        }
                    }
                }
            }
            rt.slots[idx] = fresh;
            continue;
        }
        if slot.skip {
            continue;
        }
        if slot.handle.matches(player) {
            slot.skip = true;
            rt.player_pool_id = ped_id;
            rt.slots[idx] = slot;
            continue;
        }
        if live_checks == 0 {
            rt.slots[idx] = slot;
            continue;
        }
        live_checks -= 1;
        let now_hp = native_i32(NAT_GET_ENTITY_HEALTH, &[slot.handle.lo, slot.handle.hi]);
        if slot.max_health <= 0 {
            slot.max_health = native_i32(
                NAT_GET_ENTITY_MAX_HEALTH,
                &[slot.handle.lo, slot.handle.hi, 0],
            )
            .max(now_hp)
            .max(1);
        }
        if now_hp > 0 {
            slot.dead_at = 0.0;
        }
        let prev_hp = slot.health;
        slot.health = now_hp;
        let drop = prev_hp - now_hp;
        if drop <= 0 {
            rt.slots[idx] = slot;
            continue;
        }
        let dead_now = prev_hp > 0 && now_hp <= 0;
        if dead_now {
            slot.dead_at = now;
            if cfg.kill_cam != KillCam::Off {
                let by_player = native_bool(
                    NAT_HAS_ENTITY_BEEN_DAMAGED_BY_ENTITY,
                    &[
                        slot.handle.lo,
                        slot.handle.hi,
                        player.lo,
                        player.hi,
                        1,
                        1,
                    ],
                );
                if by_player {
                    if let Some(at) = entity_coords(slot.handle) {
                        try_start_kill_cam(rt, cfg, base, now, slot.handle, at);
                    }
                }
            }
        }
        let dead_for = if slot.dead_at > 0.0 {
            (now - slot.dead_at).max(0.0) as f32
        } else {
            0.0
        };
        let fresh_or_settling = settling || now - slot.seen_at < SPAWN_GRACE_SECS;
        let share = drop as f32 / slot.max_health.max(1) as f32;
        let clears = drop_clears_threshold(drop, slot.max_health, cfg.threshold_pct);
        // Tiny health changes (script set, short fall) must not leave stale damage flags.
        if share < MIN_VALID_HIT_SHARE {
            void_native(
                NAT_CLEAR_ENTITY_LAST_DAMAGE_ENTITY,
                &[slot.handle.lo, slot.handle.hi],
            );
            rt.slots[idx] = slot;
            continue;
        }
        if fresh_or_settling || dead_for >= DEAD_SKIP_SECS {
            rt.slots[idx] = slot;
            continue;
        }
        let Some(at) = entity_coords(slot.handle) else {
            rt.slots[idx] = slot;
            continue;
        };
        let explosion_near = native_bool(
            NAT_IS_EXPLOSION_IN_SPHERE,
            &[
                u64::from(u32::MAX),
                pack_f32(at[0], at[1]),
                fbits(at[2]),
                fbits(EXPLOSION_RADIUS),
            ],
        );
        let by_vehicle = native_bool(
            NAT_HAS_ENTITY_BEEN_DAMAGED_BY_ANY_VEHICLE,
            &[slot.handle.lo, slot.handle.hi],
        );
        let by_ped = native_bool(
            NAT_HAS_ENTITY_BEEN_DAMAGED_BY_ANY_PED,
            &[slot.handle.lo, slot.handle.hi],
        );
        let by_object = native_bool(
            NAT_HAS_ENTITY_BEEN_DAMAGED_BY_ANY_OBJECT,
            &[slot.handle.lo, slot.handle.hi],
        );
        void_native(
            NAT_CLEAR_ENTITY_LAST_DAMAGE_ENTITY,
            &[slot.handle.lo, slot.handle.hi],
        );
        let Some(cause) = classify(by_vehicle, explosion_near, by_ped, by_object) else {
            rt.slots[idx] = slot;
            continue;
        };
        if !clears || !cause_allowed(cfg, cause) {
            rt.slots[idx] = slot;
            continue;
        }
        if ped_protected(cfg, slot.handle, player, dead_for) {
            rt.slots[idx] = slot;
            continue;
        }
        if cuts_left == 0 {
            rt.slots[idx] = slot;
            continue;
        }
        let direct_blast = if cause == Cause::Explosion {
            native_bool(
                NAT_IS_EXPLOSION_IN_SPHERE,
                &[
                    u64::from(u32::MAX),
                    pack_f32(at[0], at[1]),
                    fbits(at[2]),
                    fbits(BURST_RADIUS),
                ],
            )
        } else {
            false
        };
        let wanted = if cause == Cause::Explosion && direct_blast {
            BURST_MASK
        } else {
            planned_limbs(cause, hit_limb(slot.handle), false)
        };
        let limbs = remaining_limbs(wanted, slot.cut);
        if limbs == 0 {
            rt.slots[idx] = slot;
            continue;
        }
        cuts_left -= 1;
        let attacker = if rt.player_pool_id == 0 {
            INVALID_PED
        } else {
            rt.player_pool_id
        };
        let whole = limbs == BURST_MASK;
        let up = if cause == Cause::Vehicle {
            6.0
        } else if cause == Cause::Explosion {
            9.0
        } else {
            3.0
        };
        let spin = if whole || cause == Cause::Explosion { 3.0 } else { 2.0 };
        let result = submit_cut(base, ped_id, attacker, limbs, up, spin);
        log_cut(ped_id, limbs, cause, result);
        if result == CutResult::Accepted {
            slot.cut |= limbs;
            let alive = now_hp > 0;
            let fatal = limbs & HEAD_MASK != 0 || whole;
            if alive && fatal {
                if rt.pending_kills.len() < MAX_PENDING_KILLS {
                    rt.pending_kills.push(PendingKill {
                        handle: slot.handle,
                        due: now + 0.05,
                    });
                } else {
                    set_health(slot.handle, 0);
                }
                if cfg.kill_cam != KillCam::Off {
                    try_start_kill_cam(rt, cfg, base, now, slot.handle, at);
                }
            } else if alive {
                let roll = rt.rng.next();
                let survive = survives_hand_foot(cfg, limbs, roll);
                start_bleeding(rt, now, slot.handle, now_hp, survive);
            }
            if cfg.blood_pools {
                spill_blood(rt, slot.handle, at, whole, parts_count(limbs));
            }
        }
        rt.slots[idx] = slot;
    }
    rt.cursor = (start + visited) % cap;
}

// ------------------------------------------------------------------ fiber tick

/// Runs on the ViceHook script fiber every tick (game thread). All game access is here.
pub fn tick(base: usize) {
    let cfg = current_config();
    let now = now_secs();
    let mut rt = RUNTIME.lock().unwrap_or_else(|e| e.into_inner());
    let was_enabled = rt.enabled;
    if cfg.enabled != rt.enabled {
        rt.enabled = cfg.enabled;
        if cfg.enabled {
            if AVAILABLE.load(Ordering::Acquire) {
                log(format!(
                    "gore: enabled threshold={}% explosions={} vehicles={} gunshots={} full_limbs={} post_mortem={} kill_cam={}",
                    cfg.threshold_pct,
                    i32::from(cfg.explosions),
                    i32::from(cfg.vehicles),
                    i32::from(cfg.gunshots),
                    i32::from(cfg.full_limbs),
                    i32::from(cfg.post_mortem),
                    cfg.kill_cam.token()
                ));
            } else {
                log("gore: enabled result=unavailable reason=unavailable".to_string());
            }
        } else {
            log("gore: disabled".to_string());
        }
    }
    if !AVAILABLE.load(Ordering::Acquire) {
        return;
    }
    unsafe {
        if !cfg.enabled {
            if rt.cam.active {
                stop_kill_cam(&mut rt, base, now, &cfg, true, "master_off");
            }
            restore_all_patches(&mut rt, base, "master_off");
            if was_enabled {
                rt.bleeders.clear();
                rt.pending_kills.clear();
                rt.slots.clear();
                rt.cursor = 0;
            }
            return;
        }
        sync_setting_patches(&mut rt, &cfg, base);
        if rt.cam.active && (cfg.kill_cam == KillCam::Off || cfg.kill_cam != rt.cam.style) {
            stop_kill_cam(&mut rt, base, now, &cfg, true, "setting_off");
            log("gore: kill_cam end reason=setting result=restored");
        }
        killcam_tick(&mut rt, &cfg, base, now);
        aftermath_tick(&mut rt, &cfg, now);
        scan_tick(&mut rt, &cfg, base, now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_layout_matches_file_image_abi() {
        assert_eq!(core::mem::size_of::<DismemberRequest>(), 0x80);
        assert_eq!(core::mem::align_of::<DismemberRequest>(), 16);
        assert_eq!(core::mem::offset_of!(DismemberRequest, limbs), 0x60);
        assert_eq!(core::mem::offset_of!(DismemberRequest, effects), 0x6C);
        assert_eq!(core::mem::offset_of!(DismemberRequest, partial), 0x6D);
        assert_eq!(core::mem::offset_of!(DismemberRequest, force), 0x6E);
        assert_eq!(BURST_MASK, (1 << 0) | (1 << 5) | (1 << 8) | (1 << 11) | (1 << 14));
    }

    #[test]
    fn joaat_and_bone_table() {
        assert_eq!(joaat32("SKEL_Head"), 0x34C5_3E77);
        assert_eq!(joaat32("SKEL_HEAD"), 0x34C5_3E77);
        assert_eq!(joaat32("DEFAULT_SCRIPTED_CAMERA"), 0x0192_86A9);
        assert_eq!(part_of_bone(joaat32("SKEL_Head")), Some(LIMB_HEAD));
        assert_eq!(part_of_bone(joaat32("SKEL_Neck_1")), Some(LIMB_HEAD));
        assert_eq!(part_of_bone(joaat32("SKEL_L_Hand")), Some(LIMB_L_HAND));
        assert_eq!(part_of_bone(joaat32("RB_R_ForeArmRoll")), Some(LIMB_R_FOREARM));
        assert_eq!(part_of_bone(joaat32("SKEL_L_Clavicle")), Some(LIMB_L_UPPER_ARM));
        assert_eq!(part_of_bone(joaat32("SKEL_R_Toe0")), Some(LIMB_R_FOOT));
        assert_eq!(part_of_bone(joaat32("SKEL_L_Calf")), Some(LIMB_L_CALF));
        assert_eq!(part_of_bone(joaat32("RB_L_ThighRoll")), Some(LIMB_L_THIGH));
        assert_eq!(part_of_bone(joaat32("SKEL_Spine2")), Some(LIMB_TORSO));
        assert_eq!(part_of_bone(joaat32("SKEL_UNKNOWN_BONE")), None);
    }

    #[test]
    fn classification_thresholds_and_toggles() {
        assert_eq!(classify(true, true, true, true), Some(Cause::Vehicle));
        assert_eq!(classify(false, true, true, false), Some(Cause::Explosion));
        assert_eq!(classify(false, false, true, false), Some(Cause::Gunshot));
        assert_eq!(classify(false, false, false, true), Some(Cause::Gunshot));
        assert_eq!(classify(false, false, false, false), None);

        assert!(drop_clears_threshold(75, 150, 50));
        assert!(!drop_clears_threshold(74, 150, 50));
        assert!(drop_clears_threshold(150, 150, 100));
        assert!(drop_clears_threshold(15, 150, 10));
        assert!(!drop_clears_threshold(14, 150, 10));
        assert!(!drop_clears_threshold(0, 150, 10));
        assert!(!drop_clears_threshold(-5, 150, 10));
        // A threshold below the minimum clamps to 10%.
        assert!(drop_clears_threshold(15, 150, 0));
        // Threshold above maximum clamps to 100%.
        assert!(!drop_clears_threshold(149, 150, 200));

        let mut cfg = Config::DEFAULT;
        assert!(cause_allowed(&cfg, Cause::Explosion));
        assert!(cause_allowed(&cfg, Cause::Vehicle));
        assert!(cause_allowed(&cfg, Cause::Gunshot));
        cfg.explosions = false;
        assert!(!cause_allowed(&cfg, Cause::Explosion));
        assert!(cause_allowed(&cfg, Cause::Vehicle));
        cfg.vehicles = false;
        cfg.gunshots = false;
        assert!(!cause_allowed(&cfg, Cause::Vehicle));
        assert!(!cause_allowed(&cfg, Cause::Gunshot));
    }

    #[test]
    fn protection_rules() {
        let cfg = Config::DEFAULT;
        let normal = PedFlags {
            is_human: true,
            can_be_damaged: true,
            ..Default::default()
        };
        assert!(!protected(&cfg, &normal));
        // Player and non-humans are never touched.
        assert!(protected(&cfg, &PedFlags { is_player: true, ..normal }));
        assert!(protected(&cfg, &PedFlags { is_human: false, ..normal }));
        // Invulnerable/mission peds are always skipped, even with protection off.
        let mut no_protect = cfg;
        no_protect.protect_story = false;
        assert!(protected(&no_protect, &PedFlags { can_be_damaged: false, ..normal }));
        // Partner / group / story protection follows the switch.
        for flags in [
            PedFlags { is_story: true, ..normal },
            PedFlags { is_partner: true, ..normal },
            PedFlags { in_player_group: true, ..normal },
        ] {
            assert!(protected(&cfg, &flags));
            assert!(!protected(&no_protect, &flags));
        }
        // Dead-for-long is skipped; fresh dead is allowed at the rule stage.
        assert!(protected(&cfg, &PedFlags { dead_for_secs: DEAD_SKIP_SECS, ..normal }));
        assert!(!protected(&cfg, &PedFlags { dead_for_secs: 1.0, ..normal }));
    }

    #[test]
    fn limb_planning_and_survival() {
        let mut cfg = Config::DEFAULT;
        assert_eq!(planned_limbs(Cause::Explosion, None, true), BURST_MASK);
        assert_eq!(planned_limbs(Cause::Explosion, Some(LIMB_L_FOOT), false), 1 << LIMB_L_FOOT);
        assert_eq!(planned_limbs(Cause::Gunshot, Some(LIMB_HEAD), false), HEAD_MASK);
        assert_eq!(planned_limbs(Cause::Gunshot, Some(LIMB_TORSO), false), 0);
        assert_eq!(planned_limbs(Cause::Vehicle, None, false), 0);
        assert_eq!(remaining_limbs(BURST_MASK, 1 << LIMB_R_THIGH), BURST_MASK & !(1 << LIMB_R_THIGH));
        assert_eq!(remaining_limbs(HEAD_MASK, HEAD_MASK), 0);

        assert_eq!(limb_token(LIMB_HEAD), "head");
        assert_eq!(limb_token(LIMB_L_UPPER_ARM), "left-arm");
        assert_eq!(limb_token(LIMB_R_THIGH), "right-leg");
        assert_eq!(describe_limbs(BURST_MASK), "whole-body");
        assert_eq!(describe_limbs(1 << LIMB_L_HAND), "left-hand");
        assert_eq!(describe_limbs(SMALL_MASK), "left-hand+right-hand+left-foot+right-foot");
        assert_eq!(parts_count(BURST_MASK), 5);

        assert!(survives_hand_foot(&cfg, 1 << LIMB_L_HAND, 0.99));
        assert!(survives_hand_foot(&cfg, (1 << LIMB_R_HAND) | (1 << LIMB_L_FOOT), 0.5));
        assert!(!survives_hand_foot(&cfg, 1 << LIMB_HEAD, 0.0));
        assert!(!survives_hand_foot(&cfg, BURST_MASK, 0.0));
        assert!(!survives_hand_foot(&cfg, 1 << LIMB_L_FOREARM, 0.0));
        assert!(!survives_hand_foot(&cfg, 0, 0.0));
        cfg.survive_hand_foot_pct = 0;
        assert!(!survives_hand_foot(&cfg, 1 << LIMB_L_HAND, 0.0));
        cfg.survive_hand_foot_pct = 50;
        assert!(survives_hand_foot(&cfg, 1 << LIMB_L_HAND, 0.49));
        assert!(!survives_hand_foot(&cfg, 1 << LIMB_L_HAND, 0.5));
    }

    #[test]
    fn ini_value_parsing_and_clamping() {
        let mut cfg = Config::DEFAULT;
        assert!(parse_ini_value(&mut cfg, "GoreEnabled", "true"));
        assert!(cfg.enabled);
        assert!(parse_ini_value(&mut cfg, "GoreDamageThreshold", "42"));
        assert_eq!(cfg.threshold_pct, 40);
        assert!(parse_ini_value(&mut cfg, "GoreDamageThreshold", "999"));
        assert_eq!(cfg.threshold_pct, 100);
        assert!(parse_ini_value(&mut cfg, "GoreDamageThreshold", "-5"));
        assert_eq!(cfg.threshold_pct, THRESHOLD_MIN);
        assert!(parse_ini_value(&mut cfg, "GoreSurviveHandFoot", "55"));
        assert_eq!(cfg.survive_hand_foot_pct, 60);
        assert!(parse_ini_value(&mut cfg, "GoreKillCam", "2"));
        assert_eq!(cfg.kill_cam, KillCam::Cinematic);
        assert!(parse_ini_value(&mut cfg, "GoreKillCam", "slow_motion"));
        assert_eq!(cfg.kill_cam, KillCam::SlowMotion);
        assert!(parse_ini_value(&mut cfg, "GoreKillCamSpeed", "33"));
        assert_eq!(cfg.slowmo_pct, 35);
        assert!(parse_ini_value(&mut cfg, "GoreKillCamSpeed", "99"));
        assert_eq!(cfg.slowmo_pct, SLOWMO_MAX);
        assert!(parse_ini_value(&mut cfg, "GoreKillCamCooldown", "99"));
        assert_eq!(cfg.cooldown_secs, COOLDOWN_MAX);
        assert!(parse_ini_value(&mut cfg, "GoreBloodPools", "0"));
        assert!(!cfg.blood_pools);
        assert!(parse_ini_value(&mut cfg, "GoreProtectStory", "false"));
        assert!(!cfg.protect_story);
        assert!(parse_ini_value(&mut cfg, "GoreGunshotChance", "47"));
        assert_eq!(cfg.gunshot_chance_pct, 45);
        assert!(parse_ini_value(&mut cfg, "GoreGunshotChance", "999"));
        assert_eq!(cfg.gunshot_chance_pct, GUNSHOT_CHANCE_MAX);
        assert!(parse_ini_value(&mut cfg, "GoreGunshotChance", "-5"));
        assert_eq!(cfg.gunshot_chance_pct, GUNSHOT_CHANCE_MIN);
        assert!(parse_ini_value(&mut cfg, "GoreFullLimbs", "false"));
        assert!(!cfg.full_limbs);
        assert!(parse_ini_value(&mut cfg, "GorePostMortem", "0"));
        assert!(!cfg.post_mortem);
        assert!(!parse_ini_value(&mut cfg, "UnknownKey", "true"));
        assert!(!parse_ini_value(&mut cfg, "GoreEnabled", "maybe"));
        assert!(cfg.enabled);
    }

    #[test]
    fn rng_stays_in_unit_interval() {
        let mut rng = Rng::new(0x1234_5678);
        for _ in 0..1000 {
            let v = rng.next();
            assert!((0.0..=1.0).contains(&v));
        }
    }

    #[test]
    fn config_defaults_match_the_plan() {
        let cfg = Config::DEFAULT;
        assert!(!cfg.enabled);
        assert!(cfg.explosions && cfg.vehicles && cfg.gunshots);
        assert_eq!(cfg.gunshot_chance_pct, 0);
        assert!(cfg.full_limbs && cfg.post_mortem);
        assert_eq!(cfg.threshold_pct, 50);
        assert_eq!(cfg.survive_hand_foot_pct, 100);
        assert!(cfg.protect_story);
        assert!(cfg.blood_pools);
        assert_eq!(cfg.kill_cam, KillCam::Off);
        assert_eq!(cfg.slowmo_pct, 15);
        assert_eq!(cfg.cooldown_secs, 2);
    }

    #[test]
    fn phase2_byte_fixtures_and_patch_bytes() {
        // Fixtures listed in the phase-1 report (verified against our file image).
        assert_eq!(RVA_GUNSHOT_CHANCE, 0x026D_8970);
        assert_eq!(
            ORIG_GUNSHOT_CHANCE,
            [0xD6, 0xE8, 0xEA, 0x64, 0x3F, 0xFF, 0x48, 0x8B]
        );
        assert_eq!(RVA_FULL_LIMBS, 0x026D_8BD8);
        assert_eq!(
            ORIG_FULL_LIMBS,
            [0x00, 0x48, 0x23, 0x51, 0x60, 0xE8, 0x6E, 0x5F]
        );
        assert_eq!(RVA_POST_MORTEM, 0x033A_B0F8);
        assert_eq!(
            ORIG_POST_MORTEM,
            [0x27, 0x00, 0x00, 0x7F, 0xC7, 0x48, 0x89, 0xF1]
        );
        assert_eq!(RVA_SMOOTH0, 0x0222_607D);
        assert_eq!(
            ORIG_SMOOTH0,
            [0xC5, 0xFA, 0x10, 0x0D, 0xDB, 0x15, 0x62, 0x04]
        );
        assert_eq!(RVA_SMOOTH1, 0x0222_609C);
        assert_eq!(
            ORIG_SMOOTH1,
            [0xC5, 0xFA, 0x10, 0x1D, 0xBC, 0x15, 0x62, 0x04]
        );
        assert_eq!(RVA_SCALE_LOCK, 0x098F_8278);

        assert_eq!(
            patched_full_limbs_bytes(ORIG_FULL_LIMBS),
            [0x00, 0x48, 0x8B, 0x51, 0x60, 0xE8, 0x6E, 0x5F]
        );
        assert_eq!(
            patched_post_mortem_bytes(ORIG_POST_MORTEM),
            [0x27, 0x00, 0x00, 0x90, 0x90, 0x48, 0x89, 0xF1]
        );

        let base = 0x7FF6_1234_0000usize;
        let site = base + RVA_GUNSHOT_CHANCE;
        let stub = base + 0x026E_0000usize;
        let patched = patched_gunshot_bytes(ORIG_GUNSHOT_CHANCE, site, stub).unwrap();
        assert_eq!(patched[0], 0xD6);
        assert_eq!(patched[1], 0xE8);
        assert_eq!(&patched[6..8], &ORIG_GUNSHOT_CHANCE[6..8]);
        let rel = i32::from_le_bytes(patched[2..6].try_into().unwrap()) as isize;
        assert_eq!(rel + (site + 6) as isize, stub as isize);
        assert!(patched_gunshot_bytes(
            ORIG_GUNSHOT_CHANCE,
            site,
            site + 0x9000_0000
        )
        .is_none());

        assert_eq!(
            gunshot_stub_code(0),
            [0xB8, 0, 0, 0, 0, 0x66, 0x0F, 0x6E, 0xC0, 0xC3]
        );
        assert_eq!(
            u32::from_le_bytes(gunshot_stub_code(100)[1..5].try_into().unwrap()),
            1.0f32.to_bits()
        );
        assert_eq!(
            u32::from_le_bytes(gunshot_stub_code(50)[1..5].try_into().unwrap()),
            0.5f32.to_bits()
        );
        assert_eq!(gunshot_chance_bits(0), 0);
        assert_eq!(gunshot_chance_bits(100), 1.0f32.to_bits());
        assert_eq!(gunshot_chance_bits(15), 0.15f32.to_bits());

        let page = base + 0x0222_7000usize;
        let site0 = base + RVA_SMOOTH0;
        let site1 = base + RVA_SMOOTH1;
        let b0 = patched_smooth_bytes(ORIG_SMOOTH0, site0, page).unwrap();
        let b1 = patched_smooth_bytes(ORIG_SMOOTH1, site1, page).unwrap();
        assert_eq!(&b0[..4], &ORIG_SMOOTH0[..4]);
        assert_eq!(&b1[..4], &ORIG_SMOOTH1[..4]);
        let d0 = i32::from_le_bytes(b0[4..8].try_into().unwrap()) as isize;
        let d1 = i32::from_le_bytes(b1[4..8].try_into().unwrap()) as isize;
        assert_eq!(d0 + (site0 + 8) as isize, page as isize);
        assert_eq!(d1 + (site1 + 8) as isize, page as isize);
        assert!(patched_smooth_bytes(
            ORIG_SMOOTH0,
            site0,
            site0 + 0x9000_0000
        )
        .is_none());
    }

    #[test]
    fn patch_state_machine_per_setting_and_kill_cam_phase() {
        let mut cfg = Config::DEFAULT;
        assert_eq!(desired_patches(&cfg, false), [false; PATCH_COUNT]);
        assert_eq!(desired_patches(&cfg, true), [false; PATCH_COUNT]);

        cfg.enabled = true;
        assert_eq!(
            desired_patches(&cfg, false),
            [true, true, true, false, false]
        );
        // Kill-cam patches stay off while Kill Cam is Off.
        assert_eq!(
            desired_patches(&cfg, true),
            [true, true, true, false, false]
        );
        cfg.kill_cam = KillCam::SlowMotion;
        assert_eq!(
            desired_patches(&cfg, false),
            [true, true, true, false, false]
        );
        assert_eq!(
            desired_patches(&cfg, true),
            [true, true, true, true, true]
        );

        // Each controlling switch turns off only its own patch.
        cfg.gunshots = false;
        assert_eq!(
            desired_patches(&cfg, true),
            [false, true, true, true, true]
        );
        cfg.gunshots = true;
        cfg.full_limbs = false;
        assert_eq!(
            desired_patches(&cfg, true),
            [true, false, true, true, true]
        );
        cfg.full_limbs = true;
        cfg.post_mortem = false;
        assert_eq!(
            desired_patches(&cfg, true),
            [true, true, false, true, true]
        );
        cfg.post_mortem = true;
        cfg.kill_cam = KillCam::Off;
        assert_eq!(
            desired_patches(&cfg, true),
            [true, true, true, false, false]
        );
        cfg.kill_cam = KillCam::Cinematic;
        cfg.enabled = false;
        assert_eq!(desired_patches(&cfg, true), [false; PATCH_COUNT]);

        let verified = [true; PATCH_COUNT];
        assert_eq!(
            patch_actions([false; PATCH_COUNT], [true, true, true, false, false], verified),
            [
                PatchAction::Apply,
                PatchAction::Apply,
                PatchAction::Apply,
                PatchAction::None,
                PatchAction::None
            ]
        );
        assert_eq!(
            patch_actions(
                [true, true, true, false, false],
                [true, false, true, false, false],
                verified
            ),
            [
                PatchAction::None,
                PatchAction::Restore,
                PatchAction::None,
                PatchAction::None,
                PatchAction::None
            ]
        );
        assert_eq!(
            patch_actions([true; PATCH_COUNT], [false; PATCH_COUNT], verified),
            [PatchAction::Restore; PATCH_COUNT]
        );
        // An unverified patch is skipped while the others still apply/restore.
        let mut v = verified;
        v[PATCH_POST_MORTEM] = false;
        assert_eq!(
            patch_actions([false; PATCH_COUNT], [true, true, true, false, false], v),
            [
                PatchAction::Apply,
                PatchAction::Apply,
                PatchAction::None,
                PatchAction::None,
                PatchAction::None
            ]
        );
        // Kill-cam patches are applied only during a kill cam and restored after it.
        let cam = [true, true, true, true, true];
        assert_eq!(
            patch_actions(cam, [true, true, true, false, false], verified),
            [
                PatchAction::None,
                PatchAction::None,
                PatchAction::None,
                PatchAction::Restore,
                PatchAction::Restore
            ]
        );
    }

    #[test]
    fn patch_log_line_format() {
        assert_eq!(
            patch_log_line("full_limbs", 0x026D_8BD8, "applied", "setting_on", ""),
            "gore: patch=full_limbs rva=0x26D8BD8 result=applied reason=setting_on"
        );
        assert_eq!(
            patch_log_line(
                "time_scale_lock",
                0x098F_8278,
                "applied",
                "kill_cam",
                " original=0x01"
            ),
            "gore: patch=time_scale_lock rva=0x98F8278 result=applied reason=kill_cam original=0x01"
        );
        assert_eq!(
            patch_log_line(
                "smooth_slowmo",
                0x0222_607D,
                "skipped",
                "file_image_mismatch",
                ""
            ),
            "gore: patch=smooth_slowmo rva=0x222607D result=skipped reason=file_image_mismatch"
        );
    }
}
