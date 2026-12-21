//! Sandbox tab: 24 physics/fun toys grouped into 6 short subcategories
//! (On Foot, Special Weapons, Driving, World Events, Mayhem, Reset).
//! Approach per Kerosene (MIT). Never persists active toggles to INI or presets.

use crate::{
    core::tab::*,
    keys::{ENTER, LEFT, RIGHT},
    menu::{Fav, Menu},
    tabs,
};
use std::sync::{LazyLock, Mutex};
use std::time::Instant;
use windows::Win32::Foundation::HMODULE;

mod catalog;
pub(crate) mod natives;
mod physics;

use physics::{
    Action, Config, Engine, MAX_CAR_RAIN_CAP, MAX_CASH_CAP, MAX_LAUNCHED_CAP, MAX_PED_RAIN_CAP,
};

#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub struct State {
    /// Monotonic revision synced from the Sandbox engine so `Menu` equality
    /// triggers an immediate UI repaint and click cue on every toggle/slider/action.
    pub rev: u64,
}

pub struct Sandbox;
pub static TAB: Sandbox = Sandbox;

// --- Pages (0 = root, 1..=6 = subcategories, 7..=30 = toy subpages) ---
const P_ROOT: usize = 0;
const P_ON_FOOT: usize = 1;
const P_SPECIAL_WEAPONS: usize = 2;
const P_DRIVING: usize = 3;
const P_WORLD_EVENTS: usize = 4;
const P_MAYHEM: usize = 5;
const P_RESET: usize = 6;

const P_TORNADO: usize = 7;
const P_BLACK_HOLE: usize = 8;
const P_SHOCKWAVE: usize = 9;
const P_FORCE_FIELD: usize = 10;
const P_GRAV_FLIP: usize = 11;
const P_EARTHQUAKE: usize = 12;

const P_VEH_LAUNCHER: usize = 13;
const P_FREEZE_GUN: usize = 14;
const P_GRAV_GUN: usize = 15;
const P_RAGDOLL_GUN: usize = 16;
const P_MONEY_GUN: usize = 17;
const P_TELEKINESIS: usize = 18;

const P_SUPER_PUNCH: usize = 19;
const P_GROUND_SLAM: usize = 20;
const P_DASH: usize = 21;
const P_IGNITION_TOUCH: usize = 22;
const P_FIRE_TRAIL: usize = 23;

const P_CAR_RAIN: usize = 24;
const P_PED_RAIN: usize = 25;
const P_METEOR: usize = 26;

const P_EJECTOR: usize = 27;
const P_LOW_GRAV: usize = 28;

const P_CHAIN_EXPLOSIONS: usize = 29;
const P_ZOMBIE_MODE: usize = 30;

const PAGES: &[PageDef] = &[
    PageDef::new("Extras", "MODS / EXTRAS", false),
    PageDef::new("On Foot", "MODS / EXTRAS / ON FOOT", false),
    PageDef::new("Special Weapons", "MODS / EXTRAS / SPECIAL WEAPONS", false),
    PageDef::new("Driving", "MODS / EXTRAS / DRIVING", false),
    PageDef::new("World Events", "MODS / EXTRAS / WORLD EVENTS", false),
    PageDef::new("Mayhem", "MODS / EXTRAS / MAYHEM", false),
    PageDef::new("Reset", "MODS / EXTRAS / RESET", false),
    // World Events
    PageDef::new("Tornado", "EXTRAS / WORLD EVENTS / TORNADO", false),
    PageDef::new("Black Hole", "EXTRAS / WORLD EVENTS / BLACK HOLE", false),
    PageDef::new("Shockwave", "EXTRAS / WORLD EVENTS / SHOCKWAVE", false),
    PageDef::new("Force Field", "EXTRAS / WORLD EVENTS / FORCE FIELD", false),
    PageDef::new("Gravity Flip", "EXTRAS / WORLD EVENTS / GRAVITY FLIP", false),
    PageDef::new("Earthquake", "EXTRAS / WORLD EVENTS / EARTHQUAKE", false),
    // Special Weapons
    PageDef::new("Vehicle Launcher", "EXTRAS / SPECIAL WEAPONS / VEHICLE LAUNCHER", false),
    PageDef::new("Freeze Gun", "EXTRAS / SPECIAL WEAPONS / FREEZE GUN", false),
    PageDef::new("Gravity Gun", "EXTRAS / SPECIAL WEAPONS / GRAVITY GUN", false),
    PageDef::new("Ragdoll Gun", "EXTRAS / SPECIAL WEAPONS / RAGDOLL GUN", false),
    PageDef::new("Money Gun", "EXTRAS / SPECIAL WEAPONS / MONEY GUN", false),
    // On Foot
    PageDef::new("Telekinesis", "EXTRAS / ON FOOT / TELEKINESIS", false),
    PageDef::new("Super Punch", "EXTRAS / ON FOOT / SUPER PUNCH", false),
    PageDef::new("Ground Slam", "EXTRAS / ON FOOT / GROUND SLAM", false),
    PageDef::new("Dash", "EXTRAS / ON FOOT / DASH", false),
    PageDef::new("Ignition Touch", "EXTRAS / ON FOOT / IGNITION TOUCH", false),
    PageDef::new("Fire Trail", "EXTRAS / ON FOOT / FIRE TRAIL", false),
    // Mayhem
    PageDef::new("Car Rain", "EXTRAS / MAYHEM / CAR RAIN", false),
    PageDef::new("Ped Rain", "EXTRAS / MAYHEM / PED RAIN", false),
    PageDef::new("Meteor Shower", "EXTRAS / MAYHEM / METEOR SHOWER", false),
    // Driving
    PageDef::new("Ejector Seat", "EXTRAS / DRIVING / EJECTOR SEAT", false),
    PageDef::new("Low-Gravity Cars", "EXTRAS / DRIVING / LOW-GRAVITY CARS", false),
    // Mayhem
    PageDef::new("Chain Explosions", "EXTRAS / MAYHEM / CHAIN EXPLOSIONS", false),
    PageDef::new("Zombie Mode", "EXTRAS / MAYHEM / ZOMBIE MODE", false),
];

pub const PAGE_COUNT: usize = PAGES.len();

/// Old Extras page names used in `section:sandbox.<hash>` favorites before the regroup.
/// Several old pages merged into Mayhem or were renamed, so all stay resolvable.
const LEGACY_PAGE_KEYS: &[(&str, usize)] = &[
    ("Extras", P_ROOT),
    ("Forces", P_WORLD_EVENTS),
    ("Gun Toys", P_SPECIAL_WEAPONS),
    ("Powers", P_ON_FOOT),
    ("Rain", P_MAYHEM),
    ("Vehicles", P_DRIVING),
    ("Chaos", P_MAYHEM),
    ("Cleanup", P_RESET),
];

/// FNV-1a as used by `menu::page_key` for legacy `section:` tokens.
fn legacy_fingerprint(label: &str) -> u64 {
    label.bytes().fold(0xcbf29ce484222325u64, |h, b| {
        (h ^ b as u64).wrapping_mul(0x100000001b3)
    })
}

/// Ascending owned control IDs for every toggle, action, and setting.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(usize)]
enum Ctrl {
    // Forces
    TornadoToggle = 0,
    TornadoPlace,
    TornadoRadius,
    TornadoHeight,
    TornadoSpin,
    TornadoMove,
    TornadoFx,

    BlackHoleToggle,
    BlackHolePlace,
    BlackHoleCollapse,
    BlackHoleRadius,
    BlackHolePull,
    BlackHoleFx,

    ShockwaveTrigger,
    ShockwaveRadius,
    ShockwaveStrength,
    ShockwaveTarget,
    ShockwaveBlast,

    FieldToggle,
    FieldRadius,
    FieldStrength,
    FieldTarget,

    GravFlipToggle,
    GravFlipDropAll,
    GravFlipRadius,
    GravFlipCeiling,
    GravFlipLift,
    GravFlipTarget,

    QuakeToggle,
    QuakeStrength,
    QuakeRadius,

    // Gun Toys
    VehGunToggle,
    VehLaunchNow,
    VehClass,
    VehSpeed,
    VehCap,

    FreezeGunToggle,
    FreezeUnfreezeAll,

    GravGunToggle,
    GravGunLift,
    GravGunTime,

    RagdollGunToggle,
    RagdollSpeed,
    RagdollDown,
    RagdollKeepAlive,

    MoneyGunToggle,
    MoneyStyle,
    MoneyPerShot,
    MoneyCap,

    TkGrabOrThrow,
    TkDrop,
    TkDistance,
    TkThrowSpeed,

    // Powers
    SuperPunchToggle,
    PunchSpeed,
    PunchWave,

    GroundSlamTrigger,
    SlamSpeed,
    SlamRadius,
    SlamStrength,
    SlamBlast,

    DashTrigger,
    DashDistance,

    IgnitionToggle,
    IgniteRange,
    IgniteDuration,
    IgniteFireproof,

    FireTrailToggle,
    FireSpacing,
    FireDuration,
    FireMax,

    // Rain
    CarRainToggle,
    CarRainClass,
    CarRainRadius,
    CarRainHeight,
    CarRainRate,
    CarRainCap,

    PedRainToggle,
    PedRainKind,
    PedRainRadius,
    PedRainHeight,
    PedRainRate,
    PedRainCap,

    MeteorToggle,
    MeteorRadius,
    MeteorSafe,
    MeteorRate,
    MeteorSize,

    // Vehicles
    EjectTrigger,
    EjectSpeed,
    EjectSafe,
    EjectExplode,

    LowGravToggle,
    LowGravShare,
    LowGravRadius,

    // Chaos
    ChainToggle,
    ChainRadius,
    ChainDelay,

    ZombieToggle,
    ZombieShare,
    ZombieRadius,
    ZombieAttackPlayer,

    // Cleanup
    StopAllToys,
    DeleteSpawned,
}

const ALL_CTRLS: &[Ctrl] = &[
    Ctrl::TornadoToggle,
    Ctrl::TornadoPlace,
    Ctrl::TornadoRadius,
    Ctrl::TornadoHeight,
    Ctrl::TornadoSpin,
    Ctrl::TornadoMove,
    Ctrl::TornadoFx,
    Ctrl::BlackHoleToggle,
    Ctrl::BlackHolePlace,
    Ctrl::BlackHoleCollapse,
    Ctrl::BlackHoleRadius,
    Ctrl::BlackHolePull,
    Ctrl::BlackHoleFx,
    Ctrl::ShockwaveTrigger,
    Ctrl::ShockwaveRadius,
    Ctrl::ShockwaveStrength,
    Ctrl::ShockwaveTarget,
    Ctrl::ShockwaveBlast,
    Ctrl::FieldToggle,
    Ctrl::FieldRadius,
    Ctrl::FieldStrength,
    Ctrl::FieldTarget,
    Ctrl::GravFlipToggle,
    Ctrl::GravFlipDropAll,
    Ctrl::GravFlipRadius,
    Ctrl::GravFlipCeiling,
    Ctrl::GravFlipLift,
    Ctrl::GravFlipTarget,
    Ctrl::QuakeToggle,
    Ctrl::QuakeStrength,
    Ctrl::QuakeRadius,
    Ctrl::VehGunToggle,
    Ctrl::VehLaunchNow,
    Ctrl::VehClass,
    Ctrl::VehSpeed,
    Ctrl::VehCap,
    Ctrl::FreezeGunToggle,
    Ctrl::FreezeUnfreezeAll,
    Ctrl::GravGunToggle,
    Ctrl::GravGunLift,
    Ctrl::GravGunTime,
    Ctrl::RagdollGunToggle,
    Ctrl::RagdollSpeed,
    Ctrl::RagdollDown,
    Ctrl::RagdollKeepAlive,
    Ctrl::MoneyGunToggle,
    Ctrl::MoneyStyle,
    Ctrl::MoneyPerShot,
    Ctrl::MoneyCap,
    Ctrl::TkGrabOrThrow,
    Ctrl::TkDrop,
    Ctrl::TkDistance,
    Ctrl::TkThrowSpeed,
    Ctrl::SuperPunchToggle,
    Ctrl::PunchSpeed,
    Ctrl::PunchWave,
    Ctrl::GroundSlamTrigger,
    Ctrl::SlamSpeed,
    Ctrl::SlamRadius,
    Ctrl::SlamStrength,
    Ctrl::SlamBlast,
    Ctrl::DashTrigger,
    Ctrl::DashDistance,
    Ctrl::IgnitionToggle,
    Ctrl::IgniteRange,
    Ctrl::IgniteDuration,
    Ctrl::IgniteFireproof,
    Ctrl::FireTrailToggle,
    Ctrl::FireSpacing,
    Ctrl::FireDuration,
    Ctrl::FireMax,
    Ctrl::CarRainToggle,
    Ctrl::CarRainClass,
    Ctrl::CarRainRadius,
    Ctrl::CarRainHeight,
    Ctrl::CarRainRate,
    Ctrl::CarRainCap,
    Ctrl::PedRainToggle,
    Ctrl::PedRainKind,
    Ctrl::PedRainRadius,
    Ctrl::PedRainHeight,
    Ctrl::PedRainRate,
    Ctrl::PedRainCap,
    Ctrl::MeteorToggle,
    Ctrl::MeteorRadius,
    Ctrl::MeteorSafe,
    Ctrl::MeteorRate,
    Ctrl::MeteorSize,
    Ctrl::EjectTrigger,
    Ctrl::EjectSpeed,
    Ctrl::EjectSafe,
    Ctrl::EjectExplode,
    Ctrl::LowGravToggle,
    Ctrl::LowGravShare,
    Ctrl::LowGravRadius,
    Ctrl::ChainToggle,
    Ctrl::ChainRadius,
    Ctrl::ChainDelay,
    Ctrl::ZombieToggle,
    Ctrl::ZombieShare,
    Ctrl::ZombieRadius,
    Ctrl::ZombieAttackPlayer,
    Ctrl::StopAllToys,
    Ctrl::DeleteSpawned,
];

pub const ROW_COUNT: usize = ALL_CTRLS.len();

#[derive(Clone, Copy)]
enum Item {
    Header(&'static str),
    Link(usize),
    Row(Ctrl),
}

use Item::{Header as H, Link as L, Row as R};

fn page_items(page: usize) -> &'static [Item] {
    match page {
        P_ROOT => &[
            L(P_ON_FOOT),
            L(P_SPECIAL_WEAPONS),
            L(P_DRIVING),
            L(P_WORLD_EVENTS),
            L(P_MAYHEM),
            L(P_RESET),
        ],
        // Sorted most-used / iconic first within each subcategory.
        P_ON_FOOT => &[
            L(P_GROUND_SLAM),
            L(P_DASH),
            L(P_SUPER_PUNCH),
            L(P_IGNITION_TOUCH),
            L(P_FIRE_TRAIL),
            L(P_TELEKINESIS),
        ],
        P_SPECIAL_WEAPONS => &[
            L(P_VEH_LAUNCHER),
            L(P_FREEZE_GUN),
            L(P_GRAV_GUN),
            L(P_RAGDOLL_GUN),
            L(P_MONEY_GUN),
        ],
        P_DRIVING => &[L(P_LOW_GRAV), L(P_EJECTOR)],
        P_WORLD_EVENTS => &[
            L(P_TORNADO),
            L(P_BLACK_HOLE),
            L(P_EARTHQUAKE),
            L(P_SHOCKWAVE),
            L(P_FORCE_FIELD),
            L(P_GRAV_FLIP),
        ],
        P_MAYHEM => &[
            L(P_CAR_RAIN),
            L(P_PED_RAIN),
            L(P_METEOR),
            L(P_CHAIN_EXPLOSIONS),
            L(P_ZOMBIE_MODE),
        ],
        P_RESET => &[R(Ctrl::StopAllToys), R(Ctrl::DeleteSpawned)],

        // Toy subpages (every page <= 8 entries total)
        P_TORNADO => &[
            R(Ctrl::TornadoToggle),
            R(Ctrl::TornadoPlace),
            R(Ctrl::TornadoRadius),
            R(Ctrl::TornadoHeight),
            R(Ctrl::TornadoSpin),
            R(Ctrl::TornadoMove),
            R(Ctrl::TornadoFx),
        ],
        P_BLACK_HOLE => &[
            R(Ctrl::BlackHoleToggle),
            R(Ctrl::BlackHolePlace),
            R(Ctrl::BlackHoleCollapse),
            H("Settings"),
            R(Ctrl::BlackHoleRadius),
            R(Ctrl::BlackHolePull),
            R(Ctrl::BlackHoleFx),
        ],
        P_SHOCKWAVE => &[
            R(Ctrl::ShockwaveTrigger),
            H("Settings"),
            R(Ctrl::ShockwaveRadius),
            R(Ctrl::ShockwaveStrength),
            R(Ctrl::ShockwaveTarget),
            R(Ctrl::ShockwaveBlast),
        ],
        P_FORCE_FIELD => &[
            R(Ctrl::FieldToggle),
            H("Settings"),
            R(Ctrl::FieldRadius),
            R(Ctrl::FieldStrength),
            R(Ctrl::FieldTarget),
        ],
        P_GRAV_FLIP => &[
            R(Ctrl::GravFlipToggle),
            R(Ctrl::GravFlipDropAll),
            H("Settings"),
            R(Ctrl::GravFlipRadius),
            R(Ctrl::GravFlipCeiling),
            R(Ctrl::GravFlipLift),
            R(Ctrl::GravFlipTarget),
        ],
        P_EARTHQUAKE => &[
            R(Ctrl::QuakeToggle),
            H("Settings"),
            R(Ctrl::QuakeStrength),
            R(Ctrl::QuakeRadius),
        ],
        P_VEH_LAUNCHER => &[
            R(Ctrl::VehGunToggle),
            R(Ctrl::VehLaunchNow),
            H("Settings"),
            R(Ctrl::VehClass),
            R(Ctrl::VehSpeed),
            R(Ctrl::VehCap),
        ],
        P_FREEZE_GUN => &[R(Ctrl::FreezeGunToggle), R(Ctrl::FreezeUnfreezeAll)],
        P_GRAV_GUN => &[
            R(Ctrl::GravGunToggle),
            H("Settings"),
            R(Ctrl::GravGunLift),
            R(Ctrl::GravGunTime),
        ],
        P_RAGDOLL_GUN => &[
            R(Ctrl::RagdollGunToggle),
            H("Settings"),
            R(Ctrl::RagdollSpeed),
            R(Ctrl::RagdollDown),
            R(Ctrl::RagdollKeepAlive),
        ],
        P_MONEY_GUN => &[
            R(Ctrl::MoneyGunToggle),
            H("Settings"),
            R(Ctrl::MoneyStyle),
            R(Ctrl::MoneyPerShot),
            R(Ctrl::MoneyCap),
        ],
        P_TELEKINESIS => &[
            R(Ctrl::TkGrabOrThrow),
            R(Ctrl::TkDrop),
            H("Settings"),
            R(Ctrl::TkDistance),
            R(Ctrl::TkThrowSpeed),
        ],
        P_SUPER_PUNCH => &[
            R(Ctrl::SuperPunchToggle),
            H("Settings"),
            R(Ctrl::PunchSpeed),
            R(Ctrl::PunchWave),
        ],
        P_GROUND_SLAM => &[
            R(Ctrl::GroundSlamTrigger),
            H("Settings"),
            R(Ctrl::SlamSpeed),
            R(Ctrl::SlamRadius),
            R(Ctrl::SlamStrength),
            R(Ctrl::SlamBlast),
        ],
        P_DASH => &[R(Ctrl::DashTrigger), H("Settings"), R(Ctrl::DashDistance)],
        P_IGNITION_TOUCH => &[
            R(Ctrl::IgnitionToggle),
            H("Settings"),
            R(Ctrl::IgniteRange),
            R(Ctrl::IgniteDuration),
            R(Ctrl::IgniteFireproof),
        ],
        P_FIRE_TRAIL => &[
            R(Ctrl::FireTrailToggle),
            H("Settings"),
            R(Ctrl::FireSpacing),
            R(Ctrl::FireDuration),
            R(Ctrl::FireMax),
        ],
        P_CAR_RAIN => &[
            R(Ctrl::CarRainToggle),
            H("Settings"),
            R(Ctrl::CarRainClass),
            R(Ctrl::CarRainRadius),
            R(Ctrl::CarRainHeight),
            R(Ctrl::CarRainRate),
            R(Ctrl::CarRainCap),
        ],
        P_PED_RAIN => &[
            R(Ctrl::PedRainToggle),
            H("Settings"),
            R(Ctrl::PedRainKind),
            R(Ctrl::PedRainRadius),
            R(Ctrl::PedRainHeight),
            R(Ctrl::PedRainRate),
            R(Ctrl::PedRainCap),
        ],
        P_METEOR => &[
            R(Ctrl::MeteorToggle),
            H("Settings"),
            R(Ctrl::MeteorRadius),
            R(Ctrl::MeteorSafe),
            R(Ctrl::MeteorRate),
            R(Ctrl::MeteorSize),
        ],
        P_EJECTOR => &[
            R(Ctrl::EjectTrigger),
            H("Settings"),
            R(Ctrl::EjectSpeed),
            R(Ctrl::EjectSafe),
            R(Ctrl::EjectExplode),
        ],
        P_LOW_GRAV => &[
            R(Ctrl::LowGravToggle),
            H("Settings"),
            R(Ctrl::LowGravShare),
            R(Ctrl::LowGravRadius),
        ],
        P_CHAIN_EXPLOSIONS => &[
            R(Ctrl::ChainToggle),
            H("Settings"),
            R(Ctrl::ChainRadius),
            R(Ctrl::ChainDelay),
        ],
        P_ZOMBIE_MODE => &[
            R(Ctrl::ZombieToggle),
            H("Settings"),
            R(Ctrl::ZombieShare),
            R(Ctrl::ZombieRadius),
            R(Ctrl::ZombieAttackPlayer),
        ],
        _ => &[],
    }
}

fn selectable(page: usize) -> impl Iterator<Item = Item> {
    page_items(page)
        .iter()
        .copied()
        .filter(|i| !matches!(i, H(_)))
}

fn item_at(page: usize, row: usize) -> Option<Item> {
    selectable(page).nth(row)
}

fn ctrl_from_id(row_id: usize) -> Option<Ctrl> {
    let local = row_id.checked_sub(tabs::ROW_BASE_SANDBOX)?;
    ALL_CTRLS.get(local).copied()
}

fn ctrl_label(c: Ctrl) -> &'static str {
    match c {
        Ctrl::TornadoToggle => "Tornado",
        Ctrl::TornadoPlace | Ctrl::BlackHolePlace => "Place Where Looking",
        Ctrl::TornadoRadius
        | Ctrl::BlackHoleRadius
        | Ctrl::ShockwaveRadius
        | Ctrl::FieldRadius
        | Ctrl::GravFlipRadius
        | Ctrl::QuakeRadius
        | Ctrl::SlamRadius
        | Ctrl::CarRainRadius
        | Ctrl::PedRainRadius
        | Ctrl::MeteorRadius
        | Ctrl::LowGravRadius
        | Ctrl::ZombieRadius => "Radius",
        Ctrl::TornadoHeight | Ctrl::CarRainHeight | Ctrl::PedRainHeight => "Height",
        Ctrl::TornadoSpin => "Spin Speed",
        Ctrl::TornadoMove => "Movement",
        Ctrl::TornadoFx | Ctrl::BlackHoleFx => "Particle Effects",
        Ctrl::BlackHoleToggle => "Black Hole",
        Ctrl::BlackHoleCollapse => "Collapse Blast",
        Ctrl::BlackHolePull => "Pull Strength",
        Ctrl::ShockwaveTrigger => "Trigger Shockwave",
        Ctrl::ShockwaveStrength | Ctrl::FieldStrength | Ctrl::QuakeStrength | Ctrl::SlamStrength => {
            "Strength"
        }
        Ctrl::ShockwaveTarget | Ctrl::FieldTarget | Ctrl::GravFlipTarget => "Affects",
        Ctrl::ShockwaveBlast | Ctrl::SlamBlast => "Blast Effect",
        Ctrl::FieldToggle => "Force Field",
        Ctrl::GravFlipToggle => "Gravity Flip",
        Ctrl::GravFlipDropAll => "Drop All Now",
        Ctrl::GravFlipCeiling => "Ceiling",
        Ctrl::GravFlipLift | Ctrl::GravGunLift => "Lift Speed",
        Ctrl::QuakeToggle => "Earthquake",
        Ctrl::VehGunToggle => "Vehicle Launcher",
        Ctrl::VehLaunchNow => "Launch Now",
        Ctrl::VehClass | Ctrl::CarRainClass => "Vehicle Class",
        Ctrl::VehSpeed | Ctrl::EjectSpeed => "Launch Speed",
        Ctrl::VehCap | Ctrl::MoneyCap | Ctrl::CarRainCap | Ctrl::PedRainCap => "Keep Limit",
        Ctrl::FreezeGunToggle => "Freeze Gun",
        Ctrl::FreezeUnfreezeAll => "Unfreeze All",
        Ctrl::GravGunToggle => "Gravity Gun",
        Ctrl::GravGunTime => "Float Time",
        Ctrl::RagdollGunToggle => "Ragdoll Gun",
        Ctrl::RagdollSpeed => "Knock Speed",
        Ctrl::RagdollDown => "Down Time",
        Ctrl::RagdollKeepAlive => "Keep Alive",
        Ctrl::MoneyGunToggle => "Money Gun",
        Ctrl::MoneyStyle => "Cash Style",
        Ctrl::MoneyPerShot => "Per Shot",
        Ctrl::TkGrabOrThrow => "Grab / Throw",
        Ctrl::TkDrop => "Drop Held",
        Ctrl::TkDistance => "Hold Distance",
        Ctrl::TkThrowSpeed | Ctrl::PunchSpeed => "Throw Speed",
        Ctrl::SuperPunchToggle => "Super Punch",
        Ctrl::PunchWave => "Punch Shockwave",
        Ctrl::GroundSlamTrigger => "Trigger Ground Slam",
        Ctrl::SlamSpeed => "Fall Speed",
        Ctrl::DashTrigger => "Trigger Dash",
        Ctrl::DashDistance => "Distance",
        Ctrl::IgnitionToggle => "Ignition Touch",
        Ctrl::IgniteRange => "Touch Range",
        Ctrl::IgniteDuration => "Flame Time",
        Ctrl::IgniteFireproof => "Fireproof Self",
        Ctrl::FireTrailToggle => "Fire Trail",
        Ctrl::FireSpacing => "Spacing",
        Ctrl::FireDuration => "Duration",
        Ctrl::FireMax => "Max Fires",
        Ctrl::CarRainToggle => "Car Rain",
        Ctrl::CarRainRate | Ctrl::PedRainRate | Ctrl::MeteorRate => "Rate",
        Ctrl::PedRainToggle => "Ped Rain",
        Ctrl::PedRainKind => "Drop Kind",
        Ctrl::MeteorToggle => "Meteor Shower",
        Ctrl::MeteorSafe => "Safe Radius",
        Ctrl::MeteorSize => "Blast Size",
        Ctrl::EjectTrigger => "Eject Now",
        Ctrl::EjectSafe => "Safe Landing",
        Ctrl::EjectExplode => "Explode Vehicle",
        Ctrl::LowGravToggle => "Low-Gravity Cars",
        Ctrl::LowGravShare => "Gravity Share",
        Ctrl::ChainToggle => "Chain Explosions",
        Ctrl::ChainRadius => "Chain Radius",
        Ctrl::ChainDelay => "Fuse Delay",
        Ctrl::ZombieToggle => "Zombie Mode",
        Ctrl::ZombieShare => "Infected Share",
        Ctrl::ZombieAttackPlayer => "Attack Player",
        Ctrl::StopAllToys => "Stop All Toys",
        Ctrl::DeleteSpawned => "Delete Everything Sandbox Spawned",
    }
}

fn is_action_ctrl(c: Ctrl) -> bool {
    matches!(
        c,
        Ctrl::TornadoPlace
            | Ctrl::BlackHolePlace
            | Ctrl::BlackHoleCollapse
            | Ctrl::ShockwaveTrigger
            | Ctrl::GravFlipDropAll
            | Ctrl::VehLaunchNow
            | Ctrl::FreezeUnfreezeAll
            | Ctrl::TkGrabOrThrow
            | Ctrl::TkDrop
            | Ctrl::GroundSlamTrigger
            | Ctrl::DashTrigger
            | Ctrl::EjectTrigger
            | Ctrl::StopAllToys
            | Ctrl::DeleteSpawned
    )
}

fn slider(val: f32, min: f32, max: f32, text: String) -> Widget {
    Widget::Slider {
        fraction: ((val - min) / (max - min).max(0.001)).clamp(0.0, 1.0),
        text,
        show_handle: true,
    }
}

fn step_f(v: &mut f32, dir: i32, step: f32, min: f32, max: f32) {
    *v = (*v + step * dir as f32).clamp(min, max);
}

fn step_u8(v: &mut u8, dir: i32, step: u8, min: u8, max: u8) {
    let next = (*v as i32) + (step as i32) * dir;
    *v = next.clamp(min as i32, max as i32) as u8;
}

fn step_idx(v: &mut usize, dir: i32, len: usize) {
    *v = ((*v as i32 + dir).rem_euclid(len as i32)) as usize;
}

static ENGINE: LazyLock<Mutex<Engine>> = LazyLock::new(|| Mutex::new(Engine::new()));

pub(crate) fn stop() {
    if let Ok(mut eng) = ENGINE.lock() {
        eng.stop_all_live("unload");
    }
}

fn view_ctrl(c: Ctrl, eng: &Engine) -> RowView {
    let cfg = &eng.cfg;
    let label = ctrl_label(c);
    let widget = match c {
        Ctrl::TornadoToggle => Widget::Switch { on: cfg.tornado },
        Ctrl::TornadoPlace | Ctrl::BlackHolePlace => Widget::Action { verb: "Place" },
        Ctrl::TornadoRadius => slider(cfg.tornado_radius, 10.0, 40.0, format!("{:.0} m", cfg.tornado_radius)),
        Ctrl::TornadoHeight => slider(cfg.tornado_height, 25.0, 80.0, format!("{:.0} m", cfg.tornado_height)),
        Ctrl::TornadoSpin => slider(cfg.tornado_spin, 15.0, 45.0, format!("{:.0} m/s", cfg.tornado_spin)),
        Ctrl::TornadoMove => Widget::Choice { text: cfg.tornado_move.label().into() },
        Ctrl::TornadoFx => Widget::Switch { on: cfg.tornado_fx },

        Ctrl::BlackHoleToggle => Widget::Switch { on: cfg.black_hole },
        Ctrl::BlackHoleCollapse => Widget::Action { verb: "Collapse" },
        Ctrl::BlackHoleRadius => slider(cfg.hole_radius, 15.0, 70.0, format!("{:.0} m", cfg.hole_radius)),
        Ctrl::BlackHolePull => slider(cfg.hole_pull, 10.0, 40.0, format!("{:.0} m/s", cfg.hole_pull)),
        Ctrl::BlackHoleFx => Widget::Switch { on: cfg.hole_fx },

        Ctrl::ShockwaveTrigger => Widget::Action { verb: "Trigger" },
        Ctrl::ShockwaveRadius => slider(cfg.wave_radius, 5.0, 50.0, format!("{:.0} m", cfg.wave_radius)),
        Ctrl::ShockwaveStrength => slider(cfg.wave_strength, 15.0, 120.0, format!("{:.0}", cfg.wave_strength)),
        Ctrl::ShockwaveTarget => Widget::Choice { text: cfg.wave_filter.label().into() },
        Ctrl::ShockwaveBlast => Widget::Switch { on: cfg.wave_blast },

        Ctrl::FieldToggle => Widget::Switch { on: cfg.field },
        Ctrl::FieldRadius => slider(cfg.field_radius, 3.0, 25.0, format!("{:.0} m", cfg.field_radius)),
        Ctrl::FieldStrength => slider(cfg.field_strength, 5.0, 60.0, format!("{:.0}", cfg.field_strength)),
        Ctrl::FieldTarget => Widget::Choice { text: cfg.field_filter.label().into() },

        Ctrl::GravFlipToggle => Widget::Switch { on: cfg.grav_flip },
        Ctrl::GravFlipDropAll => Widget::Action { verb: "Drop" },
        Ctrl::GravFlipRadius => slider(cfg.grav_radius, 10.0, 60.0, format!("{:.0} m", cfg.grav_radius)),
        Ctrl::GravFlipCeiling => slider(cfg.grav_ceiling, 5.0, 50.0, format!("{:.0} m", cfg.grav_ceiling)),
        Ctrl::GravFlipLift => slider(cfg.grav_lift, 3.0, 20.0, format!("{:.0} m/s", cfg.grav_lift)),
        Ctrl::GravFlipTarget => Widget::Choice { text: cfg.grav_filter.label().into() },

        Ctrl::QuakeToggle => Widget::Switch { on: cfg.quake },
        Ctrl::QuakeStrength => slider(cfg.quake_strength, 1.0, 10.0, format!("{:.0}", cfg.quake_strength)),
        Ctrl::QuakeRadius => slider(cfg.quake_radius, 20.0, 100.0, format!("{:.0} m", cfg.quake_radius)),

        Ctrl::VehGunToggle => Widget::Switch { on: cfg.veh_gun },
        Ctrl::VehLaunchNow => Widget::Action { verb: "Launch" },
        Ctrl::VehClass => Widget::Choice { text: catalog::VEHICLE_CLASSES[cfg.veh_class].0.into() },
        Ctrl::VehSpeed => slider(cfg.veh_speed, 30.0, 200.0, format!("{:.0} m/s", cfg.veh_speed)),
        Ctrl::VehCap => slider(cfg.veh_cap as f32, 4.0, MAX_LAUNCHED_CAP as f32, format!("{}", cfg.veh_cap)),

        Ctrl::FreezeGunToggle => Widget::Switch { on: cfg.freeze_gun },
        Ctrl::FreezeUnfreezeAll => Widget::Action { verb: "Unfreeze" },

        Ctrl::GravGunToggle => Widget::Switch { on: cfg.grav_gun },
        Ctrl::GravGunLift => slider(cfg.grav_gun_lift, 2.0, 15.0, format!("{:.0} m/s", cfg.grav_gun_lift)),
        Ctrl::GravGunTime => slider(cfg.grav_gun_time, 2.0, 15.0, format!("{:.0}s", cfg.grav_gun_time)),

        Ctrl::RagdollGunToggle => Widget::Switch { on: cfg.ragdoll_gun },
        Ctrl::RagdollSpeed => slider(cfg.ragdoll_speed, 4.0, 30.0, format!("{:.0} m/s", cfg.ragdoll_speed)),
        Ctrl::RagdollDown => slider(cfg.ragdoll_down, 1.0, 8.0, format!("{:.0}s", cfg.ragdoll_down)),
        Ctrl::RagdollKeepAlive => Widget::Switch { on: cfg.ragdoll_keep_alive },

        Ctrl::MoneyGunToggle => Widget::Switch { on: cfg.money_gun },
        Ctrl::MoneyStyle => Widget::Choice { text: catalog::CASH_STYLES[cfg.money_style].0.into() },
        Ctrl::MoneyPerShot => slider(cfg.money_per_shot as f32, 1.0, 5.0, format!("{}", cfg.money_per_shot)),
        Ctrl::MoneyCap => slider(cfg.money_cap as f32, 6.0, MAX_CASH_CAP as f32, format!("{}", cfg.money_cap)),

        Ctrl::TkGrabOrThrow => Widget::Action { verb: "Use" },
        Ctrl::TkDrop => Widget::Action { verb: "Drop" },
        Ctrl::TkDistance => slider(cfg.tk_distance, 4.0, 25.0, format!("{:.0} m", cfg.tk_distance)),
        Ctrl::TkThrowSpeed => slider(cfg.tk_throw, 20.0, 120.0, format!("{:.0} m/s", cfg.tk_throw)),

        Ctrl::SuperPunchToggle => Widget::Switch { on: cfg.super_punch },
        Ctrl::PunchSpeed => slider(cfg.punch_speed, 15.0, 80.0, format!("{:.0} m/s", cfg.punch_speed)),
        Ctrl::PunchWave => Widget::Switch { on: cfg.punch_wave },

        Ctrl::GroundSlamTrigger => Widget::Action { verb: "Slam" },
        Ctrl::SlamSpeed => slider(cfg.slam_speed, 20.0, 80.0, format!("{:.0} m/s", cfg.slam_speed)),
        Ctrl::SlamRadius => slider(cfg.slam_radius, 6.0, 30.0, format!("{:.0} m", cfg.slam_radius)),
        Ctrl::SlamStrength => slider(cfg.slam_strength, 20.0, 100.0, format!("{:.0}", cfg.slam_strength)),
        Ctrl::SlamBlast => Widget::Switch { on: cfg.slam_blast },

        Ctrl::DashTrigger => Widget::Action { verb: "Dash" },
        Ctrl::DashDistance => slider(cfg.dash_distance, 5.0, 35.0, format!("{:.0} m", cfg.dash_distance)),

        Ctrl::IgnitionToggle => Widget::Switch { on: cfg.ignition_touch },
        Ctrl::IgniteRange => slider(cfg.ignite_range, 1.0, 4.0, format!("{:.1} m", cfg.ignite_range)),
        Ctrl::IgniteDuration => slider(cfg.ignite_duration, 2.0, 12.0, format!("{:.0}s", cfg.ignite_duration)),
        Ctrl::IgniteFireproof => Widget::Switch { on: cfg.ignite_fireproof },

        Ctrl::FireTrailToggle => Widget::Switch { on: cfg.fire_trail },
        Ctrl::FireSpacing => slider(cfg.fire_spacing, 1.5, 6.0, format!("{:.1} m", cfg.fire_spacing)),
        Ctrl::FireDuration => slider(cfg.fire_duration, 2.0, 15.0, format!("{:.0}s", cfg.fire_duration)),
        Ctrl::FireMax => slider(cfg.fire_max as f32, 5.0, 30.0, format!("{}", cfg.fire_max)),

        Ctrl::CarRainToggle => Widget::Switch { on: cfg.car_rain },
        Ctrl::CarRainClass => Widget::Choice { text: catalog::VEHICLE_CLASSES[cfg.car_rain_class].0.into() },
        Ctrl::CarRainRadius => slider(cfg.car_rain_radius, 15.0, 100.0, format!("{:.0} m", cfg.car_rain_radius)),
        Ctrl::CarRainHeight => slider(cfg.car_rain_height, 20.0, 80.0, format!("{:.0} m", cfg.car_rain_height)),
        Ctrl::CarRainRate => slider(cfg.car_rain_rate, 0.5, 4.0, format!("{:.1}/s", cfg.car_rain_rate)),
        Ctrl::CarRainCap => slider(cfg.car_rain_cap as f32, 4.0, MAX_CAR_RAIN_CAP as f32, format!("{}", cfg.car_rain_cap)),

        Ctrl::PedRainToggle => Widget::Switch { on: cfg.ped_rain },
        Ctrl::PedRainKind => Widget::Choice { text: catalog::PED_RAIN_KINDS[cfg.ped_rain_kind].into() },
        Ctrl::PedRainRadius => slider(cfg.ped_rain_radius, 15.0, 100.0, format!("{:.0} m", cfg.ped_rain_radius)),
        Ctrl::PedRainHeight => slider(cfg.ped_rain_height, 20.0, 80.0, format!("{:.0} m", cfg.ped_rain_height)),
        Ctrl::PedRainRate => slider(cfg.ped_rain_rate, 0.5, 4.0, format!("{:.1}/s", cfg.ped_rain_rate)),
        Ctrl::PedRainCap => slider(cfg.ped_rain_cap as f32, 4.0, MAX_PED_RAIN_CAP as f32, format!("{}", cfg.ped_rain_cap)),

        Ctrl::MeteorToggle => Widget::Switch { on: cfg.meteor },
        Ctrl::MeteorRadius => slider(cfg.meteor_radius, 20.0, 100.0, format!("{:.0} m", cfg.meteor_radius)),
        Ctrl::MeteorSafe => slider(cfg.meteor_safe, 8.0, 30.0, format!("{:.0} m", cfg.meteor_safe)),
        Ctrl::MeteorRate => slider(cfg.meteor_rate, 0.5, 5.0, format!("{:.1}/s", cfg.meteor_rate)),
        Ctrl::MeteorSize => slider(cfg.meteor_size, 0.5, 3.0, format!("{:.1}x", cfg.meteor_size)),

        Ctrl::EjectTrigger => Widget::Action { verb: "Eject" },
        Ctrl::EjectSpeed => slider(cfg.eject_speed, 15.0, 70.0, format!("{:.0} m/s", cfg.eject_speed)),
        Ctrl::EjectSafe => Widget::Switch { on: cfg.eject_safe },
        Ctrl::EjectExplode => Widget::Switch { on: cfg.eject_explode },

        Ctrl::LowGravToggle => Widget::Switch { on: cfg.low_grav_cars },
        Ctrl::LowGravShare => slider(cfg.low_grav_share as f32, 10.0, 75.0, format!("{}%", cfg.low_grav_share)),
        Ctrl::LowGravRadius => slider(cfg.low_grav_radius, 30.0, 150.0, format!("{:.0} m", cfg.low_grav_radius)),

        Ctrl::ChainToggle => Widget::Switch { on: cfg.chain_explosions },
        Ctrl::ChainRadius => slider(cfg.chain_radius, 5.0, 25.0, format!("{:.0} m", cfg.chain_radius)),
        Ctrl::ChainDelay => slider(cfg.chain_delay, 0.2, 2.0, format!("{:.1}s", cfg.chain_delay)),

        Ctrl::ZombieToggle => Widget::Switch { on: cfg.zombie_mode },
        Ctrl::ZombieShare => slider(cfg.zombie_share as f32, 10.0, 100.0, format!("{}%", cfg.zombie_share)),
        Ctrl::ZombieRadius => slider(cfg.zombie_radius, 20.0, 100.0, format!("{:.0} m", cfg.zombie_radius)),
        Ctrl::ZombieAttackPlayer => Widget::Switch { on: cfg.zombie_attack_player },

        Ctrl::StopAllToys => Widget::Action { verb: "Stop" },
        Ctrl::DeleteSpawned => Widget::Action { verb: "Delete" },
    };
    RowView::new(label, widget, true)
}

fn interact_ctrl(c: Ctrl, key: u32) -> Option<u64> {
    let mut eng = ENGINE.lock().unwrap();
    interact_ctrl_on(&mut eng, c, key)
}

fn interact_ctrl_on(eng: &mut Engine, c: Ctrl, key: u32) -> Option<u64> {
    let dir: i32 = match key {
        LEFT => -1,
        RIGHT => 1,
        ENTER => 0,
        _ => return None,
    };
    let toggle_key = matches!(key, ENTER | LEFT | RIGHT);
    let step_key = matches!(key, LEFT | RIGHT);
    let cfg = &mut eng.cfg;
    let flip = |b: &mut bool, name: &str| {
        *b = !*b;
        crate::log(format!("sandbox: {name} path=toggle on={}", *b));
    };

    match c {
        Ctrl::TornadoToggle if toggle_key => flip(&mut cfg.tornado, "tornado"),
        Ctrl::TornadoPlace if key == ENTER => {
            eng.queue_action(Action::TornadoPlace);
            crate::log("sandbox: tornado path=place_queue");
        }
        Ctrl::TornadoRadius if step_key => step_f(&mut cfg.tornado_radius, dir, 2.0, 10.0, 40.0),
        Ctrl::TornadoHeight if step_key => step_f(&mut cfg.tornado_height, dir, 5.0, 25.0, 80.0),
        Ctrl::TornadoSpin if step_key => step_f(&mut cfg.tornado_spin, dir, 3.0, 15.0, 45.0),
        Ctrl::TornadoMove if toggle_key => {
            cfg.tornado_move = cfg.tornado_move.step(if dir == 0 { 1 } else { dir });
        }
        Ctrl::TornadoFx if toggle_key => cfg.tornado_fx = !cfg.tornado_fx,

        Ctrl::BlackHoleToggle if toggle_key => flip(&mut cfg.black_hole, "black_hole"),
        Ctrl::BlackHolePlace if key == ENTER => {
            eng.queue_action(Action::BlackHolePlace);
            crate::log("sandbox: black_hole path=place_queue");
        }
        Ctrl::BlackHoleCollapse if key == ENTER => {
            eng.queue_action(Action::BlackHoleCollapse);
            crate::log("sandbox: black_hole path=collapse_queue");
        }
        Ctrl::BlackHoleRadius if step_key => step_f(&mut cfg.hole_radius, dir, 5.0, 15.0, 70.0),
        Ctrl::BlackHolePull if step_key => step_f(&mut cfg.hole_pull, dir, 3.0, 10.0, 40.0),
        Ctrl::BlackHoleFx if toggle_key => cfg.hole_fx = !cfg.hole_fx,

        Ctrl::ShockwaveTrigger if key == ENTER => {
            eng.queue_action(Action::Shockwave);
            crate::log("sandbox: shockwave path=queue");
        }
        Ctrl::ShockwaveRadius if step_key => step_f(&mut cfg.wave_radius, dir, 3.0, 5.0, 50.0),
        Ctrl::ShockwaveStrength if step_key => step_f(&mut cfg.wave_strength, dir, 5.0, 15.0, 120.0),
        Ctrl::ShockwaveTarget if toggle_key => {
            cfg.wave_filter = cfg.wave_filter.step(if dir == 0 { 1 } else { dir });
        }
        Ctrl::ShockwaveBlast if toggle_key => cfg.wave_blast = !cfg.wave_blast,

        Ctrl::FieldToggle if toggle_key => flip(&mut cfg.field, "force_field"),
        Ctrl::FieldRadius if step_key => step_f(&mut cfg.field_radius, dir, 1.0, 3.0, 25.0),
        Ctrl::FieldStrength if step_key => step_f(&mut cfg.field_strength, dir, 3.0, 5.0, 60.0),
        Ctrl::FieldTarget if toggle_key => {
            cfg.field_filter = cfg.field_filter.step(if dir == 0 { 1 } else { dir });
        }

        Ctrl::GravFlipToggle if toggle_key => flip(&mut cfg.grav_flip, "gravity_flip"),
        Ctrl::GravFlipDropAll if key == ENTER => {
            eng.queue_action(Action::GravityDropAll);
            crate::log("sandbox: gravity_flip path=drop_queue");
        }
        Ctrl::GravFlipRadius if step_key => step_f(&mut cfg.grav_radius, dir, 5.0, 10.0, 60.0),
        Ctrl::GravFlipCeiling if step_key => step_f(&mut cfg.grav_ceiling, dir, 5.0, 5.0, 50.0),
        Ctrl::GravFlipLift if step_key => step_f(&mut cfg.grav_lift, dir, 1.0, 3.0, 20.0),
        Ctrl::GravFlipTarget if toggle_key => {
            cfg.grav_filter = cfg.grav_filter.step(if dir == 0 { 1 } else { dir });
        }

        Ctrl::QuakeToggle if toggle_key => flip(&mut cfg.quake, "earthquake"),
        Ctrl::QuakeStrength if step_key => step_f(&mut cfg.quake_strength, dir, 1.0, 1.0, 10.0),
        Ctrl::QuakeRadius if step_key => step_f(&mut cfg.quake_radius, dir, 10.0, 20.0, 100.0),

        Ctrl::VehGunToggle if toggle_key => flip(&mut cfg.veh_gun, "vehicle_launcher"),
        Ctrl::VehLaunchNow if key == ENTER => {
            eng.queue_action(Action::VehicleLaunchNow);
            crate::log("sandbox: vehicle_launcher path=launch_queue");
        }
        Ctrl::VehClass if toggle_key => {
            step_idx(&mut cfg.veh_class, if dir == 0 { 1 } else { dir }, catalog::VEHICLE_CLASSES.len());
        }
        Ctrl::VehSpeed if step_key => step_f(&mut cfg.veh_speed, dir, 10.0, 30.0, 200.0),
        Ctrl::VehCap if step_key => step_u8(&mut cfg.veh_cap, dir, 2, 4, MAX_LAUNCHED_CAP),

        Ctrl::FreezeGunToggle if toggle_key => {
            flip(&mut cfg.freeze_gun, "freeze_gun");
            if cfg.freeze_gun {
                cfg.grav_gun = false;
                cfg.ragdoll_gun = false;
            }
        }
        Ctrl::FreezeUnfreezeAll if key == ENTER => {
            eng.queue_action(Action::FreezeUnfreezeAll);
            crate::log("sandbox: freeze_gun path=unfreeze_queue");
        }

        Ctrl::GravGunToggle if toggle_key => {
            flip(&mut cfg.grav_gun, "gravity_gun");
            if cfg.grav_gun {
                cfg.freeze_gun = false;
                cfg.ragdoll_gun = false;
            }
        }
        Ctrl::GravGunLift if step_key => step_f(&mut cfg.grav_gun_lift, dir, 1.0, 2.0, 15.0),
        Ctrl::GravGunTime if step_key => step_f(&mut cfg.grav_gun_time, dir, 1.0, 2.0, 15.0),

        Ctrl::RagdollGunToggle if toggle_key => {
            flip(&mut cfg.ragdoll_gun, "ragdoll_gun");
            if cfg.ragdoll_gun {
                cfg.freeze_gun = false;
                cfg.grav_gun = false;
            }
        }
        Ctrl::RagdollSpeed if step_key => step_f(&mut cfg.ragdoll_speed, dir, 2.0, 4.0, 30.0),
        Ctrl::RagdollDown if step_key => step_f(&mut cfg.ragdoll_down, dir, 1.0, 1.0, 8.0),
        Ctrl::RagdollKeepAlive if toggle_key => cfg.ragdoll_keep_alive = !cfg.ragdoll_keep_alive,

        Ctrl::MoneyGunToggle if toggle_key => flip(&mut cfg.money_gun, "money_gun"),
        Ctrl::MoneyStyle if toggle_key => {
            step_idx(&mut cfg.money_style, if dir == 0 { 1 } else { dir }, catalog::CASH_STYLES.len());
        }
        Ctrl::MoneyPerShot if step_key => step_u8(&mut cfg.money_per_shot, dir, 1, 1, 5),
        Ctrl::MoneyCap if step_key => step_u8(&mut cfg.money_cap, dir, 2, 6, MAX_CASH_CAP),

        Ctrl::TkGrabOrThrow if key == ENTER => {
            eng.queue_action(Action::TelekinesisGrabOrThrow);
            crate::log("sandbox: telekinesis path=grab_throw_queue");
        }
        Ctrl::TkDrop if key == ENTER => {
            eng.queue_action(Action::TelekinesisDrop);
            crate::log("sandbox: telekinesis path=drop_queue");
        }
        Ctrl::TkDistance if step_key => step_f(&mut cfg.tk_distance, dir, 1.0, 4.0, 25.0),
        Ctrl::TkThrowSpeed if step_key => step_f(&mut cfg.tk_throw, dir, 10.0, 20.0, 120.0),

        Ctrl::SuperPunchToggle if toggle_key => flip(&mut cfg.super_punch, "super_punch"),
        Ctrl::PunchSpeed if step_key => step_f(&mut cfg.punch_speed, dir, 5.0, 15.0, 80.0),
        Ctrl::PunchWave if toggle_key => cfg.punch_wave = !cfg.punch_wave,

        Ctrl::GroundSlamTrigger if key == ENTER => {
            eng.queue_action(Action::GroundSlam);
            crate::log("sandbox: ground_slam path=queue");
        }
        Ctrl::SlamSpeed if step_key => step_f(&mut cfg.slam_speed, dir, 5.0, 20.0, 80.0),
        Ctrl::SlamRadius if step_key => step_f(&mut cfg.slam_radius, dir, 2.0, 6.0, 30.0),
        Ctrl::SlamStrength if step_key => step_f(&mut cfg.slam_strength, dir, 10.0, 20.0, 100.0),
        Ctrl::SlamBlast if toggle_key => cfg.slam_blast = !cfg.slam_blast,

        Ctrl::DashTrigger if key == ENTER => {
            eng.queue_action(Action::Dash);
            crate::log("sandbox: dash path=queue");
        }
        Ctrl::DashDistance if step_key => step_f(&mut cfg.dash_distance, dir, 2.0, 5.0, 35.0),

        Ctrl::IgnitionToggle if toggle_key => flip(&mut cfg.ignition_touch, "ignition_touch"),
        Ctrl::IgniteRange if step_key => step_f(&mut cfg.ignite_range, dir, 0.2, 1.0, 4.0),
        Ctrl::IgniteDuration if step_key => step_f(&mut cfg.ignite_duration, dir, 1.0, 2.0, 12.0),
        Ctrl::IgniteFireproof if toggle_key => cfg.ignite_fireproof = !cfg.ignite_fireproof,

        Ctrl::FireTrailToggle if toggle_key => flip(&mut cfg.fire_trail, "fire_trail"),
        Ctrl::FireSpacing if step_key => step_f(&mut cfg.fire_spacing, dir, 0.5, 1.5, 6.0),
        Ctrl::FireDuration if step_key => step_f(&mut cfg.fire_duration, dir, 1.0, 2.0, 15.0),
        Ctrl::FireMax if step_key => step_u8(&mut cfg.fire_max, dir, 2, 5, 30),

        Ctrl::CarRainToggle if toggle_key => flip(&mut cfg.car_rain, "car_rain"),
        Ctrl::CarRainClass if toggle_key => {
            step_idx(&mut cfg.car_rain_class, if dir == 0 { 1 } else { dir }, catalog::VEHICLE_CLASSES.len());
        }
        Ctrl::CarRainRadius if step_key => step_f(&mut cfg.car_rain_radius, dir, 5.0, 15.0, 100.0),
        Ctrl::CarRainHeight if step_key => step_f(&mut cfg.car_rain_height, dir, 5.0, 20.0, 80.0),
        Ctrl::CarRainRate if step_key => step_f(&mut cfg.car_rain_rate, dir, 0.5, 0.5, 4.0),
        Ctrl::CarRainCap if step_key => step_u8(&mut cfg.car_rain_cap, dir, 2, 4, MAX_CAR_RAIN_CAP),

        Ctrl::PedRainToggle if toggle_key => flip(&mut cfg.ped_rain, "ped_rain"),
        Ctrl::PedRainKind if toggle_key => {
            step_idx(&mut cfg.ped_rain_kind, if dir == 0 { 1 } else { dir }, catalog::PED_RAIN_KINDS.len());
        }
        Ctrl::PedRainRadius if step_key => step_f(&mut cfg.ped_rain_radius, dir, 5.0, 15.0, 100.0),
        Ctrl::PedRainHeight if step_key => step_f(&mut cfg.ped_rain_height, dir, 5.0, 20.0, 80.0),
        Ctrl::PedRainRate if step_key => step_f(&mut cfg.ped_rain_rate, dir, 0.5, 0.5, 4.0),
        Ctrl::PedRainCap if step_key => step_u8(&mut cfg.ped_rain_cap, dir, 2, 4, MAX_PED_RAIN_CAP),

        Ctrl::MeteorToggle if toggle_key => flip(&mut cfg.meteor, "meteor_shower"),
        Ctrl::MeteorRadius if step_key => step_f(&mut cfg.meteor_radius, dir, 5.0, 20.0, 100.0),
        Ctrl::MeteorSafe if step_key => step_f(&mut cfg.meteor_safe, dir, 2.0, 8.0, 30.0),
        Ctrl::MeteorRate if step_key => step_f(&mut cfg.meteor_rate, dir, 0.5, 0.5, 5.0),
        Ctrl::MeteorSize if step_key => step_f(&mut cfg.meteor_size, dir, 0.5, 0.5, 3.0),

        Ctrl::EjectTrigger if key == ENTER => {
            eng.queue_action(Action::EjectorSeat);
            crate::log("sandbox: ejector_seat path=queue");
        }
        Ctrl::EjectSpeed if step_key => step_f(&mut cfg.eject_speed, dir, 5.0, 15.0, 70.0),
        Ctrl::EjectSafe if toggle_key => cfg.eject_safe = !cfg.eject_safe,
        Ctrl::EjectExplode if toggle_key => cfg.eject_explode = !cfg.eject_explode,

        Ctrl::LowGravToggle if toggle_key => cfg.low_grav_cars = !cfg.low_grav_cars,
        Ctrl::LowGravShare if step_key => step_u8(&mut cfg.low_grav_share, dir, 5, 10, 75),
        Ctrl::LowGravRadius if step_key => step_f(&mut cfg.low_grav_radius, dir, 10.0, 30.0, 150.0),

        Ctrl::ChainToggle if toggle_key => flip(&mut cfg.chain_explosions, "chain_explosions"),
        Ctrl::ChainRadius if step_key => step_f(&mut cfg.chain_radius, dir, 2.0, 5.0, 25.0),
        Ctrl::ChainDelay if step_key => step_f(&mut cfg.chain_delay, dir, 0.1, 0.2, 2.0),

        Ctrl::ZombieToggle if toggle_key => flip(&mut cfg.zombie_mode, "zombie_mode"),
        Ctrl::ZombieShare if step_key => step_u8(&mut cfg.zombie_share, dir, 10, 10, 100),
        Ctrl::ZombieRadius if step_key => step_f(&mut cfg.zombie_radius, dir, 10.0, 20.0, 100.0),
        Ctrl::ZombieAttackPlayer if toggle_key => {
            cfg.zombie_attack_player = !cfg.zombie_attack_player
        }

        Ctrl::StopAllToys if key == ENTER => {
            eng.request_stop_all("user_cleanup");
            crate::log("sandbox: stop_all reason=user_cleanup path=queue");
        }
        Ctrl::DeleteSpawned if key == ENTER => {
            eng.queue_action(Action::DeleteSpawned);
            crate::log("sandbox: cleanup_spawned path=queue");
        }
        _ => return None,
    }
    Some(eng.bump_rev())
}

fn interact_bound_ctrl_on(
    eng: &mut Engine,
    m: &mut Menu,
    c: Ctrl,
    key: u32,
    source: &'static str,
) -> Option<u64> {
    let q_before = eng.queue_len();
    let rev = interact_ctrl_on(eng, c, key);
    let result = if let Some(r) = rev {
        m.tabs.sandbox.rev = r;
        if matches!(c, Ctrl::StopAllToys) {
            "queued".to_string()
        } else if is_action_ctrl(c) {
            if eng.queue_len() > q_before {
                "queued".to_string()
            } else {
                "queue_full".to_string()
            }
        } else {
            match view_ctrl(c, eng).widget {
                Widget::Switch { on } => if on { "on" } else { "off" }.to_string(),
                Widget::Choice { text } => format!("choice:{text}"),
                _ => "ok".to_string(),
            }
        }
    } else {
        "ignored".to_string()
    };
    if (c != Ctrl::LowGravToggle || rev.is_none()) && eng.can_log_bind(c as usize, Instant::now()) {
        crate::log(format!(
            "sandbox: bind action={c:?} source={source} result={result}"
        ));
    }
    rev
}

fn press_on(eng: &mut Engine, m: &mut Menu, tab: usize, page: usize, key: u32) {
    match item_at(page, m.row) {
        Some(L(target)) => {
            if key == ENTER {
                m.nav.push((m.page, m.row));
                m.page = tabs::global_page(tab, target);
                m.row = 0;
                m.top = 0;
            }
        }
        Some(R(c)) => {
            if let Some(rev) = interact_ctrl_on(eng, c, key) {
                m.tabs.sandbox.rev = rev;
            }
        }
        _ => {}
    }
}

fn reset_defaults_on(eng: &mut Engine, m: &mut Menu) {
    eng.request_stop_all("reset_all");
    eng.cfg = Config::default();
    m.tabs.sandbox.rev = eng.rev;
    crate::log("sandbox: reset_defaults path=stop_all reason=reset_all ok=true");
}

impl Tab for Sandbox {
    fn id(&self) -> &'static str {
        "sandbox"
    }

    fn pages(&self) -> &'static [PageDef] {
        PAGES
    }

    /// Keep the legacy page names for `section:` favorite tokens across the rename.
    fn page_key_name(&self, local: usize) -> &'static str {
        match local {
            P_ROOT => "Extras",
            P_ON_FOOT => "Powers",
            P_SPECIAL_WEAPONS => "Gun Toys",
            P_DRIVING => "Vehicles",
            P_WORLD_EVENTS => "Forces",
            P_MAYHEM => "Rain",
            P_RESET => "Cleanup",
            _ => PAGES[local].name,
        }
    }

    fn decode_section_key(&self, key: &str) -> Option<usize> {
        let hash = key.strip_prefix("sandbox.")?;
        LEGACY_PAGE_KEYS.iter().find_map(|&(name, page)| {
            (format!("{:016x}", legacy_fingerprint(name)) == hash).then_some(page)
        })
    }

    fn encode_page(&self, local: usize) -> Option<&'static str> {
        Some(match local {
            P_ROOT => "ExtrasRoot",
            P_ON_FOOT => "ExtrasOnFoot",
            P_SPECIAL_WEAPONS => "ExtrasSpecialWeapons",
            P_DRIVING => "ExtrasDriving",
            P_WORLD_EVENTS => "ExtrasWorldEvents",
            P_MAYHEM => "ExtrasMayhem",
            P_RESET => "ExtrasReset",
            _ => return None,
        })
    }

    fn decode_page(&self, token: &str) -> Option<DecodedFav> {
        Some(DecodedFav::Page(match token {
            "ExtrasRoot" => P_ROOT,
            "ExtrasOnFoot" => P_ON_FOOT,
            "ExtrasSpecialWeapons" => P_SPECIAL_WEAPONS,
            "ExtrasDriving" => P_DRIVING,
            "ExtrasWorldEvents" => P_WORLD_EVENTS,
            "ExtrasMayhem" => P_MAYHEM,
            "ExtrasReset" => P_RESET,
            _ => return None,
        }))
    }

    fn home(&self) -> Option<HomeEntry> {
        Some(HomeEntry {
            label: "Extras",
            target_page: P_ROOT,
            style: HomeStyle::NoStarLink,
            favoritable: false,
        })
    }

    fn favoritable(&self, _: &Menu, page: usize, row: usize) -> bool {
        matches!(item_at(page, row), Some(R(_)))
    }

    fn fav_target(&self, _: &Menu, page: usize, row: usize) -> Option<Fav> {
        match item_at(page, row) {
            Some(R(c)) => Some(Fav::Row(tabs::ROW_BASE_SANDBOX + c as usize)),
            _ => None,
        }
    }

    fn favorite_row_ids(&self) -> Vec<usize> {
        (tabs::ROW_BASE_SANDBOX..tabs::ROW_BASE_SANDBOX + ROW_COUNT).collect()
    }

    fn count(&self, _: &Menu, page: usize) -> usize {
        selectable(page).count()
    }

    fn entries(&self, _: &Menu, page: usize) -> Vec<Entry> {
        let mut out = Vec::new();
        let mut row = 0usize;
        for &item in page_items(page) {
            match item {
                H(text) => out.push(Entry::Header(text)),
                L(_) | R(_) => {
                    out.push(Entry::Row(row));
                    row += 1;
                }
            }
        }
        out
    }

    fn parent(&self, _: &Menu, page: usize) -> Parent {
        if page == P_ROOT {
            return Parent::Home;
        }
        for p in 0..P_TORNADO {
            if let Some(row) = selectable(p).position(|it| matches!(it, L(target) if target == page))
            {
                return Parent::Local { page: p, row };
            }
        }
        Parent::Local {
            page: P_ROOT,
            row: 0,
        }
    }

    fn index(&self, _: &Menu, page: usize, row: usize) -> usize {
        match item_at(page, row) {
            Some(R(c)) => tabs::ROW_BASE_SANDBOX + c as usize,
            _ => 0,
        }
    }

    fn owns_row(&self, row_id: usize) -> bool {
        ctrl_from_id(row_id).is_some()
    }

    fn row_label(&self, row_id: usize) -> Option<&'static str> {
        ctrl_from_id(row_id).map(ctrl_label)
    }

    fn is_action(&self, _: &Menu, row_id: usize) -> bool {
        ctrl_from_id(row_id).is_some_and(is_action_ctrl)
    }

    fn row_view_by_id(&self, _: &Menu, row_id: usize) -> Option<RowView> {
        let c = ctrl_from_id(row_id)?;
        let eng = ENGINE.lock().unwrap();
        Some(view_ctrl(c, &eng))
    }

    fn row_view(&self, _: &Menu, page: usize, row: usize) -> RowView {
        match item_at(page, row) {
            Some(L(target)) => RowView::new(PAGES[target].name, Widget::LinkNoStar, true),
            Some(R(c)) => {
                let eng = ENGINE.lock().unwrap();
                view_ctrl(c, &eng)
            }
            _ => RowView::new("", Widget::Plain, false),
        }
    }

    fn interact_row(&self, m: &mut Menu, row_id: usize, key: u32) {
        if let Some(c) = ctrl_from_id(row_id)
            && let Some(rev) = interact_ctrl(c, key)
        {
            m.tabs.sandbox.rev = rev;
        }
    }

    fn interact_bound_row(&self, m: &mut Menu, row_id: usize, key: u32, source: &'static str) {
        if let Some(c) = ctrl_from_id(row_id) {
            let mut eng = ENGINE.lock().unwrap();
            interact_bound_ctrl_on(&mut eng, m, c, key, source);
        }
    }

    fn press(&self, m: &mut Menu, tab: usize, page: usize, key: u32) {
        let mut eng = ENGINE.lock().unwrap();
        press_on(&mut eng, m, tab, page, key);
    }

    fn encode_row(&self, row_id: usize) -> Option<String> {
        Some(format!("row:Sandbox.{:?}", ctrl_from_id(row_id)?))
    }

    fn decode_row(&self, owner: &str, key: &str) -> Option<usize> {
        if owner != "Sandbox" {
            return None;
        }
        ALL_CTRLS
            .iter()
            .position(|c| format!("{c:?}") == key)
            .map(|i| tabs::ROW_BASE_SANDBOX + i)
    }

    fn changed(&self, a: &Menu, b: &Menu) -> bool {
        a.tabs.sandbox != b.tabs.sandbox
    }

    fn poll_session(&self, m: &mut Menu) {
        if let Ok(eng) = ENGINE.try_lock() {
            m.tabs.sandbox.rev = eng.rev;
        }
    }

    fn reset_defaults(&self, m: &mut Menu) {
        if let Ok(mut eng) = ENGINE.lock() {
            reset_defaults_on(&mut eng, m);
        }
    }

    fn init_fiber(&self, vh: HMODULE, _: usize, _: usize) {
        natives::init(vh);
    }

    fn tick(&self, _: usize) {
        let Ok(mut eng) = ENGINE.try_lock() else {
            return;
        };
        eng.tick();
    }

    fn needs_fiber(&self, m: &Menu) -> bool {
        if ENGINE.lock().is_ok_and(|e| e.needs_fiber()) {
            return true;
        }
        m.binds
            .rows
            .iter()
            .any(|b| matches!(b.target, Fav::Row(id) if self.owns_row(id)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn menu_layout_ids_ascending_page_sizes_and_all_24_toys_reachable() {
        let m = Menu::fake();

        // 1. Control IDs are strictly ascending and cover 0..ROW_COUNT.
        for (idx, &ctrl) in ALL_CTRLS.iter().enumerate() {
            assert_eq!(ctrl as usize, idx, "Ctrl enum order mismatch at {idx}");
            let global = tabs::ROW_BASE_SANDBOX + idx;
            assert!(TAB.owns_row(global));
            assert!(TAB.row_label(global).is_some());
        }
        assert!(!TAB.owns_row(tabs::ROW_BASE_SANDBOX + ROW_COUNT));

        // 2. Every page has 1..=8 total entries (headers + rows).
        for p in 0..PAGE_COUNT {
            let entries = TAB.entries(&m, p);
            assert!(
                (1..=8).contains(&entries.len()),
                "page {} ({}) has {} entries (limit 8)",
                p,
                PAGES[p].name,
                entries.len()
            );
        }

        // 3. Root page has 6 subcategories in the approved order with Reset last.
        assert_eq!(TAB.count(&m, P_ROOT), 6);
        assert_eq!(item_at(P_ROOT, 5).map(|i| matches!(i, L(P_RESET))), Some(true));

        // 4. Every page 1..PAGE_COUNT is reachable from root and parent links match.
        let mut visited = HashSet::new();
        let mut stack = vec![P_ROOT];
        let mut toy_pages = 0usize;
        while let Some(p) = stack.pop() {
            assert!(visited.insert(p), "cycle at page {p}");
            for (row, it) in selectable(p).enumerate() {
                if let L(child) = it {
                    assert_eq!(
                        TAB.parent(&m, child),
                        Parent::Local { page: p, row },
                        "parent mismatch for {}",
                        PAGES[child].name
                    );
                    if child >= P_TORNADO {
                        toy_pages += 1;
                    }
                    stack.push(child);
                }
            }
        }
        assert_eq!(visited.len(), PAGE_COUNT, "unreachable sandbox pages");
        assert_eq!(toy_pages, 24, "expected all 24 toy subpages reachable");
    }

    #[test]
    fn gun_toggles_are_mutually_exclusive_and_reset_clears_all() {
        let mut eng = Engine::new();
        let mut m = Menu::fake();
        interact_ctrl_on(&mut eng, Ctrl::FreezeGunToggle, ENTER);
        assert!(eng.cfg.freeze_gun);
        interact_ctrl_on(&mut eng, Ctrl::GravGunToggle, ENTER);
        assert!(!eng.cfg.freeze_gun);
        assert!(eng.cfg.grav_gun);
        interact_ctrl_on(&mut eng, Ctrl::RagdollGunToggle, ENTER);
        assert!(!eng.cfg.grav_gun);
        assert!(eng.cfg.ragdoll_gun);
        reset_defaults_on(&mut eng, &mut m);
        assert!(!eng.cfg.any_toggle_active());
    }

    #[test]
    fn sandbox_never_saves_to_ini() {
        let m = Menu::fake();
        let mut out = String::new();
        TAB.save(&m, &mut out);
        assert!(out.is_empty());
        assert!(!TAB.dirty(&m));
    }

    #[test]
    fn menu_close_does_not_stop_active_toys_and_toggle_repaints_immediately() {
        let mut eng = Engine::new();
        let mut m = Menu::fake();
        reset_defaults_on(&mut eng, &mut m);
        let before = m.clone();

        // Toggling Vehicle Launcher via press_on immediately mutates Menu state (no 3s repaint delay).
        let tab_idx = tabs::TABS.iter().position(|t| t.id() == "sandbox").unwrap();
        m.row = 0;
        press_on(&mut eng, &mut m, tab_idx, P_VEH_LAUNCHER, ENTER);
        assert!(before != m, "Menu state must change immediately on toggle for instant repaint");
        assert!(eng.cfg.veh_gun);
        assert!(eng.needs_fiber());
        assert!(matches!(
            view_ctrl(Ctrl::VehGunToggle, &eng).widget,
            Widget::Switch { on: true }
        ));

        // Closing the menu overlay / ending menu UI session MUST NOT touch ENGINE or call stop_all.
        {
            let _guard = ENGINE.lock().unwrap();
            TAB.on_overlay_closed();
            TAB.on_session_end();
        }
        assert!(
            eng.cfg.veh_gun,
            "closing the menu must never stop active Sandbox toys"
        );
        assert!(eng.needs_fiber());

        // Explicit Stop All Toys or Reset Defaults stops everything.
        reset_defaults_on(&mut eng, &mut m);
        assert!(!eng.cfg.any_toggle_active());
    }

    #[test]
    fn every_sandbox_action_and_toggle_is_bindable_and_sliders_are_not() {
        let tab_idx = tabs::TABS.iter().position(|t| t.id() == "sandbox").unwrap();
        let mut m = Menu::fake();
        let mut seen_tokens = HashSet::new();
        let mut seen_ctrls = HashSet::new();
        let mut actions = 0usize;
        let mut switches = 0usize;
        let mut choices = 0usize;
        let mut sliders = 0usize;

        for local in 0..PAGE_COUNT {
            m.page = tabs::global_page(tab_idx, local);
            for row in 0..TAB.count(&m, local) {
                m.row = row;
                let view = m.row_view(row);
                match item_at(local, row) {
                    Some(L(_)) => {
                        assert!(m.bind_target().is_none(), "link row should not be bindable");
                    }
                    Some(R(ctrl)) => {
                        let id = tabs::ROW_BASE_SANDBOX + ctrl as usize;
                        assert!(seen_ctrls.insert(ctrl as usize), "duplicate ctrl {ctrl:?}");
                        let fav = Fav::Row(id);
                        let token = fav.encode().expect("every Sandbox row must encode");
                        assert_eq!(token, format!("row:Sandbox.{ctrl:?}"));
                        assert!(seen_tokens.insert(token.clone()), "duplicate token {token}");
                        assert_eq!(Fav::decode(&token), Some(fav));

                        match view.widget {
                            Widget::Action { .. } => {
                                actions += 1;
                                assert_eq!(
                                    m.bind_target(),
                                    Some(fav),
                                    "action {ctrl:?} must be bindable"
                                );
                            }
                            Widget::Switch { .. } => {
                                switches += 1;
                                assert_eq!(
                                    m.bind_target(),
                                    Some(fav),
                                    "switch {ctrl:?} must be bindable"
                                );
                            }
                            Widget::Choice { .. } => {
                                choices += 1;
                                assert_eq!(
                                    m.bind_target(),
                                    Some(fav),
                                    "choice {ctrl:?} must be bindable"
                                );
                            }
                            Widget::Slider { .. } => {
                                sliders += 1;
                                assert!(
                                    m.bind_target().is_none(),
                                    "slider {ctrl:?} must not be bindable"
                                );
                            }
                            other => panic!("unexpected widget {other:?} for {ctrl:?}"),
                        }
                    }
                    _ => panic!("unexpected item at page {local} row {row}"),
                }
            }
        }

        assert_eq!(seen_ctrls.len(), ROW_COUNT, "every Ctrl must appear on a page");
        assert_eq!(actions, 14, "expected all 14 Sandbox action triggers");
        assert!(switches >= 17, "expected at least all 17 toy toggles");
        assert!(choices > 0 && sliders > 0);

        // Footer shows SET KEYBIND on Ground Slam trigger and hides it on Fall Speed slider.
        m.page = tabs::global_page(tab_idx, P_GROUND_SLAM);
        m.row = 0;
        let layers = crate::ui::scene(&m, "F2");
        assert!(layers[0].shapes.iter().any(
            |s| matches!(s, crate::ui::Shape::Text(t, ..) if t == "SET KEYBIND")
        ));
        m.row = 1; // Fall Speed slider
        let layers = crate::ui::scene(&m, "F2");
        assert!(!layers[0].shapes.iter().any(
            |s| matches!(s, crate::ui::Shape::Text(t, ..) if t == "SET KEYBIND")
        ));
    }

    #[test]
    fn sandbox_binds_persist_in_ini_and_reset_all_clears_them() {
        use crate::core::binds::{Combo, Edges};
        use crate::input_block::XInputGamepad;
        use crate::keys::BIND;
        use crate::pad::{BTN_LB, BTN_X};

        let tab_idx = tabs::TABS.iter().position(|t| t.id() == "sandbox").unwrap();
        let mut m = Menu::fake();

        // Bind Trigger Ground Slam to keyboard G (vk 71).
        m.page = tabs::global_page(tab_idx, P_GROUND_SLAM);
        m.row = 0;
        m.press(BIND);
        assert!(m.binds.capture.is_some());
        m.press(71);
        assert!(m.binds.capture.is_none());

        // Bind Trigger Dash to controller LB+X.
        m.page = tabs::global_page(tab_idx, P_DASH);
        m.row = 0;
        m.using_pad = true;
        m.press(BIND);
        let mut edges = Edges::default();
        edges.pad(
            &mut m,
            XInputGamepad {
                buttons: BTN_LB | BTN_X,
                ..Default::default()
            },
            true,
            true,
        );
        assert!(m.binds.capture.is_none());

        // Bind Earthquake toggle to keyboard H (vk 72).
        m.using_pad = false;
        m.page = tabs::global_page(tab_idx, P_EARTHQUAKE);
        m.row = 0;
        m.press(BIND);
        m.press(72);

        // Save via Settings (same path as all other tabs' keybinds); Sandbox tab itself saves nothing.
        let mut ini = String::new();
        TAB.save(&m, &mut ini);
        assert!(ini.is_empty());
        assert!(crate::tabs::settings::TAB.dirty(&m));
        crate::tabs::settings::TAB.save(&m, &mut ini);
        assert!(ini.contains("row:Sandbox.GroundSlamTrigger = key:G"), "{ini}");
        assert!(ini.contains("row:Sandbox.DashTrigger = pad:LB+X"), "{ini}");
        assert!(ini.contains("row:Sandbox.QuakeToggle = key:H"), "{ini}");

        // Reload into a fresh Menu and verify tokens, paths, and needs_fiber().
        let entries: Vec<(String, String)> = ini
            .lines()
            .filter_map(|l| l.split_once('='))
            .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
            .collect();
        let mut loaded = Menu::fake();
        loaded.load_binds(entries);
        assert_eq!(loaded.binds.rows.len(), 3);
        let slam = loaded
            .binds
            .get(Fav::Row(tabs::ROW_BASE_SANDBOX + Ctrl::GroundSlamTrigger as usize))
            .unwrap();
        assert_eq!(slam.key, Some(71));
        assert_eq!(slam.path, "Extras / On Foot / Ground Slam / Trigger Ground Slam");
        let dash = loaded
            .binds
            .get(Fav::Row(tabs::ROW_BASE_SANDBOX + Ctrl::DashTrigger as usize))
            .unwrap();
        assert_eq!(dash.pad, Some(Combo::parse("LB+X").unwrap()));
        assert_eq!(dash.path, "Extras / On Foot / Dash / Trigger Dash");
        let quake = loaded
            .binds
            .get(Fav::Row(tabs::ROW_BASE_SANDBOX + Ctrl::QuakeToggle as usize))
            .unwrap();
        assert_eq!(quake.key, Some(72));
        assert_eq!(quake.path, "Extras / World Events / Earthquake / Earthquake");

        // Having any Sandbox bind loaded causes Sandbox::needs_fiber() to start the fiber before menu open.
        assert!(TAB.needs_fiber(&loaded));

        // Reset All clears Sandbox binds just like other tabs' binds.
        assert!(crate::tabs::settings::reset_everything(&mut loaded, None));
        assert!(loaded.binds.rows.is_empty());
    }

    #[test]
    fn old_sandbox_bind_tokens_still_decode_after_extras_rename() {
        for ctrl in [Ctrl::CarRainToggle, Ctrl::GroundSlamTrigger, Ctrl::QuakeToggle] {
            let token = format!("row:Sandbox.{ctrl:?}");
            let fav = Fav::decode(&token).unwrap_or_else(|| panic!("old token {token} must decode"));
            assert_eq!(fav, Fav::Row(tabs::ROW_BASE_SANDBOX + ctrl as usize));
            assert_eq!(fav.encode().as_deref(), Some(token.as_str()));
        }
        assert_eq!(TAB.home().unwrap().label, "Extras");
        assert_eq!(PAGES[P_ROOT].name, "Extras");
    }

    #[test]
    fn approved_extras_subcategories_and_item_order() {
        let m = Menu::fake();
        let names = |page: usize| -> Vec<&'static str> {
            (0..TAB.count(&m, page))
                .map(|row| match item_at(page, row) {
                    Some(L(target)) => PAGES[target].name,
                    Some(R(c)) => ctrl_label(c),
                    _ => panic!("missing row {row} on page {page}"),
                })
                .collect()
        };
        assert_eq!(
            names(P_ROOT),
            ["On Foot", "Special Weapons", "Driving", "World Events", "Mayhem", "Reset"]
        );
        assert_eq!(
            names(P_ON_FOOT),
            ["Ground Slam", "Dash", "Super Punch", "Ignition Touch", "Fire Trail", "Telekinesis"]
        );
        assert_eq!(
            names(P_SPECIAL_WEAPONS),
            ["Vehicle Launcher", "Freeze Gun", "Gravity Gun", "Ragdoll Gun", "Money Gun"]
        );
        assert_eq!(names(P_DRIVING), ["Low-Gravity Cars", "Ejector Seat"]);
        assert_eq!(
            names(P_WORLD_EVENTS),
            ["Tornado", "Black Hole", "Earthquake", "Shockwave", "Force Field", "Gravity Flip"]
        );
        assert_eq!(
            names(P_MAYHEM),
            ["Car Rain", "Ped Rain", "Meteor Shower", "Chain Explosions", "Zombie Mode"]
        );
        assert_eq!(names(P_RESET), ["Stop All Toys", "Delete Everything Sandbox Spawned"]);
        // Title paths follow the new subcategory names.
        assert_eq!(PAGES[P_ON_FOOT].heading, "MODS / EXTRAS / ON FOOT");
        assert_eq!(PAGES[P_SPECIAL_WEAPONS].heading, "MODS / EXTRAS / SPECIAL WEAPONS");
        assert_eq!(PAGES[P_DRIVING].heading, "MODS / EXTRAS / DRIVING");
        assert_eq!(PAGES[P_WORLD_EVENTS].heading, "MODS / EXTRAS / WORLD EVENTS");
        assert_eq!(PAGES[P_MAYHEM].heading, "MODS / EXTRAS / MAYHEM");
        assert_eq!(PAGES[P_RESET].heading, "MODS / EXTRAS / RESET");
    }

    #[test]
    fn old_extras_page_favorites_migrate_to_regrouped_pages() {
        let tab_idx = tabs::TABS.iter().position(|t| t.id() == "sandbox").unwrap();
        let global = |local: usize| tabs::global_page(tab_idx, local);
        for (old_name, page) in [
            ("Extras", P_ROOT),
            ("Forces", P_WORLD_EVENTS),
            ("Gun Toys", P_SPECIAL_WEAPONS),
            ("Powers", P_ON_FOOT),
            ("Rain", P_MAYHEM),
            ("Vehicles", P_DRIVING),
            ("Chaos", P_MAYHEM),
            ("Cleanup", P_RESET),
        ] {
            let old = format!("section:sandbox.{:016x}", legacy_fingerprint(old_name));
            assert_eq!(
                Fav::decode(&old),
                Some(Fav::Page(global(page))),
                "old Extras page favorite {old_name} ({old})"
            );
        }
        // New page tokens round-trip, including the merged/renamed pages.
        for page in [P_ON_FOOT, P_SPECIAL_WEAPONS, P_DRIVING, P_WORLD_EVENTS, P_MAYHEM, P_RESET] {
            let fav = Fav::Page(global(page));
            let token = fav.encode().expect("extras page token");
            assert!(token.starts_with("page:Extras"), "{token}");
            assert_eq!(Fav::decode(&token), Some(fav));
        }
    }

    #[test]
    fn firing_sandbox_binds_runs_row_handler_and_never_auto_repeats() {
        use crate::core::binds::{Edges, Input};
        use crate::input_block::XInputGamepad;
        use crate::pad::{BTN_LB, BTN_X};
        use std::time::Duration;

        // 1. Isolated Engine parity check: bound trigger/toggle runs the exact row handler.
        let mut eng = Engine::new();
        let mut m = Menu::fake();
        let before = m.clone();
        assert!(interact_bound_ctrl_on(&mut eng, &mut m, Ctrl::GroundSlamTrigger, ENTER, "key").is_some());
        assert_eq!(eng.queue_len(), 1);
        assert!(matches!(eng.last_queued_action(), Some(Action::GroundSlam)));
        assert!(before != m, "bound fire must update Menu rev for immediate repaint");

        assert!(interact_bound_ctrl_on(&mut eng, &mut m, Ctrl::DashTrigger, ENTER, "pad").is_some());
        assert_eq!(eng.queue_len(), 2);
        assert!(matches!(eng.last_queued_action(), Some(Action::Dash)));

        assert!(!eng.cfg.quake);
        assert!(interact_bound_ctrl_on(&mut eng, &mut m, Ctrl::QuakeToggle, ENTER, "key").is_some());
        assert!(eng.cfg.quake);
        assert!(matches!(
            view_ctrl(Ctrl::QuakeToggle, &eng).widget,
            Widget::Switch { on: true }
        ));
        assert!(interact_bound_ctrl_on(&mut eng, &mut m, Ctrl::QuakeToggle, ENTER, "key").is_some());
        assert!(!eng.cfg.quake);

        // Rate-limiter allows first log, suppresses immediate duplicate, allows after 150 ms.
        let mut log_eng = Engine::new();
        let t0 = Instant::now();
        assert!(log_eng.can_log_bind(Ctrl::DashTrigger as usize, t0));
        assert!(!log_eng.can_log_bind(Ctrl::DashTrigger as usize, t0 + Duration::from_millis(40)));
        assert!(log_eng.can_log_bind(Ctrl::DashTrigger as usize, t0 + Duration::from_millis(160)));

        // 2. End-to-end closed-menu fire via Menu::fire & Edges::pad (no auto-repeat while held).
        let mut live_menu = Menu::fake();
        live_menu.load_binds(vec![
            ("row:Sandbox.GroundSlamTrigger".into(), "key:G".into()),
            ("row:Sandbox.DashTrigger".into(), "pad:LB+X".into()),
        ]);
        let rev0 = live_menu.tabs.sandbox.rev;
        let mut edges = Edges::default();
        assert!(edges.key(71, true));
        assert!(live_menu.fire(Input::Key(71), false));
        let rev1 = live_menu.tabs.sandbox.rev;
        assert!(rev1 > rev0, "closed-menu keyboard bind must invoke Sandbox handler");
        // Holding key produces no second rising edge.
        assert!(!edges.key(71, true));

        let pad_held = XInputGamepad {
            buttons: BTN_LB | BTN_X,
            ..Default::default()
        };
        assert!(edges.pad(&mut live_menu, pad_held, true, false));
        let rev2 = live_menu.tabs.sandbox.rev;
        assert!(rev2 > rev1, "closed-menu controller bind must invoke Sandbox handler");
        // Holding combo must not auto-repeat.
        assert!(!edges.pad(&mut live_menu, pad_held, true, false));
        assert_eq!(live_menu.tabs.sandbox.rev, rev2);
    }
}
