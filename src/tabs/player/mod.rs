//! Player tab: Home > Player and its five sub pages, plus the rows from the
//! Freecam / LongGunCarry / ClothingHider services exposed under Movement/Look/Wanted.
#![allow(dead_code)]
#![allow(dead_code)]

use crate::core::tab::{
    DecodedFav, Entry, HomeEntry, HomeStyle, PageDef, Parent, RowView, Shot, Tab, Widget,
};
pub mod clothing_data;
pub mod clothing_names;
pub mod story_outfit;
pub(super) mod model_catalog;
pub(crate) mod model_changer;
mod wardrobe;
mod crime;
mod protagonist;
mod criminal_profile;
mod relationship;
use crate::keys::{ENTER, RIGHT};
use crate::menu::{number, Fav, Menu, HOME_PAGE};
use crate::player as engine;
use std::path::Path;
use std::sync::Mutex;

// --- Local pages (namespaced to global ids by the registry) ---
const LOCAL_PLAYER: usize = 0;
const LOCAL_HEALTH: usize = 1;
const LOCAL_MOVEMENT: usize = 2;
const LOCAL_LOOK: usize = 3;
const LOCAL_WANTED: usize = 4;
const LOCAL_CASH: usize = 5;
const LOCAL_NOCLIP: usize = 6;
const LOCAL_FREECAM: usize = 7;
const LOCAL_BODY: usize = 8;
const LOCAL_CLOTHING: usize = 9;
const LOCAL_OUTFITS: usize = 10;
const LOCAL_FOOT: usize = 11;
const LOCAL_WATER: usize = 12;
const LOCAL_PHYSICS: usize = 13;
const LOCAL_FIRST_PERSON: usize = 14;
const LOCAL_PROTAGONIST: usize = 15;
const LOCAL_CRIMINAL_PROFILE: usize = 16;
const LOCAL_RELATIONSHIP: usize = 17;
// Body Shape / Physique pages appended after the original local pages so their
// tokens and global page ids stay stable; clothing pages follow them.
const LOCAL_PHYSIQUE: usize = 18;
const LOCAL_FINE_TUNE: usize = 19;
// Fixed placeholder slots: page IDs stay reserved so later page IDs/tokens
// (Advanced Body Shape, regions, clothing) remain stable, but these pages are
// unreachable (no links, zero rows, old tokens dropped).
const LOCAL_TRAINING_RANKS: usize = 20;
const LOCAL_ADVANCED_BODY: usize = 21;
const LOCAL_BODY_REGIONS: usize = 22;
const LOCAL_REGION_FINE_BASE: usize = 23;
const LOCAL_REGION_ADV_BASE: usize = 29;
const LOCAL_SIZE_STANCE: usize = 35;
const LOCAL_SOFT_BODY: usize = 36;
const LOCAL_RANDOMIZE_RESET: usize = 37;
const LOCAL_FACE_SHAPE: usize = 38;
const LOCAL_FACE_SECTION_BASE: usize = 39;
const LOCAL_CLOTHES_FIT: usize = 45;
// Fixed removed-page slot for the old Bounce page (keeps clothing IDs stable).
const LOCAL_BOUNCE: usize = 46;
const FIRST_CLOTHING: usize = 47;
use engine::hair;
pub(crate) const FIRST_MODEL: usize = FIRST_CLOTHING + clothing_data::PAGES.len();
pub const PAGE_COUNT: usize = FIRST_MODEL + model_changer::PAGE_COUNT;

pub const PLAYER_PAGE: usize = crate::tabs::PLAYER_BASE + LOCAL_PLAYER;
pub const HEALTH_PAGE: usize = crate::tabs::PLAYER_BASE + LOCAL_HEALTH;
pub const MOVEMENT_PAGE: usize = crate::tabs::PLAYER_BASE + LOCAL_MOVEMENT;
pub const LOOK_PAGE: usize = crate::tabs::PLAYER_BASE + LOCAL_LOOK;
pub const WANTED_PAGE: usize = crate::tabs::PLAYER_BASE + LOCAL_WANTED;
pub const CASH_PAGE: usize = crate::tabs::PLAYER_BASE + LOCAL_CASH;
pub const NOCLIP_PAGE: usize = crate::tabs::PLAYER_BASE + LOCAL_NOCLIP;
pub const FREECAM_PAGE: usize = crate::tabs::PLAYER_BASE + LOCAL_FREECAM;

pub const BODY_PAGE: usize = crate::tabs::PLAYER_BASE + LOCAL_BODY;
pub const CLOTHING_PAGE: usize = crate::tabs::PLAYER_BASE + LOCAL_CLOTHING;
pub const OUTFITS_PAGE: usize = crate::tabs::PLAYER_BASE + LOCAL_OUTFITS;
pub const FOOT_PAGE: usize = crate::tabs::PLAYER_BASE + LOCAL_FOOT;
pub const WATER_PAGE: usize = crate::tabs::PLAYER_BASE + LOCAL_WATER;
pub const PHYSICS_PAGE: usize = crate::tabs::PLAYER_BASE + LOCAL_PHYSICS;
pub const FIRST_PERSON_PAGE: usize = crate::tabs::PLAYER_BASE + LOCAL_FIRST_PERSON;
pub const PROTAGONIST_PAGE: usize = crate::tabs::PLAYER_BASE + LOCAL_PROTAGONIST;
pub const CRIMINAL_PROFILE_PAGE: usize = crate::tabs::PLAYER_BASE + LOCAL_CRIMINAL_PROFILE;
pub const RELATIONSHIP_PAGE: usize = crate::tabs::PLAYER_BASE + LOCAL_RELATIONSHIP;
pub const PHYSIQUE_PAGE: usize = crate::tabs::PLAYER_BASE + LOCAL_PHYSIQUE;
pub const FINE_TUNE_PAGE: usize = crate::tabs::PLAYER_BASE + LOCAL_FINE_TUNE;
pub const ADVANCED_BODY_PAGE: usize = crate::tabs::PLAYER_BASE + LOCAL_ADVANCED_BODY;
pub const BODY_REGIONS_PAGE: usize = crate::tabs::PLAYER_BASE + LOCAL_BODY_REGIONS;
pub const SIZE_STANCE_PAGE: usize = crate::tabs::PLAYER_BASE + LOCAL_SIZE_STANCE;
pub const SOFT_BODY_PAGE: usize = crate::tabs::PLAYER_BASE + LOCAL_SOFT_BODY;
pub const RANDOMIZE_RESET_PAGE: usize = crate::tabs::PLAYER_BASE + LOCAL_RANDOMIZE_RESET;
pub const FACE_SHAPE_PAGE: usize = crate::tabs::PLAYER_BASE + LOCAL_FACE_SHAPE;
pub const CLOTHES_FIT_PAGE: usize = crate::tabs::PLAYER_BASE + LOCAL_CLOTHES_FIT;
pub const MODEL_CHANGER_PAGE: usize = crate::tabs::PLAYER_BASE + FIRST_MODEL;

fn removed_page(local: usize) -> bool {
    matches!(local, LOCAL_TRAINING_RANKS | LOCAL_BOUNCE)
}

const LOOK_LINKS: &[(&str, usize)] = &[
    ("Body Shape", BODY_PAGE),
    ("Undress", CLOTHING_PAGE),
    ("Outfits", OUTFITS_PAGE),
    ("Model Changer", MODEL_CHANGER_PAGE),
];
const BODY_LINKS: &[(&str, usize)] = &[
    ("Physique", PHYSIQUE_PAGE),
    ("Size & Stance", SIZE_STANCE_PAGE),
    ("Soft Body & Effects", SOFT_BODY_PAGE),
];
const FINE_TUNE_LINKS: &[(&str, usize)] = &[
    ("Chest", crate::tabs::PLAYER_BASE + LOCAL_REGION_FINE_BASE),
    ("Belly & Waist", crate::tabs::PLAYER_BASE + LOCAL_REGION_FINE_BASE + 1),
    ("Hips & Butt", crate::tabs::PLAYER_BASE + LOCAL_REGION_FINE_BASE + 2),
    ("Legs", crate::tabs::PLAYER_BASE + LOCAL_REGION_FINE_BASE + 3),
    ("Arms & Shoulders", crate::tabs::PLAYER_BASE + LOCAL_REGION_FINE_BASE + 4),
    ("Back & Neck", crate::tabs::PLAYER_BASE + LOCAL_REGION_FINE_BASE + 5),
];
const BODY_REGION_LINKS: &[(&str, usize)] = &[
    ("Chest", crate::tabs::PLAYER_BASE + LOCAL_REGION_ADV_BASE),
    ("Belly & Waist", crate::tabs::PLAYER_BASE + LOCAL_REGION_ADV_BASE + 1),
    ("Hips & Butt", crate::tabs::PLAYER_BASE + LOCAL_REGION_ADV_BASE + 2),
    ("Legs", crate::tabs::PLAYER_BASE + LOCAL_REGION_ADV_BASE + 3),
    ("Arms & Shoulders", crate::tabs::PLAYER_BASE + LOCAL_REGION_ADV_BASE + 4),
    ("Back & Neck", crate::tabs::PLAYER_BASE + LOCAL_REGION_ADV_BASE + 5),
];
const FINE_TUNE_PAGE_TOKENS: [&str; crate::physique::REGION_COUNT] = [
    "FineTuneChest",
    "FineTuneBelly",
    "FineTuneHips",
    "FineTuneLegs",
    "FineTuneArms",
    "FineTuneBack",
];
const BODY_REGION_PAGE_TOKENS: [&str; crate::physique::REGION_COUNT] = [
    "BodyRegionChest",
    "BodyRegionBelly",
    "BodyRegionHips",
    "BodyRegionLegs",
    "BodyRegionArms",
    "BodyRegionBack",
];
const MOVEMENT_LINKS: &[(&str, usize)] = &[
    ("On Foot", FOOT_PAGE),
    ("Water", WATER_PAGE),
    ("Physics", PHYSICS_PAGE),
    ("NoClip", NOCLIP_PAGE),
    ("Freecam", FREECAM_PAGE),
];

mod hairstyles;

fn links(page: usize) -> Option<&'static [(&'static str, usize)]> {
    match page {
        LOCAL_PLAYER => Some(&SUBPAGES),
        LOCAL_LOOK => Some(LOOK_LINKS),
        LOCAL_MOVEMENT => Some(MOVEMENT_LINKS),
        LOCAL_BODY => Some(BODY_LINKS),
        LOCAL_FINE_TUNE => Some(FINE_TUNE_LINKS),
        LOCAL_BODY_REGIONS => Some(BODY_REGION_LINKS),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PageItem {
    Link(&'static str, usize),
    Row(usize),
}

const PHYSIQUE_ITEMS: &[PageItem] = &[
    PageItem::Row(STRENGTH),
    PageItem::Row(PHYSIQUE),
    PageItem::Row(PHYSIQUE_WEIGHT),
    PageItem::Link("Fine Tune", FINE_TUNE_PAGE),
    PageItem::Link("Advanced Body Shape", ADVANCED_BODY_PAGE),
    PageItem::Row(RESET_PHYSIQUE),
];
const ADVANCED_BODY_ITEMS: &[PageItem] = &[
    PageItem::Row(PHYSIQUE_WEIGHT),
    PageItem::Row(PHYSIQUE),
    PageItem::Row(BODY_SIZE),
    PageItem::Row(STAND_STRAIGHT),
    PageItem::Link("Body Regions", BODY_REGIONS_PAGE),
    PageItem::Link("Face Shape", FACE_SHAPE_PAGE),
    PageItem::Link("Clothes Fit", CLOTHES_FIT_PAGE),
    PageItem::Link("Randomize & Reset", RANDOMIZE_RESET_PAGE),
];
const FACE_SHAPE_ITEMS: &[PageItem] = &[
    PageItem::Link("Head", crate::tabs::PLAYER_BASE + LOCAL_FACE_SECTION_BASE),
    PageItem::Link("Jaw & Chin", crate::tabs::PLAYER_BASE + LOCAL_FACE_SECTION_BASE + 1),
    PageItem::Link("Cheeks", crate::tabs::PLAYER_BASE + LOCAL_FACE_SECTION_BASE + 2),
    PageItem::Link("Eyes", crate::tabs::PLAYER_BASE + LOCAL_FACE_SECTION_BASE + 3),
    PageItem::Link("Ears", crate::tabs::PLAYER_BASE + LOCAL_FACE_SECTION_BASE + 4),
    PageItem::Link("Teeth & Neck", crate::tabs::PLAYER_BASE + LOCAL_FACE_SECTION_BASE + 5),
    PageItem::Row(RANDOM_FACE),
    PageItem::Row(RESET_FACE),
];
const FACE_SECTION_PAGE_TOKENS: [&str; crate::body_pose::FACE_SECTION_NAMES.len()] = [
    "FaceHead",
    "FaceJawChin",
    "FaceCheeks",
    "FaceEyes",
    "FaceEars",
    "FaceTeethNeck",
];
const FACE_SECTION_LINKS: [(&str, usize); crate::body_pose::FACE_SECTION_NAMES.len()] = [
    ("Head", crate::tabs::PLAYER_BASE + LOCAL_FACE_SECTION_BASE),
    ("Jaw & Chin", crate::tabs::PLAYER_BASE + LOCAL_FACE_SECTION_BASE + 1),
    ("Cheeks", crate::tabs::PLAYER_BASE + LOCAL_FACE_SECTION_BASE + 2),
    ("Eyes", crate::tabs::PLAYER_BASE + LOCAL_FACE_SECTION_BASE + 3),
    ("Ears", crate::tabs::PLAYER_BASE + LOCAL_FACE_SECTION_BASE + 4),
    ("Teeth & Neck", crate::tabs::PLAYER_BASE + LOCAL_FACE_SECTION_BASE + 5),
];

fn page_items(page: usize) -> Option<&'static [PageItem]> {
    match page {
        LOCAL_PHYSIQUE => Some(PHYSIQUE_ITEMS),
        LOCAL_ADVANCED_BODY => Some(ADVANCED_BODY_ITEMS),
        LOCAL_FACE_SHAPE => Some(FACE_SHAPE_ITEMS),
        _ => None,
    }
}

pub const SUBPAGES: [(&str, usize); 9] = [
    ("Health", HEALTH_PAGE),
    ("Movement", MOVEMENT_PAGE),
    ("Look", LOOK_PAGE),
    ("Wanted", WANTED_PAGE),
    ("Cash", CASH_PAGE),
    ("First Person", FIRST_PERSON_PAGE),
    ("Protagonist", PROTAGONIST_PAGE),
    ("Criminal Profile", CRIMINAL_PROFILE_PAGE),
    ("Relationship", RELATIONSHIP_PAGE),
];

// --- Row ids in the Player tab value space (base 0 in the registry) ---
pub const LONG_GUNS_ROW: usize = 14;
pub const UNDRESS_ROW: usize = 15;
pub const NO_HAT_ROW: usize = 16;
pub const NO_GLASSES_ROW: usize = 17;
pub const INCLUDE_NPCS_ROW: usize = 62;
// Additional clothing category rows (new ids appended so old favourites/INI stay valid).
pub const HATS_ROW: usize = 63;
pub const GLASSES_ROW: usize = 64;
pub const GLOVES_ROW: usize = 65;
pub const BAGS_ROW: usize = 66;
pub const JEWELLERY_ROW: usize = 67;
pub const MASKS_ROW: usize = 68;
pub const SOCKS_ROW: usize = 69;
pub const HAIR_ROW: usize = 70;
// v16 additional clothing categories (appended after the last old row id).
pub const DRESSES_ROW: usize = 239;
pub const COVERALLS_ROW: usize = 240;
pub const SWIMSUITS_ROW: usize = 241;
pub const VESTS_ROW: usize = 242;
pub const BODY_ARMOR_ROW: usize = 243;
pub const HEADPHONES_ROW: usize = 244;
pub const PLAYER_INVINCIBLE: usize = 18;
pub const PLAYER_NO_POLICE: usize = 19;
pub const PLAYER_WANTED_LEVEL: usize = 20;
pub const PLAYER_RESTORE_VITALS: usize = 21;
pub const PROT_BULLETS: usize = 22;
pub const PROT_FIRE: usize = 23;
pub const PROT_EXPLOSIONS: usize = 24;
pub const PROT_FALLS: usize = 25;
pub const PROT_MELEE: usize = 26;
pub const KEEP_VITALS: usize = 27;
pub const RUN_SPEED: usize = 28;
pub const SUPER_JUMP: usize = 29;
pub const NEVER_RAGDOLL: usize = 30;
pub const UNLIMITED_STAMINA: usize = 31;
pub const FAST_SWIM: usize = 32;
pub const UNLIMITED_BREATH: usize = 33;
pub const NO_GRAVITY: usize = 34;
pub const NO_COLLISION: usize = 35;
pub const LAUNCH_UP: usize = 36;
pub const FREEZE_SELF: usize = 37;
pub const NOCLIP: usize = 38;
pub const SIZE: usize = 39;
pub const STANCE: usize = 40;
pub const PHYSIQUE: usize = 41;
pub const OPACITY: usize = 42;
pub const CLEAN_UP: usize = 43;
pub const OUTFIT_RANDOM: usize = 44;
// Keep the old outfit row keys/ids so existing favourites still resolve.
pub const OUTFIT_JASON: usize = 45;
pub const OUTFIT_LUCIA: usize = 46;
pub const OUTFIT_OTHER: usize = 47;
pub const OUTFIT_SHOES: usize = 48;
pub const OUTFIT_ACCESSORIES: usize = 49;
pub const SPECIAL_ABILITY: usize = 50;
pub const EXPLOSIVE_MELEE: usize = 51;
const CASH_DEFAULT: usize = 2;
const CASH: [(u32, &str); 7] = [
    (1_000, "1k"), (5_000, "5k"), (10_000, "10k"), (50_000, "50k"),
    (100_000, "100k"), (500_000, "500k"), (1_000_000, "1M"),
];

fn nearest_cash(value: f64) -> usize {
    CASH.windows(2)
        .position(|pair| value <= (pair[0].0 + pair[1].0) as f64 / 2.0)
        .unwrap_or(CASH.len() - 1)
}

pub const ADD_CASH: usize = 52;
pub const ADD_BANK: usize = 53;
// NoClip page settings (independent [NoClip] ini section).
pub const NOCLIP_BASE_SPEED: usize = 54;
pub const NOCLIP_SPRINT_SPEED: usize = 55;
pub const NOCLIP_FAST_MULTIPLIER: usize = 56;
pub const NOCLIP_SLOW_MULTIPLIER: usize = 57;
pub const NOCLIP_SPRINT_TOGGLE: usize = 58;
pub const NOCLIP_PAD_SENSITIVITY: usize = 59;
pub const NOCLIP_PAD_DEADZONE: usize = 60;
pub const NOCLIP_INVERT_Y: usize = 61;
pub const CHEST_PHYSICS: usize = 71;
pub const BUTT_PHYSICS: usize = 72;
pub const PHYSIQUE_WEIGHT: usize = 73;
pub const PHYSIQUE_APPLY: usize = 74;
pub const PHYSIQUE_RESTORE: usize = 75;
const ABDOMEN: usize = 76;
const HIP_SPAN: usize = 77;
const HIP_LEVEL: usize = 78;
const CHEST_LEVEL: usize = 79;
pub const RESTORE_STORY_OUTFIT: usize = 80;
// First Person page rows ([FirstPerson] ini section; appended after main's last row).
pub const FIRST_PERSON_ENABLED: usize = 81;
pub const FIRST_PERSON_IN_VEHICLES: usize = 82;
pub const FIRST_PERSON_STATUS: usize = 83;
// Task 96 rows appended so existing row ids/INI keys/favorites stay valid.
pub const ARMOUR_VEST: usize = 84;
pub const REMOVE_ARMOUR: usize = 85;
pub const ARMOUR_INFO: usize = 86;
pub const EVERYONE_IGNORES: usize = 87;
pub const JUMP_HEIGHT: usize = 88;
pub const EXPLOSIVE_LANDING: usize = 89;
pub const CASH_BALANCE: usize = 90;
pub const BANK_BALANCE: usize = 91;
pub const CASH_AMOUNT: usize = 92;
pub const CASH_ADD: usize = 93;
pub const CASH_REMOVE: usize = 94;
pub const CASH_SET: usize = 95;
pub const BANK_AMOUNT: usize = 96;
pub const BANK_ADD: usize = 97;
pub const BANK_SET: usize = 98;
// Player: Wanted crime record / heat / witnesses actions and Crimes Add No Stars.
pub const CLEAR_WANTED: usize = 99;
pub const CLEAR_CRIME_RECORD: usize = 100;
pub const CLEAR_HEAT: usize = 101;
pub const CLEAR_WITNESSES: usize = 102;
pub const CRIMES_NO_STARS: usize = 103;
// Player: Protagonist (session-only Jason <-> Lucia switch).
pub const PROTAGONIST_CURRENT: usize = 104;
pub const PROTAGONIST_PARTNER: usize = 105;
pub const PROTAGONIST_REFRESH: usize = 106;
pub const PROTAGONIST_SWAP: usize = 107;
pub const PROTAGONIST_JASON: usize = 108;
pub const PROTAGONIST_LUCIA: usize = 109;
// Player: Criminal Profile (story temperament readback & controls).
pub const CRIMINAL_JASON_STATUS: usize = 110;
pub const CRIMINAL_LUCIA_STATUS: usize = 111;
pub const CRIMINAL_CHARACTER: usize = 112;
pub const CRIMINAL_TIER: usize = 113;
pub const CRIMINAL_APPLY: usize = 114;
pub const CRIMINAL_RESET: usize = 115;
pub const CRIMINAL_LOCK: usize = 116;
// Player: Relationship (Jason & Lucia relationship readback & controls).
pub const RELATIONSHIP_STATUS: usize = 117;
pub const RELATIONSHIP_REFRESH: usize = 118;
pub const RELATIONSHIP_TARGET: usize = 119;
pub const RELATIONSHIP_APPLY: usize = 120;
pub const RELATIONSHIP_LOCK: usize = 121;
// Player: First Person FOV rows (same [FirstPerson] ini section).
pub const FIRST_PERSON_FOV_FOOT: usize = 122;
pub const FIRST_PERSON_FOV_VEHICLE: usize = 123;
pub const FIRST_PERSON_FOV_RESET: usize = 124;
// Player: Look > Body Shape controls appended after row 124 so every existing
// row id, INI key and favorite token keeps its meaning. Four regional legacy
// rows are reused above (ABDOMEN/HIP_SPAN/HIP_LEVEL/CHEST_LEVEL).
pub const CHEST_FAT: usize = 125;
pub const CHEST_MUSCLE: usize = 126;
pub const BREAST_SIZE: usize = 127;
pub const BREAST_HEIGHT: usize = 128;
pub const BREAST_SPACING: usize = 129;
pub const BREAST_ROUND: usize = 130;
pub const CLEAVAGE: usize = 131;
pub const BELLY_FAT: usize = 132;
pub const BELLY_MUSCLE: usize = 133;
pub const LOVE_HANDLES: usize = 134;
pub const LOVE_HANDLES_MUSCLE: usize = 135;
pub const HIP_FAT: usize = 136;
pub const HIP_MUSCLE: usize = 137;
pub const BUTT_FAT: usize = 138;
pub const BUTT_MUSCLE: usize = 139;
pub const BUTT_SIZE: usize = 140;
pub const THIGH_FAT: usize = 141;
pub const THIGH_MUSCLE: usize = 142;
pub const CALF_FAT: usize = 143;
pub const CALF_MUSCLE: usize = 144;
pub const SHOULDER_FAT: usize = 145;
pub const SHOULDER_MUSCLE: usize = 146;
pub const UPPER_ARM_FAT: usize = 147;
pub const UPPER_ARM_MUSCLE: usize = 148;
pub const BICEPS: usize = 149;
pub const TRICEPS: usize = 150;
pub const FOREARM_FAT: usize = 151;
pub const FOREARM_MUSCLE: usize = 152;
pub const BACK_FAT: usize = 153;
pub const BACK_MUSCLE: usize = 154;
pub const NECK_FAT: usize = 155;
pub const NECK_MUSCLE: usize = 156;
// Fine Tune region Muscle/Fat aggregate sliders (kind 2 / kind 1 average).
pub const FINE_TUNE_CHEST_MUSCLE: usize = 157;
pub const FINE_TUNE_CHEST_FAT: usize = 158;
pub const FINE_TUNE_BELLY_MUSCLE: usize = 159;
pub const FINE_TUNE_BELLY_FAT: usize = 160;
pub const FINE_TUNE_HIPS_MUSCLE: usize = 161;
pub const FINE_TUNE_HIPS_FAT: usize = 162;
pub const FINE_TUNE_LEGS_MUSCLE: usize = 163;
pub const FINE_TUNE_LEGS_FAT: usize = 164;
pub const FINE_TUNE_ARMS_MUSCLE: usize = 165;
pub const FINE_TUNE_ARMS_FAT: usize = 166;
pub const FINE_TUNE_BACK_MUSCLE: usize = 167;
pub const FINE_TUNE_BACK_FAT: usize = 168;
// Session-only attribute ranks.
pub const STRENGTH: usize = 169;
pub const STAMINA: usize = 170;
pub const MELEE_STAMINA: usize = 171;
pub const GRIT: usize = 172;
pub const RESTORE_RANKS: usize = 173;
// Physique / Body Shape actions and build selector.
pub const APPLY_BUILD: usize = 174;
pub const RESET_PHYSIQUE: usize = 175;
pub const RANDOM_BODY: usize = 176;
pub const RESET_BODY: usize = 177;
pub const RESET_EVERYTHING: usize = 178;
// Fine Tune region resets ("Reset <Region>").
pub const RESET_CHEST: usize = 179;
pub const RESET_BELLY_WAIST: usize = 180;
pub const RESET_HIPS_BUTT: usize = 181;
pub const RESET_LEGS: usize = 182;
pub const RESET_ARMS_SHOULDERS: usize = 183;
pub const RESET_BACK_NECK: usize = 184;
// Advanced region detail resets ("Reset This Region").
pub const RESET_REGION_CHEST: usize = 185;
pub const RESET_REGION_BELLY_WAIST: usize = 186;
pub const RESET_REGION_HIPS_BUTT: usize = 187;
pub const RESET_REGION_LEGS: usize = 188;
pub const RESET_REGION_ARMS_SHOULDERS: usize = 189;
pub const RESET_REGION_BACK_NECK: usize = 190;
// Part 2: face shape (30), clothes fit (8), bounce (4), stand toggle,
// Body Size alias and their actions appended after Part 1's row space.
pub const FACE_ROW_BASE: usize = 191;
pub const FIT_ROW_BASE: usize = 221;
pub const BOUNCE_ROW_BASE: usize = 229;
pub const STAND_STRAIGHT: usize = 233;
pub const BODY_SIZE: usize = 234;
pub const RANDOM_FACE: usize = 235;
pub const RESET_FACE: usize = 236;
pub const RESET_CLOTHES_FIT: usize = 237;
pub const BOUNCE_OFF: usize = 238;
pub const STAY_ON_VEHICLES: usize = 245;
pub const ROW_COUNT: usize = 246;
pub(crate) const FACE_ROWS: [usize; crate::body_pose::FACE_COUNT] = [
    191, 192, 193, 194, 195, 196, 197, 198, 199, 200, 201, 202, 203, 204, 205, 206, 207, 208,
    209, 210, 211, 212, 213, 214, 215, 216, 217, 218, 219, 220,
];
pub(crate) const FIT_ROWS: [usize; crate::body_pose::FIT_COUNT] =
    [221, 222, 223, 224, 225, 226, 227, 228];
pub(crate) const BOUNCE_ROWS: [usize; crate::body_pose::BOUNCE_COUNT] = [229, 230, 231, 232];
pub(crate) const FACE_SECTION_RANGES: [(usize, usize); crate::body_pose::FACE_SECTION_NAMES.len()] = [
    (0, 4),
    (4, 12),
    (12, 15),
    (15, 21),
    (21, 27),
    (27, 30),
];
pub(crate) const SHAPE: [usize; 6] = [PHYSIQUE, PHYSIQUE_WEIGHT, ABDOMEN, HIP_SPAN, HIP_LEVEL, CHEST_LEVEL];
pub(crate) const SHAPE_CONTROLS: [usize; crate::physique::CONTROL_COUNT] = [
    CHEST_FAT, CHEST_MUSCLE, BREAST_SIZE, BREAST_HEIGHT, BREAST_SPACING, BREAST_ROUND,
    CLEAVAGE, CHEST_LEVEL, BELLY_FAT, BELLY_MUSCLE, ABDOMEN, LOVE_HANDLES,
    LOVE_HANDLES_MUSCLE, HIP_FAT, HIP_MUSCLE, HIP_SPAN, HIP_LEVEL, BUTT_FAT, BUTT_MUSCLE,
    BUTT_SIZE, THIGH_FAT, THIGH_MUSCLE, CALF_FAT, CALF_MUSCLE, SHOULDER_FAT,
    SHOULDER_MUSCLE, UPPER_ARM_FAT, UPPER_ARM_MUSCLE, BICEPS, TRICEPS, FOREARM_FAT,
    FOREARM_MUSCLE, BACK_FAT, BACK_MUSCLE, NECK_FAT, NECK_MUSCLE,
];
pub(crate) const FINE_TUNE_ROWS: [[usize; 2]; crate::physique::REGION_COUNT] = [
    [FINE_TUNE_CHEST_MUSCLE, FINE_TUNE_CHEST_FAT],
    [FINE_TUNE_BELLY_MUSCLE, FINE_TUNE_BELLY_FAT],
    [FINE_TUNE_HIPS_MUSCLE, FINE_TUNE_HIPS_FAT],
    [FINE_TUNE_LEGS_MUSCLE, FINE_TUNE_LEGS_FAT],
    [FINE_TUNE_ARMS_MUSCLE, FINE_TUNE_ARMS_FAT],
    [FINE_TUNE_BACK_MUSCLE, FINE_TUNE_BACK_FAT],
];
pub(crate) const FINE_TUNE_RESET_ROWS: [usize; crate::physique::REGION_COUNT] = [
    RESET_CHEST, RESET_BELLY_WAIST, RESET_HIPS_BUTT, RESET_LEGS, RESET_ARMS_SHOULDERS,
    RESET_BACK_NECK,
];
pub(crate) const REGION_RESET_ROWS: [usize; crate::physique::REGION_COUNT] = [
    RESET_REGION_CHEST, RESET_REGION_BELLY_WAIST, RESET_REGION_HIPS_BUTT, RESET_REGION_LEGS,
    RESET_REGION_ARMS_SHOULDERS, RESET_REGION_BACK_NECK,
];
pub(crate) const RANK_ROWS: [usize; crate::physique::RANK_COUNT] =
    [STRENGTH, STAMINA, MELEE_STAMINA, GRIT];

pub const ROWS: [(&str, &str); ROW_COUNT] = [
    // Freecam (under Player > Movement > Freecam)
    ("Active", "Freecam"),
    ("BaseSpeed", "Speed"),
    ("SprintSpeed", "Sprint Speed"),
    ("FastMultiplier", "Fast Multiplier"),
    ("SlowMultiplier", "Slow Multiplier"),
    ("SprintToggle", "Sprint Toggle"),
    ("Fov", "Field of View"),
    ("MouseSensitivity", "Mouse Sensitivity"),
    ("PadSensitivity", "Controller Sensitivity"),
    ("PadDeadzone", "Stick Deadzone"),
    ("InvertY", "Invert Y"),
    ("FreezePlayerInput", "Freeze Player"),
    ("BlockIdleCam", "Block Idle Camera"),
    ("HairFix", "Sync Hair"),
    // LongGunCarry (under Player > Wanted)
    ("Enabled", "NPCs Ignore Slung Guns"),
    // ClothingHider (under Player > Look > Clothing)
    ("Enabled", "Undress"),
    ("HideHat", "No Hat"),
    ("HideGlasses", "No Glasses"),
    // Player
    ("Invincible", "Invincible"),
    ("NoPolice", "Never Wanted"),
    ("WantedLevel", "Wanted Level"),
    ("RestoreVitals", "Restore Vitals"),
    // Player: Health
    ("Bullets", "Bullets"),
    ("Fire", "Fire"),
    ("Explosions", "Explosions"),
    ("FallsCrashes", "Falls & Crashes"),
    ("Melee", "Melee"),
    ("KeepVitalsFull", "Keep Vitals Full"),
    // Player: Movement
    ("RunSpeed", "Run Speed"),
    ("SuperJump", "Super Jump"),
    ("NeverRagdoll", "Never Ragdoll"),
    ("UnlimitedStamina", "Unlimited Stamina"),
    ("FastSwim", "Fast Swim"),
    ("UnlimitedBreath", "Unlimited Breath"),
    ("NoGravity", "No Gravity"),
    ("NoCollision", "No Collision"),
    ("LaunchUp", "Launch Up"),
    ("FreezeYourself", "Freeze Yourself"),
    ("NoClip", "NoClip"),
    // Player: Look
    ("Size", "Size"),
    ("Stance", "Stance"),
    ("Physique", "Body Muscle"),
    ("Opacity", "Opacity"),
    ("CleanUp", "Clean Up"),
    ("RandomOutfit", "Random"),
    ("JasonOutfits", "Outfits"),
    ("LuciaOutfits", "Tops"),
    ("OtherOutfits", "Bottoms"),
    ("ShoesClothing", "Shoes"),
    ("AccessoriesClothing", "Accessories"),
    // Legacy hidden rows (ids/keys kept stable; no longer shown on any page)
    ("SpecialAbility", "Unlimited Special Ability"),
    ("ExplosiveMelee", "Explosive Melee"),
    ("AddCash", "Add Cash"),
    ("AddBankMoney", "Add Bank Money"),
    // NoClip
    ("BaseSpeed", "Speed"),
    ("SprintSpeed", "Sprint Speed"),
    ("FastMultiplier", "Fast Multiplier"),
    ("SlowMultiplier", "Slow Multiplier"),
    ("SprintToggle", "Sprint Toggle"),
    ("PadSensitivity", "Controller Sensitivity"),
    ("PadDeadzone", "Stick Deadzone"),
    ("InvertY", "Invert Y"),
    // ClothingHider (continued; row id kept at the end to preserve existing ids)
    ("IncludeNpcs", "Nearby NPCs"),
    // Player: Look, additional clothing categories
    ("HatsClothing", "Hats"),
    ("GlassesClothing", "Glasses"),
    ("GlovesClothing", "Gloves"),
    ("BagsClothing", "Bags"),
    ("JewelleryClothing", "Jewellery"),
    ("MasksClothing", "Masks"),
    ("SocksClothing", "Socks"),
    ("HairClothing", "Hair"),
    // Player: Look soft-body physics choices (persisted in [Player])
    ("ChestPhysics", "Chest Physics"),
    ("ButtPhysics", "Butt Physics"),
    // Persisted body-shape sliders in [Player]; actions/outfits stay session-only.
    ("PhysiqueWeight", "Body Fat"),
    ("PhysiqueApply", "Apply Body Shape"),
    ("PhysiqueRestore", "Restore Body Shape"),
    ("Abdomen", "Belly Roundness"),
    ("HipSpan", "Hip Width"),
    ("HipLevel", "Hip Height"),
    ("ChestLevel", "Chest Height"),
    // Player: Look > Outfits (restores the saved story override)
    ("RestoreStoryOutfit", "Restore Story Outfit"),
    // Player: First Person (own [FirstPerson] section; status row is read-only)
    ("Enabled", "First Person"),
    ("InVehicles", "In Vehicles"),
    ("Status", "View"),
    // Player: Health - Armour Vest & Everyone Ignores You
    ("ArmourVest", "Armour Vest"),
    ("RemoveArmourVest", "Remove Armour Vest"),
    ("Armour", "Armour"),
    ("EveryoneIgnoresYou", "Everyone Ignores You"),
    // Player: Movement > On Foot - Super Jump height & Explosive Landing
    ("JumpHeight", "Jump Height"),
    ("ExplosiveLanding", "Explosive Landing"),
    // Player: Cash page
    ("CashBalance", "Cash"),
    ("BankBalance", "Bank Balance"),
    ("CashAmount", "Cash Amount"),
    ("CashAdd", "Add Cash"),
    ("CashRemove", "Remove Cash"),
    ("CashSet", "Set Cash"),
    ("BankAmount", "Bank Amount"),
    ("BankAdd", "Add Bank"),
    ("BankSet", "Set Bank"),
    // Player: Wanted crime record / heat / witnesses actions and Crimes Add No Stars
    ("ClearWanted", "Clear Wanted"),
    ("ClearCrimeRecord", "Clear Crime Record"),
    ("ClearHeat", "Clear Heat"),
    ("ClearWitnesses", "Clear Witnesses"),
    ("CrimesAddNoStars", "Crimes Add No Stars"),
    // Player: Protagonist
    ("ActiveProtagonist", "Active Protagonist"),
    ("PartnerStatus", "Partner Status"),
    ("RefreshProtagonist", "Refresh Status"),
    ("SwapProtagonist", "Swap to Partner"),
    ("SwitchToJason", "Switch to Jason"),
    ("SwitchToLucia", "Switch to Lucia"),
    // Player: Criminal Profile
    ("JasonCriminalProfile", "Jason Profile"),
    ("LuciaCriminalProfile", "Lucia Profile"),
    ("CriminalProfileCharacter", "Character"),
    ("CriminalProfileTier", "Target Profile"),
    ("ApplyCriminalProfile", "Apply Profile"),
    ("ResetCriminalProfile", "Reset to Professional"),
    ("LockCriminalProfile", "Lock Profile"),
    // Player: Relationship
    ("RelationshipStatus", "Current Relationship"),
    ("ReadRelationship", "Read Relationship"),
    ("RelationshipTarget", "Target Value"),
    ("ApplyRelationship", "Apply Relationship"),
    ("LockRelationshipLevel", "Lock Relationship Level"),
    // Player: First Person FOV
    ("FootFov", "On Foot FOV"),
    ("VehicleFov", "In Vehicles FOV"),
    ("ResetFov", "Reset FOV"),
    // Player: Look > Body Shape individual controls (full parameter store)
    ("ChestFat", "Chest Fat"),
    ("ChestMuscle", "Chest Muscle"),
    ("BreastSize", "Breast Size"),
    ("BreastHeight", "Breast Height"),
    ("BreastSpacing", "Breast Spacing"),
    ("BreastRound", "Breast Roundness"),
    ("Cleavage", "Cleavage"),
    ("BellyFat", "Belly Fat"),
    ("BellyMuscle", "Belly Muscle"),
    ("LoveHandles", "Love Handles"),
    ("LoveHandlesMuscle", "Love Handles Muscle"),
    ("HipFat", "Hip Fat"),
    ("HipMuscle", "Hip Muscle"),
    ("ButtFat", "Butt Fat"),
    ("ButtMuscle", "Butt Muscle"),
    ("ButtSize", "Butt Size"),
    ("ThighFat", "Thigh Fat"),
    ("ThighMuscle", "Thigh Muscle"),
    ("CalfFat", "Calf Fat"),
    ("CalfMuscle", "Calf Muscle"),
    ("ShoulderFat", "Shoulder Fat"),
    ("ShoulderMuscle", "Shoulder Muscle"),
    ("UpperArmFat", "Upper Arm Fat"),
    ("UpperArmMuscle", "Upper Arm Muscle"),
    ("Biceps", "Biceps"),
    ("Triceps", "Triceps"),
    ("ForearmFat", "Forearm Fat"),
    ("ForearmMuscle", "Forearm Muscle"),
    ("BackFat", "Back Fat"),
    ("BackMuscle", "Back Muscle"),
    ("NeckFat", "Neck Fat"),
    ("NeckMuscle", "Neck Muscle"),
    // Player: Look > Body Shape > Fine Tune region averages (persisted)
    ("FineTuneChestMuscle", "Muscle"),
    ("FineTuneChestFat", "Fat"),
    ("FineTuneBellyMuscle", "Muscle"),
    ("FineTuneBellyFat", "Fat"),
    ("FineTuneHipsMuscle", "Muscle"),
    ("FineTuneHipsFat", "Fat"),
    ("FineTuneLegsMuscle", "Muscle"),
    ("FineTuneLegsFat", "Fat"),
    ("FineTuneArmsMuscle", "Muscle"),
    ("FineTuneArmsFat", "Fat"),
    ("FineTuneBackMuscle", "Muscle"),
    ("FineTuneBackFat", "Fat"),
    // Player: Look > Body Shape > Physique / Training Ranks (session-only)
    ("Strength", "Strength"),
    ("Stamina", "Stamina"),
    ("MeleeStamina", "Melee Stamina"),
    ("Grit", "Grit"),
    ("RestoreRanks", "Restore Ranks"),
    ("ApplyBuild", "Apply Build"),
    ("ResetPhysique", "Reset Physique"),
    ("RandomBody", "Random Body"),
    ("ResetBody", "Reset Body"),
    ("ResetEverything", "Reset Everything"),
    // Player: Look > Body Shape > Fine Tune region resets
    ("ResetChest", "Reset Chest"),
    ("ResetBellyWaist", "Reset Belly & Waist"),
    ("ResetHipsButt", "Reset Hips & Butt"),
    ("ResetLegs", "Reset Legs"),
    ("ResetArmsShoulders", "Reset Arms & Shoulders"),
    ("ResetBackNeck", "Reset Back & Neck"),
    // Player: Look > Body Shape > Advanced region resets
    ("ResetRegionChest", "Reset This Region"),
    ("ResetRegionBellyWaist", "Reset This Region"),
    ("ResetRegionHipsButt", "Reset This Region"),
    ("ResetRegionLegs", "Reset This Region"),
    ("ResetRegionArmsShoulders", "Reset This Region"),
    ("ResetRegionBackNeck", "Reset This Region"),
    // Player: Look > Body Shape > Face Shape controls
    ("FaceHeadWidth", "Head Width"),
    ("FaceHeadHeight", "Head Height"),
    ("FaceHeadDepth", "Head Depth"),
    ("FaceBackOfHead", "Back of the Head"),
    ("FaceJawSize", "Jaw Size"),
    ("FaceJawWidth", "Jaw Width"),
    ("FaceJawForward", "Jaw Forward"),
    ("FaceJawHeight", "Jaw Height"),
    ("FaceChinSize", "Chin Size"),
    ("FaceChinWidth", "Chin Width"),
    ("FaceChinForward", "Chin Forward"),
    ("FaceChinHeight", "Chin Height"),
    ("FaceCheekFullness", "Cheek Fullness"),
    ("FaceCheeksOut", "Cheeks Out"),
    ("FaceCheekHeight", "Cheek Height"),
    ("FaceEyeSize", "Eye Size"),
    ("FaceEyeSpacing", "Eye Spacing"),
    ("FaceEyeHeight", "Eye Height"),
    ("FaceEyeDepth", "Eye Depth"),
    ("FaceIrisSize", "Iris Size"),
    ("FacePupilSize", "Pupil Size"),
    ("FaceEarSize", "Ear Size"),
    ("FaceEarsOut", "Ears Out"),
    ("FaceEarHeight", "Ear Height"),
    ("FaceEarlobeSize", "Earlobe Size"),
    ("FaceEarTipsHeight", "Ear Tips Height"),
    ("FaceEarTipsOut", "Ear Tips Out"),
    ("FaceTeethSize", "Teeth Size"),
    ("FaceThroat", "Throat"),
    ("FaceNeckSides", "Neck Sides"),
    // Player: Look > Body Shape > Clothes Fit controls
    ("FitChest", "Clothes at the Chest"),
    ("FitWaist", "Clothes at the Waist"),
    ("FitHips", "Clothes at the Hips"),
    ("FitLegs", "Clothes at the Legs"),
    ("FitShoulders", "Clothes at the Shoulders"),
    ("FitBust", "Bust of the Clothes"),
    ("FitShoulderWidth", "Shoulder Width"),
    ("FitArmLength", "Arm Length"),
    // Player: Look > Body Shape > Bounce controls
    ("BounceBreast", "Breast Bounce"),
    ("BounceButt", "Butt Bounce"),
    ("BounceSoftness", "Bounce Softness"),
    ("BounceSettling", "Bounce Settling"),
    // Player: Look > Body Shape > standing height, Body Size alias and actions
    ("StandStraight", "Stand Straight When Taller"),
    ("BodySize", "Body Size"),
    ("RandomFace", "Random Face"),
    ("ResetFace", "Reset Face"),
    ("ResetClothesFit", "Reset Clothes Fit"),
    ("BounceOff", "Bounce Off"),
    // Player: Look v16 clothing categories
    ("DressesClothing", "Dresses"),
    ("CoverallsClothing", "Coveralls"),
    ("SwimsuitsClothing", "Swimsuits"),
    ("VestsClothing", "Vests & Gilets"),
    ("BodyArmorClothing", "Body Armor"),
    ("HeadphonesClothing", "Headphones"),
    ("StayOnVehicles", "No Ragdoll on Top of Vehicles"),
];

const HEALTH_ROWS: [usize; 13] = [
    PLAYER_INVINCIBLE,
    PROT_BULLETS,
    PROT_FIRE,
    PROT_EXPLOSIONS,
    PROT_FALLS,
    PROT_MELEE,
    PLAYER_RESTORE_VITALS,
    KEEP_VITALS,
    SPECIAL_ABILITY,
    ARMOUR_VEST,
    REMOVE_ARMOUR,
    ARMOUR_INFO,
    EVERYONE_IGNORES,
];
const FOOT_ROWS: &[usize] = &[
    RUN_SPEED,
    SUPER_JUMP,
    JUMP_HEIGHT,
    EXPLOSIVE_LANDING,
    NEVER_RAGDOLL,
    STAY_ON_VEHICLES,
    UNLIMITED_STAMINA,
    STANCE,
];
const WATER_ROWS: &[usize] = &[FAST_SWIM, UNLIMITED_BREATH];
const PHYSICS_ROWS: &[usize] = &[NO_GRAVITY, NO_COLLISION, LAUNCH_UP, FREEZE_SELF];
const FREECAM_ACTIVE: usize = 0;
const FREECAM_BASE_SPEED: usize = 1;
const FREECAM_SPRINT_SPEED: usize = 2;
const FREECAM_FAST_MULTIPLIER: usize = 3;
const FREECAM_SLOW_MULTIPLIER: usize = 4;
const FREECAM_SPRINT_TOGGLE: usize = 5;
const FREECAM_FOV: usize = 6;
const FREECAM_MOUSE_SENSITIVITY: usize = 7;
const FREECAM_PAD_SENSITIVITY: usize = 8;
const FREECAM_PAD_DEADZONE: usize = 9;
const FREECAM_INVERT_Y: usize = 10;
const FREECAM_FREEZE_INPUT: usize = 11;
const FREECAM_BLOCK_IDLE: usize = 12;
const FREECAM_HAIR_FIX: usize = 13;
const FREECAM_SETTING_ROWS: [usize; 10] = [
    FREECAM_BASE_SPEED,
    FREECAM_SPRINT_SPEED,
    FREECAM_FAST_MULTIPLIER,
    FREECAM_SLOW_MULTIPLIER,
    FREECAM_SPRINT_TOGGLE,
    FREECAM_FOV,
    FREECAM_MOUSE_SENSITIVITY,
    FREECAM_PAD_SENSITIVITY,
    FREECAM_PAD_DEADZONE,
    FREECAM_INVERT_Y,
];
const FREECAM_ROWS: [usize; 11] = [
    FREECAM_ACTIVE,
    FREECAM_BASE_SPEED,
    FREECAM_SPRINT_SPEED,
    FREECAM_FAST_MULTIPLIER,
    FREECAM_SLOW_MULTIPLIER,
    FREECAM_SPRINT_TOGGLE,
    FREECAM_FOV,
    FREECAM_MOUSE_SENSITIVITY,
    FREECAM_PAD_SENSITIVITY,
    FREECAM_PAD_DEADZONE,
    FREECAM_INVERT_Y,
];
const FREECAM_VALUE_ONLY_ROWS: [usize; 3] = [
    FREECAM_FREEZE_INPUT,
    FREECAM_BLOCK_IDLE,
    FREECAM_HAIR_FIX,
];
const NOCLIP_ROWS: [usize; 9] = [
    NOCLIP,
    NOCLIP_BASE_SPEED,
    NOCLIP_SPRINT_SPEED,
    NOCLIP_FAST_MULTIPLIER,
    NOCLIP_SLOW_MULTIPLIER,
    NOCLIP_SPRINT_TOGGLE,
    NOCLIP_PAD_SENSITIVITY,
    NOCLIP_PAD_DEADZONE,
    NOCLIP_INVERT_Y,
];
const SIZE_STANCE_ROWS: [usize; 2] = [SIZE, STANCE];
const SOFT_BODY_ROWS: [usize; 4] = [CHEST_PHYSICS, BUTT_PHYSICS, OPACITY, CLEAN_UP];
const REGION_FINE_PAGE_ROWS: [[usize; 3]; crate::physique::REGION_COUNT] = [
    [FINE_TUNE_CHEST_MUSCLE, FINE_TUNE_CHEST_FAT, RESET_CHEST],
    [FINE_TUNE_BELLY_MUSCLE, FINE_TUNE_BELLY_FAT, RESET_BELLY_WAIST],
    [FINE_TUNE_HIPS_MUSCLE, FINE_TUNE_HIPS_FAT, RESET_HIPS_BUTT],
    [FINE_TUNE_LEGS_MUSCLE, FINE_TUNE_LEGS_FAT, RESET_LEGS],
    [FINE_TUNE_ARMS_MUSCLE, FINE_TUNE_ARMS_FAT, RESET_ARMS_SHOULDERS],
    [FINE_TUNE_BACK_MUSCLE, FINE_TUNE_BACK_FAT, RESET_BACK_NECK],
];
const REGION_CHEST_ROWS: [usize; 9] = [
    CHEST_FAT, CHEST_MUSCLE, BREAST_SIZE, BREAST_HEIGHT, BREAST_SPACING, BREAST_ROUND,
    CLEAVAGE, CHEST_LEVEL, RESET_REGION_CHEST,
];
const REGION_BELLY_ROWS: [usize; 6] = [
    BELLY_FAT, BELLY_MUSCLE, ABDOMEN, LOVE_HANDLES, LOVE_HANDLES_MUSCLE,
    RESET_REGION_BELLY_WAIST,
];
const REGION_HIPS_ROWS: [usize; 8] = [
    HIP_FAT, HIP_MUSCLE, HIP_SPAN, HIP_LEVEL, BUTT_FAT, BUTT_MUSCLE, BUTT_SIZE,
    RESET_REGION_HIPS_BUTT,
];
const REGION_LEGS_ROWS: [usize; 5] =
    [THIGH_FAT, THIGH_MUSCLE, CALF_FAT, CALF_MUSCLE, RESET_REGION_LEGS];
const REGION_ARMS_ROWS: [usize; 9] = [
    SHOULDER_FAT, SHOULDER_MUSCLE, UPPER_ARM_FAT, UPPER_ARM_MUSCLE, BICEPS, TRICEPS,
    FOREARM_FAT, FOREARM_MUSCLE, RESET_REGION_ARMS_SHOULDERS,
];
const REGION_BACK_ROWS: [usize; 5] = [
    BACK_FAT, BACK_MUSCLE, NECK_FAT, NECK_MUSCLE, RESET_REGION_BACK_NECK,
];
const RANDOMIZE_RESET_ROWS: [usize; 6] = [
    RANDOM_BODY,
    RANDOM_FACE,
    RESET_BODY,
    RESET_EVERYTHING,
    PHYSIQUE_APPLY,
    PHYSIQUE_RESTORE,
];
const CLOTHES_FIT_ROWS: [usize; 9] = [
    FIT_ROW_BASE,
    FIT_ROW_BASE + 1,
    FIT_ROW_BASE + 2,
    FIT_ROW_BASE + 3,
    FIT_ROW_BASE + 4,
    FIT_ROW_BASE + 5,
    FIT_ROW_BASE + 6,
    FIT_ROW_BASE + 7,
    RESET_CLOTHES_FIT,
];
const CLOTHING_ROWS: &[usize] = &[
    UNDRESS_ROW,
    NO_HAT_ROW,
    NO_GLASSES_ROW,
    INCLUDE_NPCS_ROW,
];
const OUTFITS_ROWS: &[usize] = &[
    RESTORE_STORY_OUTFIT,
    OUTFIT_RANDOM,
    OUTFIT_JASON,
    OUTFIT_LUCIA,
    OUTFIT_OTHER,
    OUTFIT_SHOES,
    OUTFIT_ACCESSORIES,
    HATS_ROW,
    GLASSES_ROW,
    GLOVES_ROW,
    BAGS_ROW,
    JEWELLERY_ROW,
    MASKS_ROW,
    SOCKS_ROW,
    HAIR_ROW,
    DRESSES_ROW,
    COVERALLS_ROW,
    SWIMSUITS_ROW,
    VESTS_ROW,
    BODY_ARMOR_ROW,
    HEADPHONES_ROW,
];
const WANTED_ROWS: [usize; 8] = [
    PLAYER_WANTED_LEVEL,
    PLAYER_NO_POLICE,
    CLEAR_WANTED,
    CLEAR_CRIME_RECORD,
    CLEAR_HEAT,
    CLEAR_WITNESSES,
    CRIMES_NO_STARS,
    LONG_GUNS_ROW,
];
const CASH_ROWS: [usize; 4] = [CASH_AMOUNT, CASH_ADD, BANK_AMOUNT, BANK_ADD];
// Status ("View") row hidden from the page, user 2026-12-18; its value still tracks the module.
const FIRST_PERSON_ROWS: [usize; 5] = [
    FIRST_PERSON_ENABLED,
    FIRST_PERSON_IN_VEHICLES,
    FIRST_PERSON_FOV_FOOT,
    FIRST_PERSON_FOV_VEHICLE,
    FIRST_PERSON_FOV_RESET,
];
const PROTAGONIST_ROWS: [usize; 6] = [
    PROTAGONIST_CURRENT,
    PROTAGONIST_PARTNER,
    PROTAGONIST_REFRESH,
    PROTAGONIST_SWAP,
    PROTAGONIST_JASON,
    PROTAGONIST_LUCIA,
];
const CRIMINAL_PROFILE_ROWS: [usize; 7] = [
    CRIMINAL_JASON_STATUS,
    CRIMINAL_LUCIA_STATUS,
    CRIMINAL_CHARACTER,
    CRIMINAL_TIER,
    CRIMINAL_APPLY,
    CRIMINAL_RESET,
    CRIMINAL_LOCK,
];
const RELATIONSHIP_ROWS: [usize; 5] = [
    RELATIONSHIP_STATUS,
    RELATIONSHIP_REFRESH,
    RELATIONSHIP_TARGET,
    RELATIONSHIP_APPLY,
    RELATIONSHIP_LOCK,
];

pub fn player_rows(page: usize) -> Option<&'static [usize]> {
    match page {
        LOCAL_HEALTH => Some(&HEALTH_ROWS),
        LOCAL_CLOTHING => Some(CLOTHING_ROWS),
        LOCAL_OUTFITS => Some(OUTFITS_ROWS),
        LOCAL_FOOT => Some(FOOT_ROWS),
        LOCAL_WATER => Some(WATER_ROWS),
        LOCAL_PHYSICS => Some(PHYSICS_ROWS),
        LOCAL_WANTED => Some(&WANTED_ROWS),
        LOCAL_CASH => Some(&CASH_ROWS),
        LOCAL_NOCLIP => Some(&NOCLIP_ROWS),
        LOCAL_FREECAM => Some(&FREECAM_ROWS),
        LOCAL_FIRST_PERSON => Some(&FIRST_PERSON_ROWS),
        LOCAL_PROTAGONIST => Some(&PROTAGONIST_ROWS),
        LOCAL_CRIMINAL_PROFILE => Some(&CRIMINAL_PROFILE_ROWS),
        LOCAL_RELATIONSHIP => Some(&RELATIONSHIP_ROWS),
        LOCAL_SIZE_STANCE => Some(&SIZE_STANCE_ROWS),
        LOCAL_SOFT_BODY => Some(&SOFT_BODY_ROWS),
        LOCAL_RANDOMIZE_RESET => Some(&RANDOMIZE_RESET_ROWS),
        LOCAL_CLOTHES_FIT => Some(&CLOTHES_FIT_ROWS),
        p if (LOCAL_FACE_SECTION_BASE
            ..LOCAL_FACE_SECTION_BASE + crate::body_pose::FACE_SECTION_NAMES.len())
            .contains(&p) =>
        {
            let section = p - LOCAL_FACE_SECTION_BASE;
            let (a, b) = FACE_SECTION_RANGES[section];
            Some(&FACE_ROWS[a..b])
        }
        p if (LOCAL_REGION_FINE_BASE..LOCAL_REGION_FINE_BASE + crate::physique::REGION_COUNT)
            .contains(&p) =>
        {
            Some(&REGION_FINE_PAGE_ROWS[p - LOCAL_REGION_FINE_BASE])
        }
        p if (LOCAL_REGION_ADV_BASE..LOCAL_REGION_ADV_BASE + crate::physique::REGION_COUNT)
            .contains(&p) =>
        {
            let region = p - LOCAL_REGION_ADV_BASE;
            Some(match region {
                0 => &REGION_CHEST_ROWS,
                1 => &REGION_BELLY_ROWS,
                2 => &REGION_HIPS_ROWS,
                3 => &REGION_LEGS_ROWS,
                4 => &REGION_ARMS_ROWS,
                _ => &REGION_BACK_ROWS,
            })
        }
        _ => None,
    }
}

const HEALTH_LAYOUT: &[Entry] = &[
    Entry::Row(0),
    Entry::Header("Protection"),
    Entry::Row(1),
    Entry::Row(2),
    Entry::Row(3),
    Entry::Row(4),
    Entry::Row(5),
    Entry::Header("Vitals"),
    Entry::Row(6),
    Entry::Row(7),
    Entry::Row(8),
    Entry::Row(9),
    Entry::Row(10),
    Entry::Row(11),
    Entry::Row(12),
];
const FREECAM_LAYOUT: &[Entry] = &[
    Entry::Row(0),
    Entry::Header("Speed"),
    Entry::Row(1),
    Entry::Row(2),
    Entry::Row(3),
    Entry::Row(4),
    Entry::Row(5),
    Entry::Header("Camera"),
    Entry::Row(6),
    Entry::Row(7),
    Entry::Header("Controller"),
    Entry::Row(8),
    Entry::Row(9),
    Entry::Row(10),
];
const NOCLIP_LAYOUT: &[Entry] = &[
    Entry::Row(0),
    Entry::Header("Speed"),
    Entry::Row(1),
    Entry::Row(2),
    Entry::Row(3),
    Entry::Row(4),
    Entry::Row(5),
    Entry::Header("Controller"),
    Entry::Row(6),
    Entry::Row(7),
    Entry::Row(8),
];
const WANTED_LAYOUT: &[Entry] = &[
    Entry::Row(0),
    Entry::Row(1),
    Entry::Row(2),
    Entry::Row(3),
    Entry::Row(4),
    Entry::Row(5),
    Entry::Row(6),
    Entry::Row(7),
];
const CASH_LAYOUT: &[Entry] = &[
    Entry::Row(0),
    Entry::Row(1),
    Entry::Header("Bank"),
    Entry::Row(2),
    Entry::Row(3),
];
const FIRST_PERSON_LAYOUT: &[Entry] = &[
    Entry::Row(0),
    Entry::Row(1),
    Entry::Header("Field of View"),
    Entry::Row(2),
    Entry::Row(3),
    Entry::Row(4),
];
const PROTAGONIST_LAYOUT: &[Entry] = &[
    Entry::Header("Status"),
    Entry::Row(0),
    Entry::Row(1),
    Entry::Row(2),
    Entry::Header("Switch"),
    Entry::Row(3),
    Entry::Row(4),
    Entry::Row(5),
];
const CRIMINAL_PROFILE_LAYOUT: &[Entry] = &[
    Entry::Header("Current"),
    Entry::Row(0),
    Entry::Row(1),
    Entry::Header("Modify"),
    Entry::Row(2),
    Entry::Row(3),
    Entry::Row(4),
    Entry::Row(5),
    Entry::Row(6),
];
const RELATIONSHIP_LAYOUT: &[Entry] = &[
    Entry::Header("Current"),
    Entry::Row(0),
    Entry::Row(1),
    Entry::Header("Value"),
    Entry::Row(2),
    Entry::Row(3),
    Entry::Header("Lock"),
    Entry::Row(4),
];

const BASIC_PAGES: &[PageDef; FIRST_CLOTHING] = &[
    PageDef::new("Player", "MODS / PLAYER", true),
    PageDef::new("Health", "MODS / PLAYER / HEALTH", false),
    PageDef::new("Movement", "MODS / PLAYER / MOVEMENT", true),
    PageDef::new("Look", "MODS / PLAYER / LOOK", true),
    PageDef::new("Wanted", "MODS / PLAYER / WANTED", false),
    PageDef::new("Cash", "MODS / PLAYER / CASH", false),
    PageDef::new("NoClip", "MODS / PLAYER / MOVEMENT / NOCLIP", false),
    PageDef::new("Freecam", "MODS / PLAYER / MOVEMENT / FREECAM", false),
    PageDef::new("Body Shape", "MODS / PLAYER / LOOK / BODY SHAPE", false),
    PageDef::new("Undress", "MODS / PLAYER / LOOK / UNDRESS", false),
    PageDef::new("Outfits", "MODS / PLAYER / LOOK / OUTFITS", false),
    PageDef::new("On Foot", "MODS / PLAYER / MOVEMENT / ON FOOT", false),
    PageDef::new("Water", "MODS / PLAYER / MOVEMENT / WATER", false),
    PageDef::new("Physics", "MODS / PLAYER / MOVEMENT / PHYSICS", false),
    PageDef::new("First Person", "MODS / PLAYER / FIRST PERSON", false),
    PageDef::new("Protagonist", "MODS / PLAYER / PROTAGONIST", false),
    PageDef::new("Criminal Profile", "MODS / PLAYER / CRIMINAL PROFILE", false),
    PageDef::new("Relationship", "MODS / PLAYER / RELATIONSHIP", false),
    PageDef::new("Physique", "MODS / PLAYER / LOOK / BODY SHAPE / PHYSIQUE", false),
    PageDef::new("Fine Tune", "MODS / PLAYER / LOOK / BODY SHAPE / PHYSIQUE / FINE TUNE", false),
    // Fixed placeholder slots keep later page IDs/tokens stable; unreachable.
    PageDef::new("", "", false),
    PageDef::new("Advanced Body Shape", "MODS / PLAYER / LOOK / BODY SHAPE / PHYSIQUE / ADVANCED BODY SHAPE", false),
    PageDef::new("Body Regions", "MODS / PLAYER / LOOK / BODY SHAPE / PHYSIQUE / ADVANCED BODY SHAPE / BODY REGIONS", false),
    PageDef::new("Chest", "MODS / PLAYER / LOOK / BODY SHAPE / PHYSIQUE / FINE TUNE / CHEST", false),
    PageDef::new("Belly & Waist", "MODS / PLAYER / LOOK / BODY SHAPE / PHYSIQUE / FINE TUNE / BELLY & WAIST", false),
    PageDef::new("Hips & Butt", "MODS / PLAYER / LOOK / BODY SHAPE / PHYSIQUE / FINE TUNE / HIPS & BUTT", false),
    PageDef::new("Legs", "MODS / PLAYER / LOOK / BODY SHAPE / PHYSIQUE / FINE TUNE / LEGS", false),
    PageDef::new("Arms & Shoulders", "MODS / PLAYER / LOOK / BODY SHAPE / PHYSIQUE / FINE TUNE / ARMS & SHOULDERS", false),
    PageDef::new("Back & Neck", "MODS / PLAYER / LOOK / BODY SHAPE / PHYSIQUE / FINE TUNE / BACK & NECK", false),
    PageDef::new("Chest", "MODS / PLAYER / LOOK / BODY SHAPE / PHYSIQUE / ADVANCED BODY SHAPE / BODY REGIONS / CHEST", false),
    PageDef::new("Belly & Waist", "MODS / PLAYER / LOOK / BODY SHAPE / PHYSIQUE / ADVANCED BODY SHAPE / BODY REGIONS / BELLY & WAIST", false),
    PageDef::new("Hips & Butt", "MODS / PLAYER / LOOK / BODY SHAPE / PHYSIQUE / ADVANCED BODY SHAPE / BODY REGIONS / HIPS & BUTT", false),
    PageDef::new("Legs", "MODS / PLAYER / LOOK / BODY SHAPE / PHYSIQUE / ADVANCED BODY SHAPE / BODY REGIONS / LEGS", false),
    PageDef::new("Arms & Shoulders", "MODS / PLAYER / LOOK / BODY SHAPE / PHYSIQUE / ADVANCED BODY SHAPE / BODY REGIONS / ARMS & SHOULDERS", false),
    PageDef::new("Back & Neck", "MODS / PLAYER / LOOK / BODY SHAPE / PHYSIQUE / ADVANCED BODY SHAPE / BODY REGIONS / BACK & NECK", false),
    PageDef::new("Size & Stance", "MODS / PLAYER / LOOK / BODY SHAPE / SIZE & STANCE", false),
    PageDef::new("Soft Body & Effects", "MODS / PLAYER / LOOK / BODY SHAPE / SOFT BODY & EFFECTS", false),
    PageDef::new("Randomize & Reset", "MODS / PLAYER / LOOK / BODY SHAPE / PHYSIQUE / ADVANCED BODY SHAPE / RANDOMIZE & RESET", false),
    PageDef::new("Face Shape", "MODS / PLAYER / LOOK / BODY SHAPE / PHYSIQUE / ADVANCED BODY SHAPE / FACE SHAPE", false),
    PageDef::new("Head", "MODS / PLAYER / LOOK / BODY SHAPE / PHYSIQUE / ADVANCED BODY SHAPE / FACE SHAPE / HEAD", false),
    PageDef::new("Jaw & Chin", "MODS / PLAYER / LOOK / BODY SHAPE / PHYSIQUE / ADVANCED BODY SHAPE / FACE SHAPE / JAW & CHIN", false),
    PageDef::new("Cheeks", "MODS / PLAYER / LOOK / BODY SHAPE / PHYSIQUE / ADVANCED BODY SHAPE / FACE SHAPE / CHEEKS", false),
    PageDef::new("Eyes", "MODS / PLAYER / LOOK / BODY SHAPE / PHYSIQUE / ADVANCED BODY SHAPE / FACE SHAPE / EYES", false),
    PageDef::new("Ears", "MODS / PLAYER / LOOK / BODY SHAPE / PHYSIQUE / ADVANCED BODY SHAPE / FACE SHAPE / EARS", false),
    PageDef::new("Teeth & Neck", "MODS / PLAYER / LOOK / BODY SHAPE / PHYSIQUE / ADVANCED BODY SHAPE / FACE SHAPE / TEETH & NECK", false),
    PageDef::new("Clothes Fit", "MODS / PLAYER / LOOK / BODY SHAPE / PHYSIQUE / ADVANCED BODY SHAPE / CLOTHES FIT", false),
    PageDef::new("", "", false),
];

#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct WardrobePending {
    pub char_hash: u32,
    pub kind_idx: u8,
    pub item_id: u32,
    pub equip_id: u32,
    pub target_on: bool,
    pub action_rev: u64,
    pub started_ms: u64,
}

#[derive(Clone, PartialEq, Debug)]
pub struct State {
    cash_choice: usize,
    cash_step: usize,
    bank_step: usize,
    outfit_char: u32,
    outfit_idx: [usize; engine::CLOTHING_TYPE_COUNT],
    pub(super) outfit_rev: u64,
    pub(super) outfit_ids: Vec<u32>,
    pub(super) worn_kits: Option<Vec<u32>>,
    pub(super) blocked_kits: Vec<(u8, u32)>,
    pub(super) wardrobe_pending: Option<WardrobePending>,
    /// Hair baseline stamp so a capture repaints the Hair page availability.
    pub(super) hair_stamp: u64,
    rel_lock_arm_until_ms: u64,
    custom_shape: bool,
    pub values: [Option<f64>; ROW_COUNT],
    pub dirty: [Option<f64>; ROW_COUNT],
}
impl Default for State {
    fn default() -> Self {
        Self {
            cash_choice: CASH_DEFAULT,
            cash_step: crate::wallet::CASH_DEFAULT_IDX,
            bank_step: crate::wallet::BANK_DEFAULT_IDX,
            outfit_char: 0,
            outfit_idx: [0; engine::CLOTHING_TYPE_COUNT],
            outfit_rev: 0,
            outfit_ids: Vec::new(),
            worn_kits: None,
            blocked_kits: Vec::new(),
            wardrobe_pending: None,
            hair_stamp: 0,
            rel_lock_arm_until_ms: 0,
            custom_shape: false,
            values: default_values(),
            dirty: [None; ROW_COUNT],
        }
    }
}

fn cycle_index(len: usize, idx: usize, up: bool) -> usize {
    if len == 0 {
        0
    } else if up {
        (idx + 1) % len
    } else {
        (idx + len - 1) % len
    }
}

pub static TAB: PlayerTab = PlayerTab;
pub struct PlayerTab;

pub fn default_values() -> [Option<f64>; ROW_COUNT] {
    let mut v = [None; ROW_COUNT];
    let base: [(usize, f64); 22] = [
        (0, 0.),
        (1, 5.),
        (2, 20.),
        (3, 4.),
        (4, 0.25),
        (5, 1.),
        (6, 70.),
        (7, 0.125),
        (8, 135.),
        (9, 0.15),
        (10, 0.),
        (11, 1.),
        (12, 1.),
        (13, 1.),
        (14, 0.),
        (15, 0.),
        (16, 0.),
        (17, 0.),
        (18, 0.),
        (19, 0.),
        (20, 0.),
        (21, 0.),
    ];
    for (i, x) in base {
        v[i] = Some(x);
    }
    for i in PROT_BULLETS..=PROT_MELEE {
        v[i] = Some(0.);
    }
    v[KEEP_VITALS] = Some(0.);
    v[RUN_SPEED] = Some(1.);
    v[SUPER_JUMP] = Some(0.);
    v[NEVER_RAGDOLL] = Some(0.);
    v[STAY_ON_VEHICLES] = Some(0.);
    v[UNLIMITED_STAMINA] = Some(0.);
    v[FAST_SWIM] = None;
    v[UNLIMITED_BREATH] = Some(0.);
    v[NO_GRAVITY] = Some(0.);
    v[NO_COLLISION] = Some(0.);
    v[LAUNCH_UP] = Some(0.);
    v[FREEZE_SELF] = Some(0.);
    v[NOCLIP] = Some(0.);
    v[SIZE] = Some(100.);
    v[STANCE] = Some(0.);
    for i in shape_rows_all() {
        v[i] = Some(0.);
    }
    v[PHYSIQUE_APPLY] = Some(0.);
    v[PHYSIQUE_RESTORE] = Some(0.);
    for i in RANK_ROWS {
        v[i] = Some(0.);
    }
    v[RESTORE_RANKS] = Some(0.);
    v[APPLY_BUILD] = Some(0.);
    v[RESET_PHYSIQUE] = Some(0.);
    v[RANDOM_BODY] = Some(0.);
    v[RESET_BODY] = Some(0.);
    v[RESET_EVERYTHING] = Some(0.);
    for i in FINE_TUNE_RESET_ROWS.into_iter().chain(REGION_RESET_ROWS) {
        v[i] = Some(0.);
    }
    for row in FACE_ROWS.into_iter().chain(FIT_ROWS) {
        v[row] = Some(0.);
    }
    for (i, &row) in BOUNCE_ROWS.iter().enumerate() {
        v[row] = Some(crate::body_pose::BOUNCE_DEFAULTS[i] as f64);
    }
    v[STAND_STRAIGHT] = Some(1.);
    v[BODY_SIZE] = Some(100.);
    for row in [RANDOM_FACE, RESET_FACE, RESET_CLOTHES_FIT, BOUNCE_OFF] {
        v[row] = Some(0.);
    }
    v[CHEST_PHYSICS] = Some(crate::soft_body::GAME_LEVEL as f64);
    v[BUTT_PHYSICS] = Some(crate::soft_body::GAME_LEVEL as f64);
    v[OPACITY] = Some(100.);
    v[CLEAN_UP] = Some(0.);
    for i in OUTFIT_RANDOM..=OUTFIT_ACCESSORIES {
        v[i] = None;
    }
    for i in HATS_ROW..=HAIR_ROW {
        v[i] = None;
    }
    for i in [
        DRESSES_ROW, COVERALLS_ROW, SWIMSUITS_ROW, VESTS_ROW, BODY_ARMOR_ROW, HEADPHONES_ROW,
    ] {
        v[i] = None;
    }
    v[SPECIAL_ABILITY] = Some(0.);
    v[EXPLOSIVE_MELEE] = None;
    v[ADD_CASH] = Some(CASH[CASH_DEFAULT].0 as f64);
    v[ADD_BANK] = None;
    v[NOCLIP_BASE_SPEED] = Some(5.0);
    v[NOCLIP_SPRINT_SPEED] = Some(20.0);
    v[NOCLIP_FAST_MULTIPLIER] = Some(4.0);
    v[NOCLIP_SLOW_MULTIPLIER] = Some(0.25);
    v[NOCLIP_SPRINT_TOGGLE] = Some(1.0);
    v[NOCLIP_PAD_SENSITIVITY] = Some(135.0);
    v[NOCLIP_PAD_DEADZONE] = Some(0.15);
    v[NOCLIP_INVERT_Y] = Some(0.0);
    v[INCLUDE_NPCS_ROW] = Some(0.);
    v[FIRST_PERSON_ENABLED] = Some(0.);
    v[FIRST_PERSON_IN_VEHICLES] = Some(0.);
    v[FIRST_PERSON_STATUS] = Some(0.);
    v[FIRST_PERSON_FOV_FOOT] = Some(0.);
    v[FIRST_PERSON_FOV_VEHICLE] = Some(0.);
    v[FIRST_PERSON_FOV_RESET] = Some(0.);
    v[ARMOUR_VEST] = Some(0.);
    v[REMOVE_ARMOUR] = Some(0.);
    v[ARMOUR_INFO] = Some(0.);
    v[EVERYONE_IGNORES] = Some(0.);
    v[JUMP_HEIGHT] = Some(5.);
    v[EXPLOSIVE_LANDING] = Some(0.);
    v[CASH_AMOUNT] = Some(crate::wallet::CASH_STEPS[crate::wallet::CASH_DEFAULT_IDX] as f64);
    v[CASH_ADD] = Some(0.);
    v[BANK_AMOUNT] = Some(crate::wallet::BANK_STEPS[crate::wallet::BANK_DEFAULT_IDX] as f64);
    v[BANK_ADD] = Some(0.);
    v[CLEAR_WANTED] = Some(0.);
    v[CLEAR_CRIME_RECORD] = Some(0.);
    v[CLEAR_HEAT] = Some(0.);
    v[CLEAR_WITNESSES] = Some(0.);
    v[CRIMES_NO_STARS] = Some(0.);
    for i in PROTAGONIST_CURRENT..=CRIMINAL_LOCK {
        v[i] = Some(0.);
    }
    v[RELATIONSHIP_STATUS] = Some(0.);
    v[RELATIONSHIP_REFRESH] = Some(0.);
    v[RELATIONSHIP_TARGET] = Some(relationship::DEFAULT_TARGET as f64);
    v[RELATIONSHIP_APPLY] = Some(0.);
    v[RELATIONSHIP_LOCK] = Some(0.);
    v
}

// Independent build presets: names and muscle/fat offsets are our own.
pub const BUILDS: [(&str, i16, i16); 5] = [
    ("Slender", 0, -30),
    ("Toned", 25, -15),
    ("Bodybuilder", 65, -5),
    ("Champion", 90, 20),
    ("Broad", 15, 60),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ShapeRow {
    Macro(u8),
    Control(usize),
    Region { region: usize, kind: u8 },
}

fn shape_row(i: usize) -> Option<ShapeRow> {
    if i == PHYSIQUE {
        return Some(ShapeRow::Macro(crate::physique::KIND_MUSCLE));
    }
    if i == PHYSIQUE_WEIGHT {
        return Some(ShapeRow::Macro(crate::physique::KIND_FAT));
    }
    if let Some(index) = SHAPE_CONTROLS.iter().position(|&id| id == i) {
        return Some(ShapeRow::Control(index));
    }
    for (region, rows) in FINE_TUNE_ROWS.iter().enumerate() {
        if rows[0] == i {
            return Some(ShapeRow::Region {
                region,
                kind: crate::physique::KIND_MUSCLE,
            });
        }
        if rows[1] == i {
            return Some(ShapeRow::Region {
                region,
                kind: crate::physique::KIND_FAT,
            });
        }
    }
    None
}

fn shape_kind(row: ShapeRow) -> u8 {
    match row {
        ShapeRow::Macro(kind) => kind,
        ShapeRow::Control(index) => crate::physique::CONTROLS[index].kind,
        ShapeRow::Region { kind, .. } => kind,
    }
}

fn shape_limit(kind: u8) -> f64 {
    if kind == crate::physique::KIND_MUSCLE { 40. } else { 100. }
}

fn shape_rows_all() -> impl Iterator<Item = usize> {
    [PHYSIQUE, PHYSIQUE_WEIGHT]
        .into_iter()
        .chain(SHAPE_CONTROLS)
        .chain(FINE_TUNE_ROWS.into_iter().flatten())
}

fn fine_tune_i18n_key(i: usize) -> Option<&'static str> {
    for rows in FINE_TUNE_ROWS {
        if rows[0] == i {
            return Some("Body / Muscle");
        }
        if rows[1] == i {
            return Some("Body / Fat");
        }
    }
    None
}

fn shape_bounded(row: ShapeRow, v: f64) -> f64 {
    let (lo, hi) = match shape_kind(row) {
        crate::physique::KIND_MUSCLE => (-40., 100.),
        _ => (-100., 100.),
    };
    v.round().clamp(lo, hi)
}

/// Next 5% step in the given direction, always landing on a multiple of 5.
fn shape_step_value(v: f64, up: bool, kind: u8) -> f64 {
    let next = if up {
        (v / 5.).floor() * 5. + 5.
    } else {
        (v / 5.).ceil() * 5. - 5.
    };
    let (lo, hi) = if kind == crate::physique::KIND_MUSCLE { (-40., 100.) } else { (-100., 100.) };
    next.clamp(lo, hi)
}

fn levels_from_values(values: &[Option<f64>; ROW_COUNT]) -> crate::physique::Levels {
    std::array::from_fn(|index| {
        let row = SHAPE_CONTROLS[index];
        let raw = values.get(row).copied().flatten().unwrap_or(0.);
        crate::physique::bounded(index, raw.round().clamp(-100., 100.) as i16)
    })
}

/// Writes `levels` back into the shape slider rows and their derived averages.
/// In live mode missing/unavailable rows stay unavailable.
fn refresh_shape_values(m: &mut Menu, levels: crate::physique::Levels) {
    let live = m.live;
    let present: [bool; crate::physique::CONTROL_COUNT] = std::array::from_fn(|index| {
        !live || m.tabs.player.values[SHAPE_CONTROLS[index]].is_some()
    });
    for index in 0..crate::physique::CONTROL_COUNT {
        let row = SHAPE_CONTROLS[index];
        if present[index] {
            m.tabs.player.values[row] = Some(f64::from(levels[index]));
        }
    }
    for (kind, row) in [
        (crate::physique::KIND_MUSCLE, PHYSIQUE),
        (crate::physique::KIND_FAT, PHYSIQUE_WEIGHT),
    ] {
        let any = crate::physique::CONTROLS
            .iter()
            .enumerate()
            .any(|(i, c)| c.kind == kind && present[i]);
        m.tabs.player.values[row] = any
            .then(|| crate::physique::macro_level(&levels, kind).map(|v| v.round()))
            .flatten();
    }
    for (region, rows) in FINE_TUNE_ROWS.into_iter().enumerate() {
        for (slot, kind) in [
            (0usize, crate::physique::KIND_MUSCLE),
            (1usize, crate::physique::KIND_FAT),
        ] {
            let any = crate::physique::CONTROLS.iter().enumerate().any(|(i, c)| {
                c.group == region && c.kind == kind && present[i]
            });
            m.tabs.player.values[rows[slot]] = any
                .then(|| crate::physique::region_level(&levels, region, kind).map(|v| v.round()))
                .flatten();
        }
    }
}

fn mark_shape_dirty(m: &mut Menu, levels: crate::physique::Levels) {
    refresh_shape_values(m, levels);
    if m.live && (m.tabs.player.custom_shape || crate::physique::session_only()) {
        return;
    }
    for row in shape_rows_all() {
        if let Some(v) = m.tabs.player.values[row] {
            m.tabs.player.dirty[row] = Some(v);
        }
    }
}

fn build_shape_levels(
    m: &Menu,
    mutate: impl FnOnce(&mut crate::physique::Levels),
) -> crate::physique::Levels {
    let mut levels = if m.live {
        crate::physique::ui_snapshot().levels
    } else {
        levels_from_values(&m.tabs.player.values)
    };
    mutate(&mut levels);
    crate::physique::clamp_levels(levels)
}

fn face_index(i: usize) -> Option<usize> {
    if (FACE_ROW_BASE..FIT_ROW_BASE).contains(&i) { Some(i - FACE_ROW_BASE) } else { None }
}
fn fit_index(i: usize) -> Option<usize> {
    if (FIT_ROW_BASE..BOUNCE_ROW_BASE).contains(&i) { Some(i - FIT_ROW_BASE) } else { None }
}
fn bounce_index(i: usize) -> Option<usize> {
    if (BOUNCE_ROW_BASE..STAND_STRAIGHT).contains(&i) { Some(i - BOUNCE_ROW_BASE) } else { None }
}
fn bounce_step(index: usize, v: f64, up: bool) -> f64 {
    let d = if index < 2 { 10.0 } else { 5.0 };
    let hi = crate::body_pose::BOUNCE_MAX.get(index).copied().unwrap_or(0.0) as f64;
    (v + if up { d } else { -d }).clamp(0.0, hi)
}
fn face_step(v: f64, up: bool) -> f64 {
    (v + if up { 5.0 } else { -5.0 }).clamp(-100.0, 100.0)
}
fn fit_step(index: usize, v: f64, up: bool) -> f64 {
    let lo = crate::body_pose::FIT_LO.get(index).copied().unwrap_or(-6.0) as f64;
    let hi = crate::body_pose::FIT_HI as f64;
    (v + if up { 0.5 } else { -0.5 }).clamp(lo, hi)
}
fn pose_settings_from_values(values: &[Option<f64>; ROW_COUNT]) -> crate::body_pose::Settings {
    let mut s = crate::body_pose::Settings::default();
    for i in 0..crate::body_pose::FACE_COUNT {
        s.face[i] = values[FACE_ROW_BASE + i].unwrap_or(0.0) as f32;
    }
    for i in 0..crate::body_pose::FIT_COUNT {
        s.fit[i] = values[FIT_ROW_BASE + i].unwrap_or(0.0) as f32;
    }
    for i in 0..crate::body_pose::BOUNCE_COUNT {
        s.bounce[i] = values[BOUNCE_ROW_BASE + i]
            .unwrap_or(crate::body_pose::BOUNCE_DEFAULTS[i] as f64) as f32;
    }
    s.stand = values[STAND_STRAIGHT].unwrap_or(1.0) != 0.0;
    s
}
fn sync_body_pose(m: &Menu) {
    if m.live {
        crate::body_pose::set_settings(pose_settings_from_values(&m.tabs.player.values));
    }
}
fn set_bounce_defaults(m: &mut Menu) {
    for (i, &row) in BOUNCE_ROWS.iter().enumerate() {
        let v = crate::body_pose::BOUNCE_DEFAULTS[i] as f64;
        if m.tabs.player.values[row].is_some() || !m.live {
            m.tabs.player.values[row] = Some(v);
            m.tabs.player.dirty[row] = Some(v);
        }
    }
}
fn set_face_zero(m: &mut Menu) {
    for &row in &FACE_ROWS {
        if m.tabs.player.values[row].is_some() || !m.live {
            m.tabs.player.values[row] = Some(0.);
            m.tabs.player.dirty[row] = Some(0.);
        }
    }
}
fn set_fit_zero(m: &mut Menu) {
    for &row in &FIT_ROWS {
        if m.tabs.player.values[row].is_some() || !m.live {
            m.tabs.player.values[row] = Some(0.);
            m.tabs.player.dirty[row] = Some(0.);
        }
    }
}
fn set_size_rows(m: &mut Menu, pct: f64) {
    let pct = pct.round().clamp(0., 255.);
    if m.tabs.player.values[SIZE].is_some() || !m.live {
        m.tabs.player.values[SIZE] = Some(pct);
        m.tabs.player.dirty[SIZE] = Some(pct);
    }
    if m.tabs.player.values[BODY_SIZE].is_some() || !m.live {
        m.tabs.player.values[BODY_SIZE] = Some(pct);
        m.tabs.player.dirty[BODY_SIZE] = Some(pct);
    }
}

pub fn is_switch(i: usize) -> bool {
    matches!(
        i,
        0 | 5
            | 10..=17
            | PLAYER_INVINCIBLE
            | PLAYER_NO_POLICE
            | PROT_BULLETS..=PROT_MELEE
            | KEEP_VITALS
            | SUPER_JUMP
            | NEVER_RAGDOLL
            | STAY_ON_VEHICLES
            | UNLIMITED_STAMINA
            | FAST_SWIM
            | UNLIMITED_BREATH
            | NO_GRAVITY
            | NO_COLLISION
            | FREEZE_SELF
            | NOCLIP
            | SPECIAL_ABILITY
            | EXPLOSIVE_MELEE
            | NOCLIP_SPRINT_TOGGLE
            | NOCLIP_INVERT_Y
            | INCLUDE_NPCS_ROW
            | FIRST_PERSON_ENABLED
            | FIRST_PERSON_IN_VEHICLES
            | EVERYONE_IGNORES
            | EXPLOSIVE_LANDING
            | CRIMES_NO_STARS
            | CRIMINAL_LOCK
            | RELATIONSHIP_LOCK
            | STAND_STRAIGHT
    )
}
pub fn is_action(i: usize) -> bool {
    matches!(
        i,
        PLAYER_RESTORE_VITALS
            | LAUNCH_UP
            | CLEAN_UP
            | PHYSIQUE_APPLY
            | PHYSIQUE_RESTORE
            | RESTORE_STORY_OUTFIT
            | OUTFIT_RANDOM
            | ARMOUR_VEST
            | REMOVE_ARMOUR
            | CASH_ADD
            | BANK_ADD
            | CLEAR_WANTED
            | CLEAR_CRIME_RECORD
            | CLEAR_HEAT
            | CLEAR_WITNESSES
            | PROTAGONIST_REFRESH
            | PROTAGONIST_SWAP
            | PROTAGONIST_JASON
            | PROTAGONIST_LUCIA
            | CRIMINAL_APPLY
            | CRIMINAL_RESET
            | RELATIONSHIP_REFRESH
            | RELATIONSHIP_APPLY
            | FIRST_PERSON_FOV_RESET
            | RESTORE_RANKS
            | RESET_PHYSIQUE
            | RANDOM_BODY
            | RESET_BODY
            | RESET_EVERYTHING
            | RESET_CHEST..=RESET_REGION_BACK_NECK
            | RANDOM_FACE
            | RESET_FACE
            | RESET_CLOTHES_FIT
            | BOUNCE_OFF
    )
}
/// Player rows that are settings saved in `[Player]` of ModMenu.ini.
pub fn player_saved(i: usize) -> bool {
    shape_row(i).is_some()
        || (FACE_ROW_BASE..=BODY_SIZE).contains(&i)
        || matches!(
            i,
            // WantedLevel is session-only: it must start at 0 after a restart and
            // is never written to or restored from ModMenu.ini. Keep Never Wanted
            // (PLAYER_NO_POLICE) and Invincible persisted.
            PLAYER_INVINCIBLE..PLAYER_WANTED_LEVEL
                | PROT_BULLETS..=PROT_MELEE
                | KEEP_VITALS
                | RUN_SPEED
                | SUPER_JUMP
                | NEVER_RAGDOLL
                | STAY_ON_VEHICLES
                | UNLIMITED_STAMINA
                | UNLIMITED_BREATH
                | NO_GRAVITY
                | NO_COLLISION
                | FREEZE_SELF
                | NOCLIP
                | ADD_CASH
                | SIZE
                | STANCE
                | CHEST_PHYSICS
                | BUTT_PHYSICS
                | OPACITY
                | SPECIAL_ABILITY
                | EVERYONE_IGNORES
                | JUMP_HEIGHT
                | EXPLOSIVE_LANDING
                | CRIMES_NO_STARS
                | CASH_AMOUNT
                | BANK_AMOUNT
                | CRIMINAL_CHARACTER
                | CRIMINAL_TIER
                | RELATIONSHIP_TARGET
        )
}

fn clothing_kind_for_row(i: usize) -> Option<engine::ClothingType> {
    match i {
        OUTFIT_JASON => Some(engine::ClothingType::Outfits),
        OUTFIT_LUCIA => Some(engine::ClothingType::Tops),
        OUTFIT_OTHER => Some(engine::ClothingType::Bottoms),
        OUTFIT_SHOES => Some(engine::ClothingType::Shoes),
        OUTFIT_ACCESSORIES => Some(engine::ClothingType::Accessories),
        HATS_ROW => Some(engine::ClothingType::Hats),
        GLASSES_ROW => Some(engine::ClothingType::Glasses),
        GLOVES_ROW => Some(engine::ClothingType::Gloves),
        BAGS_ROW => Some(engine::ClothingType::Bags),
        JEWELLERY_ROW => Some(engine::ClothingType::Jewellery),
        MASKS_ROW => Some(engine::ClothingType::Masks),
        SOCKS_ROW => Some(engine::ClothingType::Socks),
        HAIR_ROW => Some(engine::ClothingType::Hair),
        DRESSES_ROW => Some(engine::ClothingType::Dresses),
        COVERALLS_ROW => Some(engine::ClothingType::Coveralls),
        SWIMSUITS_ROW => Some(engine::ClothingType::Swimsuits),
        VESTS_ROW => Some(engine::ClothingType::Vests),
        BODY_ARMOR_ROW => Some(engine::ClothingType::BodyArmor),
        HEADPHONES_ROW => Some(engine::ClothingType::Headphones),
        _ => None,
    }
}
fn clothing_row(kind: engine::ClothingType) -> usize {
    match kind {
        engine::ClothingType::Outfits => OUTFIT_JASON,
        engine::ClothingType::Tops => OUTFIT_LUCIA,
        engine::ClothingType::Bottoms => OUTFIT_OTHER,
        engine::ClothingType::Shoes => OUTFIT_SHOES,
        engine::ClothingType::Accessories => OUTFIT_ACCESSORIES,
        engine::ClothingType::Hats => HATS_ROW,
        engine::ClothingType::Glasses => GLASSES_ROW,
        engine::ClothingType::Gloves => GLOVES_ROW,
        engine::ClothingType::Bags => BAGS_ROW,
        engine::ClothingType::Jewellery => JEWELLERY_ROW,
        engine::ClothingType::Masks => MASKS_ROW,
        engine::ClothingType::Socks => SOCKS_ROW,
        engine::ClothingType::Hair => HAIR_ROW,
        engine::ClothingType::Dresses => DRESSES_ROW,
        engine::ClothingType::Coveralls => COVERALLS_ROW,
        engine::ClothingType::Swimsuits => SWIMSUITS_ROW,
        engine::ClothingType::Vests => VESTS_ROW,
        engine::ClothingType::BodyArmor => BODY_ARMOR_ROW,
        engine::ClothingType::Headphones => HEADPHONES_ROW,
    }
}

pub fn step(i: usize, v: f64, up: bool) -> f64 {
    if matches!(i, FIRST_PERSON_FOV_FOOT | FIRST_PERSON_FOV_VEHICLE) {
        let cur = if !v.is_finite() || v <= 0. {
            0
        } else {
            v.round().clamp(40., 100.) as i32
        };
        if up {
            return if cur == 0 { 40. } else { (cur + 1).min(100) as f64 };
        }
        return if cur <= 40 { 0. } else { (cur - 1) as f64 };
    }
    if i == OPACITY {
        // Only the four real opacity levels are offered (0/33/67/100 %).
        let v = v.clamp(0., 100.);
        let cur = engine::opacity_level_index(v.round() as u32);
        let cur_val = engine::OPACITY_LEVEL_PCT[cur] as f64;
        if up && v < cur_val {
            return cur_val;
        }
        if !up && v > cur_val {
            return cur_val;
        }
        let next = if up {
            (cur + 1).min(engine::OPACITY_LEVEL_COUNT - 1)
        } else {
            cur.saturating_sub(1)
        };
        return engine::OPACITY_LEVEL_PCT[next] as f64;
    }
    if i == SIZE || i == BODY_SIZE {
        let cur = engine::normalize_size_pct(v.round().clamp(0., 255.) as u32) as i32;
        let next = if up { (cur + 10).min(200) } else { (cur - 10).max(50) };
        return next as f64;
    }
    if face_index(i).is_some() {
        return face_step(v, up);
    }
    if let Some(index) = fit_index(i) {
        return fit_step(index, v, up);
    }
    if let Some(index) = bounce_index(i) {
        return bounce_step(index, v, up);
    }
    if let Some(row) = shape_row(i) {
        return shape_step_value(v, up, shape_kind(row));
    }
    if RANK_ROWS.contains(&i) {
        let cur = v.round().clamp(0., crate::physique::RANK_MAX as f64) as i32;
        let next = (cur + if up { 1 } else { -1 }).clamp(0, crate::physique::RANK_MAX);
        return f64::from(next);
    }
    if i == APPLY_BUILD {
        let len = BUILDS.len();
        let cur = v.round().clamp(0., (len - 1) as f64) as usize;
        return cycle_index(len, cur, up) as f64;
    }
    let x = (v * 1000.).round() as i32;
    let base = x - i32::from(!up);
    let (min, max, d) = match i {
        1 | 2 | NOCLIP_BASE_SPEED | NOCLIP_SPRINT_SPEED => (
            500,
            500000,
            match base {
                ..10000 => 500,
                ..50000 => 1000,
                ..100000 => 5000,
                _ => 25000,
            },
        ),
        3 | NOCLIP_FAST_MULTIPLIER => (500, 50000, 500),
        4 | NOCLIP_SLOW_MULTIPLIER => (50, 5000, 50),
        6 => {
            if up && x == 0 {
                return 10.;
            }
            if !up && x <= 10000 {
                return 0.;
            }
            (10000, 140000, 5000)
        }
        7 => (5, 5000, if base < 200 { 5 } else { 50 }),
        8 | NOCLIP_PAD_SENSITIVITY => (5000, 720000, 5000),
        9 | NOCLIP_PAD_DEADZONE => (0, 950, 10),
        PLAYER_WANTED_LEVEL => (0, 6000, 1000),
        RUN_SPEED => (1000, engine::run_speed_cap_milli() as i32, 50),
        JUMP_HEIGHT => (2000, 50000, 1000),
        RELATIONSHIP_TARGET => (0, 100_000, 5_000),
        _ => return if up { 1. } else { 0. },
    };
    (x + if up { d } else { -d }).clamp(min, max) as f64 / 1000.
}

pub fn fraction(i: usize, v: f64) -> f32 {
    if let Some(row) = shape_row(i) {
        // Keep the story baseline at the midpoint even for the shorter negative muscle range.
        let limit = if v < 0. { shape_limit(shape_kind(row)) } else { 100. };
        return (0.5 + 0.5 * v / limit).clamp(0., 1.) as f32;
    }
    if face_index(i).is_some() {
        return ((v + 100.0) / 200.0).clamp(0., 1.) as f32;
    }
    if let Some(index) = fit_index(i) {
        let lo = crate::body_pose::FIT_LO.get(index).copied().unwrap_or(-6.0) as f64;
        let hi = crate::body_pose::FIT_HI as f64;
        return ((v - lo) / (hi - lo)).clamp(0., 1.) as f32;
    }
    if let Some(index) = bounce_index(i) {
        let hi = crate::body_pose::BOUNCE_MAX.get(index).copied().unwrap_or(1.0) as f64;
        return (v / hi).clamp(0., 1.) as f32;
    }
    if i == BODY_SIZE {
        return fraction(SIZE, v);
    }
    if i == STAND_STRAIGHT {
        return if v != 0. { 1.0 } else { 0.0 };
    }
    if RANK_ROWS.contains(&i) {
        return (v / crate::physique::RANK_MAX as f64).clamp(0., 1.) as f32;
    }
    let (lo, hi): (f64, f64) = match i {
        1 | 2 | NOCLIP_BASE_SPEED | NOCLIP_SPRINT_SPEED => (0.5, 500.),
        3 | NOCLIP_FAST_MULTIPLIER => (0.5, 50.),
        4 | NOCLIP_SLOW_MULTIPLIER => (0.05, 5.),
        6 => (10., 140.),
        FIRST_PERSON_FOV_FOOT | FIRST_PERSON_FOV_VEHICLE => (40., 100.),
        7 => (0.005, 5.),
        8 | NOCLIP_PAD_SENSITIVITY => (5., 720.),
        9 | NOCLIP_PAD_DEADZONE => (0., 0.95),
        PLAYER_WANTED_LEVEL => (0., 6.),
        RUN_SPEED => (1., engine::run_speed_slider_max()),
        SIZE => (50., 200.),
        OPACITY => (0., 100.),
        JUMP_HEIGHT => (2., 50.),
        RELATIONSHIP_TARGET => (0., 100.),
        _ => return 0.,
    };
    let v = v.clamp(lo, hi);
    if matches!(i, 1..=4 | 7 | NOCLIP_BASE_SPEED..=NOCLIP_SLOW_MULTIPLIER) {
        ((v / lo).ln() / (hi / lo).ln()) as f32
    } else {
        ((v - lo) / (hi - lo)) as f32
    }
}
pub fn display(i: usize, v: f64) -> String {
    if matches!(i, 6 | FIRST_PERSON_FOV_FOOT | FIRST_PERSON_FOV_VEHICLE) && v == 0. {
        return "Game".into();
    }
    if shape_row(i).is_some() || face_index(i).is_some() {
        return if v == 0. { "0%".into() } else { format!("{v:+.0}%") };
    }
    if fit_index(i).is_some() {
        return if v == 0. { "0 cm".into() } else { format!("{v:+.1} cm") };
    }
    if bounce_index(i).is_some() {
        return format!("{v:.0}%");
    }
    if i == BODY_SIZE {
        return display(SIZE, v);
    }
    if RANK_ROWS.contains(&i) {
        return format!("{v:.0} / 10");
    }
    if i == APPLY_BUILD {
        let idx = v.round().clamp(0., (BUILDS.len() - 1) as f64) as usize;
        return BUILDS[idx].0.into();
    }
    let unit = match i {
        1 | 2 | NOCLIP_BASE_SPEED | NOCLIP_SPRINT_SPEED => " m/s",
        3 | 4 | RUN_SPEED | NOCLIP_FAST_MULTIPLIER | NOCLIP_SLOW_MULTIPLIER => "×",
        6 => "°",
        FIRST_PERSON_FOV_FOOT | FIRST_PERSON_FOV_VEHICLE => "°",
        8 | NOCLIP_PAD_SENSITIVITY => "°/s",
        9 | OPACITY | SIZE | NOCLIP_PAD_DEADZONE => "%",
        JUMP_HEIGHT => " m",
        _ => "",
    };
    format!(
        "{}{unit}",
        number(if matches!(i, 9 | NOCLIP_PAD_DEADZONE) { 100. * v } else { v })
    )
}

fn noclip_row(i: usize) -> bool {
    (NOCLIP_BASE_SPEED..=NOCLIP_INVERT_Y).contains(&i)
}
fn first_person_row(i: usize) -> bool {
    matches!(
        i,
        FIRST_PERSON_ENABLED
            | FIRST_PERSON_IN_VEHICLES
            | FIRST_PERSON_STATUS
            | FIRST_PERSON_FOV_FOOT
            | FIRST_PERSON_FOV_VEHICLE
            | FIRST_PERSON_FOV_RESET
    )
}

/// Rows stored in their own INI sections ([Freecam]/[LongGunCarry]/[ClothingHider]/[NoClip]/[FirstPerson]).
fn config_row(i: usize) -> bool {
    FREECAM_ROWS.contains(&i)
        || FREECAM_VALUE_ONLY_ROWS.contains(&i)
        || matches!(
            i,
            LONG_GUNS_ROW
                | UNDRESS_ROW
                | NO_HAT_ROW
                | NO_GLASSES_ROW
                | INCLUDE_NPCS_ROW
                | FIRST_PERSON_ENABLED
                | FIRST_PERSON_IN_VEHICLES
                | FIRST_PERSON_FOV_FOOT
                | FIRST_PERSON_FOV_VEHICLE
        )
        || noclip_row(i)
}

/// Rows whose persisted value or live effect Reset to Defaults restores.
pub fn is_resettable_row(i: usize) -> bool {
    config_row(i)
        || matches!(
            i,
            PLAYER_INVINCIBLE..=PLAYER_WANTED_LEVEL
                | PROT_BULLETS..=PROT_MELEE
                | KEEP_VITALS
                | RUN_SPEED
                | SUPER_JUMP
                | NEVER_RAGDOLL
                | STAY_ON_VEHICLES
                | UNLIMITED_STAMINA
                | UNLIMITED_BREATH
                | NO_GRAVITY
                | NO_COLLISION
                | FREEZE_SELF
                | NOCLIP
                | SIZE
                | STANCE
                | OPACITY
                | SPECIAL_ABILITY
                | EVERYONE_IGNORES
                | JUMP_HEIGHT
                | EXPLOSIVE_LANDING
                | CRIMES_NO_STARS
                | CRIMINAL_LOCK
                | CHEST_PHYSICS
                | BUTT_PHYSICS
                | CASH_AMOUNT
                | BANK_AMOUNT
        )
        || shape_row(i).is_some()
        || (FACE_ROW_BASE..=BODY_SIZE).contains(&i)
}

pub fn encode(i: usize, v: f64) -> (&'static str, String) {
    let section = match i {
        14 => "LongGunCarry",
        15..18 => "ClothingHider",
        INCLUDE_NPCS_ROW => "ClothingHider",
        i if noclip_row(i) => "NoClip",
        i if first_person_row(i) => "FirstPerson",
        CHEST_PHYSICS | BUTT_PHYSICS | PHYSIQUE_WEIGHT..=CHEST_LEVEL => "Player",
        i if shape_row(i).is_some() => "Player",
        FACE_ROW_BASE..=BOUNCE_OFF => "Player",
        _ => "Freecam",
    };
    (
        section,
        if (i < 14 || noclip_row(i) || first_person_row(i)) && i != INCLUDE_NPCS_ROW && is_switch(i) {
            (v != 0.).to_string()
        } else {
            number(v)
        },
    )
}

fn removed_ui_row(i: usize) -> bool {
    // Removed from the UI (old Extras rows, balance rows, Remove/Set Cash and
    // Set Bank); ids stay stable so old INI/favourite entries are ignored.
    matches!(
        i,
        EXPLOSIVE_MELEE
            | ADD_BANK
            | CASH_BALANCE
            | BANK_BALANCE
            | CASH_REMOVE
            | CASH_SET
            | BANK_SET
    )
}

fn hidden_ui_row(i: usize) -> bool {
    // ADD_CASH is no longer shown (Cash page supersedes it) but keeps its
    // legacy token/INI compatibility; removed rows drop old tokens.
    removed_ui_row(i) || i == ADD_CASH
}

fn row_owner_token(index: usize) -> Option<&'static str> {
    if removed_ui_row(index) {
        return None;
    }
    match index {
        0..14 => Some("Freecam"),
        14 => Some("LongGuns"),
        15..18 | INCLUDE_NPCS_ROW => Some("Clothing"),
        HATS_ROW..=HAIR_ROW
        | DRESSES_ROW..=HEADPHONES_ROW
        | CHEST_PHYSICS
        | BUTT_PHYSICS
        | PHYSIQUE_WEIGHT..=CHEST_LEVEL
        | CHEST_FAT..=RESET_REGION_BACK_NECK
        | FACE_ROW_BASE..=BOUNCE_OFF
        | RESTORE_STORY_OUTFIT
        | ARMOUR_VEST..=BANK_SET
        | CLEAR_WANTED..=CRIMES_NO_STARS
        | PROTAGONIST_CURRENT..=RELATIONSHIP_LOCK => Some("Player"),
        18..NOCLIP_BASE_SPEED | STAY_ON_VEHICLES => Some("Player"),
        i if noclip_row(i) => Some("NoClip"),
        i if first_person_row(i) => Some("FirstPerson"),
        _ => None,
    }
}

const WALLET_CAP_HINT: &str = "Maximum $20,000";
const BANK_CAP_HINT: &str = "Maximum $2,000,000";

fn cash_action_label(
    lang: crate::i18n::Language,
    i: usize,
    cash: Option<i64>,
    bank: Option<i64>,
) -> String {
    let raw = ROWS.get(i).map(|r| r.1).unwrap_or("");
    let hint = match i {
        CASH_ADD if cash.is_some_and(|v| v >= crate::wallet::WALLET_CAP) => Some(WALLET_CAP_HINT),
        BANK_ADD if bank.is_some_and(|v| v >= crate::wallet::BANK_CAP) => Some(BANK_CAP_HINT),
        _ => None,
    };
    match hint {
        Some(hint) => format!(
            "{}  ({})",
            crate::i18n::tr(lang, raw),
            crate::i18n::tr(lang, hint)
        ),
        None => raw.to_string(),
    }
}

fn row_view_for(m: &Menu, i: usize) -> RowView {
    let label = if i == CASH_ADD || i == BANK_ADD {
        cash_action_label(
            m.language,
            i,
            crate::wallet::cash_readback(),
            crate::wallet::bank_readback(),
        )
    } else {
        ROWS.get(i).map(|r| r.1).unwrap_or("").to_string()
    };
    let value = m.tabs.player.values.get(i).copied().flatten();
    // Reset FOV is an action, never a stored value: it must stay available.
    let available = value.is_some() || i == FIRST_PERSON_FOV_RESET;
    let v = value.unwrap_or(0.);
    if i == FIRST_PERSON_STATUS {
        let status = if m.live {
            crate::first_person::status_label()
        } else if m.tabs.player.values[FIRST_PERSON_ENABLED] == Some(1.) {
            "View: First person"
        } else {
            "View: Off"
        };
        return RowView::new(status, Widget::Plain, available);
    }
    if i == PHYSIQUE && !available && m.live && crate::physique::unavailable_notice() {
        return RowView::new(label, Widget::Choice { text: "Unavailable".into() }, false);
    }
    let widget = if i == ARMOUR_INFO {
        Widget::Choice { text: crate::player_plus::armour_text() }
    } else if i == PROTAGONIST_CURRENT {
        Widget::Choice { text: protagonist::current_label().into() }
    } else if i == PROTAGONIST_PARTNER {
        Widget::Choice { text: protagonist::partner_label().into() }
    } else if i == CRIMINAL_JASON_STATUS {
        Widget::Choice {
            text: criminal_profile::format_reading_text(
                criminal_profile::reading_jason(),
                m.language,
            ),
        }
    } else if i == CRIMINAL_LUCIA_STATUS {
        Widget::Choice {
            text: criminal_profile::format_reading_text(
                criminal_profile::reading_lucia(),
                m.language,
            ),
        }
    } else if i == CRIMINAL_CHARACTER {
        let idx = v
            .round()
            .clamp(0., (criminal_profile::CHARACTER_CHOICES.len() - 1) as f64)
            as usize;
        Widget::Choice {
            text: criminal_profile::CHARACTER_CHOICES[idx].into(),
        }
    } else if i == CRIMINAL_TIER {
        let idx = v
            .round()
            .clamp(0., (criminal_profile::Tier::ALL.len() - 1) as f64) as usize;
        Widget::Choice {
            text: criminal_profile::Tier::from_index(idx).label().into(),
        }
    } else if i == RELATIONSHIP_STATUS {
        Widget::Choice {
            text: relationship::format_status_text(relationship::snapshot(), m.language),
        }
    } else if i == CASH_AMOUNT {
        Widget::Choice { text: crate::wallet::cash_step_text(m.tabs.player.cash_step) }
    } else if i == BANK_AMOUNT {
        Widget::Choice { text: crate::wallet::bank_step_text(m.tabs.player.bank_step) }
    } else if i == ADD_CASH {
        Widget::Choice { text: CASH[m.tabs.player.cash_choice].1.into() }
    } else if i == STANCE {
        let idx = v.round().clamp(0., (engine::STANCE_CHOICES.len() - 1) as f64) as usize;
        Widget::Choice { text: engine::STANCE_CHOICES[idx].into() }
    } else if shape_row(i).is_some() {
        Widget::Slider {
            fraction: fraction(i, v),
            text: if v == 0. { "0%".into() } else { format!("{v:+.0}%") },
            show_handle: true,
        }
    } else if face_index(i).is_some() || fit_index(i).is_some() || bounce_index(i).is_some() {
        Widget::Slider {
            fraction: fraction(i, v),
            text: display(i, v),
            show_handle: true,
        }
    } else if i == BODY_SIZE {
        Widget::Slider {
            fraction: fraction(SIZE, v),
            text: display(SIZE, v),
            show_handle: true,
        }
    } else if RANK_ROWS.contains(&i) {
        Widget::Slider {
            fraction: fraction(i, v),
            text: format!("{v:.0} / 10"),
            show_handle: true,
        }
    } else if i == APPLY_BUILD {
        let idx = v.round().clamp(0., (BUILDS.len() - 1) as f64) as usize;
        Widget::Choice { text: BUILDS[idx].0.into() }
    } else if matches!(
        i,
        PHYSIQUE_APPLY | RANDOM_BODY | RANDOM_FACE
    ) {
        Widget::Action { verb: "Apply" }
    } else if matches!(
        i,
        PHYSIQUE_RESTORE | RESTORE_RANKS | RESTORE_STORY_OUTFIT
    ) {
        Widget::Action { verb: "Restore" }
    } else if matches!(
        i,
        FIRST_PERSON_FOV_RESET
            | RESET_PHYSIQUE
            | RESET_BODY
            | RESET_EVERYTHING
            | RESET_CHEST..=RESET_REGION_BACK_NECK
            | RESET_FACE
            | RESET_CLOTHES_FIT
            | BOUNCE_OFF
    ) {
        Widget::Action { verb: "Reset" }
    } else if i == CHEST_PHYSICS || i == BUTT_PHYSICS {
        let idx = v
            .round()
            .clamp(0., (crate::soft_body::CHOICES.len() - 1) as f64) as usize;
        Widget::Choice { text: crate::soft_body::level_label(idx).into() }
    } else if let Some(kind) = clothing_kind_for_row(i) {
        let st = &m.tabs.player;
        let idx = st.outfit_idx[kind.index()];
        let text = if !m.live || st.outfit_rev == 0 {
            let snap = engine::outfit_snapshot();
            engine::clothing_choice_text(&snap, kind, idx)
        } else {
            wardrobe::choice_text_cached(st, kind, idx)
        };
        Widget::Choice { text }
    } else if is_action(i) {
        Widget::Action { verb: "Apply" }
    } else if is_switch(i) {
        Widget::Switch { on: v != 0. }
    } else {
        Widget::Slider {
            fraction: fraction(i, v),
            text: display(i, v),
            show_handle: !matches!(
                i,
                FREECAM_FOV | FIRST_PERSON_FOV_FOOT | FIRST_PERSON_FOV_VEHICLE
            ) || v != 0.,
        }
    };
    let view = RowView::new(label, widget, available);
    let view = match fine_tune_i18n_key(i) {
        Some(key) => view.with_i18n_key(key),
        None => view,
    };
    if matches!(
        i,
        ARMOUR_INFO
            | PROTAGONIST_CURRENT
            | PROTAGONIST_PARTNER
            | CRIMINAL_JASON_STATUS
            | CRIMINAL_LUCIA_STATUS
            | RELATIONSHIP_STATUS
    ) {
        view.read_only()
    } else {
        view
    }
}

fn retry_freecam_defaults() -> Result<(), &'static str> {
    if !crate::freecam::is_ready() {
        return Err("module_not_ready");
    }
    let defaults = default_values();
    if !crate::freecam::menu_set("Active", 0.0) {
        return Err("active_set_refused");
    }
    for &i in &FREECAM_SETTING_ROWS {
        let (Some(value), Some(row)) = (defaults[i], ROWS.get(i)) else {
            continue;
        };
        if !crate::freecam::menu_set(row.0, value) {
            return Err("freecam_set_refused");
        }
    }
    for i in NOCLIP_BASE_SPEED..=NOCLIP_INVERT_Y {
        let (Some(value), Some(row)) = (defaults[i], ROWS.get(i)) else {
            continue;
        };
        if !crate::freecam::noclip_menu_set(row.0, value) {
            return Err("noclip_set_refused");
        }
    }
    Ok(())
}

fn retry_longgun_defaults() -> Result<(), &'static str> {
    if !crate::longgun::is_ready() {
        return Err("module_not_ready");
    }
    if !crate::longgun::menu_set("Enabled", 0.0) {
        return Err("set_refused");
    }
    Ok(())
}

fn retry_clothing_defaults() -> Result<(), &'static str> {
    if !crate::clothing::is_ready() {
        return Err("module_not_ready");
    }
    for key in ["Enabled", "HideHat", "HideGlasses", "IncludeNpcs"] {
        if !crate::clothing::menu_set(key, 0.0) {
            return Err("set_refused");
        }
    }
    Ok(())
}

fn retry_first_person_defaults() -> Result<(), &'static str> {
    if !crate::first_person::is_ready() {
        return Err("module_not_ready");
    }
    if !crate::first_person::menu_set("Enabled", 0.0) {
        return Err("set_refused");
    }
    if !crate::first_person::menu_set("InVehicles", 0.0) {
        return Err("vehicle_detection_unavailable");
    }
    if !crate::first_person::menu_set("FootFov", 0.0)
        || !crate::first_person::menu_set("VehicleFov", 0.0)
    {
        return Err("set_refused");
    }
    Ok(())
}

fn retry_physique_restore() -> Result<(), &'static str> {
    if crate::physique::request_restore() {
        Ok(())
    } else {
        Err("player_not_ready")
    }
}

fn retry_soft_body_defaults() -> Result<(), &'static str> {
    for part in [crate::soft_body::PART_CHEST, crate::soft_body::PART_BUTT] {
        if !crate::soft_body::set_level(part, crate::soft_body::GAME_LEVEL) {
            return Err("soft_body_refused");
        }
    }
    Ok(())
}

/// Persisted Chest/Butt Physics levels queued from ModMenu.ini for the fiber
/// tick, which applies them once the soft-body hook preflight has completed.
static PENDING_SOFT_BODY: Mutex<[Option<usize>; crate::soft_body::PARTS]> =
    Mutex::new([None; crate::soft_body::PARTS]);

fn queue_soft_body_levels(levels: [usize; crate::soft_body::PARTS]) {
    let mut pending = PENDING_SOFT_BODY.lock().unwrap_or_else(|e| e.into_inner());
    *pending = std::array::from_fn(|i| Some(levels[i]));
}

fn clear_pending_soft_body() {
    *PENDING_SOFT_BODY.lock().unwrap_or_else(|e| e.into_inner()) = [None; crate::soft_body::PARTS];
}

fn clear_soft_body_pending(part: usize) {
    if part < crate::soft_body::PARTS {
        PENDING_SOFT_BODY.lock().unwrap_or_else(|e| e.into_inner())[part] = None;
    }
}

fn apply_pending_soft_body() {
    if !crate::soft_body::available() {
        return;
    }
    let pending = {
        let mut guard = PENDING_SOFT_BODY.lock().unwrap_or_else(|e| e.into_inner());
        if guard.iter().all(Option::is_none) {
            return;
        }
        std::mem::replace(&mut *guard, [None; crate::soft_body::PARTS])
    };
    for (part, level) in pending.into_iter().enumerate() {
        let Some(level) = level else { continue };
        let level = crate::soft_body::clamp_level(level);
        if crate::soft_body::level(part) == level {
            continue;
        }
        if !crate::soft_body::set_level(part, level) {
            crate::log(format!(
                "player: Look {} load value={} path=ModMenu.ini [Player] result=failed reason=soft_body_not_ready",
                crate::soft_body::PART_LABELS[part],
                crate::soft_body::level_label(level),
            ));
        }
    }
}

/// Reconstructs the 36 per-control levels from loaded INI values. Explicit
/// individual rows win; when an old INI only has a macro (or a region row),
/// missing fat/muscle controls inherit it. Old six-row files therefore apply
/// exactly as before, while a full snapshot restores every control verbatim.
fn shape_levels_from_loaded(
    v: &[Option<f64>; ROW_COUNT],
    loaded: &[bool; ROW_COUNT],
) -> crate::physique::Levels {
    let mut levels = [0i16; crate::physique::CONTROL_COUNT];
    let read = |row: usize| -> i16 {
        v.get(row)
            .copied()
            .flatten()
            .unwrap_or(0.)
            .round()
            .clamp(-100., 100.) as i16
    };
    for (index, control) in crate::physique::CONTROLS.iter().enumerate() {
        let row = SHAPE_CONTROLS[index];
        if loaded[row] {
            levels[index] = crate::physique::bounded(index, read(row));
            continue;
        }
        if control.kind == crate::physique::KIND_FAT
            || control.kind == crate::physique::KIND_MUSCLE
        {
            let slot = if control.kind == crate::physique::KIND_MUSCLE { 0 } else { 1 };
            let region_row = FINE_TUNE_ROWS[control.group][slot];
            if loaded[region_row] {
                levels[index] = crate::physique::bounded(index, read(region_row));
                continue;
            }
            let macro_row = if control.kind == crate::physique::KIND_MUSCLE {
                PHYSIQUE
            } else {
                PHYSIQUE_WEIGHT
            };
            if loaded[macro_row] {
                levels[index] = crate::physique::bounded(index, read(macro_row));
            }
        }
    }
    crate::physique::clamp_levels(levels)
}

/// Live Mode part of PlayerTab::load: pushes the final loaded values into the
/// engine desired state / deferred hooks. Runs after the ini has been parsed
/// (with defaults for missing keys), so presets also return old values to default.
/// Saved options missing from the ini at `path`, with their default value.
fn missing_defaults(path: &Path) -> Vec<(usize, f64)> {
    let entries = crate::ini::section_values(path, "Player").unwrap_or_default();
    let defaults = default_values();
    (0..ROW_COUNT)
        .filter(|&i| {
            player_saved(i)
                && !entries.iter().any(|(k, v)| {
                    ROWS[i].0.eq_ignore_ascii_case(k.trim())
                        && v.trim().parse::<f64>().is_ok_and(f64::is_finite)
                })
        })
        .filter_map(|i| defaults[i].map(|d| (i, d)))
        .collect()
}

/// Preset load: switches off in the game what the preset does not contain.
/// `load` alone only sets the options it finds.
pub(crate) fn reset_missing(path: &Path) {
    for (i, default) in missing_defaults(path) {
        load_player_setting(i, default);
    }
    let _ = criminal_profile::set_lock(false, 0);
    crate::freecam::menu_set("Active", 0.0);
}

fn apply_loaded_look(m: &Menu, loaded: &[bool; ROW_COUNT]) {
    let v = &m.tabs.player.values;
    let size = v[SIZE].unwrap_or(100.).round().clamp(0., 255.) as u32;
    engine::set_size_pct(size);
    let stance = v[STANCE]
        .unwrap_or(0.)
        .round()
        .clamp(0., (engine::STANCE_CHOICES.len() - 1) as f64) as u32;
    if engine::stance_idx() != stance {
        engine::request_stance(stance);
    }
    let max_body = (crate::soft_body::CHOICES.len() - 1) as f64;
    queue_soft_body_levels([
        v[CHEST_PHYSICS].unwrap_or(crate::soft_body::GAME_LEVEL as f64).round().clamp(0., max_body) as usize,
        v[BUTT_PHYSICS].unwrap_or(crate::soft_body::GAME_LEVEL as f64).round().clamp(0., max_body) as usize,
    ]);
    crate::physique::restore_persisted(shape_levels_from_loaded(v, loaded));
    crate::body_pose::set_settings(pose_settings_from_values(v));
}

fn load_player_setting(i: usize, v: f64) -> Option<f64> {
    let on = v != 0.;
    let bit = match i {
        PROT_BULLETS..=PROT_MELEE => 1u32 << (i - PROT_BULLETS),
        _ => 0,
    };
    match i {
        PLAYER_INVINCIBLE => {
            engine::set_invincible(on);
            Some(if on { 1. } else { 0. })
        }
        PLAYER_NO_POLICE => {
            engine::set_no_police(on);
            Some(if on { 1. } else { 0. })
        }
        PLAYER_WANTED_LEVEL => {
            let l = v.round().clamp(0., 6.);
            engine::set_wanted_level(l as i32);
            Some(l)
        }
        PROT_BULLETS..=PROT_MELEE => {
            engine::set_protection(bit, on);
            Some(if on { 1. } else { 0. })
        }
        KEEP_VITALS => {
            engine::set_keep_vitals(on);
            Some(if on { 1. } else { 0. })
        }
        RUN_SPEED => {
            let cap = engine::run_speed_cap_milli() as f64;
            let rate = (v * 1000.).round().clamp(1000., cap) / 1000.;
            engine::set_run_speed((rate * 1000.).round() as u32);
            Some(rate)
        }
        SUPER_JUMP => {
            engine::set_super_jump(on);
            Some(if on { 1. } else { 0. })
        }
        NEVER_RAGDOLL => {
            engine::set_never_ragdoll(on);
            Some(if on { 1. } else { 0. })
        }
        STAY_ON_VEHICLES => {
            engine::set_stay_on_vehicles(on);
            Some(if on { 1. } else { 0. })
        }
        UNLIMITED_STAMINA => {
            engine::set_unlimited_stamina(on);
            Some(if on { 1. } else { 0. })
        }
        UNLIMITED_BREATH => {
            engine::set_unlimited_breath(on);
            Some(if on { 1. } else { 0. })
        }
        NO_GRAVITY => {
            engine::set_no_gravity(on);
            Some(if on { 1. } else { 0. })
        }
        NO_COLLISION => {
            engine::set_no_collision(on);
            Some(if on { 1. } else { 0. })
        }
        FREEZE_SELF => {
            engine::set_freeze_self(on);
            Some(if on { 1. } else { 0. })
        }
        NOCLIP => {
            engine::set_noclip(on);
            Some(if on { 1. } else { 0. })
        }
        OPACITY => {
            // Map old saved percentages (e.g. 25/50/75 from the old steps) to the nearest real level.
            let pct = engine::normalize_opacity_pct(v.round().clamp(0., 100.) as u32);
            engine::set_opacity(pct);
            Some(pct as f64)
        }
        SPECIAL_ABILITY => {
            engine::set_special_ability(on);
            Some(if on { 1. } else { 0. })
        }
        EVERYONE_IGNORES => {
            crate::player_plus::set_everyone_ignores(on);
            Some(if on { 1. } else { 0. })
        }
        JUMP_HEIGHT => {
            let m = v.round().clamp(2., 50.) as u32;
            crate::player_plus::set_jump_height(m);
            Some(m as f64)
        }
        EXPLOSIVE_LANDING => {
            crate::player_plus::set_explosive_landing(on);
            Some(if on { 1. } else { 0. })
        }
        CRIMES_NO_STARS => {
            crime::set_crimes_no_stars(on);
            Some(if on { 1. } else { 0. })
        }
        SIZE | BODY_SIZE => {
            let pct = engine::normalize_size_pct(v.round().clamp(0., 255.) as u32);
            Some(pct as f64)
        }
        STAND_STRAIGHT => Some(if on { 1. } else { 0. }),
        _ if face_index(i).is_some() => Some(v.round().clamp(-100., 100.)),
        _ if let Some(index) = fit_index(i) => {
            let lo = crate::body_pose::FIT_LO.get(index).copied().unwrap_or(-6.0) as f64;
            let hi = crate::body_pose::FIT_HI as f64;
            Some(((v * 2.).round() / 2.).clamp(lo, hi))
        }
        _ if let Some(index) = bounce_index(i) => {
            let hi = crate::body_pose::BOUNCE_MAX.get(index).copied().unwrap_or(0.0) as f64;
            Some(v.round().clamp(0., hi))
        }
        STANCE => {
            let max = (engine::STANCE_CHOICES.len() - 1) as f64;
            Some(v.round().clamp(0., max))
        }
        CHEST_PHYSICS | BUTT_PHYSICS => {
            let max = (crate::soft_body::CHOICES.len() - 1) as f64;
            Some(v.round().clamp(0., max))
        }
        CRIMINAL_CHARACTER => {
            let max = (criminal_profile::CHARACTER_CHOICES.len() - 1) as f64;
            Some(v.round().clamp(0., max))
        }
        CRIMINAL_TIER => {
            let max = (criminal_profile::Tier::ALL.len() - 1) as f64;
            Some(v.round().clamp(0., max))
        }
        RELATIONSHIP_TARGET => Some(v.round().clamp(0., 100.)),
        _ if let Some(row) = shape_row(i) => {
            let (lo, hi) = match shape_kind(row) {
                crate::physique::KIND_MUSCLE => (-40., 100.),
                _ => (-100., 100.),
            };
            Some(v.round().clamp(lo, hi))
        }
        _ => None,
    }
}

fn apply(m: &mut Menu, i: usize, v: f64) -> bool {
    let on = v != 0.;
    let bit = match i {
        PROT_BULLETS..=PROT_MELEE => 1u32 << (i - PROT_BULLETS),
        _ => 0,
    };
    match i {
        PLAYER_INVINCIBLE => {
            engine::set_invincible(on);
            m.tabs.player.dirty[i] = Some(v);
            return true;
        }
        PLAYER_NO_POLICE => {
            engine::set_no_police(on);
            m.tabs.player.dirty[i] = Some(v);
            return true;
        }
        PLAYER_WANTED_LEVEL => {
            engine::set_wanted_level(v.round() as i32);
            m.tabs.player.dirty[i] = Some(v);
            return true;
        }
        PLAYER_RESTORE_VITALS => {
            if !engine::can_vitals() {
                return false;
            }
            engine::request_restore_vitals();
            return true;
        }
        PROT_BULLETS..=PROT_MELEE => {
            if !engine::can_protection() {
                return false;
            }
            engine::set_protection(bit, on);
            m.tabs.player.dirty[i] = Some(v);
            return true;
        }
        KEEP_VITALS => {
            if !engine::can_vitals() {
                return false;
            }
            engine::set_keep_vitals(on);
            m.tabs.player.dirty[i] = Some(v);
            return true;
        }
        RUN_SPEED => {
            if !engine::can_run_speed() {
                return false;
            }
            engine::set_run_speed((v * 1000.).round() as u32);
            m.tabs.player.dirty[i] = Some(v);
            return true;
        }
        SUPER_JUMP => {
            if !engine::can_super_jump() {
                return false;
            }
            engine::set_super_jump(on);
            m.tabs.player.dirty[i] = Some(v);
            return true;
        }
        NEVER_RAGDOLL => {
            if !engine::can_never_ragdoll() {
                return false;
            }
            engine::set_never_ragdoll(on);
            m.tabs.player.dirty[i] = Some(v);
            return true;
        }
        STAY_ON_VEHICLES => {
            if !engine::can_stay_on_vehicles() {
                return false;
            }
            engine::set_stay_on_vehicles(on);
            m.tabs.player.dirty[i] = Some(v);
            return true;
        }
        UNLIMITED_STAMINA => {
            if !engine::can_stamina() {
                return false;
            }
            engine::set_unlimited_stamina(on);
            m.tabs.player.dirty[i] = Some(v);
            return true;
        }
        UNLIMITED_BREATH => {
            if !engine::can_unlimited_breath() {
                return false;
            }
            engine::set_unlimited_breath(on);
            m.tabs.player.dirty[i] = Some(v);
            return true;
        }
        NO_GRAVITY => {
            if !engine::can_no_gravity() {
                return false;
            }
            engine::set_no_gravity(on);
            m.tabs.player.dirty[i] = Some(v);
            return true;
        }
        NO_COLLISION => {
            if !engine::can_no_collision() {
                return false;
            }
            engine::set_no_collision(on);
            m.tabs.player.dirty[i] = Some(v);
            return true;
        }
        LAUNCH_UP => {
            if !engine::can_launch() {
                return false;
            }
            engine::request_launch();
            return true;
        }
        FREEZE_SELF => {
            if !engine::can_freeze_self() {
                return false;
            }
            engine::set_freeze_self(on);
            m.tabs.player.dirty[i] = Some(v);
            return true;
        }
        NOCLIP => {
            if !engine::can_noclip() {
                return false;
            }
            engine::set_noclip(on);
            m.tabs.player.dirty[i] = Some(v);
            return true;
        }
        OPACITY => {
            if !engine::can_opacity() {
                return false;
            }
            let pct = engine::normalize_opacity_pct(v.round().clamp(0., 100.) as u32);
            engine::set_opacity(pct);
            m.tabs.player.dirty[i] = Some(pct as f64);
            return true;
        }
        SIZE | BODY_SIZE => {
            if !engine::can_size() {
                return false;
            }
            let pct = engine::normalize_size_pct(v.round().clamp(0., 255.) as u32);
            engine::set_size_pct(pct);
            set_size_rows(m, pct as f64);
            return true;
        }
        STAND_STRAIGHT => {
            if !crate::body_pose::available() {
                return false;
            }
            let val = if on { 1. } else { 0. };
            m.tabs.player.values[i] = Some(val);
            m.tabs.player.dirty[i] = Some(val);
            sync_body_pose(m);
            return true;
        }
        _ if face_index(i).is_some() => {
            if !crate::body_pose::available() {
                return false;
            }
            let val = v.round().clamp(-100., 100.);
            m.tabs.player.values[i] = Some(val);
            m.tabs.player.dirty[i] = Some(val);
            sync_body_pose(m);
            return true;
        }
        _ if let Some(index) = fit_index(i) => {
            if !crate::body_pose::available() {
                return false;
            }
            let lo = crate::body_pose::FIT_LO.get(index).copied().unwrap_or(-6.0) as f64;
            let hi = crate::body_pose::FIT_HI as f64;
            let val = ((v * 2.).round() / 2.).clamp(lo, hi);
            m.tabs.player.values[i] = Some(val);
            m.tabs.player.dirty[i] = Some(val);
            sync_body_pose(m);
            return true;
        }
        _ if let Some(index) = bounce_index(i) => {
            if !crate::body_pose::available() {
                return false;
            }
            let hi = crate::body_pose::BOUNCE_MAX.get(index).copied().unwrap_or(0.0) as f64;
            let val = v.round().clamp(0., hi);
            m.tabs.player.values[i] = Some(val);
            m.tabs.player.dirty[i] = Some(val);
            sync_body_pose(m);
            return true;
        }
        STANCE => {
            if !engine::can_stance() || !engine::request_stance(v.round() as u32) {
                return false;
            }
            m.tabs.player.dirty[i] = Some(v);
            return true;
        }
        PHYSIQUE_APPLY => {
            return crate::physique::request_apply();
        }
        PHYSIQUE_RESTORE => {
            return crate::physique::request_restore();
        }
        RESTORE_RANKS => {
            return crate::physique::request_rank_restore(crate::physique::ui_snapshot().rank_who);
        }
        RESTORE_STORY_OUTFIT => {
            if !engine::can_outfits() {
                return false;
            }
            return engine::request_outfit_restore_story();
        }
        CHEST_PHYSICS => {
            clear_soft_body_pending(crate::soft_body::PART_CHEST);
            if !crate::soft_body::available() {
                return false;
            }
            let level = v.round() as usize;
            let ok = crate::soft_body::set_level(crate::soft_body::PART_CHEST, level);
            if ok {
                m.tabs.player.dirty[i] = Some(v);
            }
            return ok;
        }
        BUTT_PHYSICS => {
            clear_soft_body_pending(crate::soft_body::PART_BUTT);
            if !crate::soft_body::available() {
                return false;
            }
            let level = v.round() as usize;
            let ok = crate::soft_body::set_level(crate::soft_body::PART_BUTT, level);
            if ok {
                m.tabs.player.dirty[i] = Some(v);
            }
            return ok;
        }
        OUTFIT_RANDOM => {
            return engine::can_outfits() && engine::request_outfit_random();
        }
        CLEAN_UP => {
            if !engine::can_clean() {
                return false;
            }
            engine::request_clean();
            return true;
        }
        SPECIAL_ABILITY => {
            if !engine::can_special_ability() {
                return false;
            }
            engine::set_special_ability(on);
            m.tabs.player.dirty[i] = Some(v);
            return true;
        }
        ARMOUR_VEST => {
            if !crate::player_plus::can_armour() {
                return false;
            }
            return crate::player_plus::request_armour_give();
        }
        REMOVE_ARMOUR => {
            if !crate::player_plus::can_armour() {
                return false;
            }
            return crate::player_plus::request_armour_remove();
        }
        EVERYONE_IGNORES => {
            if !crate::player_plus::can_ignore() {
                return false;
            }
            crate::player_plus::set_everyone_ignores(on);
            m.tabs.player.dirty[i] = Some(v);
            return true;
        }
        JUMP_HEIGHT => {
            if !engine::can_super_jump() {
                return false;
            }
            let m_h = v.round().clamp(2., 50.) as u32;
            crate::player_plus::set_jump_height(m_h);
            m.tabs.player.dirty[i] = Some(m_h as f64);
            return true;
        }
        EXPLOSIVE_LANDING => {
            if !engine::can_super_jump() {
                return false;
            }
            crate::player_plus::set_explosive_landing(on);
            m.tabs.player.dirty[i] = Some(v);
            return true;
        }
        CLEAR_WANTED | CLEAR_CRIME_RECORD | CLEAR_HEAT | CLEAR_WITNESSES => {
            let action = match i {
                CLEAR_WANTED => crime::Action::ClearWanted,
                CLEAR_CRIME_RECORD => crime::Action::ClearCrimeRecord,
                CLEAR_HEAT => crime::Action::ClearHeat,
                _ => crime::Action::ClearWitnesses,
            };
            return crime::request(action);
        }
        CRIMES_NO_STARS => {
            if !crime::can_crimes_no_stars() {
                return false;
            }
            crime::set_crimes_no_stars(on);
            m.tabs.player.dirty[i] = Some(v);
            return true;
        }
        PROTAGONIST_REFRESH => {
            return protagonist::request_refresh();
        }
        PROTAGONIST_SWAP => {
            return protagonist::request_switch(protagonist::Target::Partner);
        }
        PROTAGONIST_JASON => {
            return protagonist::request_switch(protagonist::Target::Jason);
        }
        PROTAGONIST_LUCIA => {
            return protagonist::request_switch(protagonist::Target::Lucia);
        }
        CRIMINAL_APPLY => {
            let ch = m.tabs.player.values[CRIMINAL_CHARACTER]
                .unwrap_or(0.)
                .round() as usize;
            let tier_idx = m.tabs.player.values[CRIMINAL_TIER]
                .unwrap_or(0.)
                .round() as usize;
            return criminal_profile::request_apply(
                ch,
                criminal_profile::Tier::from_index(tier_idx),
            );
        }
        CRIMINAL_RESET => {
            let ch = m.tabs.player.values[CRIMINAL_CHARACTER]
                .unwrap_or(0.)
                .round() as usize;
            return criminal_profile::request_reset(ch);
        }
        CRIMINAL_LOCK => {
            let ch = m.tabs.player.values[CRIMINAL_CHARACTER]
                .unwrap_or(0.)
                .round() as usize;
            return criminal_profile::set_lock(on, ch);
        }
        RELATIONSHIP_REFRESH => {
            return relationship::request_read();
        }
        RELATIONSHIP_APPLY => {
            let target = m.tabs.player.values[RELATIONSHIP_TARGET]
                .unwrap_or(relationship::DEFAULT_TARGET as f64)
                .round() as i32;
            return relationship::request_apply(target);
        }
        RELATIONSHIP_LOCK => {
            return if on {
                relationship::request_lock()
            } else {
                relationship::request_unlock()
            };
        }
        RELATIONSHIP_TARGET => {
            return relationship::can_write();
        }
        PROTAGONIST_CURRENT | PROTAGONIST_PARTNER | CRIMINAL_JASON_STATUS
        | CRIMINAL_LUCIA_STATUS | RELATIONSHIP_STATUS => return false,
        CASH_ADD => {
            let idx = m
                .tabs
                .player
                .cash_step
                .min(crate::wallet::CASH_STEPS.len() - 1);
            return crate::wallet::request_add_cash(crate::wallet::CASH_STEPS[idx]);
        }
        BANK_ADD => {
            let idx = m
                .tabs
                .player
                .bank_step
                .min(crate::wallet::BANK_STEPS.len() - 1);
            return crate::wallet::request_add_bank(crate::wallet::BANK_STEPS[idx]);
        }
        ADD_CASH => {
            if !engine::request_add_cash(v as u32) {
                return false;
            }
            return true;
        }
        FIRST_PERSON_ENABLED => {
            if m.live && !crate::first_person::is_ready() {
                crate::log("first_person: refused: module not ready".to_string());
                return false;
            }
            if !crate::first_person::menu_set("Enabled", v) {
                crate::log("Set failed for Enabled".to_string());
                return false;
            }
            m.tabs.player.dirty[i] = Some(v);
            if on {
                // First Person and Freecam must never be active at the same time.
                let _ = crate::freecam::menu_set("Active", 0.0);
                m.tabs.player.values[0] = Some(0.0);
            }
            return true;
        }
        FIRST_PERSON_IN_VEHICLES => {
            if m.live && !crate::first_person::is_ready() {
                crate::log("first_person: refused InVehicles: module not ready".to_string());
                return false;
            }
            if !crate::first_person::menu_set("InVehicles", v) {
                crate::log("Set failed for InVehicles".to_string());
                return false;
            }
            m.tabs.player.dirty[i] = Some(v);
            return true;
        }
        FIRST_PERSON_FOV_FOOT | FIRST_PERSON_FOV_VEHICLE => {
            if m.live && !crate::first_person::is_ready() {
                crate::log("first_person: refused fov: module not ready".to_string());
                return false;
            }
            let key = if i == FIRST_PERSON_FOV_FOOT {
                "FootFov"
            } else {
                "VehicleFov"
            };
            if !crate::first_person::menu_set(key, v) {
                crate::log(format!("Set failed for {key}"));
                return false;
            }
            m.tabs.player.dirty[i] = Some(v);
            return true;
        }
        FIRST_PERSON_FOV_RESET => {
            if !crate::first_person::reset_fov() {
                crate::log("Set failed for ResetFov".to_string());
                return false;
            }
            m.tabs.player.values[FIRST_PERSON_FOV_FOOT] = Some(0.0);
            m.tabs.player.values[FIRST_PERSON_FOV_VEHICLE] = Some(0.0);
            m.tabs.player.dirty[FIRST_PERSON_FOV_FOOT] = Some(0.0);
            m.tabs.player.dirty[FIRST_PERSON_FOV_VEHICLE] = Some(0.0);
            return true;
        }
        FIRST_PERSON_STATUS => return false,
        FAST_SWIM | OUTFIT_JASON | OUTFIT_LUCIA | OUTFIT_OTHER | OUTFIT_SHOES
        | OUTFIT_ACCESSORIES | EXPLOSIVE_MELEE
        | ADD_BANK | CASH_REMOVE | CASH_SET | BANK_SET => return false,
        _ => {}
    }
    if i == 0 && !m.save() {
        return false;
    }
    let Some((key, _)) = ROWS.get(i) else {
        return false;
    };
    let ok = if i < 14 {
        crate::freecam::is_ready() && crate::freecam::menu_set(key, v)
    } else if noclip_row(i) {
        crate::freecam::is_ready() && crate::freecam::noclip_menu_set(key, v)
    } else if i == 14 {
        crate::longgun::is_ready() && crate::longgun::menu_set(key, v)
    } else {
        crate::clothing::is_ready() && crate::clothing::menu_set(key, v)
    };
    if ok {
        if i == 0 && v != 0.0 {
            note_freecam_enabled(m);
        }
        return true;
    }
    crate::log(format!("Set failed for {key}"));
    false
}

/// Freecam was just switched on: switch First Person off in menu state and engine.
fn note_freecam_enabled(m: &mut Menu) {
    if m.tabs.player.values[FIRST_PERSON_ENABLED] != Some(1.) {
        return;
    }
    let _ = crate::first_person::menu_set("Enabled", 0.0);
    m.tabs.player.values[FIRST_PERSON_ENABLED] = Some(0.0);
    m.tabs.player.dirty[FIRST_PERSON_ENABLED] = Some(0.0);
}

fn interact_row(m: &mut Menu, i: usize, k: u32) {
    if matches!(
        i,
        FIRST_PERSON_STATUS
            | ARMOUR_INFO
            | PROTAGONIST_CURRENT
            | PROTAGONIST_PARTNER
            | CRIMINAL_JASON_STATUS
            | CRIMINAL_LUCIA_STATUS
            | RELATIONSHIP_STATUS
    ) {
        return;
    }
    if i == CRIMINAL_CHARACTER || i == CRIMINAL_TIER {
        let Some(v) = m.tabs.player.values[i] else {
            return;
        };
        if k != RIGHT && k != crate::keys::LEFT {
            return;
        }
        let len = if i == CRIMINAL_CHARACTER {
            criminal_profile::CHARACTER_CHOICES.len()
        } else {
            criminal_profile::Tier::ALL.len()
        };
        let cur = v.round().clamp(0., (len - 1) as f64) as usize;
        let next = cycle_index(len, cur, k == RIGHT) as f64;
        m.tabs.player.values[i] = Some(next);
        m.tabs.player.dirty[i] = Some(next);
        return;
    }
    if i == RELATIONSHIP_LOCK {
        let Some(cur_val) = m.tabs.player.values[i] else {
            return;
        };
        let is_locked = if m.live {
            let Some(live_locked) = relationship::lock_switch_state() else {
                m.tabs.player.values[i] = None;
                m.tabs.player.rel_lock_arm_until_ms = 0;
                return;
            };
            live_locked
        } else {
            cur_val != 0.
        };
        let want_on = match k {
            ENTER => !is_locked,
            RIGHT => true,
            crate::keys::LEFT => false,
            _ => return,
        };
        if want_on == is_locked {
            if !want_on {
                m.tabs.player.rel_lock_arm_until_ms = 0;
            }
            return;
        }
        if want_on {
            let now = crate::core::perf::now_ms();
            if m.tabs.player.rel_lock_arm_until_ms > now {
                m.tabs.player.rel_lock_arm_until_ms = 0;
                if m.live {
                    apply(m, i, 1.);
                } else {
                    m.tabs.player.values[i] = Some(1.);
                }
            } else {
                m.tabs.player.rel_lock_arm_until_ms =
                    now.saturating_add(relationship::LOCK_CONFIRM_MS);
                if m.live {
                    crate::log(
                        "player: relationship_lock result=confirm_required reason=press_again_within_3s"
                            .to_string(),
                    );
                }
            }
        } else {
            m.tabs.player.rel_lock_arm_until_ms = 0;
            if m.live {
                apply(m, i, 0.);
            } else {
                m.tabs.player.values[i] = Some(0.);
            }
        }
        return;
    }
    if i == CASH_AMOUNT || i == BANK_AMOUNT {
        if k != RIGHT && k != crate::keys::LEFT {
            return;
        }
        let up = k == RIGHT;
        let cash_len = crate::wallet::CASH_STEPS.len();
        let bank_len = crate::wallet::BANK_STEPS.len();
        if i == CASH_AMOUNT {
            let cur = m.tabs.player.cash_step.min(cash_len - 1);
            let next = cycle_index(cash_len, cur, up);
            m.tabs.player.cash_step = next;
            let amount = crate::wallet::CASH_STEPS[next] as f64;
            m.tabs.player.values[i] = Some(amount);
            m.tabs.player.dirty[i] = Some(amount);
        } else {
            let cur = m.tabs.player.bank_step.min(bank_len - 1);
            let next = cycle_index(bank_len, cur, up);
            m.tabs.player.bank_step = next;
            let amount = crate::wallet::BANK_STEPS[next] as f64;
            m.tabs.player.values[i] = Some(amount);
            m.tabs.player.dirty[i] = Some(amount);
        }
        return;
    }
    if m.live && (shape_row(i).is_some()
        || matches!(i, APPLY_BUILD | PHYSIQUE_APPLY | PHYSIQUE_RESTORE | RESET_PHYSIQUE
            | RANDOM_BODY | RESET_BODY | RESET_EVERYTHING)
        || FINE_TUNE_RESET_ROWS.contains(&i) || REGION_RESET_ROWS.contains(&i))
        && m.tabs.player.custom_shape != crate::physique::session_only()
    {
        return;
    }
    if let Some(row) = shape_row(i) {
        let Some(v) = m.tabs.player.values[i] else { return };
        if k != RIGHT && k != crate::keys::LEFT {
            return;
        }
        let up = k == RIGHT;
        let kind = shape_kind(row);
        let next = shape_step_value(v, up, kind);
        if next == v {
            return;
        }
        let outcome = match row {
            ShapeRow::Control(index) => {
                let levels = build_shape_levels(m, |levels| levels[index] = next as i16);
                (!m.live || crate::physique::request_control(index, next as i16))
                    .then_some(levels)
            }
            ShapeRow::Macro(kind) => {
                let levels = build_shape_levels(m, |levels| {
                    crate::physique::set_kind(levels, kind, next as i16);
                });
                (!m.live || crate::physique::request_kind(kind, next as i16)).then_some(levels)
            }
            ShapeRow::Region { region, kind } => {
                let levels = build_shape_levels(m, |levels| {
                    crate::physique::set_region(levels, region, kind, next as i16);
                });
                (!m.live || crate::physique::request_region(region, kind, next as i16))
                    .then_some(levels)
            }
        };
        if let Some(levels) = outcome {
            mark_shape_dirty(m, levels);
        }
        return;
    }
    if let Some(rank_index) = RANK_ROWS.iter().position(|&id| id == i) {
        let Some(v) = m.tabs.player.values[i] else { return };
        if k != RIGHT && k != crate::keys::LEFT {
            return;
        }
        let next = (v + if k == RIGHT { 1. } else { -1. })
            .clamp(0., crate::physique::RANK_MAX as f64);
        if next != v {
            let who = crate::physique::ui_snapshot().rank_who;
            if !m.live || crate::physique::request_rank(who, rank_index, next as i32) {
                m.tabs.player.values[i] = Some(next);
            }
        }
        return;
    }
    if i == APPLY_BUILD {
        let Some(v) = m.tabs.player.values[i] else { return };
        if k == RIGHT || k == crate::keys::LEFT {
            let cur = v.round().clamp(0., (BUILDS.len() - 1) as f64) as usize;
            let next = cycle_index(BUILDS.len(), cur, k == RIGHT) as f64;
            m.tabs.player.values[i] = Some(next);
        } else if k == ENTER {
            let idx = v.round().clamp(0., (BUILDS.len() - 1) as f64) as usize;
            let (name, muscle, fat) = BUILDS[idx];
            let levels = build_shape_levels(m, |levels| {
                crate::physique::set_kind(levels, crate::physique::KIND_MUSCLE, muscle);
                crate::physique::set_kind(levels, crate::physique::KIND_FAT, fat);
            });
            if !m.live || crate::physique::request_build(muscle, fat) {
                mark_shape_dirty(m, levels);
                if m.live {
                    crate::log(format!(
                        "player: Body Shape action=build name={name} muscle={muscle} fat={fat} path=ECS/0x4F95310 result=queued"
                    ));
                }
            }
        }
        return;
    }
    if matches!(i, PHYSIQUE_APPLY | PHYSIQUE_RESTORE) {
        if k == ENTER && m.tabs.player.values[i].is_some() {
            if i == PHYSIQUE_APPLY {
                if m.live {
                    let _ = crate::physique::request_apply();
                }
            } else if !m.live || crate::physique::request_restore() {
                mark_shape_dirty(m, [0; crate::physique::CONTROL_COUNT]);
            }
        }
        return;
    }
    if i == RESTORE_RANKS {
        if k == ENTER && m.tabs.player.values[i].is_some() && m.live {
            let who = crate::physique::ui_snapshot().rank_who;
            let _ = crate::physique::request_rank_restore(who);
        }
        return;
    }
    if i == RESET_PHYSIQUE {
        if k == ENTER && m.tabs.player.values[i].is_some() {
            let levels = build_shape_levels(m, |levels| {
                crate::physique::set_kind(levels, crate::physique::KIND_MUSCLE, 0);
                crate::physique::set_kind(levels, crate::physique::KIND_FAT, 0);
            });
            if !m.live || crate::physique::request_levels(levels) {
                mark_shape_dirty(m, levels);
            }
        }
        return;
    }
    if i == RANDOM_BODY {
        if k == ENTER && m.tabs.player.values[i].is_some() {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(1);
            let seed = nanos ^ u64::from(crate::core::perf::now_ms());
            let levels = crate::physique::random_levels(seed);
            if !m.live || crate::physique::request_levels(levels) {
                mark_shape_dirty(m, levels);
            }
        }
        return;
    }
    if matches!(i, RESET_BODY | RESET_EVERYTHING) {
        if k == ENTER && m.tabs.player.values[i].is_some() {
            let levels = [0; crate::physique::CONTROL_COUNT];
            if !m.live || crate::physique::request_levels(levels) {
                mark_shape_dirty(m, levels);
                if m.live && (m.tabs.player.custom_shape || crate::physique::session_only()) {
                    return;
                }
                if m.live {
                    engine::set_size_pct(100);
                }
                set_size_rows(m, 100.);
                if m.tabs.player.values[STAND_STRAIGHT].is_some() || !m.live {
                    m.tabs.player.values[STAND_STRAIGHT] = Some(1.);
                    m.tabs.player.dirty[STAND_STRAIGHT] = Some(1.);
                }
                if i == RESET_EVERYTHING {
                    set_face_zero(m);
                    set_fit_zero(m);
                    set_bounce_defaults(m);
                }
                if m.live {
                    sync_body_pose(m);
                    crate::log(format!(
                        "player: Body Shape action={} body=reset size=100 face={} fit={} bounce={} result=queued",
                        if i == RESET_EVERYTHING { "reset_everything" } else { "reset_body" },
                        if i == RESET_EVERYTHING { "reset" } else { "kept" },
                        if i == RESET_EVERYTHING { "reset" } else { "kept" },
                        if i == RESET_EVERYTHING { "defaults" } else { "kept" },
                    ));
                }
            }
        }
        return;
    }
    if let Some(index) = face_index(i) {
        let Some(v) = m.tabs.player.values[i] else { return };
        if k != RIGHT && k != crate::keys::LEFT {
            return;
        }
        let next = face_step(v, k == RIGHT);
        if next != v {
            m.tabs.player.values[i] = Some(next);
            m.tabs.player.dirty[i] = Some(next);
            if m.live {
                sync_body_pose(m);
            }
        }
        return;
    }
    if let Some(index) = fit_index(i) {
        let Some(v) = m.tabs.player.values[i] else { return };
        if k != RIGHT && k != crate::keys::LEFT {
            return;
        }
        let next = fit_step(index, v, k == RIGHT);
        if next != v {
            m.tabs.player.values[i] = Some(next);
            m.tabs.player.dirty[i] = Some(next);
            if m.live {
                sync_body_pose(m);
            }
        }
        return;
    }
    if let Some(index) = bounce_index(i) {
        let Some(v) = m.tabs.player.values[i] else { return };
        if k != RIGHT && k != crate::keys::LEFT {
            return;
        }
        let next = bounce_step(index, v, k == RIGHT);
        if next != v {
            m.tabs.player.values[i] = Some(next);
            m.tabs.player.dirty[i] = Some(next);
            if m.live {
                sync_body_pose(m);
            }
        }
        return;
    }
    if i == STAND_STRAIGHT {
        let Some(v) = m.tabs.player.values[i] else { return };
        let next = match k {
            RIGHT => 1.0,
            crate::keys::LEFT => 0.0,
            ENTER => if v != 0.0 { 0.0 } else { 1.0 },
            _ => return,
        };
        if next != v {
            m.tabs.player.values[i] = Some(next);
            m.tabs.player.dirty[i] = Some(next);
            if m.live {
                sync_body_pose(m);
            }
        }
        return;
    }
    if i == SIZE || i == BODY_SIZE {
        let Some(v) = m.tabs.player.values[i] else { return };
        if k != RIGHT && k != crate::keys::LEFT {
            return;
        }
        let next = step(SIZE, v, k == RIGHT);
        if next == v {
            return;
        }
        if m.live {
            if !engine::can_size() {
                return;
            }
            engine::set_size_pct(next.round() as u32);
        }
        set_size_rows(m, next);
        return;
    }
    if i == RANDOM_FACE {
        if k == ENTER && m.tabs.player.values[i].is_some() {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(1);
            let seed = nanos ^ u64::from(crate::core::perf::now_ms());
            let vals = crate::body_pose::random_face_values(seed);
            for (idx, &row) in FACE_ROWS.iter().enumerate() {
                let value = vals[idx] as f64;
                if m.tabs.player.values[row].is_some() || !m.live {
                    m.tabs.player.values[row] = Some(value);
                    m.tabs.player.dirty[row] = Some(value);
                }
            }
            if m.live {
                sync_body_pose(m);
                crate::log(format!(
                    "player: Body Shape action=random_face seed={seed} result=queued"
                ));
            }
        }
        return;
    }
    if i == RESET_FACE {
        if k == ENTER && m.tabs.player.values[i].is_some() {
            set_face_zero(m);
            if m.live {
                sync_body_pose(m);
                crate::log("player: Body Shape action=reset_face result=queued".to_string());
            }
        }
        return;
    }
    if i == RESET_CLOTHES_FIT {
        if k == ENTER && m.tabs.player.values[i].is_some() {
            set_fit_zero(m);
            if m.live {
                sync_body_pose(m);
                crate::log("player: Body Shape action=reset_clothes_fit result=queued".to_string());
            }
        }
        return;
    }
    if i == BOUNCE_OFF {
        if k == ENTER && m.tabs.player.values[i].is_some() {
            set_bounce_defaults(m);
            if m.live {
                sync_body_pose(m);
                crate::log("player: Body Shape action=bounce_off result=queued".to_string());
            }
        }
        return;
    }
    if let Some(region) = FINE_TUNE_RESET_ROWS.iter().position(|&r| r == i) {
        if k == ENTER && m.tabs.player.values[i].is_some() {
            let levels = build_shape_levels(m, |levels| {
                crate::physique::set_region(levels, region, crate::physique::KIND_MUSCLE, 0);
                crate::physique::set_region(levels, region, crate::physique::KIND_FAT, 0);
            });
            if !m.live || crate::physique::request_levels(levels) {
                mark_shape_dirty(m, levels);
            }
        }
        return;
    }
    if let Some(region) = REGION_RESET_ROWS.iter().position(|&r| r == i) {
        if k == ENTER && m.tabs.player.values[i].is_some() {
            let levels = build_shape_levels(m, |levels| {
                for index in crate::physique::controls_in_region(region, None) {
                    levels[index] = 0;
                }
            });
            if !m.live || crate::physique::request_levels(levels) {
                mark_shape_dirty(m, levels);
            }
        }
        return;
    }
    if i == STANCE || i == CHEST_PHYSICS || i == BUTT_PHYSICS {
        let Some(v) = m.tabs.player.values[i] else {
            return;
        };
        if k != RIGHT && k != crate::keys::LEFT {
            return;
        }
        let up = k == RIGHT;
        if i == STANCE {
            let len = engine::STANCE_CHOICES.len();
            let cur = v.round().clamp(0., (len - 1) as f64) as usize;
            let next = cycle_index(len, cur, up) as f64;
            if !m.live || apply(m, i, next) {
                m.tabs.player.values[i] = Some(next);
                m.tabs.player.dirty[i] = Some(next);
            }
        } else {
            let len = crate::soft_body::CHOICES.len();
            let cur = v.round().clamp(0., (len - 1) as f64) as usize;
            let next = cycle_index(len, cur, up) as f64;
            if !m.live || apply(m, i, next) {
                m.tabs.player.values[i] = Some(next);
                m.tabs.player.dirty[i] = Some(next);
            }
        }
        return;
    }
    if let Some(kind) = clothing_kind_for_row(i) {
        if k != RIGHT && k != crate::keys::LEFT {
            return;
        }
        let snap = engine::outfit_snapshot();
        let rows = engine::outfit_rows_for(&snap, engine::can_outfits());
        let n = engine::clothing_len(&snap, kind);
        if !rows.kind_available(kind) || n == 0 {
            return;
        }
        let cur = m.tabs.player.outfit_idx[kind.index()].min(n - 1);
        let next = engine::next_clothing_index(&snap, kind, cur, n, k == RIGHT);
        let Some(id) = engine::clothing_item(&snap, kind, next) else {
            return;
        };
        if !m.live || engine::request_outfit_set(snap.char_hash, kind, id) {
            m.tabs.player.outfit_idx[kind.index()] = next;
            m.tabs.player.values[i] = Some(next as f64);
        }
        return;
    }
    if i == ADD_CASH {
        let state = &mut m.tabs.player;
        let Some(amount) = state.values[i] else { return };
        if k == ENTER {
            if m.live { apply(m, i, amount); }
        } else {
            let offset = if k == RIGHT { 1 } else { CASH.len() - 1 };
            state.cash_choice = (state.cash_choice + offset) % CASH.len();
            state.values[i] = Some(CASH[state.cash_choice].0 as f64);
            state.dirty[i] = state.values[i];
        }
        return;
    }
    if is_action(i) {
        let action_available = m.tabs.player.values[i].is_some() || i == FIRST_PERSON_FOV_RESET;
        if k == ENTER && action_available && m.live {
            apply(m, i, 1.);
        }
    } else if let Some(v) = m.tabs.player.values[i]
        && (k != ENTER || is_switch(i))
    {
        let next = step(i, v, k == RIGHT || k == ENTER && v == 0.);
        if next != v && (!m.live || apply(m, i, next)) {
            m.tabs.player.values[i] = Some(next);
            if i == PLAYER_NO_POLICE && next != 0. {
                if m.tabs.player.values[PLAYER_WANTED_LEVEL].is_some() {
                    m.tabs.player.values[PLAYER_WANTED_LEVEL] = Some(0.);
                    if m.live && !apply(m, PLAYER_WANTED_LEVEL, 0.) {
                        m.tabs.player.values[PLAYER_WANTED_LEVEL] = Some(0.);
                    }
                }
            } else if i == PLAYER_WANTED_LEVEL && next > 0. {
                if m.tabs.player.values[PLAYER_NO_POLICE].is_some() {
                    m.tabs.player.values[PLAYER_NO_POLICE] = Some(0.);
                    if m.live && !apply(m, PLAYER_NO_POLICE, 0.) {
                        m.tabs.player.values[PLAYER_NO_POLICE] = Some(0.);
                    }
                }
            }
            if i != 0 && (config_row(i) || player_saved(i)) {
                m.tabs.player.dirty[i] = Some(next);
            }
        }
    }
}

impl Menu {
    pub fn read_module(&mut self, n: usize, get: impl Fn(&str) -> Option<f64>) {
        if n == 4 {
            for i in [
                FIRST_PERSON_ENABLED,
                FIRST_PERSON_IN_VEHICLES,
                FIRST_PERSON_STATUS,
                FIRST_PERSON_FOV_FOOT,
                FIRST_PERSON_FOV_VEHICLE,
                FIRST_PERSON_FOV_RESET,
            ] {
                // ResetFov is an action row, not a stored value: keep a
                // placeholder so it stays available even before the module is ready.
                self.tabs.player.values[i] = if i == FIRST_PERSON_FOV_RESET {
                    Some(0.0)
                } else {
                    get(ROWS[i].0).filter(|v| v.is_finite())
                };
            }
            return;
        }
        let (s, e) = match n {
            0 => (0, 14),
            1 => (14, 15),
            2 => (15, 18),
            3 => (NOCLIP_BASE_SPEED, INCLUDE_NPCS_ROW),
            _ => (0, 0),
        };
        for i in s..e {
            self.tabs.player.values[i] = get(ROWS[i].0).filter(|v| v.is_finite());
        }
        if n == 2 {
            self.tabs.player.values[INCLUDE_NPCS_ROW] =
                get(ROWS[INCLUDE_NPCS_ROW].0).filter(|v| v.is_finite());
        }
    }
}

impl Tab for PlayerTab {
    fn id(&self) -> &'static str {
        "player"
    }
    fn hidden_page(&self, local: usize) -> bool {
        removed_page(local)
    }
    fn pages(&self) -> &'static [PageDef] {
        static ALL_PAGES: std::sync::OnceLock<Vec<PageDef>> = std::sync::OnceLock::new();
        ALL_PAGES
            .get_or_init(|| {
                let mut pages = Vec::with_capacity(PAGE_COUNT);
                pages.extend_from_slice(&wardrobe::PAGES);
                pages.extend_from_slice(model_changer::page_defs());
                pages
            })
            .as_slice()
    }
    fn home(&self) -> Option<HomeEntry> {
        Some(HomeEntry {
            label: "Player",
            target_page: LOCAL_PLAYER,
            style: HomeStyle::Normal,
            favoritable: true,
        })
    }
    fn count(&self, m: &Menu, page: usize) -> usize {
        if page >= FIRST_MODEL {
            return model_changer::count(m, page - FIRST_MODEL).unwrap_or(0);
        }
        if let Some(list) = hairstyles::list(m, page) { return list.len(); }
        if page >= FIRST_CLOTHING {
            return wardrobe::List::new(m, page).len();
        }
        if let Some(items) = page_items(page) {
            items.len()
        } else if let Some(items) = links(page) {
            items.len()
        } else {
            player_rows(page).map_or(0, |r| r.len())
        }
    }
    fn entries(&self, m: &Menu, page: usize) -> Vec<Entry> {
        if page >= FIRST_MODEL {
            return model_changer::entries(m, page - FIRST_MODEL).unwrap_or_default();
        }
        match page {
            LOCAL_HEALTH => HEALTH_LAYOUT.to_vec(),
            LOCAL_WANTED => WANTED_LAYOUT.to_vec(),
            LOCAL_CASH => CASH_LAYOUT.to_vec(),
            LOCAL_NOCLIP => NOCLIP_LAYOUT.to_vec(),
            LOCAL_FREECAM => FREECAM_LAYOUT.to_vec(),
            LOCAL_FIRST_PERSON => FIRST_PERSON_LAYOUT.to_vec(),
            LOCAL_PROTAGONIST => PROTAGONIST_LAYOUT.to_vec(),
            LOCAL_CRIMINAL_PROFILE => CRIMINAL_PROFILE_LAYOUT.to_vec(),
            LOCAL_RELATIONSHIP => RELATIONSHIP_LAYOUT.to_vec(),
            _ => (0..self.count(m, page)).map(Entry::Row).collect(),
        }
    }
    fn row_view(&self, m: &Menu, page: usize, row: usize) -> RowView {
        if removed_page(page) {
            return RowView::new("", Widget::Plain, true);
        }
        if page >= FIRST_MODEL {
            return model_changer::row_view(m, page - FIRST_MODEL, row)
                .unwrap_or_else(|| RowView::new("", Widget::Plain, true));
        }
        if let Some(list) = hairstyles::list(m, page) { return list.view(m, row); }
        if page >= FIRST_CLOTHING {
            return wardrobe::List::new(m, page).view(row);
        }
        if let Some(kind) = wardrobe::look_kind(page, row) {
            return RowView::new(kind.label(), Widget::Link, true);
        }
        if let Some(items) = page_items(page) {
            return match items.get(row).copied() {
                Some(PageItem::Link(label, _)) => RowView::new(label, Widget::Link, true),
                Some(PageItem::Row(id)) => row_view_for(m, id),
                None => RowView::new("", Widget::Plain, true),
            };
        }
        if let Some(items) = links(page) {
            let label = items.get(row).map(|&(n, _)| n).unwrap_or("");
            return RowView::new(label, Widget::Link, true);
        }
        let i = player_rows(page)
            .and_then(|rows| rows.get(row).copied())
            .unwrap_or(0);
        row_view_for(m, i)
    }
    fn row_view_by_id(&self, m: &Menu, row_id: usize) -> Option<RowView> {
        if let Some(index) = model_changer::model_index_for_row_id(row_id) {
            return model_changer::model_row_view(m, index);
        }
        self.owns_row(row_id).then(|| row_view_for(m, row_id))
    }
    fn subtitle<'a>(&self, m: &'a Menu, row: usize) -> Option<&'a str> {
        if m.page == RELATIONSHIP_PAGE
            && RELATIONSHIP_ROWS.get(row) == Some(&RELATIONSHIP_LOCK)
            && m.tabs.player.values[RELATIONSHIP_LOCK].is_some()
            && m.tabs.player.rel_lock_arm_until_ms > crate::core::perf::now_ms()
        {
            return Some("Press again to lock");
        }
        None
    }
    fn index(&self, _m: &Menu, page: usize, row: usize) -> usize {
        if page >= FIRST_MODEL {
            return usize::MAX;
        }
        if let Some(items) = page_items(page) {
            return match items.get(row) {
                Some(PageItem::Row(id)) => *id,
                _ => usize::MAX,
            };
        }
        if hairstyles::list(_m, page).is_some() || links(page).is_some() {
            return usize::MAX;
        }
        player_rows(page)
            .and_then(|rows| rows.get(row).copied())
            .unwrap_or(0)
    }
    fn fav_target(&self, m: &Menu, page: usize, row: usize) -> Option<Fav> {
        if page >= FIRST_MODEL {
            return model_changer::fav_target(m, page - FIRST_MODEL, row);
        }
        if let Some(list) = hairstyles::list(m, page) { return list.target(row).map(Fav::Page); }
        if let Some(kind) = wardrobe::look_kind(page, row) {
            return Some(Fav::Page(wardrobe::main_page(kind)));
        }
        if page >= FIRST_CLOTHING {
            return wardrobe::List::new(m, page).link(row).map(Fav::Page);
        }
        if let Some(items) = page_items(page) {
            return match items.get(row).copied()? {
                PageItem::Link(_, target) => Some(Fav::Page(target)),
                PageItem::Row(id) => Some(Fav::Row(id)),
            };
        }
        if let Some(items) = links(page) {
            items.get(row).map(|&(_, p)| Fav::Page(p))
        } else {
            player_rows(page)
                .and_then(|rows| rows.get(row).copied())
                .map(Fav::Row)
        }
    }
    fn favoritable(&self, _m: &Menu, page: usize, row: usize) -> bool {
        if page >= FIRST_MODEL {
            model_changer::favoritable(page - FIRST_MODEL, row)
        } else {
            true
        }
    }
    fn owns_row(&self, row_id: usize) -> bool {
        (row_id < ROW_COUNT && !removed_ui_row(row_id))
            || model_changer::model_index_for_row_id(row_id).is_some()
    }
    fn value_at(&self, m: &Menu, row_id: usize) -> Option<f64> {
        m.tabs.player.values.get(row_id).copied().flatten()
    }
    fn row_label(&self, row_id: usize) -> Option<&'static str> {
        if let Some(index) = model_changer::model_index_for_row_id(row_id) {
            return model_changer::model_row_label(index);
        }
        ROWS.get(row_id).map(|r| r.1)
    }
    fn is_action(&self, _m: &Menu, row_id: usize) -> bool {
        if model_changer::model_index_for_row_id(row_id).is_some() {
            return true;
        }
        is_action(row_id)
    }
    fn interact_row(&self, m: &mut Menu, row_id: usize, key: u32) {
        if let Some(index) = model_changer::model_index_for_row_id(row_id) {
            model_changer::interact_model_row(m, index, key);
        } else if self.owns_row(row_id) {
            interact_row(m, row_id, key);
        }
    }
    fn press(&self, m: &mut Menu, _tab: usize, page: usize, k: u32) {
        if page >= FIRST_MODEL {
            model_changer::press(m, page - FIRST_MODEL, k);
            return;
        }
        if let Some(list) = hairstyles::list(m, page) { list.press(m, k); return; }
        if page >= FIRST_CLOTHING {
            wardrobe::press_page(m, page, k);
            return;
        }
        if let Some(kind) = wardrobe::look_kind(page, m.row) {
            if k == ENTER {
                wardrobe::open(m, wardrobe::main_page(kind));
            }
            return;
        }
        if let Some(items) = page_items(page) {
            match items.get(m.row).copied() {
                Some(PageItem::Link(_, target)) if k == ENTER => wardrobe::open(m, target),
                Some(PageItem::Row(id)) => interact_row(m, id, k),
                _ => {}
            }
            return;
        }
        if let Some(items) = links(page) {
            if k == ENTER && let Some(&(_, target)) = items.get(m.row) {
                wardrobe::open(m, target);
            }
            return;
        }
        let Some(i) = player_rows(page).and_then(|rows| rows.get(m.row).copied()) else {
            return;
        };
        interact_row(m, i, k);
    }
    fn parent(&self, m: &Menu, page: usize) -> Parent {
        if page >= FIRST_MODEL {
            return model_changer::parent(page - FIRST_MODEL).unwrap_or(Parent::Home);
        }
        if let Some(list) = hairstyles::list(m, page) { return list.parent(); }
        if page >= FIRST_CLOTHING {
            return wardrobe::List::new(m, page).parent(m, page);
        }
        match page {
            LOCAL_PHYSIQUE => return Parent::Local { page: LOCAL_BODY, row: 0 },
            LOCAL_FINE_TUNE => return Parent::Local { page: LOCAL_PHYSIQUE, row: 3 },
            LOCAL_ADVANCED_BODY => return Parent::Local { page: LOCAL_PHYSIQUE, row: 4 },
            LOCAL_SIZE_STANCE => return Parent::Local { page: LOCAL_BODY, row: 1 },
            LOCAL_SOFT_BODY => return Parent::Local { page: LOCAL_BODY, row: 2 },
            LOCAL_BODY_REGIONS => return Parent::Local { page: LOCAL_ADVANCED_BODY, row: 4 },
            LOCAL_FACE_SHAPE => return Parent::Local { page: LOCAL_ADVANCED_BODY, row: 5 },
            LOCAL_CLOTHES_FIT => return Parent::Local { page: LOCAL_ADVANCED_BODY, row: 6 },
            LOCAL_RANDOMIZE_RESET => return Parent::Local { page: LOCAL_ADVANCED_BODY, row: 7 },
            p if (LOCAL_FACE_SECTION_BASE
                ..LOCAL_FACE_SECTION_BASE + crate::body_pose::FACE_SECTION_NAMES.len())
                .contains(&p) =>
            {
                return Parent::Local {
                    page: LOCAL_FACE_SHAPE,
                    row: p - LOCAL_FACE_SECTION_BASE,
                };
            }
            p if (LOCAL_REGION_FINE_BASE..LOCAL_REGION_FINE_BASE + crate::physique::REGION_COUNT)
                .contains(&p) =>
            {
                return Parent::Local {
                    page: LOCAL_FINE_TUNE,
                    row: p - LOCAL_REGION_FINE_BASE,
                };
            }
            p if (LOCAL_REGION_ADV_BASE..LOCAL_REGION_ADV_BASE + crate::physique::REGION_COUNT)
                .contains(&p) =>
            {
                return Parent::Local {
                    page: LOCAL_BODY_REGIONS,
                    row: p - LOCAL_REGION_ADV_BASE,
                };
            }
            _ => {}
        }
        for (parent, items) in [(LOCAL_PLAYER, &SUBPAGES[..]), (LOCAL_MOVEMENT, MOVEMENT_LINKS), (LOCAL_LOOK, LOOK_LINKS)] {
            if let Some(row) = items.iter().position(|&(_, p)| p == crate::tabs::PLAYER_BASE + page) {
                return Parent::Local { page: parent, row };
            }
        }
        Parent::Home
    }
    fn page_key_name(&self, local: usize) -> &'static str {
        if local >= FIRST_MODEL {
            model_changer::page_key(local - FIRST_MODEL)
        } else if local == LOCAL_CLOTHING {
            // Persisted item fingerprints predate the Undress label.
            "Clothing"
        } else if local == LOCAL_TRAINING_RANKS {
            "HiddenTrainingRanks"
        } else if local == LOCAL_BOUNCE {
            "HiddenBounce"
        } else if local >= FIRST_CLOTHING {
            clothing_data::PAGES[local - FIRST_CLOTHING].2
        } else {
            self.pages()[local].name
        }
    }
    fn encode_page(&self, local: usize) -> Option<&'static str> {
        if local >= FIRST_MODEL {
            return model_changer::page_token(local - FIRST_MODEL);
        }
        match local {
            LOCAL_PLAYER => Some("Player"),
            LOCAL_HEALTH => Some("Health"),
            LOCAL_MOVEMENT => Some("Movement"),
            LOCAL_LOOK => Some("Look"),
            LOCAL_WANTED => Some("Wanted"),
            LOCAL_CASH => Some("Cash"),
            LOCAL_NOCLIP => Some("NoClip"),
            LOCAL_FREECAM => Some("Freecam"),
            LOCAL_BODY => Some("LookBodyShape"),
            LOCAL_CLOTHING => Some("LookClothing"),
            LOCAL_OUTFITS => Some("LookOutfits"),
            LOCAL_FOOT => Some("MovementOnFoot"),
            LOCAL_WATER => Some("MovementWater"),
            LOCAL_PHYSICS => Some("MovementPhysics"),
            LOCAL_FIRST_PERSON => Some("FirstPerson"),
            LOCAL_PROTAGONIST => Some("Protagonist"),
            LOCAL_CRIMINAL_PROFILE => Some("CriminalProfile"),
            LOCAL_RELATIONSHIP => Some("Relationship"),
            LOCAL_PHYSIQUE => Some("LookPhysique"),
            LOCAL_FINE_TUNE => Some("LookFineTune"),
            LOCAL_ADVANCED_BODY => Some("LookAdvancedBody"),
            LOCAL_BODY_REGIONS => Some("BodyRegions"),
            LOCAL_SIZE_STANCE => Some("SizeStance"),
            LOCAL_SOFT_BODY => Some("SoftBody"),
            LOCAL_RANDOMIZE_RESET => Some("LookRandomizeReset"),
            LOCAL_FACE_SHAPE => Some("LookFaceShape"),
            LOCAL_CLOTHES_FIT => Some("LookClothesFit"),
            p if (LOCAL_FACE_SECTION_BASE
                ..LOCAL_FACE_SECTION_BASE + crate::body_pose::FACE_SECTION_NAMES.len())
                .contains(&p) =>
            {
                Some(FACE_SECTION_PAGE_TOKENS[p - LOCAL_FACE_SECTION_BASE])
            }
            p if (LOCAL_REGION_FINE_BASE..LOCAL_REGION_FINE_BASE + crate::physique::REGION_COUNT)
                .contains(&p) =>
            {
                Some(FINE_TUNE_PAGE_TOKENS[p - LOCAL_REGION_FINE_BASE])
            }
            p if (LOCAL_REGION_ADV_BASE..LOCAL_REGION_ADV_BASE + crate::physique::REGION_COUNT)
                .contains(&p) =>
            {
                Some(BODY_REGION_PAGE_TOKENS[p - LOCAL_REGION_ADV_BASE])
            }
            _ => clothing_data::PAGES.get(local.checked_sub(FIRST_CLOTHING)?).map(|p| p.2),
        }
    }
    fn decode_page(&self, token: &str) -> Option<DecodedFav> {
        if let Some(local) = model_changer::decode_token(token) {
            return Some(DecodedFav::Page(FIRST_MODEL + local));
        }
        Some(match token {
            "Player" => DecodedFav::Page(LOCAL_PLAYER),
            "Health" => DecodedFav::Page(LOCAL_HEALTH),
            "Movement" => DecodedFav::Page(LOCAL_MOVEMENT),
            "Look" => DecodedFav::Page(LOCAL_LOOK),
            "Wanted" => DecodedFav::Page(LOCAL_WANTED),
            // Old Extras page favourites and earlier CashBank tokens open the Cash page.
            "Extras" | "Cash" | "CashBank" => DecodedFav::Page(LOCAL_CASH),
            "NoClip" => DecodedFav::Page(LOCAL_NOCLIP),
            "Freecam" => DecodedFav::Page(LOCAL_FREECAM),
            "LookBodyShape" => DecodedFav::Page(LOCAL_BODY),
            "NpcHairstyles" => DecodedFav::Page(wardrobe::main_page(engine::ClothingType::Hair) - crate::tabs::PLAYER_BASE),
            "LookClothing" => DecodedFav::Page(LOCAL_CLOTHING),
            "LookOutfits" | "LookMoreClothing" => DecodedFav::Page(LOCAL_OUTFITS),
            "MovementOnFoot" => DecodedFav::Page(LOCAL_FOOT),
            "MovementWater" => DecodedFav::Page(LOCAL_WATER),
            "MovementPhysics" => DecodedFav::Page(LOCAL_PHYSICS),
            "FirstPerson" => DecodedFav::Page(LOCAL_FIRST_PERSON),
            "Protagonist" => DecodedFav::Page(LOCAL_PROTAGONIST),
            "CriminalProfile" => DecodedFav::Page(LOCAL_CRIMINAL_PROFILE),
            "Relationship" => DecodedFav::Page(LOCAL_RELATIONSHIP),
            "LookPhysique" => DecodedFav::Page(LOCAL_PHYSIQUE),
            "LookFineTune" => DecodedFav::Page(LOCAL_FINE_TUNE),
            "LookAdvancedBody" => DecodedFav::Page(LOCAL_ADVANCED_BODY),
            "BodyRegions" => DecodedFav::Page(LOCAL_BODY_REGIONS),
            "SizeStance" => DecodedFav::Page(LOCAL_SIZE_STANCE),
            "SoftBody" => DecodedFav::Page(LOCAL_SOFT_BODY),
            "LookRandomizeReset" => DecodedFav::Page(LOCAL_RANDOMIZE_RESET),
            "LookFaceShape" => DecodedFav::Page(LOCAL_FACE_SHAPE),
            "LookClothesFit" => DecodedFav::Page(LOCAL_CLOTHES_FIT),
            t if let Some(index) = FACE_SECTION_PAGE_TOKENS.iter().position(|&x| x == t) => {
                DecodedFav::Page(LOCAL_FACE_SECTION_BASE + index)
            }
            t if let Some(index) = FINE_TUNE_PAGE_TOKENS.iter().position(|&x| x == t) => {
                DecodedFav::Page(LOCAL_REGION_FINE_BASE + index)
            }
            t if let Some(index) = BODY_REGION_PAGE_TOKENS.iter().position(|&x| x == t) => {
                DecodedFav::Page(LOCAL_REGION_ADV_BASE + index)
            }
            // Migration of old page tokens whose pages moved under Player.
            "Clothing" => DecodedFav::Page(LOCAL_LOOK),
            "LongGuns" => DecodedFav::Row(LONG_GUNS_ROW),
            _ => DecodedFav::Page(FIRST_CLOTHING + clothing_data::PAGES.iter().position(|p| p.2 == token)?),
        })
    }
    fn encode_row(&self, row_id: usize) -> Option<String> {
        if let Some(index) = model_changer::model_index_for_row_id(row_id) {
            let id = model_changer::model_id(index)?;
            return Some(format!("row:ModelChanger.{id}"));
        }
        if !self.owns_row(row_id) {
            return None;
        }
        let owner = row_owner_token(row_id)?;
        let key = ROWS.get(row_id)?.0;
        Some(format!("row:{owner}.{key}"))
    }
    fn decode_row(&self, owner: &str, key: &str) -> Option<usize> {
        if owner == "ModelChanger" {
            return model_changer::model_index_by_id(key)
                .map(model_changer::model_row_id);
        }
        // Old favorites/keybinds on the removed AddCash row move to the new
        // Cash page's Add Cash action instead of pointing at a hidden row.
        if owner == "Player" && key == "AddCash" {
            return Some(CASH_ADD);
        }
        for i in 0..ROW_COUNT {
            if row_owner_token(i) == Some(owner) && ROWS[i].0 == key {
                return Some(i);
            }
        }
        None
    }
    fn favorite_row_ids(&self) -> Vec<usize> {
        let mut ids: Vec<usize> = (0..ROW_COUNT).filter(|&i| !hidden_ui_row(i)).collect();
        ids.extend(model_changer::favorite_row_ids());
        ids
    }

    fn refresh(&self, m: &mut Menu) {
        let v = &mut m.tabs.player.values;
        v[PLAYER_INVINCIBLE] =
            engine::can_invincible().then(|| f64::from(u8::from(engine::invincible())));
        v[PLAYER_NO_POLICE] =
            engine::can_wanted().then(|| f64::from(u8::from(engine::no_police())));
        v[PLAYER_WANTED_LEVEL] =
            engine::can_wanted().then(|| f64::from(engine::wanted_level()));
        v[PLAYER_RESTORE_VITALS] = engine::can_vitals().then_some(0.);
        let sw = |b: bool| Some(f64::from(u8::from(b)));
        let proofs = engine::can_protection();
        let bits = engine::protection_bits();
        for i in PROT_BULLETS..=PROT_MELEE {
            let bit = 1u32 << (i - PROT_BULLETS);
            v[i] = proofs.then(|| f64::from(u8::from(bits & bit != 0)));
        }
        v[KEEP_VITALS] = engine::can_vitals().then(|| sw(engine::keep_vitals())).flatten();
        v[RUN_SPEED] =
            engine::can_run_speed().then(|| engine::run_speed() as f64 / 1000.0);
        v[SUPER_JUMP] = engine::can_super_jump().then(|| sw(engine::super_jump())).flatten();
        v[NEVER_RAGDOLL] =
            engine::can_never_ragdoll().then(|| sw(engine::never_ragdoll())).flatten();
        v[STAY_ON_VEHICLES] =
            engine::can_stay_on_vehicles().then(|| sw(engine::stay_on_vehicles())).flatten();
        v[UNLIMITED_STAMINA] =
            engine::can_stamina().then(|| sw(engine::unlimited_stamina())).flatten();
        v[FAST_SWIM] = None;
        v[UNLIMITED_BREATH] =
            engine::can_unlimited_breath().then(|| sw(engine::unlimited_breath())).flatten();
        v[NO_GRAVITY] = engine::can_no_gravity().then(|| sw(engine::no_gravity())).flatten();
        v[NO_COLLISION] =
            engine::can_no_collision().then(|| sw(engine::no_collision())).flatten();
        v[LAUNCH_UP] = engine::can_launch().then_some(0.);
        v[FREEZE_SELF] = engine::can_freeze_self().then(|| sw(engine::freeze_self())).flatten();
        v[NOCLIP] = engine::can_noclip().then(|| sw(engine::noclip())).flatten();
        v[SIZE] = engine::can_size().then(|| engine::size_pct() as f64);
        v[BODY_SIZE] = v[SIZE];
        v[STANCE] = engine::can_stance().then(|| engine::stance_idx() as f64);
        let phys = crate::physique::ui_snapshot();
        m.tabs.player.custom_shape = phys.custom_store.is_some();
        for index in 0..crate::physique::CONTROL_COUNT {
            let row = SHAPE_CONTROLS[index];
            v[row] = phys.enabled[index].then_some(f64::from(phys.levels[index]));
        }
        for (kind, row) in [
            (crate::physique::KIND_MUSCLE, PHYSIQUE),
            (crate::physique::KIND_FAT, PHYSIQUE_WEIGHT),
        ] {
            let any = crate::physique::CONTROLS
                .iter()
                .enumerate()
                .any(|(i, c)| c.kind == kind && phys.enabled[i]);
            v[row] = any
                .then(|| crate::physique::macro_level(&phys.levels, kind).map(|x| x.round()))
                .flatten();
        }
        for (region, rows) in FINE_TUNE_ROWS.into_iter().enumerate() {
            for (slot, kind) in [
                (0usize, crate::physique::KIND_MUSCLE),
                (1usize, crate::physique::KIND_FAT),
            ] {
                let any = crate::physique::CONTROLS.iter().enumerate().any(|(i, c)| {
                    c.group == region && c.kind == kind && phys.enabled[i]
                });
                v[rows[slot]] = any
                    .then(|| {
                        crate::physique::region_level(&phys.levels, region, kind)
                            .map(|x| x.round())
                    })
                    .flatten();
            }
        }
        let body_enabled = phys.enabled.iter().any(|&on| on);
        v[PHYSIQUE_APPLY] = body_enabled.then_some(0.);
        v[PHYSIQUE_RESTORE] = v[PHYSIQUE_APPLY];
        v[RESET_PHYSIQUE] = body_enabled.then_some(0.);
        v[RANDOM_BODY] = body_enabled.then_some(0.);
        v[RESET_BODY] = body_enabled.then_some(0.);
        v[RESET_EVERYTHING] = body_enabled.then_some(0.);
        for (region, row) in FINE_TUNE_RESET_ROWS.into_iter().enumerate() {
            v[row] = FINE_TUNE_ROWS[region].iter().any(|&r| v[r].is_some()).then_some(0.);
            v[REGION_RESET_ROWS[region]] = crate::physique::CONTROLS.iter().enumerate()
                .any(|(i, c)| c.group == region && phys.enabled[i]).then_some(0.);
        }
        v[APPLY_BUILD] = body_enabled
            .then(|| v[APPLY_BUILD].unwrap_or(0.).round().clamp(0., (BUILDS.len() - 1) as f64));
        for (index, &row) in RANK_ROWS.iter().enumerate() {
            v[row] = phys.ranks[index].map(f64::from);
        }
        v[RESTORE_RANKS] =
            (phys.ranks_available && phys.rank_who.is_some()).then_some(0.);
        let pose = crate::body_pose::available();
        for &row in &FACE_ROWS {
            let cur = v[row].unwrap_or(0.).round().clamp(-100., 100.);
            v[row] = pose.then_some(cur);
        }
        for (index, &row) in FIT_ROWS.iter().enumerate() {
            let lo = crate::body_pose::FIT_LO[index] as f64;
            let hi = crate::body_pose::FIT_HI as f64;
            let cur = ((v[row].unwrap_or(0.) * 2.).round() / 2.).clamp(lo, hi);
            v[row] = pose.then_some(cur);
        }
        for (index, &row) in BOUNCE_ROWS.iter().enumerate() {
            let hi = crate::body_pose::BOUNCE_MAX[index] as f64;
            let default = crate::body_pose::BOUNCE_DEFAULTS[index] as f64;
            let cur = v[row].unwrap_or(default).round().clamp(0., hi);
            v[row] = pose.then_some(cur);
        }
        let stand = if v[STAND_STRAIGHT].unwrap_or(1.) != 0. { 1. } else { 0. };
        v[STAND_STRAIGHT] = pose.then_some(stand);
        for row in [RANDOM_FACE, RESET_FACE, RESET_CLOTHES_FIT, BOUNCE_OFF] {
            v[row] = pose.then_some(0.);
        }

        let v = &mut m.tabs.player.values;
        v[CHEST_PHYSICS] =
            crate::soft_body::available().then(|| crate::soft_body::level(0) as f64);
        v[BUTT_PHYSICS] =
            crate::soft_body::available().then(|| crate::soft_body::level(1) as f64);
        v[OPACITY] = engine::can_opacity().then(|| engine::opacity() as f64);
        v[CLEAN_UP] = engine::can_clean().then_some(0.);
        v[SPECIAL_ABILITY] =
            engine::can_special_ability().then(|| sw(engine::special_ability())).flatten();
        v[EXPLOSIVE_MELEE] = None;
        v[ADD_CASH] = engine::can_add_cash().then_some(CASH[m.tabs.player.cash_choice].0 as f64);
        v[ADD_BANK] = None;
        let snap_rev = engine::outfit_snap_rev();
        let action_rev = engine::outfit_action_rev();
        let can_outfits = engine::can_outfits();
        if m.tabs.player.outfit_rev != snap_rev || m.tabs.player.outfit_rev == 0 {
            let snap = engine::outfit_snapshot();
            let blocked = engine::outfit_blocked_for(snap.char_hash);
            let rows = engine::outfit_rows_for(&snap, can_outfits);
            let n = engine::clothing_len(&snap, engine::ClothingType::Outfits);
            let current = (0..n)
                .find(|&i| snap.ids[i] == snap.current_id)
                .unwrap_or(0);
            let st = &mut m.tabs.player;
            st.outfit_rev = snap_rev;
            st.outfit_ids = if snap.valid && n > 0 {
                snap.ids[..n].to_vec()
            } else {
                Vec::new()
            };
            st.worn_kits = snap
                .worn
                .map(|ids| ids.into_iter().filter(|&id| id != 0).collect());
            st.blocked_kits = blocked;
            if st.outfit_char != snap.char_hash {
                st.outfit_char = snap.char_hash;
                st.outfit_idx = [0; engine::CLOTHING_TYPE_COUNT];
                st.outfit_idx[engine::ClothingType::Outfits.index()] = current;
            }
            st.values[OUTFIT_RANDOM] = rows.random.then_some(0.);
            for kind in engine::ClothingType::ALL {
                let ri = clothing_row(kind);
                let len = engine::clothing_len(&snap, kind);
                if len == 0 {
                    st.outfit_idx[kind.index()] = 0;
                } else if st.outfit_idx[kind.index()] >= len {
                    st.outfit_idx[kind.index()] = 0;
                }
                st.values[ri] = rows
                    .kind_available(kind)
                    .then_some(st.outfit_idx[kind.index()] as f64);
            }
        }
        let snapshot_perschar = {
            let snap = engine::outfit_snapshot();
            snap.char_hash == m.tabs.player.outfit_char && snap.handle != 0 && snap.perschar != 0
        };
        let story_ready = story_outfit::ui_ready(
            m.tabs.player.outfit_char,
            can_outfits,
            snapshot_perschar,
            m.live,
        );
        m.tabs.player.values[RESTORE_STORY_OUTFIT] = story_ready.then_some(0.);
        m.tabs.player.hair_stamp = hair::stamp();
        {
            let st = &mut m.tabs.player;
            wardrobe::reconcile_pending(
                &mut st.wardrobe_pending,
                st.outfit_char,
                st.worn_kits.as_deref(),
                &st.blocked_kits,
                action_rev,
                crate::core::perf::now_ms(),
            );
        }
        m.read_module(0, |k| {
            crate::freecam::is_ready()
                .then(|| crate::freecam::menu_get(k))
                .flatten()
        });
        m.read_module(1, |k| {
            crate::longgun::is_ready()
                .then(|| crate::longgun::menu_get(k))
                .flatten()
        });
        m.read_module(2, |k| {
            crate::clothing::is_ready()
                .then(|| crate::clothing::menu_get(k))
                .flatten()
        });
        m.read_module(3, |k| {
            crate::freecam::is_ready()
                .then(|| crate::freecam::noclip_menu_get(k))
                .flatten()
        });
        m.read_module(4, |k| {
            crate::first_person::is_ready()
                .then(|| crate::first_person::menu_get(k))
                .flatten()
        });
        let armour = crate::player_plus::can_armour();
        let can_jump = engine::can_super_jump();
        let wallet = crate::wallet::available();
        let cash_idx = m.tabs.player.cash_step.min(crate::wallet::CASH_STEPS.len() - 1);
        let bank_idx = m.tabs.player.bank_step.min(crate::wallet::BANK_STEPS.len() - 1);
        let v = &mut m.tabs.player.values;
        v[ARMOUR_VEST] = armour.then_some(0.);
        v[REMOVE_ARMOUR] = armour.then_some(0.);
        v[ARMOUR_INFO] = armour.then_some(0.);
        v[EVERYONE_IGNORES] = crate::player_plus::can_ignore()
            .then(|| sw(crate::player_plus::everyone_ignores()))
            .flatten();
        v[JUMP_HEIGHT] = can_jump.then(|| crate::player_plus::jump_height() as f64);
        v[EXPLOSIVE_LANDING] = can_jump
            .then(|| sw(crate::player_plus::explosive_landing()))
            .flatten();
        v[CASH_AMOUNT] = wallet.then(|| crate::wallet::CASH_STEPS[cash_idx] as f64);
        v[CASH_ADD] = wallet.then_some(0.);
        v[BANK_AMOUNT] = wallet.then(|| crate::wallet::BANK_STEPS[bank_idx] as f64);
        v[BANK_ADD] = wallet.then_some(0.);
        v[CLEAR_WANTED] = crime::available(crime::Action::ClearWanted).then_some(0.);
        v[CLEAR_CRIME_RECORD] = crime::available(crime::Action::ClearCrimeRecord).then_some(0.);
        v[CLEAR_HEAT] = crime::available(crime::Action::ClearHeat).then_some(0.);
        v[CLEAR_WITNESSES] = crime::available(crime::Action::ClearWitnesses).then_some(0.);
        v[CRIMES_NO_STARS] = crime::can_crimes_no_stars()
            .then(|| sw(crime::crimes_no_stars()))
            .flatten();
        let protag_status = protagonist::can_status();
        let protag_switch = protagonist::can_switch();
        v[PROTAGONIST_CURRENT] = protag_status.then_some(0.);
        v[PROTAGONIST_PARTNER] = protag_status.then_some(0.);
        v[PROTAGONIST_REFRESH] = protag_status.then_some(0.);
        v[PROTAGONIST_SWAP] = protag_switch.then_some(0.);
        v[PROTAGONIST_JASON] = protag_switch.then_some(0.);
        v[PROTAGONIST_LUCIA] = protag_switch.then_some(0.);
        let crim_read = criminal_profile::can_read();
        let crim_write = criminal_profile::can_write();
        v[CRIMINAL_JASON_STATUS] = crim_read.then_some(0.);
        v[CRIMINAL_LUCIA_STATUS] = crim_read.then_some(0.);
        v[CRIMINAL_CHARACTER] = crim_write.then(|| v[CRIMINAL_CHARACTER].unwrap_or(0.));
        v[CRIMINAL_TIER] = crim_write.then(|| v[CRIMINAL_TIER].unwrap_or(0.));
        v[CRIMINAL_APPLY] = crim_write.then_some(0.);
        v[CRIMINAL_RESET] = crim_write.then_some(0.);
        v[CRIMINAL_LOCK] = crim_write.then(|| sw(criminal_profile::locked())).flatten();
        let rel_read = relationship::can_read();
        let rel_write = relationship::can_write();
        v[RELATIONSHIP_STATUS] = rel_read.then_some(0.);
        v[RELATIONSHIP_REFRESH] = rel_read.then_some(0.);
        v[RELATIONSHIP_TARGET] = rel_write.then(|| {
            v[RELATIONSHIP_TARGET].unwrap_or(relationship::DEFAULT_TARGET as f64)
        });
        v[RELATIONSHIP_APPLY] = rel_write.then_some(0.);
        v[RELATIONSHIP_LOCK] = relationship::lock_switch_state()
            .map(|on| f64::from(u8::from(on)));
    }
    fn changed(&self, before: &Menu, after: &Menu) -> bool {
        before.tabs.player.values != after.tabs.player.values
    }
    fn on_open(&self, m: &mut Menu) {
        if m.live {
            self.refresh(m);
            model_changer::focus(Some(m));
        }
    }

    fn after_key(&self, m: &Menu, _key: u32, closed: bool) {
        model_changer::focus((!closed).then_some(m));
    }

    fn on_overlay_closed(&self) {
        model_changer::focus(None);
    }

    fn load_priority(&self) -> u8 {
        2
    }
    fn save_priority(&self) -> u8 {
        3
    }
    fn load(&self, m: &mut Menu, path: &Path) {
        story_outfit::load(path);
        hair::load(path);
        let mut loaded = [false; ROW_COUNT];
        match crate::ini::section_values(path, "Player") {
            Ok(entries) => {
                for (k, val) in entries {
                    let Some(i) = (18..ROW_COUNT).find(|&i| {
                        player_saved(i) && ROWS[i].0.eq_ignore_ascii_case(k.trim())
                    }) else {
                        continue;
                    };
                    let Ok(v) = val.trim().parse::<f64>() else {
                        continue;
                    };
                    if !v.is_finite() {
                        continue;
                    }
                    loaded[i] = true;
                    if i == SIZE || i == BODY_SIZE {
                        if let Some(pct) = load_player_setting(i, v) {
                            m.tabs.player.values[SIZE] = Some(pct);
                            m.tabs.player.values[BODY_SIZE] = Some(pct);
                        }
                        continue;
                    }
                    if i == ADD_CASH {
                        let index = nearest_cash(v);
                        m.tabs.player.cash_choice = index;
                        m.tabs.player.values[i] = Some(CASH[index].0 as f64);
                        continue;
                    }
                    if i == CASH_AMOUNT {
                        let index = crate::wallet::nearest_cash_step(v.round() as i64);
                        m.tabs.player.cash_step = index;
                        m.tabs.player.values[i] =
                            Some(crate::wallet::CASH_STEPS[index] as f64);
                        continue;
                    }
                    if i == BANK_AMOUNT {
                        let index = crate::wallet::nearest_bank_step(v.round() as i64);
                        m.tabs.player.bank_step = index;
                        m.tabs.player.values[i] =
                            Some(crate::wallet::BANK_STEPS[index] as f64);
                        continue;
                    }
                    if let Some(v) = load_player_setting(i, v) {
                        m.tabs.player.values[i] = Some(v);
                    }
                }
                if m.tabs.player.values[PLAYER_NO_POLICE] == Some(1.) {
                    m.tabs.player.values[PLAYER_WANTED_LEVEL] = Some(0.);
                    engine::set_wanted_level(0);
                }
            }
            Err(e) => crate::log(format!("ModMenu.ini [Player]: {e}")),
        }
        // First Person settings ([FirstPerson]) are read here too so needs_fiber()
        // sees a persisted Enabled=1 before the module worker has set anything.
        match crate::ini::section_values(path, "FirstPerson") {
            Ok(entries) => {
                for (k, val) in entries {
                    let key = k.trim().to_ascii_lowercase();
                    if matches!(key.as_str(), "footfov" | "vehiclefov") {
                        let Ok(raw) = val.trim().parse::<f64>() else {
                            continue;
                        };
                        let Some(v) = crate::first_person::clamp_fov_setting(raw) else {
                            continue;
                        };
                        let row = if key == "footfov" {
                            FIRST_PERSON_FOV_FOOT
                        } else {
                            FIRST_PERSON_FOV_VEHICLE
                        };
                        m.tabs.player.values[row] = Some(v);
                        continue;
                    }
                    let on = match val.trim().to_ascii_lowercase().as_str() {
                        "true" | "1" | "yes" | "on" => Some(1.0),
                        "false" | "0" | "no" | "off" => Some(0.0),
                        _ => None,
                    };
                    let Some(on) = on else { continue };
                    match key.as_str() {
                        "enabled" => m.tabs.player.values[FIRST_PERSON_ENABLED] = Some(on),
                        "invehicles" => m.tabs.player.values[FIRST_PERSON_IN_VEHICLES] = Some(on),
                        _ => {}
                    }
                }
            }
            Err(e) => crate::log(format!("ModMenu.ini [FirstPerson]: {e}")),
        }
        if m.live {
            apply_loaded_look(m, &loaded);
        }
    }
    fn reset_defaults(&self, m: &mut Menu) {
        hair::restore();
        let defaults = default_values();
        let mut values_reset = 0usize;
        let mut not_ready: Vec<(&'static str, &'static str)> = Vec::new();
        for i in 0..ROW_COUNT {
            if is_resettable_row(i) && let Some(d) = defaults[i] {
                m.tabs.player.values[i] = Some(d);
                values_reset += 1;
            }
        }
        // Add Cash is an action row whose persisted selector value still returns to default.
        m.tabs.player.values[ADD_CASH] = defaults[ADD_CASH];
        m.tabs.player.cash_choice = CASH_DEFAULT;
        m.tabs.player.cash_step = crate::wallet::CASH_DEFAULT_IDX;
        m.tabs.player.bank_step = crate::wallet::BANK_DEFAULT_IDX;
        m.tabs.player.rel_lock_arm_until_ms = 0;
        m.tabs.player.values[CRIMINAL_CHARACTER] = defaults[CRIMINAL_CHARACTER];
        m.tabs.player.values[CRIMINAL_TIER] = defaults[CRIMINAL_TIER];
        m.tabs.player.values[RELATIONSHIP_TARGET] = defaults[RELATIONSHIP_TARGET];
        m.tabs.player.dirty.fill(None);

        if m.live {
            // Player engine settings are desired-state atomics read by the game tick; writing
            // them directly works even before capability probing, so a live reset never depends
            // on UI gates. Static/preview menus do not touch shared engine state.
            clear_pending_soft_body();
            crate::physique::clear_persisted_restore();
            crate::body_pose::clear_ped();
            sync_body_pose(m);
            engine::set_invincible(false);
            engine::set_no_police(false);
            engine::set_wanted_level(0);
            for row in PROT_BULLETS..=PROT_MELEE {
                engine::set_protection(1 << (row - PROT_BULLETS), false);
            }
            engine::set_keep_vitals(false);
            engine::set_run_speed((defaults[RUN_SPEED].unwrap_or(1.) * 1000.) as u32);
            engine::set_super_jump(false);
            engine::set_never_ragdoll(false);
            engine::set_stay_on_vehicles(false);
            engine::set_unlimited_stamina(false);
            engine::set_unlimited_breath(false);
            engine::set_no_gravity(false);
            engine::set_no_collision(false);
            engine::set_freeze_self(false);
            engine::set_noclip(false);
            engine::set_size_pct(100);
            engine::request_stance(0);
            engine::set_opacity(100);
            engine::set_special_ability(false);
            crate::player_plus::set_everyone_ignores(false);
            crate::player_plus::set_jump_height(defaults[JUMP_HEIGHT].unwrap_or(5.) as u32);
            crate::player_plus::set_explosive_landing(false);
            crime::set_crimes_no_stars(false);
            let _ = criminal_profile::set_lock(false, 0);
            let physique_active = crate::physique::ui_snapshot().enabled.iter().any(|&on| on);
            if physique_active && !crate::physique::request_restore() {
                let reason = "player_not_ready";
                not_ready.push(("physique", reason));
                crate::tabs::settings::add_reset_retry(
                    "player",
                    "physique",
                    reason,
                    retry_physique_restore,
                );
            }
            for part in [crate::soft_body::PART_CHEST, crate::soft_body::PART_BUTT] {
                if !crate::soft_body::set_level(part, crate::soft_body::GAME_LEVEL) {
                    let reason = "soft_body_not_ready";
                    not_ready.push(("soft_body", reason));
                    crate::tabs::settings::add_reset_retry(
                        "player",
                        "soft_body",
                        reason,
                        retry_soft_body_defaults,
                    );
                    break;
                }
            }
        }

        if m.live {
            let freecam_keys = FREECAM_SETTING_ROWS
                .into_iter()
                .filter_map(|i| defaults[i].map(|d| (ROWS[i].0, d)))
                .collect::<Vec<_>>();
            let noclip_keys = (NOCLIP_BASE_SPEED..=NOCLIP_INVERT_Y)
                .filter_map(|i| defaults[i].map(|d| (ROWS[i].0, d)))
                .collect::<Vec<_>>();
            let mut freecam_ok = crate::freecam::menu_set("Active", 0.0);
            for (key, value) in freecam_keys {
                freecam_ok &= crate::freecam::menu_set(key, value);
            }
            for (key, value) in noclip_keys {
                freecam_ok &= crate::freecam::noclip_menu_set(key, value);
            }
            let freecam_reason = if !crate::freecam::is_ready() {
                "module_not_ready"
            } else if !freecam_ok {
                "set_refused"
            } else {
                ""
            };
            if !freecam_reason.is_empty() {
                not_ready.push(("freecam", freecam_reason));
                crate::tabs::settings::add_reset_retry(
                    "player",
                    "freecam",
                    freecam_reason,
                    retry_freecam_defaults,
                );
            }

            let longgun_ok = crate::longgun::menu_set("Enabled", 0.0);
            let longgun_reason = if !crate::longgun::is_ready() {
                "module_not_ready"
            } else if !longgun_ok {
                "set_refused"
            } else {
                ""
            };
            if !longgun_reason.is_empty() {
                not_ready.push(("longgun", longgun_reason));
                crate::tabs::settings::add_reset_retry(
                    "player",
                    "longgun",
                    longgun_reason,
                    retry_longgun_defaults,
                );
            }

            let mut clothing_ok = true;
            for key in ["Enabled", "HideHat", "HideGlasses", "IncludeNpcs"] {
                clothing_ok &= crate::clothing::menu_set(key, 0.0);
            }
            let clothing_reason = if !crate::clothing::is_ready() {
                "module_not_ready"
            } else if !clothing_ok {
                "set_refused"
            } else {
                ""
            };
            if !clothing_reason.is_empty() {
                not_ready.push(("clothing", clothing_reason));
                crate::tabs::settings::add_reset_retry(
                    "player",
                    "clothing",
                    clothing_reason,
                    retry_clothing_defaults,
                );
            }

            let fp_enabled = crate::first_person::menu_set("Enabled", 0.0);
            let fp_vehicles = crate::first_person::menu_set("InVehicles", 0.0);
            let fp_fovs = crate::first_person::menu_set("FootFov", 0.0)
                && crate::first_person::menu_set("VehicleFov", 0.0);
            let fp_reason = if !crate::first_person::is_ready() {
                "module_not_ready"
            } else if !fp_vehicles {
                "vehicle_detection_unavailable"
            } else if !fp_enabled || !fp_fovs {
                "set_refused"
            } else {
                ""
            };
            if !fp_reason.is_empty() {
                not_ready.push(("first_person", fp_reason));
                crate::tabs::settings::add_reset_retry(
                    "player",
                    "first_person",
                    fp_reason,
                    retry_first_person_defaults,
                );
            }
        }

        let not_ready_text = if not_ready.is_empty() {
            "none".to_string()
        } else {
            not_ready
                .iter()
                .map(|(item, reason)| format!("{item}:{reason}"))
                .collect::<Vec<_>>()
                .join(",")
        };
        crate::log(format!(
            "ui: reset tab=player values=default resettable_rows={values_reset} cash={} modules=[freecam,longgun,clothing,noclip,firstperson] engine=default physique=restored soft_body=game live={} not_ready=[{not_ready_text}] result=ok",
            CASH[CASH_DEFAULT].0,
            if m.live { "applied" } else { "static" }
        ));
    }
    fn save(&self, m: &Menu, s: &mut String) {
        story_outfit::save(s);
        hair::save(s);
        let mut saved: Vec<&'static str> = Vec::new();
        for (i, slot) in m.tabs.player.dirty.iter().enumerate().skip(1) {
            if let Some(v) = *slot {
                if config_row(i) {
                    let (section, value) = encode(i, v);
                    crate::ini::patch(s, section, ROWS[i].0, &value);
                    saved.push(ROWS[i].0);
                } else if player_saved(i) {
                    crate::ini::patch(s, "Player", ROWS[i].0, &number(v));
                    saved.push(ROWS[i].0);
                }
            }
        }
        if !saved.is_empty() {
            crate::log(format!(
                "player: save path=ModMenu.ini keys={} result=patched",
                saved.join(",")
            ));
        }
    }
    fn dirty(&self, m: &Menu) -> bool {
        story_outfit::dirty()
            || hair::dirty()
            || m.tabs.player.dirty.iter().enumerate().skip(1).any(|(i, slot)| {
                slot.is_some() && (config_row(i) || player_saved(i))
            })
    }
    fn dirty_state(&self, m: &Menu) -> u64 {
        let mut h = 1469598103934665603u64;
        for slot in m.tabs.player.dirty {
            h ^= match slot {
                None => 0,
                Some(v) => v.to_bits().wrapping_add(1),
            };
            h = h.wrapping_mul(1099511628211);
        }
        h ^ story_outfit::stamp() ^ hair::stamp()
    }
    fn clear_dirty(&self, m: &mut Menu) {
        m.tabs.player.dirty.fill(None);
        story_outfit::clear_dirty();
        hair::clear_dirty();
    }
    fn init_fiber(&self, vh: windows::Win32::Foundation::HMODULE, base: usize, image_size: usize) {
        unsafe {
            engine::init(vh, base, image_size);
            crate::soft_body::init(base, image_size);
            crime::init();
            protagonist::init(base, image_size);
            model_changer::init(vh, base, image_size);
            criminal_profile::init();
            relationship::init(base, image_size);
        }
    }
    fn tick(&self, base: usize) {
        apply_pending_soft_body();
        unsafe {
            engine::tick(base);
        }
        crime::tick();
        protagonist::tick();
        model_changer::tick(base);
        criminal_profile::tick();
        relationship::tick();
        crate::first_person::fiber_tick(base);
    }
    fn needs_fiber(&self, m: &Menu) -> bool {
        if model_changer::needs_fiber() || crate::physique::session_only() {
            return true;
        }
        let soft_game = crate::soft_body::GAME_LEVEL as f64;
        if m.tabs.player.values[FIRST_PERSON_ENABLED] == Some(1.)
            || m.tabs.player.values[CRIMES_NO_STARS] == Some(1.)
            || m.tabs.player.values[CRIMINAL_LOCK] == Some(1.)
            || m.tabs.player.values[CHEST_PHYSICS].is_some_and(|v| v != soft_game)
            || m.tabs.player.values[BUTT_PHYSICS].is_some_and(|v| v != soft_game)
            || shape_rows_all()
                .any(|id| m.tabs.player.values[id].is_some_and(|v| v != 0.))
            || FACE_ROWS
                .iter()
                .chain(FIT_ROWS.iter())
                .any(|&id| m.tabs.player.values[id].is_some_and(|v| v != 0.))
            || BOUNCE_ROWS[..2]
                .iter()
                .any(|&id| m.tabs.player.values[id].is_some_and(|v| v > 0.))
            || (m.tabs.player.values[STAND_STRAIGHT].unwrap_or(1.) != 0.
                && m.tabs.player.values[SIZE].is_some_and(|v| v > 100.))
            || engine::stance_idx() != 0
            || engine::size_cam_needs_fiber()
        {
            return true;
        }
        m.binds.rows.iter().any(|b| match b.target {
            Fav::Row(id) => {
                id == FIRST_PERSON_ENABLED
                    || id == FIRST_PERSON_IN_VEHICLES
                    || (CLEAR_WANTED..=CRIMES_NO_STARS).contains(&id)
                    || (PROTAGONIST_REFRESH..=RELATIONSHIP_LOCK).contains(&id)
                    || shape_row(id).is_some()
                    || RANK_ROWS.contains(&id)
                    || matches!(
                        id,
                        RESTORE_RANKS
                            | APPLY_BUILD
                            | RESET_PHYSIQUE
                            | RANDOM_BODY
                            | RESET_BODY
                            | RESET_EVERYTHING
                            | RESET_CHEST..=RESET_REGION_BACK_NECK
                            | FACE_ROW_BASE..=BOUNCE_OFF
                    )
            }
            _ => false,
        })
    }
    fn shots(&self) -> Vec<Shot> {
        fn outfits(m: &mut Menu, row: usize) {
            m.page = OUTFITS_PAGE;
            for id in [OUTFIT_RANDOM, OUTFIT_JASON, RESTORE_STORY_OUTFIT] {
                m.tabs.player.values[id] = Some(0.);
            }
            m.row = row;
            m.top = row.saturating_sub(4).min(OUTFITS_ROWS.len().saturating_sub(crate::menu::page_rows(m)));
        }

        fn fixture(m: &mut Menu) {
            m.favorites = vec![
                Fav::Row(PLAYER_INVINCIBLE),
                Fav::Row(PLAYER_WANTED_LEVEL),
                Fav::Row(PLAYER_RESTORE_VITALS),
                Fav::Page(MOVEMENT_PAGE),
            ];
            m.tabs.player.values[PLAYER_INVINCIBLE] = Some(1.);
            m.tabs.player.values[PLAYER_WANTED_LEVEL] = Some(3.);
        }
        vec![
            Shot {
                name: "home",
                setup: |m| {
                    m.page = HOME_PAGE;
                    fixture(m);
                },
            },
            Shot {
                name: "player",
                setup: |m| {
                    m.page = PLAYER_PAGE;
                    fixture(m);
                    m.row = 1;
                },
            },
            Shot {
                name: "health",
                setup: |m| {
                    m.page = HEALTH_PAGE;
                    m.row = 1;
                },
            },
            Shot {
                name: "movement",
                setup: |m| {
                    m.page = MOVEMENT_PAGE;
                    m.tabs.player.values[RUN_SPEED] = Some(1.15);
                    m.tabs.player.values[SUPER_JUMP] = Some(1.);
                    m.row = 0;
                },
            },
            Shot {
                name: "look-tops",
                setup: |m| m.page = wardrobe::main_page(engine::ClothingType::Tops),
            },
            Shot {
                name: "look-tshirts",
                setup: |m| m.page = crate::tabs::PLAYER_BASE + FIRST_CLOTHING
                    + clothing_data::PAGES.iter().position(|p| p.2 == "LookTopsTShirts").unwrap(),
            },
            Shot {
                name: "look",
                setup: |m| m.page = LOOK_PAGE,
            },
            Shot {
                name: "look-de",
                setup: |m| {
                    m.page = LOOK_PAGE;
                    m.language = crate::i18n::Language::De;
                },
            },
            Shot {
                name: "look-undress",
                setup: |m| m.page = CLOTHING_PAGE,
            },
            Shot {
                name: "look-outfits",
                setup: |m| outfits(m, 0),
            },
            Shot {
                name: "look-outfits-de",
                setup: |m| {
                    m.language = crate::i18n::Language::De;
                    outfits(m, 0);
                },
            },
            Shot {
                name: "look-body",
                setup: |m| {
                    m.page = BODY_PAGE;
                    m.tabs.player.values[SIZE] = Some(125.);
                    m.tabs.player.values[STANCE] = Some(1.);
                    m.tabs.player.values[PHYSIQUE] = Some(25.);
                    m.tabs.player.values[PHYSIQUE_WEIGHT] = Some(-35.);
                    m.tabs.player.values[ABDOMEN] = Some(10.);
                    m.tabs.player.values[HIP_LEVEL] = Some(-15.);
                    m.tabs.player.values[CHEST_LEVEL] = Some(85.);
                    m.tabs.player.values[PHYSIQUE_APPLY] = Some(0.);
                    m.tabs.player.values[PHYSIQUE_RESTORE] = Some(0.);
                    m.tabs.player.values[CHEST_PHYSICS] = Some(3.);
                    m.tabs.player.values[BUTT_PHYSICS] = Some(2.);
                    m.top = 0;
                    m.row = 0;
                },
            },
            Shot {
                name: "look-physique",
                setup: |m| {
                    m.page = PHYSIQUE_PAGE;
                    m.tabs.player.values[STRENGTH] = Some(6.);
                    m.tabs.player.values[PHYSIQUE] = Some(25.);
                    m.tabs.player.values[PHYSIQUE_WEIGHT] = Some(-35.);
                    m.tabs.player.values[APPLY_BUILD] = Some(2.);
                    m.tabs.player.values[RESET_PHYSIQUE] = Some(0.);
                    m.top = 0;
                    m.row = 1;
                },
            },
            Shot {
                name: "look-physique-de",
                setup: |m| {
                    m.language = crate::i18n::Language::De;
                    m.page = PHYSIQUE_PAGE;
                    m.tabs.player.values[STRENGTH] = Some(6.);
                    m.tabs.player.values[PHYSIQUE] = Some(25.);
                    m.tabs.player.values[PHYSIQUE_WEIGHT] = Some(-35.);
                    m.tabs.player.values[APPLY_BUILD] = Some(2.);
                    m.tabs.player.values[RESET_PHYSIQUE] = Some(0.);
                    m.top = 0;
                    m.row = 1;
                },
            },
            Shot {
                name: "look-fine-tune",
                setup: |m| {
                    m.page = FINE_TUNE_PAGE;
                    m.top = 0;
                    m.row = 0;
                },
            },
            Shot {
                name: "look-fine-tune-arms",
                setup: |m| {
                    m.page = crate::tabs::PLAYER_BASE + LOCAL_REGION_FINE_BASE + 4;
                    m.tabs.player.values[FINE_TUNE_ARMS_MUSCLE] = Some(15.);
                    m.tabs.player.values[FINE_TUNE_ARMS_FAT] = Some(-5.);
                    m.tabs.player.values[RESET_ARMS_SHOULDERS] = Some(0.);
                    m.top = 0;
                    m.row = 0;
                },
            },
            Shot {
                name: "look-advanced-body",
                setup: |m| {
                    m.page = ADVANCED_BODY_PAGE;
                    m.tabs.player.values[PHYSIQUE_WEIGHT] = Some(-35.);
                    m.tabs.player.values[PHYSIQUE] = Some(25.);
                    m.tabs.player.values[RANDOM_BODY] = Some(0.);
                    m.tabs.player.values[RESET_BODY] = Some(0.);
                    m.tabs.player.values[RESET_EVERYTHING] = Some(0.);
                    m.tabs.player.values[PHYSIQUE_APPLY] = Some(0.);
                    m.tabs.player.values[PHYSIQUE_RESTORE] = Some(0.);
                    m.top = 0;
                    m.row = 0;
                },
            },
            Shot {
                name: "look-body-regions",
                setup: |m| {
                    m.page = BODY_REGIONS_PAGE;
                    m.top = 0;
                    m.row = 0;
                },
            },
            Shot {
                name: "look-body-region-chest",
                setup: |m| {
                    m.page = crate::tabs::PLAYER_BASE + LOCAL_REGION_ADV_BASE;
                    m.tabs.player.values[CHEST_FAT] = Some(10.);
                    m.tabs.player.values[CHEST_MUSCLE] = Some(-5.);
                    m.tabs.player.values[BREAST_SIZE] = Some(5.);
                    m.tabs.player.values[BREAST_HEIGHT] = Some(15.);
                    m.tabs.player.values[BREAST_SPACING] = Some(0.);
                    m.tabs.player.values[BREAST_ROUND] = Some(0.);
                    m.tabs.player.values[CLEAVAGE] = Some(0.);
                    m.tabs.player.values[CHEST_LEVEL] = Some(85.);
                    m.tabs.player.values[RESET_REGION_CHEST] = Some(0.);
                    m.load_binds(vec![(Fav::Row(CHEST_LEVEL).encode().unwrap(), "pad:LB+X;key:G".into())]);
                    m.top = 0;
                    m.row = 7;
                },
            },
            Shot {
                name: "look-body-region-chest-de",
                setup: |m| {
                    m.language = crate::i18n::Language::De;
                    m.page = crate::tabs::PLAYER_BASE + LOCAL_REGION_ADV_BASE;
                    m.tabs.player.values[CHEST_FAT] = Some(10.);
                    m.tabs.player.values[CHEST_MUSCLE] = Some(-5.);
                    m.tabs.player.values[BREAST_SIZE] = Some(5.);
                    m.tabs.player.values[BREAST_HEIGHT] = Some(15.);
                    m.tabs.player.values[CHEST_LEVEL] = Some(85.);
                    m.tabs.player.values[RESET_REGION_CHEST] = Some(0.);
                    m.top = 0;
                    m.row = 1;
                },
            },
            Shot {
                name: "look-body-restore",
                setup: |m| {
                    m.page = crate::tabs::PLAYER_BASE + LOCAL_REGION_ADV_BASE;
                    m.tabs.player.values[CHEST_LEVEL] = Some(85.);
                    m.tabs.player.values[HIP_SPAN] = Some(10.);
                    m.tabs.player.values[RESET_REGION_CHEST] = Some(0.);
                    m.load_binds(vec![(Fav::Row(CHEST_LEVEL).encode().unwrap(), "pad:LB+X;key:G".into())]);
                    m.top = 0;
                    m.row = 7;
                },
            },
            Shot {
                name: "look-outfits-categories",
                setup: |m| outfits(m, 9),
            },
            Shot {
                name: "look-outfits-categories-de",
                setup: |m| {
                    m.language = crate::i18n::Language::De;
                    outfits(m, 9);
                },
            },
            Shot {
                name: "look-story-outfit",
                setup: |m| outfits(m, 0),
            },
            Shot {
                name: "look-story-outfit-de",
                setup: |m| {
                    m.language = crate::i18n::Language::De;
                    outfits(m, 0);
                },
            },
            Shot {
                name: "wanted",
                setup: |m| {
                    m.page = WANTED_PAGE;
                    m.tabs.player.values[LONG_GUNS_ROW] = Some(1.);
                    m.tabs.player.values[PLAYER_WANTED_LEVEL] = Some(3.);
                    m.tabs.player.values[PLAYER_NO_POLICE] = Some(0.);
                    m.row = 0;
                },
            },
            Shot {
                name: "health-armour",
                setup: |m| {
                    m.page = HEALTH_PAGE;
                    crate::player_plus::preview_armour(125.0, 150.0);
                    m.tabs.player.values[SPECIAL_ABILITY] = Some(1.);
                    m.tabs.player.values[ARMOUR_INFO] = Some(0.);
                    m.tabs.player.values[EVERYONE_IGNORES] = Some(1.);
                    m.top = 6;
                    m.row = 12;
                },
            },
            Shot {
                name: "movement-jump",
                setup: |m| {
                    m.page = FOOT_PAGE;
                    m.tabs.player.values[SUPER_JUMP] = Some(1.);
                    m.tabs.player.values[JUMP_HEIGHT] = Some(12.);
                    m.tabs.player.values[EXPLOSIVE_LANDING] = Some(1.);
                    m.row = 3;
                    m.top = 0;
                },
            },
            Shot {
                name: "cash-bank",
                setup: |m| {
                    m.page = CASH_PAGE;
                    crate::wallet::preview_fill(12_345, 250_000);
                    m.row = 0;
                    m.top = 0;
                },
            },
            Shot {
                name: "cash-bank-actions",
                setup: |m| {
                    m.page = CASH_PAGE;
                    crate::wallet::preview_fill(12_345, crate::wallet::BANK_CAP);
                    m.row = 3;
                    m.top = 0;
                },
            },
            Shot {
                name: "movement-foot",
                setup: |m| m.page = FOOT_PAGE,
            },
            Shot {
                name: "movement-water",
                setup: |m| {
                    m.page = WATER_PAGE;
                    m.tabs.player.values[FAST_SWIM] = Some(1.);
                },
            },
            Shot {
                name: "movement-physics",
                setup: |m| m.page = PHYSICS_PAGE,
            },
            Shot {
                name: "noclip",
                setup: |m| {
                    m.page = NOCLIP_PAGE;
                    m.tabs.player.values[NOCLIP] = Some(1.);
                    m.row = 0;
                },
            },
            Shot {
                name: "freecam",
                setup: |m| {
                    m.page = FREECAM_PAGE;
                    m.row = 0;
                },
            },
            Shot {
                name: "first-person",
                setup: |m| {
                    m.page = FIRST_PERSON_PAGE;
                    m.tabs.player.values[FIRST_PERSON_ENABLED] = Some(1.);
                    m.tabs.player.values[FIRST_PERSON_IN_VEHICLES] = Some(1.);
                    m.tabs.player.values[FIRST_PERSON_STATUS] = Some(0.);
                    m.row = 0;
                },
            },
            Shot {
                name: "first-person-off",
                setup: |m| {
                    m.page = FIRST_PERSON_PAGE;
                    m.tabs.player.values[FIRST_PERSON_ENABLED] = Some(0.);
                    m.tabs.player.values[FIRST_PERSON_IN_VEHICLES] = Some(0.);
                    m.tabs.player.values[FIRST_PERSON_STATUS] = Some(0.);
                    m.row = 0;
                },
            },
            Shot {
                name: "first-person-de",
                setup: |m| {
                    m.page = FIRST_PERSON_PAGE;
                    m.language = crate::i18n::Language::De;
                    m.tabs.player.values[FIRST_PERSON_ENABLED] = Some(1.);
                    m.tabs.player.values[FIRST_PERSON_IN_VEHICLES] = Some(0.);
                    m.tabs.player.values[FIRST_PERSON_STATUS] = Some(0.);
                    m.row = 0;
                },
            },
        ]
    }
}

/// Old favorite page token decode helper kept for tests/tools.
pub fn decode_page_token(token: &str) -> Option<usize> {
    match TAB.decode_page(token)? {
        DecodedFav::Page(id) => Some(crate::tabs::PLAYER_BASE + id),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cash_choice_wraps_and_persists_without_payout() {
        for &(amount, _) in &CASH {
            assert!(engine::cash_step(amount));
            assert_eq!(CASH[nearest_cash(amount as f64)].0, amount);
        }
        assert_eq!(CASH[nearest_cash(250_000.)].0, 100_000);
        assert_eq!(CASH[nearest_cash(2_000_000.)].0, 1_000_000);
        let mut menu = Menu::fake();
        assert_eq!(menu.tabs.player.values[ADD_CASH], Some(10_000.));
        for n in [50_000., 100_000., 500_000., 1_000_000., 1_000., 5_000., 10_000.] {
            interact_row(&mut menu, ADD_CASH, RIGHT);
            assert_eq!(menu.tabs.player.values[ADD_CASH], Some(n));
        }
        interact_row(&mut menu, ADD_CASH, crate::keys::LEFT);
        let mut ini = String::new();
        TAB.save(&menu, &mut ini);
        assert!(ini.contains("AddCash = 5000"));
        assert!(menu.tabs.player.values[ADD_BANK].is_none());
    }

    #[test]
    fn slider_positions() {
        for (i, min, max) in [
            (1, 0.5, 500.),
            (2, 0.5, 500.),
            (3, 0.5, 50.),
            (4, 0.05, 5.),
            (6, 10., 140.),
            (7, 0.005, 5.),
            (8, 5., 720.),
            (9, 0., 0.95),
            (PLAYER_WANTED_LEVEL, 0., 6.),
            (RUN_SPEED, 1., 1.15),
            (OPACITY, 0., 100.),
            (NOCLIP_BASE_SPEED, 0.5, 500.),
            (NOCLIP_SPRINT_SPEED, 0.5, 500.),
            (NOCLIP_FAST_MULTIPLIER, 0.5, 50.),
            (NOCLIP_SLOW_MULTIPLIER, 0.05, 5.),
            (NOCLIP_PAD_SENSITIVITY, 5., 720.),
            (NOCLIP_PAD_DEADZONE, 0., 0.95),
        ] {
            assert_eq!(fraction(i, min), 0.);
            assert_eq!(fraction(i, max), 1.);
        }
        assert_eq!(fraction(6, 0.), 0.);
        assert_eq!(display(6, 0.), "Game");
        assert_eq!(fraction(6, 75.), 0.5);
        assert_eq!(fraction(3, 5.), 0.5);
        assert_eq!(display(RUN_SPEED, 1.45), "1.45×");
        assert_eq!(display(OPACITY, 50.), "50%");
        assert_eq!(display(NOCLIP_BASE_SPEED, 5.0), "5 m/s");
        assert_eq!(display(NOCLIP_PAD_DEADZONE, 0.15), "15%");
    }

    #[test]
    fn look_choices_cycle_and_render() {
        assert_eq!(engine::SIZE_CHOICES.len(), 16);
        assert_eq!(engine::SIZE_CHOICES[0], 50);
        assert_eq!(engine::SIZE_CHOICES[5], 100);
        assert_eq!(engine::SIZE_CHOICES[15], 200);
        assert!(engine::SIZE_CHOICES.windows(2).all(|w| w[1] - w[0] == 10));
        assert_eq!(engine::STANCE_CHOICES, ["Default", "Drunk", "Injured"]);
        assert_eq!(default_values()[SIZE], Some(100.));
        assert_eq!(default_values()[STANCE], Some(0.));
        assert_eq!(default_values()[PHYSIQUE], Some(0.));
        assert_eq!(default_values()[PHYSIQUE_WEIGHT], Some(0.));
        assert_eq!(default_values()[PHYSIQUE_APPLY], Some(0.));
        assert_eq!(default_values()[PHYSIQUE_RESTORE], Some(0.));
        assert_eq!(default_values()[CHEST_PHYSICS], Some(2.));
        assert_eq!(default_values()[BUTT_PHYSICS], Some(2.));
        for i in OUTFIT_RANDOM..=OUTFIT_ACCESSORIES {
            assert_eq!(default_values()[i], None);
        }
        assert_eq!(cycle_index(16, 15, true), 0);
        assert_eq!(cycle_index(16, 0, false), 15);
        assert_eq!(cycle_index(3, 0, false), 2);
        assert_eq!(cycle_index(0, 4, true), 0);

        let mut menu = Menu::fake();
        interact_row(&mut menu, SIZE, RIGHT);
        assert_eq!(menu.tabs.player.values[SIZE], Some(110.));
        assert_eq!(
            row_view_for(&menu, SIZE).widget_text_for_test(),
            Some("110%".into())
        );
        assert!(matches!(
            row_view_for(&menu, SIZE).widget,
            Widget::Slider { fraction, show_handle: true, .. } if (fraction - 0.4).abs() < 1e-6
        ));
        menu.tabs.player.values[SIZE] = Some(200.);
        interact_row(&mut menu, SIZE, RIGHT);
        assert_eq!(menu.tabs.player.values[SIZE], Some(200.));
        interact_row(&mut menu, SIZE, crate::keys::LEFT);
        assert_eq!(menu.tabs.player.values[SIZE], Some(190.));
        // Slider geometry and snapping of unknown values to the nearest 10% step.
        assert_eq!(fraction(SIZE, 50.), 0.);
        assert_eq!(fraction(SIZE, 125.), 0.5);
        assert_eq!(fraction(SIZE, 200.), 1.);
        assert_eq!(display(SIZE, 75.), "75%");
        assert_eq!(step(SIZE, 100., true), 110.);
        assert_eq!(step(SIZE, 100., false), 90.);
        assert_eq!(step(SIZE, 200., true), 200.);
        assert_eq!(step(SIZE, 50., false), 50.);
        assert_eq!(step(SIZE, 125., true), 130.);
        assert_eq!(step(SIZE, 125., false), 110.);
        assert_eq!(step(SIZE, 250., true), 200.);
        assert_eq!(step(SIZE, 20., false), 50.);
        assert_eq!(engine::normalize_size_pct(125), 120);
        assert_eq!(engine::normalize_size_pct(126), 130);
        assert_eq!(engine::normalize_size_pct(10), 50);
        assert_eq!(engine::normalize_size_pct(999), 200);
        menu.tabs.player.values[SIZE] = Some(125.);
        interact_row(&mut menu, SIZE, RIGHT);
        assert_eq!(menu.tabs.player.values[SIZE], Some(130.));
        // Camera distance factor math, guards and one-line log transitions.
        assert_eq!(engine::size_cam_factor(50), 0.5);
        assert_eq!(engine::size_cam_factor(100), 1.0);
        assert_eq!(engine::size_cam_factor(150), 1.5);
        assert_eq!(engine::size_cam_factor(200), 2.0);
        assert_eq!(engine::size_cam_active_factor(100, false), None);
        assert_eq!(engine::size_cam_active_factor(200, true), None);
        assert_eq!(engine::size_cam_active_factor(200, false), Some(2.0));
        assert_eq!(engine::size_cam_active_factor(50, false), Some(0.5));
        let mut cam_log = engine::SizeCamLog::new();
        assert_eq!(cam_log.update(None, "size_100", "none"), None);
        assert_eq!(
            cam_log.update(Some(1.5), "active", "scripted_cam").as_deref(),
            Some("player: size_cam on factor=1.50 path=scripted_cam result=started")
        );
        assert_eq!(cam_log.update(Some(1.5), "active", "scripted_cam"), None);
        assert_eq!(
            cam_log.update(Some(2.0), "active", "scripted_cam").as_deref(),
            Some("player: size_cam on factor=2.00 path=scripted_cam result=factor_changed")
        );
        assert_eq!(
            cam_log.update(None, "first_person", "scripted_cam").as_deref(),
            Some("player: size_cam off reason=first_person path=scripted_cam result=stopped")
        );
        assert_eq!(cam_log.update(None, "vehicle", "scripted_cam"), None);
        assert!(!cam_log.is_active());
        // Off-condition guard matrix: active only on foot, third person, size != 100%.
        let on_foot = engine::SizeCamInputs {
            pct: 150,
            ..Default::default()
        };
        assert_eq!(engine::size_cam_off_reason(on_foot), None);
        assert_eq!(
            engine::size_cam_off_reason(engine::SizeCamInputs { pct: 50, ..on_foot }),
            None
        );
        assert_eq!(
            engine::size_cam_off_reason(engine::SizeCamInputs { pct: 100, ..on_foot }),
            Some("size_100")
        );
        assert_eq!(
            engine::size_cam_off_reason(engine::SizeCamInputs { no_player: true, ..on_foot }),
            Some("no_player")
        );
        assert_eq!(
            engine::size_cam_off_reason(engine::SizeCamInputs { first_person: true, ..on_foot }),
            Some("first_person")
        );
        assert_eq!(
            engine::size_cam_off_reason(engine::SizeCamInputs { in_vehicle: true, ..on_foot }),
            Some("vehicle")
        );
        assert_eq!(
            engine::size_cam_off_reason(engine::SizeCamInputs { dead: true, ..on_foot }),
            Some("dead")
        );
        assert_eq!(
            engine::size_cam_off_reason(engine::SizeCamInputs { cutscene: true, ..on_foot }),
            Some("cutscene")
        );
        assert_eq!(
            engine::size_cam_off_reason(engine::SizeCamInputs { faded: true, ..on_foot }),
            Some("faded")
        );
        assert_eq!(
            engine::size_cam_off_reason(engine::SizeCamInputs { player_switch: true, ..on_foot }),
            Some("player_switch")
        );
        assert_eq!(
            engine::size_cam_off_reason(
                engine::SizeCamInputs { gameplay_cam_off: true, ..on_foot }
            ),
            Some("gameplay_cam_off")
        );
        assert_eq!(
            engine::size_cam_off_reason(engine::SizeCamInputs { freecam: true, ..on_foot }),
            Some("freecam")
        );
        assert_eq!(
            engine::size_cam_off_reason(engine::SizeCamInputs { noclip: true, ..on_foot }),
            Some("noclip")
        );
        assert_eq!(
            engine::size_cam_off_reason(engine::SizeCamInputs { gore_cam: true, ..on_foot }),
            Some("gore_cam")
        );
        assert_eq!(
            engine::size_cam_off_reason(engine::SizeCamInputs {
                pct: 100,
                first_person: true,
                in_vehicle: true,
                ..on_foot
            }),
            Some("size_100")
        );
        // Smoothing eases toward the factor and clamps.
        let mid = engine::size_cam_smooth_factor(1.0, 2.0, 0.125);
        assert!(mid > 1.0 && mid < 2.0);
        assert_eq!(engine::size_cam_smooth_factor(1.0, 2.0, 0.0), 1.0);
        assert_eq!(engine::size_cam_smooth_factor(1.0, 1.0, 0.125), 1.0);
        assert_eq!(engine::size_cam_smooth_factor(1.998, 2.0, 0.125), 2.0);
        assert!(engine::size_cam_smooth_factor(1.0, 5.0, 0.125) <= 2.0);
        // View-ray offset and collision clamp math.
        let fwd = engine::size_cam_forward([0.0, 0.0, 0.0]);
        assert!((fwd[0]).abs() < 1e-5 && (fwd[1] - 1.0).abs() < 1e-5 && fwd[2].abs() < 1e-5);
        let yaw90 = engine::size_cam_forward([0.0, 0.0, std::f32::consts::FRAC_PI_2]);
        assert!((yaw90[0] + 1.0).abs() < 1e-5 && yaw90[1].abs() < 1e-5);
        let back = engine::size_cam_desired_pos([0.0, 10.0, 2.0], [0.0, -1.0, 0.0], 8.0, 2.0);
        assert_eq!(back, [0.0, 18.0, 2.0]);
        let close = engine::size_cam_desired_pos([0.0, 10.0, 2.0], [0.0, -1.0, 0.0], 8.0, 0.5);
        assert_eq!(close, [0.0, 6.0, 2.0]);
        assert_eq!(engine::size_cam_clamp_distance(4.0, None), 4.0);
        assert_eq!(
            engine::size_cam_clamp_distance(0.2, None),
            engine::SIZE_CAM_MIN_DISTANCE
        );
        assert_eq!(
            engine::size_cam_clamp_distance(4.0, Some(2.0)),
            2.0 - engine::SIZE_CAM_WALL_MARGIN
        );
        assert_eq!(engine::size_cam_clamp_distance(1.0, Some(3.0)), 1.0);
        assert_eq!(engine::size_cam_clamp_distance(4.0, Some(0.2)), 0.15);
        assert_eq!(
            engine::size_cam_failure_log_line(1.5, "scripted_cam", "probe_failed"),
            "player: size_cam on factor=1.50 path=scripted_cam result=failed reason=probe_failed"
        );
        // Player fiber stays alive while scaled or while the scripted camera settles/releases.
        assert!(!engine::size_cam_keeps_fiber(100, false));
        assert!(engine::size_cam_keeps_fiber(150, false));
        assert!(engine::size_cam_keeps_fiber(50, false));
        assert!(engine::size_cam_keeps_fiber(100, true));
        // State machine: starts smoothed, blockers release immediately, 100% settles then releases.
        assert_eq!(
            engine::size_cam_step(false, 1.0, 150, None, 0.0),
            engine::SizeCamDecision::Apply {
                factor: 1.0,
                target: 1.5,
                settling_off: false
            }
        );
        assert_eq!(
            engine::size_cam_step(true, 1.5, 150, Some("first_person"), 0.016),
            engine::SizeCamDecision::Release("first_person")
        );
        assert_eq!(
            engine::size_cam_step(false, 1.0, 150, Some("first_person"), 0.016),
            engine::SizeCamDecision::Idle
        );
        assert_eq!(
            engine::size_cam_step(false, 1.0, 100, None, 0.016),
            engine::SizeCamDecision::Idle
        );
        match engine::size_cam_step(false, 1.0, 50, None, 0.016) {
            engine::SizeCamDecision::Apply { factor, target, settling_off } => {
                assert_eq!(target, 0.5);
                assert!(factor < 1.0 && factor >= 0.5);
                assert!(!settling_off);
            }
            other => panic!("unexpected {other:?}"),
        }
        let mut settle = 1.5f32;
        let mut released = false;
        for _ in 0..200 {
            match engine::size_cam_step(true, settle, 100, None, 0.016) {
                engine::SizeCamDecision::Apply { factor, target, settling_off } => {
                    assert_eq!(target, 1.0);
                    assert!(settling_off);
                    assert!(factor <= settle && factor >= 1.0);
                    settle = factor;
                }
                engine::SizeCamDecision::Release(reason) => {
                    assert_eq!(reason, "size_100");
                    released = true;
                    break;
                }
                other => panic!("unexpected {other:?}"),
            }
        }
        assert!(released, "100% should smooth back to 1.0 then release");

        interact_row(&mut menu, STANCE, RIGHT);
        assert_eq!(menu.tabs.player.values[STANCE], Some(1.));
        assert_eq!(
            row_view_for(&menu, STANCE).widget_text_for_test(),
            Some("Drunk".into())
        );
        interact_row(&mut menu, STANCE, RIGHT);
        assert_eq!(menu.tabs.player.values[STANCE], Some(2.));
        interact_row(&mut menu, STANCE, RIGHT);
        assert_eq!(menu.tabs.player.values[STANCE], Some(0.));
        interact_row(&mut menu, STANCE, crate::keys::LEFT);
        assert_eq!(menu.tabs.player.values[STANCE], Some(2.));
        assert!(matches!(row_view_for(&menu, SIZE).widget, Widget::Slider { show_handle: true, .. }));
        assert!(matches!(row_view_for(&menu, STANCE).widget, Widget::Choice { .. }));
        for id in SHAPE {
            assert!(matches!(row_view_for(&menu, id).widget, Widget::Slider { fraction: 0.5, show_handle: true, .. }));
            let min = if id == PHYSIQUE { -40. } else { -100. };
            assert_eq!(fraction(id, min), 0.);
            assert_eq!(fraction(id, min / 2.), 0.25);
            assert_eq!(fraction(id, 50.), 0.75);
            assert_eq!(fraction(id, 100.), 1.);
        }
        assert!(matches!(row_view_for(&menu, PHYSIQUE_APPLY).widget, Widget::Action { verb: "Apply" }));
        assert!(matches!(row_view_for(&menu, PHYSIQUE_RESTORE).widget, Widget::Action { verb: "Restore" }));
        assert!(row_view_for(&menu, PHYSIQUE).available);
        for id in SHAPE {
            interact_row(&mut menu, id, RIGHT);
            assert_eq!(row_view_for(&menu, id).widget_text_for_test(), Some("+5%".into()));
            interact_row(&mut menu, id, crate::keys::LEFT);
            interact_row(&mut menu, id, crate::keys::LEFT);
            assert_eq!(menu.tabs.player.values[id], Some(-5.));
            assert!(player_saved(id));
            assert_eq!(menu.tabs.player.dirty[id], Some(-5.));
        }
        interact_row(&mut menu, PHYSIQUE_RESTORE, ENTER);
        assert!(SHAPE.iter().all(|&id| menu.tabs.player.values[id] == Some(0.)));
        assert!(SHAPE.iter().all(|&id| menu.tabs.player.dirty[id] == Some(0.)));

        // Chest/Butt soft-body choice rows cycle and mark their persisted row dirty.
        assert!(row_view_for(&menu, CHEST_PHYSICS).available);
        assert_eq!(row_view_for(&menu, CHEST_PHYSICS).widget_text_for_test(), Some("Game".into()));
        assert!(matches!(row_view_for(&menu, CHEST_PHYSICS).widget, Widget::Choice { .. }));
        assert!(matches!(row_view_for(&menu, BUTT_PHYSICS).widget, Widget::Choice { .. }));
        interact_row(&mut menu, CHEST_PHYSICS, RIGHT);
        assert_eq!(menu.tabs.player.values[CHEST_PHYSICS], Some(3.));
        assert_eq!(menu.tabs.player.dirty[CHEST_PHYSICS], Some(3.));
        assert_eq!(row_view_for(&menu, CHEST_PHYSICS).widget_text_for_test(), Some("High".into()));
        interact_row(&mut menu, CHEST_PHYSICS, crate::keys::LEFT);
        assert_eq!(menu.tabs.player.values[CHEST_PHYSICS], Some(2.));
        interact_row(&mut menu, BUTT_PHYSICS, crate::keys::LEFT);
        assert_eq!(menu.tabs.player.values[BUTT_PHYSICS], Some(1.));
        assert_eq!(menu.tabs.player.dirty[BUTT_PHYSICS], Some(1.));
        assert_eq!(row_view_for(&menu, BUTT_PHYSICS).widget_text_for_test(), Some("Low".into()));
        interact_row(&mut menu, BUTT_PHYSICS, RIGHT);
        assert_eq!(menu.tabs.player.values[BUTT_PHYSICS], Some(2.));
        // Without live capability, refresh marks soft-body and Physique rows unavailable.

        TAB.refresh(&mut menu);
        assert_eq!(menu.tabs.player.values[CHEST_PHYSICS], None);
        assert_eq!(menu.tabs.player.values[BUTT_PHYSICS], None);
        assert!(!row_view_for(&menu, CHEST_PHYSICS).available);
        assert!(!row_view_for(&menu, BUTT_PHYSICS).available);
        assert_eq!(menu.tabs.player.values[PHYSIQUE], None);
        assert_eq!(menu.tabs.player.values[PHYSIQUE_WEIGHT], None);
        assert_eq!(menu.tabs.player.values[PHYSIQUE_APPLY], None);
        assert_eq!(menu.tabs.player.values[PHYSIQUE_RESTORE], None);
        assert!(!row_view_for(&menu, PHYSIQUE).available);
        assert!(!row_view_for(&menu, PHYSIQUE_APPLY).available);

        interact_row(&mut menu, PHYSIQUE, RIGHT);
        assert_eq!(menu.tabs.player.values[PHYSIQUE], None);
    }

    trait WidgetTextForTest {
        fn widget_text_for_test(&self) -> Option<String>;
    }
    impl WidgetTextForTest for RowView {
        fn widget_text_for_test(&self) -> Option<String> {
            match &self.widget {
                Widget::Choice { text } | Widget::Slider { text, .. } => Some(text.clone()),
                _ => None,
            }
        }
    }

    #[test]
    fn look_outfit_availability_gates_character_and_caps() {
        use engine::ClothingType as T;
        let mut snap = engine::OutfitSnapshot::default();
        assert_eq!(
            engine::outfit_rows_for(&snap, true),
            engine::OutfitRows::default()
        );
        snap.valid = true;
        snap.count = 2;
        snap.ids[0] = 0xA1B2_C3D4;
        snap.ids[1] = 0x0102_0304;
        snap.handle = 7;
        snap.perschar = 0x1000;
        snap.current_id = 0x0102_0304;
        snap.char_hash = engine::CHAR_HASH_JASON;
        let jason = engine::outfit_rows_for(&snap, true);
        assert!(jason.random && jason.outfits);
        assert!(jason.tops && jason.bottoms && jason.shoes && jason.accessories);
        assert!(jason.hats && jason.glasses && jason.gloves && jason.bags && jason.jewellery && jason.masks && jason.socks && jason.hair);
        assert!(jason.dresses && jason.coveralls && !jason.swimsuits && jason.vests && jason.body_armor && jason.headphones);
        assert_eq!(engine::clothing_unavailable_reason(&snap, true, T::Tops), "");
        assert_eq!(engine::outfit_char_name(snap.char_hash), "Jason");
        assert_eq!(engine::clothing_choice_text(&snap, T::Outfits, 0), "Outfit 01");
        assert_eq!(engine::clothing_choice_text(&snap, T::Outfits, 1), "Outfit 02");
        assert_eq!(engine::clothing_choice_text(&snap, T::Outfits, 2), "--");
        for kind in T::ALL {
            if kind == T::Outfits {
                continue;
            }
            let items = engine::clothing_items(snap.char_hash, kind);
            let n = engine::clothing_len(&snap, kind);
            if kind == T::Swimsuits {
                // The game has no male catalog swimsuit/bodysuit items.
                assert!(items.is_empty() && n == 0, "{}", kind.label());
                assert!(!jason.kind_available(kind));
                continue;
            }
            assert!(n > 0, "{}", kind.label());
            assert_eq!(engine::clothing_item(&snap, kind, 0), Some(items[0].id));
            assert_eq!(engine::clothing_choice_text(&snap, kind, 0), clothing_names::name(items[0].id).unwrap_or(items[0].name));
            assert!(!items[0].name.contains("0x"), "{}", items[0].name);
            assert_eq!(engine::clothing_choice_text(&snap, kind, n), "--");
        }
        assert_eq!(
            engine::outfit_rows_for(&snap, false),
            engine::OutfitRows::default()
        );
        snap.char_hash = engine::CHAR_HASH_LUCIA;
        let lucia = engine::outfit_rows_for(&snap, true);
        assert!(lucia.random && lucia.outfits);
        assert!(lucia.tops && lucia.bottoms && lucia.shoes && lucia.accessories);
        assert!(lucia.hats && lucia.glasses && lucia.gloves && lucia.bags && lucia.jewellery && lucia.masks && lucia.socks && lucia.hair);
        assert!(lucia.dresses && lucia.coveralls && lucia.swimsuits && lucia.vests && lucia.body_armor && lucia.headphones);
        assert_eq!(engine::outfit_char_name(snap.char_hash), "Lucia");
        for kind in engine::ClothingType::ALL {
            if kind != T::Outfits {
                let items = engine::clothing_items(snap.char_hash, kind);
                assert!(!items.is_empty(), "{}", kind.label());
                assert!(items.iter().all(|e| e.id != 0 && e.category != 0));
            }
        }
        snap.char_hash = 0xDEAD_BEEF;
        let other = engine::outfit_rows_for(&snap, true);
        assert!(other.random && other.outfits);
        assert!(!other.tops && !other.bottoms && !other.shoes && !other.accessories);
        assert!(!engine::clothing_unavailable_reason(&snap, true, T::Tops).is_empty());
        snap.valid = false;
        assert!(!engine::outfit_rows_for(&snap, true).outfits);
        snap.valid = true;
        snap.count = 0;
        assert!(!engine::outfit_rows_for(&snap, true).outfits);
    }

    #[test]
    fn look_outfit_rows_do_not_depend_on_perschar_key() {
        use engine::ClothingType as T;
        // Outfit list + character known, but no persistent key/Q resolved yet:
        // all rows must still be available (the key is only needed to store).
        let mut snap = engine::OutfitSnapshot::default();
        snap.char_hash = engine::CHAR_HASH_LUCIA;
        snap.valid = true;
        snap.count = 2;
        snap.ids[0] = 0x1111_2222;
        snap.ids[1] = 0x3333_4444;
        snap.reason = "no perschar key for current character";
        assert_eq!(snap.handle, 0);
        assert_eq!(snap.perschar, 0);
        let rows = engine::outfit_rows_for(&snap, true);
        assert!(rows.random && rows.outfits);
        assert!(rows.tops && rows.bottoms && rows.shoes && rows.accessories);
        assert!(rows.hats && rows.glasses && rows.gloves && rows.bags && rows.jewellery && rows.masks && rows.socks && rows.hair);
        assert_eq!(engine::clothing_unavailable_reason(&snap, true, T::Outfits), "");
        for kind in T::ALL {
            if kind != T::Outfits {
                assert!(rows.kind_available(kind), "{}", kind.label());
                assert_eq!(engine::clothing_unavailable_reason(&snap, true, kind), "");
            }
        }
    }

    #[test]
    fn look_type_rows_survive_missing_outfit_list_and_explain_reasons() {
        use engine::ClothingType as T;
        // Character known, outfit list failed -> item rows available, whole
        // outfit rows unavailable with the list reason.
        let mut snap = engine::OutfitSnapshot::default();
        snap.char_hash = engine::CHAR_HASH_JASON;
        snap.reason = "no outfit list for current ped";
        let rows = engine::outfit_rows_for(&snap, true);
        assert!(!rows.random && !rows.outfits);
        assert!(rows.tops && rows.bottoms && rows.shoes && rows.accessories);
        assert!(rows.hats && rows.glasses && rows.gloves && rows.bags && rows.jewellery && rows.masks && rows.socks && rows.hair);
        assert_eq!(
            engine::clothing_unavailable_reason(&snap, true, T::Outfits),
            "no outfit list for current ped"
        );
        assert_eq!(engine::clothing_unavailable_reason(&snap, true, T::Tops), "");

        // No ped at all -> every row unavailable and carries the probe reason.
        let none = engine::OutfitSnapshot {
            reason: "no player ped",
            ..engine::OutfitSnapshot::default()
        };
        let none_rows = engine::outfit_rows_for(&none, true);
        for kind in T::ALL {
            assert!(!none_rows.kind_available(kind), "{}", kind.label());
            assert_eq!(
                engine::clothing_unavailable_reason(&none, true, kind),
                "no player ped",
                "{}",
                kind.label()
            );
        }

        // Natives unavailable -> single combined reason, no rows.
        assert_eq!(
            engine::outfit_rows_for(&snap, false),
            engine::OutfitRows::default()
        );
        assert_eq!(
            engine::clothing_unavailable_reason(&snap, false, T::Outfits),
            "outfit natives unavailable in this build"
        );

        // Unknown character with a real list keeps whole-outfit rows only.
        snap.char_hash = 0xDEAD_BEEF;
        snap.valid = true;
        snap.count = 1;
        snap.ids[0] = 0xAAAA_BBBB;
        snap.reason = "";
        let other = engine::outfit_rows_for(&snap, true);
        assert!(other.random && other.outfits);
        assert!(!other.tops && !other.bottoms && !other.shoes && !other.accessories);
        assert_eq!(
            engine::clothing_unavailable_reason(&snap, true, T::Shoes),
            "no real item catalog for current character"
        );
    }

    #[test]
    fn look_rows_map_to_wardrobe_types_and_preserve_keys() {
        use engine::ClothingType as T;
        assert_eq!(clothing_row(T::Outfits), OUTFIT_JASON);
        assert_eq!(clothing_row(T::Tops), OUTFIT_LUCIA);
        assert_eq!(clothing_row(T::Bottoms), OUTFIT_OTHER);
        assert_eq!(clothing_row(T::Shoes), OUTFIT_SHOES);
        assert_eq!(clothing_row(T::Accessories), OUTFIT_ACCESSORIES);
        for (row, kind) in [
            (OUTFIT_JASON, T::Outfits),
            (OUTFIT_LUCIA, T::Tops),
            (OUTFIT_OTHER, T::Bottoms),
            (OUTFIT_SHOES, T::Shoes),
            (OUTFIT_ACCESSORIES, T::Accessories),
        ] {
            assert_eq!(clothing_kind_for_row(row), Some(kind));
            assert_eq!(ROWS[row].1, kind.label());
            assert!(!is_action(row));
            assert!(!is_switch(row));
        }
        assert_eq!(ROWS[OUTFIT_JASON].0, "JasonOutfits");
        assert_eq!(ROWS[OUTFIT_LUCIA].0, "LuciaOutfits");
        assert_eq!(ROWS[OUTFIT_OTHER].0, "OtherOutfits");
        assert_eq!(ROWS[OUTFIT_RANDOM].1, "Random");
        assert_eq!(SOFT_BODY_ROWS, [CHEST_PHYSICS, BUTT_PHYSICS, OPACITY, CLEAN_UP]);
        assert_eq!(SIZE_STANCE_ROWS, [SIZE, STANCE]);
        assert_eq!(BODY_LINKS.len(), 3);
        assert_eq!(
            BODY_LINKS.iter().map(|&(label, _)| label).collect::<Vec<_>>(),
            ["Physique", "Size & Stance", "Soft Body & Effects"]
        );
        assert_eq!(BODY_REGION_LINKS.len(), 6);
        assert_eq!(OUTFITS_ROWS, &[
            RESTORE_STORY_OUTFIT, OUTFIT_RANDOM, OUTFIT_JASON, OUTFIT_LUCIA, OUTFIT_OTHER,
            OUTFIT_SHOES, OUTFIT_ACCESSORIES, HATS_ROW, GLASSES_ROW, GLOVES_ROW, BAGS_ROW,
            JEWELLERY_ROW, MASKS_ROW, SOCKS_ROW, HAIR_ROW,
            DRESSES_ROW, COVERALLS_ROW, SWIMSUITS_ROW, VESTS_ROW, BODY_ARMOR_ROW, HEADPHONES_ROW,
        ]);
        assert_eq!(ROWS[RESTORE_STORY_OUTFIT], ("RestoreStoryOutfit", "Restore Story Outfit"));
        assert_eq!(row_owner_token(RESTORE_STORY_OUTFIT), Some("Player"));
        assert_eq!(TAB.decode_row("Player", "RestoreStoryOutfit"), Some(RESTORE_STORY_OUTFIT));
        assert!(is_action(RESTORE_STORY_OUTFIT));
        assert_eq!(ROWS[CHEST_PHYSICS], ("ChestPhysics", "Chest Physics"));
        assert_eq!(ROWS[BUTT_PHYSICS], ("ButtPhysics", "Butt Physics"));
        assert_eq!(row_owner_token(CHEST_PHYSICS), Some("Player"));
        assert_eq!(row_owner_token(BUTT_PHYSICS), Some("Player"));
        assert_eq!(TAB.decode_row("Player", "ChestPhysics"), Some(CHEST_PHYSICS));
        assert_eq!(TAB.decode_row("Player", "ButtPhysics"), Some(BUTT_PHYSICS));
        assert_eq!(ROWS[OUTFIT_RANDOM].1, "Random");
        assert_eq!(ROWS[OUTFIT_SHOES].0, "ShoesClothing");
        assert_eq!(ROWS[OUTFIT_ACCESSORIES].0, "AccessoriesClothing");
        for (row, kind, key) in [
            (HATS_ROW, T::Hats, "HatsClothing"),
            (GLASSES_ROW, T::Glasses, "GlassesClothing"),
            (GLOVES_ROW, T::Gloves, "GlovesClothing"),
            (BAGS_ROW, T::Bags, "BagsClothing"),
            (JEWELLERY_ROW, T::Jewellery, "JewelleryClothing"),
            (MASKS_ROW, T::Masks, "MasksClothing"),
            (SOCKS_ROW, T::Socks, "SocksClothing"),
            (HAIR_ROW, T::Hair, "HairClothing"),
            (DRESSES_ROW, T::Dresses, "DressesClothing"),
            (COVERALLS_ROW, T::Coveralls, "CoverallsClothing"),
            (SWIMSUITS_ROW, T::Swimsuits, "SwimsuitsClothing"),
            (VESTS_ROW, T::Vests, "VestsClothing"),
            (BODY_ARMOR_ROW, T::BodyArmor, "BodyArmorClothing"),
            (HEADPHONES_ROW, T::Headphones, "HeadphonesClothing"),
        ] {
            assert_eq!(clothing_row(kind), row);
            assert_eq!(clothing_kind_for_row(row), Some(kind));
            assert_eq!(ROWS[row], (key, kind.label()));
            assert_eq!(row_owner_token(row), Some("Player"));
            assert!(!is_action(row) && !is_switch(row) && !player_saved(row));
        }
    }

    #[test]
    fn generated_catalogs_have_unique_named_items_for_both_characters() {
        use engine::ClothingType as T;
        for ch in [engine::CHAR_HASH_JASON, engine::CHAR_HASH_LUCIA] {
            for kind in T::ALL {
                if kind == T::Outfits {
                    continue;
                }
                let items = engine::clothing_items(ch, kind);
                if ch == engine::CHAR_HASH_JASON && kind == T::Swimsuits {
                    // No male catalog swimsuit/bodysuit items exist in SP data.
                    assert!(items.is_empty());
                    continue;
                }
                assert!(!items.is_empty(), "char {ch:08X} {}", kind.label());
                let mut ids = items.iter().map(|e| e.id).collect::<Vec<_>>();
                ids.sort_unstable();
                ids.dedup();
                assert_eq!(ids.len(), items.len(), "duplicate id for {}", kind.label());
                assert!(items.iter().all(|e| e.id != 0 && !e.name.is_empty() && !e.name.contains("0x")));
                // Every generated item resolves to its slot category for replacement.
                assert!(items.iter().all(|e| {
                    clothing_data::kit_category(e.id) == Some(e.category)
                }), "kit_category mismatch for {}", kind.label());
                // Catalog rows have the new source tag and are named.
                assert!(items.iter().filter(|e| e.source == "catalog").all(|e| {
                    clothing_names::name(e.id).is_some() || !e.name.is_empty()
                }));
            }
        }
        let first = engine::clothing_items(engine::CHAR_HASH_LUCIA, T::Hats)[0];
        assert_eq!(clothing_data::kit_category(first.id), Some(first.category));
        // Generator count invariants.
        let mut total = 0usize;
        let mut ids = std::collections::BTreeSet::new();
        for ch in [engine::CHAR_HASH_JASON, engine::CHAR_HASH_LUCIA] {
            for kind in T::ALL.into_iter().skip(1) {
                for item in engine::clothing_items(ch, kind) {
                    total += 1;
                    ids.insert(item.id);
                }
            }
        }
        assert_eq!(total, clothing_data::TOTAL_ROWS);
        assert_eq!(ids.len(), clothing_data::UNIQUE_IDS);
        assert_eq!(clothing_data::CATALOG_ROWS, 4627);
        // Every new v16 category is populated for at least one character.
        for kind in [
            T::Dresses, T::Coveralls, T::Swimsuits, T::Vests, T::BodyArmor, T::Headphones,
        ] {
            assert!(
                !engine::clothing_items(engine::CHAR_HASH_LUCIA, kind).is_empty()
                    || !engine::clothing_items(engine::CHAR_HASH_JASON, kind).is_empty(),
                "{}", kind.label()
            );
        }
        // Old items remain resolvable with their original categories.
        for (ch, kind, id) in [
            (engine::CHAR_HASH_LUCIA, T::Tops, 0x012D_E0B7u32),
            (engine::CHAR_HASH_LUCIA, T::Bottoms, 0x080C_9F97u32),
            (engine::CHAR_HASH_LUCIA, T::Shoes, 0x07AD_E72Bu32),
            (engine::CHAR_HASH_JASON, T::Hats, 0x08E5_805Du32),
            (engine::CHAR_HASH_LUCIA, T::Hair, 0xB82F_E78Du32),
        ] {
            assert!(
                engine::clothing_items(ch, kind).iter().any(|e| e.id == id),
                "old item {id:08X} missing from {}", kind.label()
            );
        }
    }

    #[test]
    fn look_random_outfit_pick_is_in_range_and_avoids_current() {
        assert_eq!(engine::pick_random_index(0, 99, None), 0);
        for seed in 0..64u64 {
            let idx = engine::pick_random_index(5, seed, Some(1));
            assert!(idx < 5);
            assert_ne!(idx, 1);
        }
        assert_eq!(engine::pick_random_index(1, 7, Some(0)), 0);
    }

    #[test]
    fn look_outfit_request_and_push_sequencer() {
        // Single kit: request may be rejected; apply runs immediately.
        assert!(engine::outfit_request_settled(0, false));
        assert!(engine::outfit_should_apply(0, false, false));
        // Accepted outfit request: wait a bounded number of ticks, apply once.
        assert!(!engine::outfit_should_apply(0, true, false));
        assert!(!engine::outfit_should_apply(1, true, false));
        assert!(engine::outfit_should_apply(2, true, false));
        assert!(!engine::outfit_should_apply(10, true, true));
        // Retry only a rejected apply inside the verify window, never a live change.
        assert!(!engine::outfit_should_retry_apply(10, false, false));
        assert!(engine::outfit_should_retry_apply(10, true, false));
        assert!(engine::outfit_should_retry_apply(20, true, false));
        assert!(!engine::outfit_should_retry_apply(20, true, true));
        assert!(!engine::outfit_should_retry_apply(30, true, false));
        // Push (0x19E4E60) retries only when apply succeeded but the push flag stayed false.
        assert!(!engine::outfit_should_retry_push(10, false, true, false));
        assert!(!engine::outfit_should_retry_push(10, true, false, false));
        assert!(!engine::outfit_should_retry_push(10, true, true, true));
        assert!(engine::outfit_should_retry_push(10, true, true, false));
        assert!(engine::outfit_should_retry_push(20, true, true, false));
        assert!(!engine::outfit_should_retry_push(30, true, true, false));
        // An accepted push that changed nothing is resubmitted at the checkpoints.
        for w in [12u8, 24, 40, 60] {
            assert!(engine::outfit_should_repush(w));
        }
        for w in [0u8, 11, 13, 23, 30, 61, 90] {
            assert!(!engine::outfit_should_repush(w));
        }
    }

    #[test]
    fn look_outfit_state_flags_and_push_gate() {
        // Packed h_obj flags: bit0 +0x7b (bound), bit1 +0x7c (committed), bit2 +0x7d (applied).
        assert_eq!(engine::outfit_flags_pack(0, 0, 0), 0);
        assert_eq!(engine::outfit_flags_pack(1, 0, 0), 0b001);
        assert_eq!(engine::outfit_flags_pack(1, 1, 1), 0b111);
        assert_eq!(engine::outfit_flags_pack(0, 5, 9), 0b110);
        // Push needs committed + applied bits; commit and applied-mark are only
        // requested when their own bit is missing.
        assert!(!engine::outfit_push_ready(0b000));
        assert!(!engine::outfit_push_ready(0b010));
        assert!(!engine::outfit_push_ready(0b100));
        assert!(engine::outfit_push_ready(0b110));
        assert!(engine::outfit_push_ready(0b111));
    }

    #[test]
    fn look_persisted_rows_save_and_load_roundtrip() {
        let persisted = [
            SIZE,
            STANCE,
            CHEST_PHYSICS,
            BUTT_PHYSICS,
            PHYSIQUE,
            PHYSIQUE_WEIGHT,
            ABDOMEN,
            HIP_SPAN,
            HIP_LEVEL,
            CHEST_LEVEL,
        ];
        for i in persisted {
            assert!(player_saved(i), "row {i} should persist");
        }
        assert!(player_saved(OPACITY));

        // Interactions mark the new persisted Look rows dirty.
        let mut menu = Menu::fake();
        interact_row(&mut menu, CHEST_PHYSICS, RIGHT);
        assert_eq!(menu.tabs.player.values[CHEST_PHYSICS], Some(3.));
        assert_eq!(menu.tabs.player.dirty[CHEST_PHYSICS], Some(3.));
        interact_row(&mut menu, BUTT_PHYSICS, crate::keys::LEFT);
        assert_eq!(menu.tabs.player.values[BUTT_PHYSICS], Some(1.));
        assert_eq!(menu.tabs.player.dirty[BUTT_PHYSICS], Some(1.));
        interact_row(&mut menu, SIZE, RIGHT);
        assert_eq!(menu.tabs.player.values[SIZE], Some(110.));
        assert_eq!(menu.tabs.player.dirty[SIZE], Some(110.));
        interact_row(&mut menu, STANCE, RIGHT);
        assert_eq!(menu.tabs.player.values[STANCE], Some(1.));
        assert_eq!(menu.tabs.player.dirty[STANCE], Some(1.));
        interact_row(&mut menu, PHYSIQUE, RIGHT);
        assert_eq!(menu.tabs.player.values[PHYSIQUE], Some(5.));
        assert_eq!(menu.tabs.player.dirty[PHYSIQUE], Some(5.));

        // Save every new key with distinctive values, then load into a fresh menu.
        let mut menu = Menu::fake();
        for (i, v) in [
            (SIZE, 130.),
            (STANCE, 2.),
            (CHEST_PHYSICS, 4.),
            (BUTT_PHYSICS, 0.),
            (PHYSIQUE, 25.),
            (PHYSIQUE_WEIGHT, -35.),
            (ABDOMEN, 10.),
            (HIP_SPAN, 5.),
            (HIP_LEVEL, -15.),
            (CHEST_LEVEL, 85.),
        ] {
            menu.tabs.player.values[i] = Some(v);
            menu.tabs.player.dirty[i] = Some(v);
        }
        assert!(TAB.dirty(&menu));
        let mut ini = String::new();
        TAB.save(&menu, &mut ini);
        for line in [
            "Size = 130",
            "Stance = 2",
            "ChestPhysics = 4",
            "ButtPhysics = 0",
            "Physique = 25",
            "PhysiqueWeight = -35",
            "Abdomen = 10",
            "HipSpan = 5",
            "HipLevel = -15",
            "ChestLevel = 85",
        ] {
            assert!(ini.contains(line), "missing {line} in {ini}");
        }
        let path = std::env::temp_dir().join(format!(
            "modmenu-player-look-roundtrip-{}.ini",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        std::fs::write(&path, &ini).unwrap();
        let mut loaded = Menu::fake();
        TAB.load(&mut loaded, &path);
        assert_eq!(loaded.tabs.player.values[SIZE], Some(130.));
        assert_eq!(loaded.tabs.player.values[STANCE], Some(2.));
        assert_eq!(loaded.tabs.player.values[CHEST_PHYSICS], Some(4.));
        assert_eq!(loaded.tabs.player.values[BUTT_PHYSICS], Some(0.));
        assert_eq!(loaded.tabs.player.values[PHYSIQUE], Some(25.));
        assert_eq!(loaded.tabs.player.values[PHYSIQUE_WEIGHT], Some(-35.));
        assert_eq!(loaded.tabs.player.values[ABDOMEN], Some(10.));
        assert_eq!(loaded.tabs.player.values[HIP_SPAN], Some(5.));
        assert_eq!(loaded.tabs.player.values[HIP_LEVEL], Some(-15.));
        assert_eq!(loaded.tabs.player.values[CHEST_LEVEL], Some(85.));

        // Out-of-range values clamp to the offered steps/ranges without crashing.
        std::fs::write(
            &path,
            "[Player]\r\nChestPhysics = 99\r\nButtPhysics = -3\r\nSize = 999\r\nStance = 99\r\nPhysique = 500\r\nHipSpan = -999\r\n",
        )
        .unwrap();
        let mut clamped = Menu::fake();
        TAB.load(&mut clamped, &path);
        assert_eq!(clamped.tabs.player.values[CHEST_PHYSICS], Some(4.));
        assert_eq!(clamped.tabs.player.values[BUTT_PHYSICS], Some(0.));
        assert_eq!(clamped.tabs.player.values[SIZE], Some(200.));
        assert_eq!(clamped.tabs.player.values[STANCE], Some(2.));
        assert_eq!(clamped.tabs.player.values[PHYSIQUE], Some(100.));
        assert_eq!(clamped.tabs.player.values[HIP_SPAN], Some(-100.));

        // An old ini without the new keys keeps the built-in defaults.
        std::fs::write(&path, "[Player]\r\nOpacity = 100\r\n").unwrap();
        let mut old = Menu::fake();
        TAB.load(&mut old, &path);
        let defaults = default_values();
        for i in persisted {
            assert_eq!(old.tabs.player.values[i], defaults[i], "row {i} default");
        }
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn action_selector_rows_persist_and_clamp() {
        let mut menu = Menu::fake();
        interact_row(&mut menu, CASH_AMOUNT, RIGHT);
        let cash = crate::wallet::CASH_STEPS[crate::wallet::CASH_DEFAULT_IDX + 1] as f64;
        assert_eq!(menu.tabs.player.values[CASH_AMOUNT], Some(cash));
        assert_eq!(menu.tabs.player.dirty[CASH_AMOUNT], Some(cash));
        interact_row(&mut menu, BANK_AMOUNT, crate::keys::LEFT);
        let bank = crate::wallet::BANK_STEPS[crate::wallet::BANK_DEFAULT_IDX - 1] as f64;
        assert_eq!(menu.tabs.player.values[BANK_AMOUNT], Some(bank));
        assert_eq!(menu.tabs.player.dirty[BANK_AMOUNT], Some(bank));
        interact_row(&mut menu, CRIMINAL_CHARACTER, RIGHT);
        assert_eq!(menu.tabs.player.values[CRIMINAL_CHARACTER], Some(1.));
        assert_eq!(menu.tabs.player.dirty[CRIMINAL_CHARACTER], Some(1.));
        interact_row(&mut menu, CRIMINAL_TIER, RIGHT);
        assert_eq!(menu.tabs.player.values[CRIMINAL_TIER], Some(1.));
        assert_eq!(menu.tabs.player.dirty[CRIMINAL_TIER], Some(1.));
        interact_row(&mut menu, RELATIONSHIP_TARGET, RIGHT);
        assert_eq!(menu.tabs.player.values[RELATIONSHIP_TARGET], Some(55.));
        assert_eq!(menu.tabs.player.dirty[RELATIONSHIP_TARGET], Some(55.));
        assert!(TAB.dirty(&menu));
        let mut ini = String::new();
        TAB.save(&menu, &mut ini);
        for line in [
            "CashAmount = 10000",
            "BankAmount = 50000",
            "CriminalProfileCharacter = 1",
            "CriminalProfileTier = 1",
            "RelationshipTarget = 55",
        ] {
            assert!(ini.contains(line), "missing {line} in {ini}");
        }
        let path = std::env::temp_dir().join(format!(
            "modmenu-player-selectors-{}.ini",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        std::fs::write(&path, &ini).unwrap();
        let mut loaded = Menu::fake();
        TAB.load(&mut loaded, &path);
        assert_eq!(loaded.tabs.player.cash_step, crate::wallet::CASH_DEFAULT_IDX + 1);
        assert_eq!(loaded.tabs.player.bank_step, crate::wallet::BANK_DEFAULT_IDX - 1);
        assert_eq!(loaded.tabs.player.values[CASH_AMOUNT], Some(cash));
        assert_eq!(loaded.tabs.player.values[BANK_AMOUNT], Some(bank));
        assert_eq!(loaded.tabs.player.values[CRIMINAL_CHARACTER], Some(1.));
        assert_eq!(loaded.tabs.player.values[CRIMINAL_TIER], Some(1.));
        assert_eq!(loaded.tabs.player.values[RELATIONSHIP_TARGET], Some(55.));

        // Out-of-range values clamp to offered steps/ranges.
        std::fs::write(
            &path,
            "[Player]\r\nCashAmount = 999999\r\nBankAmount = -50\r\nCriminalProfileCharacter = 99\r\nCriminalProfileTier = 99\r\nRelationshipTarget = 999\r\n",
        )
        .unwrap();
        let mut clamped = Menu::fake();
        TAB.load(&mut clamped, &path);
        assert_eq!(
            clamped.tabs.player.values[CASH_AMOUNT],
            Some(*crate::wallet::CASH_STEPS.last().unwrap() as f64)
        );
        assert_eq!(
            clamped.tabs.player.values[BANK_AMOUNT],
            Some(crate::wallet::BANK_STEPS[0] as f64)
        );
        assert_eq!(
            clamped.tabs.player.values[CRIMINAL_CHARACTER],
            Some((criminal_profile::CHARACTER_CHOICES.len() - 1) as f64)
        );
        assert_eq!(
            clamped.tabs.player.values[CRIMINAL_TIER],
            Some((criminal_profile::Tier::ALL.len() - 1) as f64)
        );
        assert_eq!(clamped.tabs.player.values[RELATIONSHIP_TARGET], Some(100.));
        // Legacy high bank values clamp to the new $2,000,000 maximum step.
        std::fs::write(&path, "[Player]\r\nBankAmount = 999999999\r\n").unwrap();
        let mut high = Menu::fake();
        TAB.load(&mut high, &path);
        assert_eq!(
            high.tabs.player.bank_step,
            crate::wallet::BANK_STEPS.len() - 1
        );
        assert_eq!(
            high.tabs.player.values[BANK_AMOUNT],
            Some(*crate::wallet::BANK_STEPS.last().unwrap() as f64)
        );
        assert_eq!(
            high.tabs.player.values[BANK_AMOUNT],
            Some(crate::wallet::BANK_CAP as f64)
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn persisted_soft_body_and_shape_rows_need_fiber() {
        let mut m = Menu::fake();
        assert!(!TAB.needs_fiber(&m));
        m.tabs.player.values[CHEST_PHYSICS] = Some(3.);
        assert!(TAB.needs_fiber(&m));
        m.tabs.player.values[CHEST_PHYSICS] = Some(crate::soft_body::GAME_LEVEL as f64);
        m.tabs.player.values[BUTT_PHYSICS] = Some(1.);
        assert!(TAB.needs_fiber(&m));
        m.tabs.player.values[BUTT_PHYSICS] = Some(crate::soft_body::GAME_LEVEL as f64);
        m.tabs.player.values[PHYSIQUE] = Some(5.);
        assert!(TAB.needs_fiber(&m));
        m.tabs.player.values[PHYSIQUE] = Some(0.);
        assert!(!TAB.needs_fiber(&m));
    }

    #[test]
    fn look_session_only_actions_and_outfits_stay_out_of_ini() {
        for i in [
            PHYSIQUE_APPLY,
            PHYSIQUE_RESTORE,
            RESTORE_STORY_OUTFIT,
            OUTFIT_RANDOM,
            OUTFIT_JASON,
            OUTFIT_LUCIA,
            OUTFIT_OTHER,
            OUTFIT_SHOES,
            OUTFIT_ACCESSORIES,
            HATS_ROW,
            GLASSES_ROW,
            GLOVES_ROW,
            BAGS_ROW,
            JEWELLERY_ROW,
            MASKS_ROW,
            SOCKS_ROW,
            HAIR_ROW,
            DRESSES_ROW,
            COVERALLS_ROW,
            SWIMSUITS_ROW,
            VESTS_ROW,
            BODY_ARMOR_ROW,
            HEADPHONES_ROW,
        ] {
            assert!(!player_saved(i), "row {i} must stay session-only");
        }
        let mut menu = Menu::fake();
        for i in [OUTFIT_RANDOM, OUTFIT_JASON, PHYSIQUE_APPLY] {
            menu.tabs.player.dirty[i] = Some(1.);
            assert!(!TAB.dirty(&menu));
            let mut ini = String::new();
            TAB.save(&menu, &mut ini);
            assert!(ini.is_empty(), "{ini}");
            menu.tabs.player.dirty[i] = None;
        }
    }

    #[test]
    fn include_npcs_clothing_switch_saves_to_clothinghider() {
        // Row id/key stay stable; only the visible label is renamed.
        assert_eq!(INCLUDE_NPCS_ROW, 62);
        assert_eq!(ROWS[INCLUDE_NPCS_ROW], ("IncludeNpcs", "Nearby NPCs"));
        let mut menu = Menu::fake();
        assert_eq!(menu.tabs.player.values[INCLUDE_NPCS_ROW], Some(0.));
        interact_row(&mut menu, INCLUDE_NPCS_ROW, ENTER);
        assert_eq!(menu.tabs.player.values[INCLUDE_NPCS_ROW], Some(1.));
        assert_eq!(menu.tabs.player.dirty[INCLUDE_NPCS_ROW], Some(1.));
        assert!(TAB.dirty(&menu));
        let mut ini = String::new();
        TAB.save(&menu, &mut ini);
        assert!(ini.contains("[ClothingHider]"), "{ini}");
        assert!(ini.contains("IncludeNpcs = 1"), "{ini}");
        let (cfg, warnings) = crate::clothing::config::parse_ini(&ini);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(cfg.include_npcs);
        // Turning Nearby NPCs on does not turn player Undress on in the INI.
        assert!(!cfg.enabled);
        assert!(!ini.contains("Enabled = 1"), "{ini}");
    }

    #[test]
    fn restore_story_outfit_row_is_an_action_under_outfits() {
        let mut menu = Menu::fake();
        assert_eq!(ROWS[RESTORE_STORY_OUTFIT], ("RestoreStoryOutfit", "Restore Story Outfit"));
        assert!(is_action(RESTORE_STORY_OUTFIT));
        assert!(!player_saved(RESTORE_STORY_OUTFIT));
        menu.page = OUTFITS_PAGE;
        assert_eq!(menu.index(0), RESTORE_STORY_OUTFIT);
        assert_eq!(menu.row_view(0).label, "Restore Story Outfit");
        assert_eq!(OUTFITS_ROWS.iter().filter(|&&id| id == RESTORE_STORY_OUTFIT).count(), 1);
        assert_eq!(LOOK_LINKS.iter().filter(|(_, p)| *p == OUTFITS_PAGE).count(), 1);
        // Unavailable without a saved story outfit, still a Restore action.
        let off = row_view_for(&menu, RESTORE_STORY_OUTFIT);
        assert_eq!(off.label, "Restore Story Outfit");
        assert!(matches!(off.widget, Widget::Action { verb: "Restore" }));
        assert!(!off.available);
        menu.tabs.player.values[RESTORE_STORY_OUTFIT] = Some(0.);
        let on = row_view_for(&menu, RESTORE_STORY_OUTFIT);
        assert!(on.available);
        assert!(matches!(on.widget, Widget::Action { verb: "Restore" }));
    }

    #[test]
    fn noclip_page_and_fini_roundtrip() {
        let mut menu = Menu::fake();
        assert_eq!(NOCLIP_ROWS.len(), 9);
        assert_eq!(FREECAM_ROWS.len(), 11);
        // Removed Freecam switches are not on the Freecam page.
        assert!(!FREECAM_ROWS.contains(&11));
        assert!(!FREECAM_ROWS.contains(&12));
        assert!(!FREECAM_ROWS.contains(&13));
        for row in [11usize, 12, 13] {
            assert_eq!(row_view_for(&menu, row).label, ROWS[row].1);
        }
        // Defaults match the Freecam defaults requested for NoClip.
        assert_eq!(menu.tabs.player.values[NOCLIP_BASE_SPEED], Some(5.0));
        assert_eq!(menu.tabs.player.values[NOCLIP_SPRINT_SPEED], Some(20.0));
        assert_eq!(menu.tabs.player.values[NOCLIP_FAST_MULTIPLIER], Some(4.0));
        assert_eq!(menu.tabs.player.values[NOCLIP_SLOW_MULTIPLIER], Some(0.25));
        assert_eq!(menu.tabs.player.values[NOCLIP_SPRINT_TOGGLE], Some(1.0));
        assert_eq!(menu.tabs.player.values[NOCLIP_PAD_SENSITIVITY], Some(135.0));
        assert_eq!(menu.tabs.player.values[NOCLIP_PAD_DEADZONE], Some(0.15));
        assert_eq!(menu.tabs.player.values[NOCLIP_INVERT_Y], Some(0.0));
        // Interact updates values/dirty and saves under the [NoClip] section.
        interact_row(&mut menu, NOCLIP_BASE_SPEED, RIGHT); // 5.0 -> 5.5
        interact_row(&mut menu, NOCLIP_PAD_SENSITIVITY, RIGHT); // 135 -> 140
        interact_row(&mut menu, NOCLIP_INVERT_Y, RIGHT); // false -> true
        menu.tabs.player.values[NOCLIP_SLOW_MULTIPLIER] = Some(0.5);
        menu.tabs.player.dirty[NOCLIP_SLOW_MULTIPLIER] = Some(0.5);
        let mut ini = String::new();
        TAB.save(&menu, &mut ini);
        assert!(ini.contains("[NoClip]"), "{ini}");
        assert!(ini.contains("BaseSpeed = 5.5"), "{ini}");
        assert!(ini.contains("PadSensitivity = 140"), "{ini}");
        assert!(ini.contains("SlowMultiplier = 0.5"), "{ini}");
        assert!(ini.contains("InvertY = true"), "{ini}");
        assert!(!ini.contains("[Freecam]"), "{ini}");
        let (cfg, warnings) = crate::freecam::config::parse_ini(&ini);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!((cfg.base_speed - 5.5).abs() < 1e-9);
        assert!((cfg.pad_sens_deg - 140.0).abs() < 1e-9);
        assert!((cfg.slow_mult - 0.5).abs() < 1e-9);
        assert!(cfg.invert_y);
    }

    #[test]
    fn first_person_page_rows_ini_and_navigation() {
        assert_eq!(
            FIRST_PERSON_ROWS,
            [
                FIRST_PERSON_ENABLED,
                FIRST_PERSON_IN_VEHICLES,
                FIRST_PERSON_FOV_FOOT,
                FIRST_PERSON_FOV_VEHICLE,
                FIRST_PERSON_FOV_RESET,
            ]
        );
        assert_eq!(ROWS[FIRST_PERSON_ENABLED], ("Enabled", "First Person"));
        assert_eq!(ROWS[FIRST_PERSON_IN_VEHICLES], ("InVehicles", "In Vehicles"));
        assert_eq!(ROWS[FIRST_PERSON_STATUS], ("Status", "View"));
        assert_eq!(ROWS[FIRST_PERSON_FOV_FOOT], ("FootFov", "On Foot FOV"));
        assert_eq!(ROWS[FIRST_PERSON_FOV_VEHICLE], ("VehicleFov", "In Vehicles FOV"));
        assert_eq!(ROWS[FIRST_PERSON_FOV_RESET], ("ResetFov", "Reset FOV"));
        assert!(is_switch(FIRST_PERSON_ENABLED));
        assert!(is_switch(FIRST_PERSON_IN_VEHICLES));
        assert!(!is_switch(FIRST_PERSON_STATUS));
        assert!(!is_switch(FIRST_PERSON_FOV_FOOT));
        assert!(!is_switch(FIRST_PERSON_FOV_VEHICLE));
        assert!(!is_action(FIRST_PERSON_ENABLED));
        assert!(!is_action(FIRST_PERSON_FOV_FOOT));
        assert!(is_action(FIRST_PERSON_FOV_RESET));
        assert!(config_row(FIRST_PERSON_ENABLED) && config_row(FIRST_PERSON_IN_VEHICLES));
        assert!(config_row(FIRST_PERSON_FOV_FOOT) && config_row(FIRST_PERSON_FOV_VEHICLE));
        assert!(!config_row(FIRST_PERSON_STATUS));
        assert!(!config_row(FIRST_PERSON_FOV_RESET));
        assert_eq!(encode(FIRST_PERSON_ENABLED, 1.), ("FirstPerson", "true".into()));
        assert_eq!(encode(FIRST_PERSON_IN_VEHICLES, 0.), ("FirstPerson", "false".into()));
        assert_eq!(encode(FIRST_PERSON_FOV_FOOT, 55.), ("FirstPerson", "55".into()));
        assert_eq!(encode(FIRST_PERSON_FOV_VEHICLE, 70.), ("FirstPerson", "70".into()));
        assert_eq!(row_owner_token(FIRST_PERSON_ENABLED), Some("FirstPerson"));
        assert_eq!(row_owner_token(FIRST_PERSON_FOV_FOOT), Some("FirstPerson"));
        assert_eq!(row_owner_token(FIRST_PERSON_FOV_VEHICLE), Some("FirstPerson"));
        assert_eq!(TAB.decode_row("FirstPerson", "InVehicles"), Some(FIRST_PERSON_IN_VEHICLES));
        assert_eq!(TAB.decode_row("FirstPerson", "FootFov"), Some(FIRST_PERSON_FOV_FOOT));
        assert_eq!(TAB.decode_row("FirstPerson", "VehicleFov"), Some(FIRST_PERSON_FOV_VEHICLE));
        assert_eq!(
            Fav::Row(FIRST_PERSON_ENABLED).encode().as_deref(),
            Some("row:FirstPerson.Enabled")
        );
        assert_eq!(
            Fav::decode("row:FirstPerson.InVehicles"),
            Some(Fav::Row(FIRST_PERSON_IN_VEHICLES))
        );
        assert_eq!(Fav::decode("page:FirstPerson"), Some(Fav::Page(FIRST_PERSON_PAGE)));
        assert_eq!(decode_page_token("FirstPerson"), Some(FIRST_PERSON_PAGE));
        assert_eq!(TAB.encode_page(LOCAL_FIRST_PERSON), Some("FirstPerson"));
        assert_eq!(TAB.parent(&Menu::fake(), LOCAL_FIRST_PERSON), Parent::Local { page: LOCAL_PLAYER, row: 5 });

        let mut menu = Menu::fake();
        menu.page = PLAYER_PAGE;
        menu.row = 5;
        assert_eq!(menu.row_view(5).label, "First Person");
        menu.press(ENTER);
        assert_eq!(menu.page, FIRST_PERSON_PAGE);
        assert_eq!(menu.breadcrumb(), "MODS / PLAYER / FIRST PERSON");
        assert_eq!(menu.count(), 5);
        let entries = TAB.entries(&menu, LOCAL_FIRST_PERSON);
        assert_eq!(entries.len(), 6);
        assert_eq!(entries[2], Entry::Header("Field of View"));
        menu.press(crate::keys::BACK);
        assert_eq!((menu.page, menu.row), (PLAYER_PAGE, 5));

        let m = Menu::fake();
        assert!(matches!(row_view_for(&m, FIRST_PERSON_ENABLED).widget, Widget::Switch { on: false }));
        assert!(matches!(
            row_view_for(&m, FIRST_PERSON_IN_VEHICLES).widget,
            Widget::Switch { on: false }
        ));
        let status = row_view_for(&m, FIRST_PERSON_STATUS);
        assert_eq!(status.label, "View: Off");
        assert!(matches!(status.widget, Widget::Plain));
        assert!(status.available);
        let foot = row_view_for(&m, FIRST_PERSON_FOV_FOOT);
        assert_eq!(foot.label, "On Foot FOV");
        assert!(matches!(foot.widget, Widget::Slider { text, show_handle: false, .. } if text == "Game"));
        let vehicle = row_view_for(&m, FIRST_PERSON_FOV_VEHICLE);
        assert_eq!(vehicle.label, "In Vehicles FOV");
        assert!(matches!(vehicle.widget, Widget::Slider { text, show_handle: false, .. } if text == "Game"));
        let reset = row_view_for(&m, FIRST_PERSON_FOV_RESET);
        assert_eq!(reset.label, "Reset FOV");
        assert!(reset.available);
        assert!(matches!(reset.widget, Widget::Action { verb: "Reset" }));

        // FOV range/step/clamp and display.
        assert_eq!(step(FIRST_PERSON_FOV_FOOT, 0., true), 40.);
        assert_eq!(step(FIRST_PERSON_FOV_FOOT, 40., true), 41.);
        assert_eq!(step(FIRST_PERSON_FOV_FOOT, 100., true), 100.);
        assert_eq!(step(FIRST_PERSON_FOV_FOOT, 40., false), 0.);
        assert_eq!(step(FIRST_PERSON_FOV_VEHICLE, 100., false), 99.);
        assert_eq!(fraction(FIRST_PERSON_FOV_FOOT, 40.), 0.);
        assert_eq!(fraction(FIRST_PERSON_FOV_FOOT, 100.), 1.);
        assert_eq!(display(FIRST_PERSON_FOV_FOOT, 0.), "Game");
        assert_eq!(display(FIRST_PERSON_FOV_FOOT, 55.), "55\u{00b0}");

        // Fake menu interaction toggles switches and steps the FOV sliders.
        let mut m = Menu::fake();
        interact_row(&mut m, FIRST_PERSON_ENABLED, ENTER);
        assert_eq!(m.tabs.player.values[FIRST_PERSON_ENABLED], Some(1.));
        assert_eq!(row_view_for(&m, FIRST_PERSON_STATUS).label, "View: First person");
        interact_row(&mut m, FIRST_PERSON_ENABLED, ENTER);
        assert_eq!(m.tabs.player.values[FIRST_PERSON_ENABLED], Some(0.));
        interact_row(&mut m, FIRST_PERSON_IN_VEHICLES, ENTER);
        assert_eq!(m.tabs.player.values[FIRST_PERSON_IN_VEHICLES], Some(1.));
        interact_row(&mut m, FIRST_PERSON_FOV_FOOT, RIGHT);
        assert_eq!(m.tabs.player.values[FIRST_PERSON_FOV_FOOT], Some(40.));
        interact_row(&mut m, FIRST_PERSON_FOV_FOOT, RIGHT);
        assert_eq!(m.tabs.player.values[FIRST_PERSON_FOV_FOOT], Some(41.));
        interact_row(&mut m, FIRST_PERSON_FOV_VEHICLE, RIGHT);
        assert_eq!(m.tabs.player.values[FIRST_PERSON_FOV_VEHICLE], Some(40.));
        // The read-only status row ignores input.
        m.tabs.player.values[FIRST_PERSON_STATUS] = Some(0.);
        interact_row(&mut m, FIRST_PERSON_STATUS, RIGHT);
        assert_eq!(m.tabs.player.values[FIRST_PERSON_STATUS], Some(0.));

        // Saving writes the switches and FOV values to [FirstPerson], never status/reset.
        let mut m = Menu::fake();
        m.tabs.player.dirty[FIRST_PERSON_ENABLED] = Some(1.);
        m.tabs.player.dirty[FIRST_PERSON_IN_VEHICLES] = Some(1.);
        m.tabs.player.dirty[FIRST_PERSON_STATUS] = Some(0.);
        m.tabs.player.dirty[FIRST_PERSON_FOV_FOOT] = Some(55.);
        m.tabs.player.dirty[FIRST_PERSON_FOV_VEHICLE] = Some(72.);
        m.tabs.player.dirty[FIRST_PERSON_FOV_RESET] = Some(0.);
        let mut ini = String::new();
        TAB.save(&m, &mut ini);
        assert!(ini.contains("[FirstPerson]"), "{ini}");
        assert!(ini.contains("Enabled = true"), "{ini}");
        assert!(ini.contains("InVehicles = true"), "{ini}");
        assert!(ini.contains("FootFov = 55"), "{ini}");
        assert!(ini.contains("VehicleFov = 72"), "{ini}");
        assert!(!ini.contains("Status ="), "{ini}");
        assert!(!ini.contains("ResetFov ="), "{ini}");
        let (cfg, warnings) = crate::first_person::parse_ini(&ini);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(cfg.enabled && cfg.in_vehicles);
        assert_eq!(cfg.foot_fov, 55.0);
        assert_eq!(cfg.vehicle_fov, 72.0);

        // Reload roundtrip and out-of-range clamping in the menu loader.
        let dir = std::env::temp_dir().join(format!("modmenu-fp-fov-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("ModMenu.ini");
        std::fs::write(
            &path,
            "[FirstPerson]\nEnabled = true\nInVehicles = true\nFootFov = 5\nVehicleFov = 250\n",
        )
        .unwrap();
        let mut loaded = Menu::fake();
        TAB.load(&mut loaded, &path);
        assert_eq!(loaded.tabs.player.values[FIRST_PERSON_ENABLED], Some(1.0));
        assert_eq!(loaded.tabs.player.values[FIRST_PERSON_FOV_FOOT], Some(40.0));
        assert_eq!(loaded.tabs.player.values[FIRST_PERSON_FOV_VEHICLE], Some(100.0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn first_person_rows_are_unavailable_while_module_is_not_ready() {
        let mut m = Menu::fake();
        crate::tabs::init_menu(&mut m);
        m.page = FIRST_PERSON_PAGE;
        TAB.refresh(&mut m);
        assert_eq!(m.tabs.player.values[FIRST_PERSON_ENABLED], None);
        assert_eq!(m.tabs.player.values[FIRST_PERSON_IN_VEHICLES], None);
        assert_eq!(m.tabs.player.values[FIRST_PERSON_STATUS], None);
        assert_eq!(m.tabs.player.values[FIRST_PERSON_FOV_FOOT], None);
        assert_eq!(m.tabs.player.values[FIRST_PERSON_FOV_VEHICLE], None);
        // Reset FOV is an action row: always available, never "Not Available".
        assert_eq!(m.tabs.player.values[FIRST_PERSON_FOV_RESET], Some(0.0));
        assert!(!row_view_for(&m, FIRST_PERSON_ENABLED).available);
        assert!(!row_view_for(&m, FIRST_PERSON_IN_VEHICLES).available);
        assert!(!row_view_for(&m, FIRST_PERSON_STATUS).available);
        assert!(!row_view_for(&m, FIRST_PERSON_FOV_FOOT).available);
        assert!(!row_view_for(&m, FIRST_PERSON_FOV_VEHICLE).available);
        let reset = row_view_for(&m, FIRST_PERSON_FOV_RESET);
        assert!(reset.available);
        assert_eq!(reset.label, "Reset FOV");
        assert!(matches!(reset.widget, Widget::Action { verb: "Reset" }));
        // A row with no value cannot be toggled through interact_row.
        interact_row(&mut m, FIRST_PERSON_ENABLED, ENTER);
        assert_eq!(m.tabs.player.values[FIRST_PERSON_ENABLED], None);
    }

    #[test]
    fn first_person_and_freecam_turn_each_other_off() {
        let _g = crate::first_person::TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let _ = crate::freecam::config::take_active_request();
        let _ = crate::freecam::menu_set("Active", 0.0);
        let _ = crate::freecam::config::take_active_request();
        let _ = crate::first_person::menu_set("Enabled", 0.0);

        // Enabling First Person switches Freecam off (pending request + UI value).
        let mut m = Menu::fake(); // live=false: readiness gate is skipped
        m.tabs.player.values[0] = Some(1.0);
        assert!(apply(&mut m, FIRST_PERSON_ENABLED, 1.0));
        assert_eq!(m.tabs.player.dirty[FIRST_PERSON_ENABLED], Some(1.0));
        assert_eq!(m.tabs.player.values[0], Some(0.0));
        assert_eq!(m.tabs.player.dirty[0], None, "Freecam Active is not persisted");
        assert_eq!(crate::freecam::menu_get("Active"), Some(0.0));
        assert_eq!(crate::first_person::menu_get("Enabled"), Some(1.0));
        let _ = crate::freecam::config::take_active_request();

        // Turning Freecam on switches First Person off in menu state and engine.
        // (interact_row writes values[i] after apply succeeds.)
        m.tabs.player.values[FIRST_PERSON_ENABLED] = Some(1.0);
        m.tabs.player.dirty[FIRST_PERSON_ENABLED] = None;
        note_freecam_enabled(&mut m);
        assert_eq!(m.tabs.player.values[FIRST_PERSON_ENABLED], Some(0.0));
        assert_eq!(m.tabs.player.dirty[FIRST_PERSON_ENABLED], Some(0.0));
        assert_eq!(crate::first_person::menu_get("Enabled"), Some(0.0));

        // In Vehicles is a separate persisted switch.
        assert!(apply(&mut m, FIRST_PERSON_IN_VEHICLES, 1.0));
        assert_eq!(m.tabs.player.dirty[FIRST_PERSON_IN_VEHICLES], Some(1.0));
        assert_eq!(crate::first_person::menu_get("InVehicles"), Some(1.0));

        // FOV rows apply live and persist; Reset FOV clears both.
        assert!(apply(&mut m, FIRST_PERSON_FOV_FOOT, 55.0));
        assert_eq!(m.tabs.player.dirty[FIRST_PERSON_FOV_FOOT], Some(55.0));
        assert_eq!(crate::first_person::menu_get("FootFov"), Some(55.0));
        assert!(apply(&mut m, FIRST_PERSON_FOV_VEHICLE, 72.0));
        assert_eq!(m.tabs.player.dirty[FIRST_PERSON_FOV_VEHICLE], Some(72.0));
        assert_eq!(crate::first_person::menu_get("VehicleFov"), Some(72.0));
        m.tabs.player.values[FIRST_PERSON_FOV_FOOT] = Some(55.0);
        m.tabs.player.values[FIRST_PERSON_FOV_VEHICLE] = Some(72.0);
        assert!(apply(&mut m, FIRST_PERSON_FOV_RESET, 1.0));
        assert_eq!(m.tabs.player.values[FIRST_PERSON_FOV_FOOT], Some(0.0));
        assert_eq!(m.tabs.player.values[FIRST_PERSON_FOV_VEHICLE], Some(0.0));
        assert_eq!(m.tabs.player.dirty[FIRST_PERSON_FOV_FOOT], Some(0.0));
        assert_eq!(m.tabs.player.dirty[FIRST_PERSON_FOV_VEHICLE], Some(0.0));
        assert_eq!(crate::first_person::menu_get("FootFov"), Some(0.0));
        assert_eq!(crate::first_person::menu_get("VehicleFov"), Some(0.0));

        // Cleanup globals and pending requests for other tests.
        assert!(crate::first_person::menu_set("Enabled", 0.0));
        assert!(crate::first_person::menu_set("InVehicles", 0.0));
        assert!(crate::first_person::menu_set("FootFov", 0.0));
        assert!(crate::first_person::menu_set("VehicleFov", 0.0));
        let _ = crate::freecam::config::take_active_request();
        let _ = crate::freecam::menu_set("Active", 0.0);
        let _ = crate::freecam::config::take_active_request();
    }

    #[test]
    fn first_person_needs_fiber_when_enabled_or_keybound() {
        let mut m = Menu::fake();
        assert!(!TAB.needs_fiber(&m));
        m.tabs.player.values[FIRST_PERSON_ENABLED] = Some(1.0);
        assert!(TAB.needs_fiber(&m));
        let mut m = Menu::fake();
        m.load_binds(vec![("row:FirstPerson.Enabled".into(), "key:G".into())]);
        assert_eq!(m.binds.rows.len(), 1);
        assert!(TAB.needs_fiber(&m));
        let mut m = Menu::fake();
        m.load_binds(vec![("row:FirstPerson.InVehicles".into(), "key:H".into())]);
        assert_eq!(m.binds.rows.len(), 1);
        assert!(TAB.needs_fiber(&m));
        // A keybind on First Person toggles the switch through the existing bind system.
        let mut m = Menu::fake();
        m.tabs.player.values[FIRST_PERSON_ENABLED] = Some(0.0);
        m.tabs.player.values[FIRST_PERSON_IN_VEHICLES] = Some(0.0);
        m.load_binds(vec![("row:FirstPerson.Enabled".into(), "key:G".into())]);
        let _g = crate::first_person::TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        assert!(m.fire(crate::core::binds::Input::Key(71), false));
        assert_eq!(m.tabs.player.values[FIRST_PERSON_ENABLED], Some(1.0));
        assert!(m.fire(crate::core::binds::Input::Key(71), false));
        assert_eq!(m.tabs.player.values[FIRST_PERSON_ENABLED], Some(0.0));
        let _ = crate::first_person::menu_set("Enabled", 0.0);
    }

    #[test]
    fn armour_jump_and_cash_bank_rows_behave() {
        let d = default_values();
        assert_eq!(d[ARMOUR_VEST], Some(0.));
        assert_eq!(d[REMOVE_ARMOUR], Some(0.));
        assert_eq!(d[ARMOUR_INFO], Some(0.));
        assert_eq!(d[EVERYONE_IGNORES], Some(0.));
        assert_eq!(d[JUMP_HEIGHT], Some(5.));
        assert_eq!(d[EXPLOSIVE_LANDING], Some(0.));
        assert!(d[CASH_BALANCE].is_none() && d[BANK_BALANCE].is_none());
        assert!(d[CASH_REMOVE].is_none() && d[CASH_SET].is_none() && d[BANK_SET].is_none());
        assert_eq!(
            d[CASH_AMOUNT],
            Some(crate::wallet::CASH_STEPS[crate::wallet::CASH_DEFAULT_IDX] as f64)
        );
        assert_eq!(d[CASH_ADD], Some(0.));
        assert_eq!(
            d[BANK_AMOUNT],
            Some(crate::wallet::BANK_STEPS[crate::wallet::BANK_DEFAULT_IDX] as f64)
        );
        assert_eq!(d[BANK_ADD], Some(0.));
        assert!(is_switch(EVERYONE_IGNORES) && is_switch(EXPLOSIVE_LANDING));
        assert!(is_action(ARMOUR_VEST) && is_action(REMOVE_ARMOUR));
        assert!(is_action(CASH_ADD) && is_action(BANK_ADD));
        assert!(!is_action(CASH_REMOVE) && !is_action(CASH_SET) && !is_action(BANK_SET));
        assert!(!is_action(ADD_BANK) && !is_action(ADD_CASH));
        assert!(player_saved(EVERYONE_IGNORES)
            && player_saved(JUMP_HEIGHT)
            && player_saved(EXPLOSIVE_LANDING));
        assert!(HEALTH_ROWS.contains(&SPECIAL_ABILITY));
        assert!(FOOT_ROWS.contains(&JUMP_HEIGHT) && FOOT_ROWS.contains(&EXPLOSIVE_LANDING));
        assert_eq!(step(JUMP_HEIGHT, 5., true), 6.);
        assert_eq!(step(JUMP_HEIGHT, 5., false), 4.);
        assert_eq!(step(JUMP_HEIGHT, 50., true), 50.);
        assert_eq!(step(JUMP_HEIGHT, 2., false), 2.);
        assert_eq!(fraction(JUMP_HEIGHT, 2.), 0.);
        assert_eq!(fraction(JUMP_HEIGHT, 50.), 1.);
        assert_eq!(display(JUMP_HEIGHT, 5.), "5 m");
        assert_eq!(display(JUMP_HEIGHT, 12.), "12 m");

        let mut m = Menu::fake();
        // Player hub: Health, Movement, Look, Wanted, Cash, First Person, Protagonist, Criminal Profile, Relationship.
        m.page = PLAYER_PAGE;
        assert_eq!(m.count(), SUBPAGES.len());
        m.row = 4;
        assert_eq!(m.row_view(4).label, "Cash");
        m.press(ENTER);
        assert_eq!(m.page, CASH_PAGE);
        assert_eq!(m.page_name(), "Cash");
        assert_eq!(m.count(), CASH_ROWS.len());
        assert_eq!(CASH_ROWS, [CASH_AMOUNT, CASH_ADD, BANK_AMOUNT, BANK_ADD]);
        assert_eq!(m.count(), 4);
        let layout = TAB.entries(&m, LOCAL_CASH);
        let mut prev_row = None;
        let mut headers = 0usize;
        for entry in &layout {
            match entry {
                Entry::Row(r) => {
                    if let Some(prev) = prev_row {
                        assert!(*r > prev, "cash layout rows must ascend");
                    }
                    prev_row = Some(*r);
                }
                Entry::Header(h) => {
                    assert_eq!(*h, "Bank");
                    headers += 1;
                }
            }
        }
        assert_eq!(headers, 1);
        assert_eq!(layout.len(), CASH_ROWS.len() + 1);
        assert!(matches!(layout[2], Entry::Header("Bank")));
        assert_eq!(m.row_view(0).label, "Cash Amount");
        assert!(matches!(m.row_view(0).widget, Widget::Choice { .. }));
        assert_eq!(m.row_view(1).label, "Add Cash");
        assert!(matches!(m.row_view(1).widget, Widget::Action { .. }));
        assert_eq!(m.row_view(2).label, "Bank Amount");
        assert!(matches!(m.row_view(2).widget, Widget::Choice { .. }));
        assert_eq!(m.row_view(3).label, "Add Bank");
        assert!(matches!(m.row_view(3).widget, Widget::Action { .. }));
        // Only Cash Amount/Add Cash and Bank Amount/Add Bank remain on the page.
        for r in 0..m.count() {
            assert!(
                !matches!(
                    m.row_view(r).label.as_str(),
                    "Remove Cash" | "Set Cash" | "Set Bank" | "Bank Balance" | "Wallet Cash"
                )
            );
            assert!(!matches!(
                m.index(r),
                CASH_BALANCE | BANK_BALANCE | CASH_REMOVE | CASH_SET | BANK_SET | ADD_BANK
            ));
        }

        // Removed rows drop old tokens; ids stay stable.
        for id in [
            EXPLOSIVE_MELEE,
            ADD_BANK,
            CASH_BALANCE,
            BANK_BALANCE,
            CASH_REMOVE,
            CASH_SET,
            BANK_SET,
        ] {
            assert!(!TAB.owns_row(id), "row {id} removed from UI");
            assert!(!TAB.favorite_row_ids().contains(&id));
            assert_eq!(TAB.encode_row(id), None);
            assert_eq!(TAB.decode_row("Player", ROWS[id].0), None);
        }
        for page in 0..FIRST_CLOTHING {
            let rows = player_rows(page).unwrap_or(&[]);
            assert!(!rows.contains(&EXPLOSIVE_MELEE));
            assert!(!rows.contains(&ADD_BANK));
            assert!(!rows.contains(&ADD_CASH));
            assert!(!rows.contains(&CASH_BALANCE));
            assert!(!rows.contains(&BANK_BALANCE));
            assert!(!rows.contains(&CASH_REMOVE));
            assert!(!rows.contains(&CASH_SET));
            assert!(!rows.contains(&BANK_SET));
        }
        // Legacy AddCash token/INI stays functional and maps to the new Add Cash action.
        assert_eq!(TAB.decode_row("Player", "AddCash"), Some(CASH_ADD));
        assert_eq!(TAB.encode_row(ADD_CASH).as_deref(), Some("row:Player.AddCash"));
        assert_eq!(TAB.decode_row("Player", "ExplosiveMelee"), None);
        assert_eq!(TAB.decode_row("Player", "AddBankMoney"), None);
        assert_eq!(TAB.decode_row("Player", "BankAdd"), Some(BANK_ADD));
        assert_eq!(TAB.encode_row(BANK_ADD).as_deref(), Some("row:Player.BankAdd"));
        for key in ["CashRemove", "CashSet", "BankSet", "CashBalance", "BankBalance"] {
            assert_eq!(TAB.decode_row("Player", key), None);
            assert_eq!(
                crate::menu::Fav::decode(&format!("row:Player.{key}")),
                None
            );
        }

        // At the cap, Add Cash/Add Bank show the existing label hint.
        use crate::i18n::Language;
        let wallet_cap = crate::wallet::WALLET_CAP;
        let bank_cap = crate::wallet::BANK_CAP;
        assert_eq!(
            cash_action_label(Language::En, CASH_ADD, Some(wallet_cap - 1), None),
            "Add Cash"
        );
        assert_eq!(
            cash_action_label(Language::En, CASH_ADD, Some(wallet_cap), None),
            "Add Cash  (Maximum $20,000)"
        );
        assert_eq!(
            cash_action_label(Language::En, BANK_ADD, None, Some(bank_cap - 1)),
            "Add Bank"
        );
        assert_eq!(
            cash_action_label(Language::En, BANK_ADD, None, Some(bank_cap)),
            "Add Bank  (Maximum $2,000,000)"
        );
        assert_eq!(
            cash_action_label(Language::En, CASH_AMOUNT, Some(wallet_cap), Some(bank_cap)),
            "Cash Amount"
        );
        assert_eq!(
            cash_action_label(Language::De, CASH_ADD, Some(wallet_cap), None),
            format!(
                "{}  ({})",
                crate::i18n::tr(Language::De, "Add Cash"),
                crate::i18n::tr(Language::De, "Maximum $20,000")
            )
        );
        assert_eq!(
            cash_action_label(Language::De, BANK_ADD, None, Some(bank_cap)),
            format!(
                "{}  ({})",
                crate::i18n::tr(Language::De, "Add Bank"),
                crate::i18n::tr(Language::De, "Maximum $2,000,000")
            )
        );
        assert_eq!(crate::i18n::tr(Language::De, "Maximum $2,000,000"), "Maximum $2.000.000");

        // Cycle the cash and bank amount choices; amounts wrap.
        interact_row(&mut m, CASH_AMOUNT, RIGHT);
        assert_eq!(
            m.tabs.player.cash_step,
            crate::wallet::CASH_DEFAULT_IDX + 1
        );
        interact_row(&mut m, CASH_AMOUNT, crate::keys::LEFT);
        assert_eq!(m.tabs.player.cash_step, crate::wallet::CASH_DEFAULT_IDX);
        m.tabs.player.bank_step = 0;
        interact_row(&mut m, BANK_AMOUNT, crate::keys::LEFT);
        assert_eq!(m.tabs.player.bank_step, crate::wallet::BANK_STEPS.len() - 1);

        // Back from Cash returns to the Player page row 4.
        m.press(crate::keys::BACK);
        assert_eq!(m.page, PLAYER_PAGE);
        assert_eq!(m.row, 4);

        // New rows encode to favorite row tokens; old page tokens map to Cash.
        for id in [
            SPECIAL_ABILITY,
            ARMOUR_VEST,
            REMOVE_ARMOUR,
            ARMOUR_INFO,
            EVERYONE_IGNORES,
            JUMP_HEIGHT,
            EXPLOSIVE_LANDING,
            CASH_AMOUNT,
            CASH_ADD,
            BANK_AMOUNT,
            BANK_ADD,
        ] {
            let tok = TAB.encode_row(id).expect("token");
            assert_eq!(TAB.decode_row("Player", ROWS[id].0), Some(id));
            assert!(tok.starts_with("row:Player."));
        }
        assert_eq!(TAB.encode_page(LOCAL_CASH), Some("Cash"));
        for token in ["Cash", "CashBank", "Extras"] {
            assert_eq!(
                TAB.decode_page(token),
                Some(crate::core::tab::DecodedFav::Page(LOCAL_CASH)),
                "{token}"
            );
        }
        assert_eq!(decode_page_token("Cash"), Some(CASH_PAGE));
        assert_eq!(decode_page_token("Extras"), Some(CASH_PAGE));
    }

    #[test]
    fn removed_health_rows_are_gone_and_health_page_stays_consistent() {
        let d = default_values();
        assert_eq!(ROW_COUNT, 246);
        assert_eq!(HEALTH_ROWS.len(), 13);
        assert!(!ROWS.iter().any(|(key, _)| {
            key.eq_ignore_ascii_case("MaxHealth") || key.eq_ignore_ascii_case("FastRegeneration")
        }));
        assert!(!ROWS.iter().any(|(_, label)| {
            *label == "Max Health" || *label == "Fast Regeneration"
        }));
        assert_eq!(TAB.decode_row("Player", "MaxHealth"), None);
        assert_eq!(TAB.decode_row("Player", "FastRegeneration"), None);
        assert_eq!(Fav::decode("row:Player.MaxHealth"), None);
        assert_eq!(Fav::decode("row:Player.FastRegeneration"), None);
        assert_eq!(
            player_rows(LOCAL_HEALTH).unwrap(),
            &[
                PLAYER_INVINCIBLE,
                PROT_BULLETS,
                PROT_FIRE,
                PROT_EXPLOSIONS,
                PROT_FALLS,
                PROT_MELEE,
                PLAYER_RESTORE_VITALS,
                KEEP_VITALS,
                SPECIAL_ABILITY,
                ARMOUR_VEST,
                REMOVE_ARMOUR,
                ARMOUR_INFO,
                EVERYONE_IGNORES,
            ]
        );
        assert_eq!(d[KEEP_VITALS], Some(0.));
        assert_eq!(d[RUN_SPEED], Some(1.));

        let mut m = Menu::fake();
        m.page = HEALTH_PAGE;
        let labels: Vec<String> = (0..m.count()).map(|r| m.row_view(r).label).collect();
        assert_eq!(
            labels,
            vec![
                "Invincible",
                "Bullets",
                "Fire",
                "Explosions",
                "Falls & Crashes",
                "Melee",
                "Restore Vitals",
                "Keep Vitals Full",
                "Unlimited Special Ability",
                "Armour Vest",
                "Remove Armour Vest",
                "Armour",
                "Everyone Ignores You",
            ]
        );
        let layout = TAB.entries(&m, LOCAL_HEALTH);
        assert_eq!(layout.len(), HEALTH_ROWS.len() + 2);
        assert_eq!(m.index(0), PLAYER_INVINCIBLE);
        assert_eq!(m.index(5), PROT_MELEE);
        assert_eq!(m.index(6), PLAYER_RESTORE_VITALS);
        assert_eq!(m.index(7), KEEP_VITALS);
        assert_eq!(m.index(12), EVERYONE_IGNORES);
        // Existing Health row tokens still resolve after the renumbering.
        for id in [
            PLAYER_INVINCIBLE,
            PLAYER_RESTORE_VITALS,
            KEEP_VITALS,
            SPECIAL_ABILITY,
            ARMOUR_VEST,
            REMOVE_ARMOUR,
            ARMOUR_INFO,
            EVERYONE_IGNORES,
        ] {
            let tok = TAB.encode_row(id).expect("token");
            assert_eq!(TAB.decode_row("Player", ROWS[id].0), Some(id));
            assert!(tok.starts_with("row:Player."));
        }
        // Reset to Defaults still handles the shrunken row array.
        TAB.reset_defaults(&mut m);
        assert_eq!(m.tabs.player.values[KEEP_VITALS], Some(0.));
        assert_eq!(m.tabs.player.values[RUN_SPEED], Some(1.));
    }

    #[test]
    fn removed_health_ini_keys_and_keybinds_are_ignored() {
        let path = std::env::temp_dir().join(format!(
            "modmenu-player-removed-health-{}.ini",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        std::fs::write(
            &path,
            "[Player]\r\nMaxHealth = 500\r\nFastRegeneration = 1\r\nInvincible = 1\r\nRunSpeed = 1.15\r\n[Keybinds]\r\nrow:Player.MaxHealth = key:G\r\nrow:Player.FastRegeneration = key:H\r\nrow:Player.Invincible = key:J\r\n",
        )
        .unwrap();
        let mut m = Menu::fake();
        TAB.load(&mut m, &path);
        assert_eq!(m.tabs.player.values.len(), ROW_COUNT);
        assert_eq!(m.tabs.player.values[PLAYER_INVINCIBLE], Some(1.));
        assert_eq!(m.tabs.player.values[RUN_SPEED], Some(1.15));
        assert_eq!(m.tabs.player.values[KEEP_VITALS], Some(0.));
        let binds = crate::ini::section_values(&path, "Keybinds").unwrap();
        m.load_binds(binds);
        assert_eq!(m.binds.rows.len(), 1);
        assert_eq!(m.binds.rows[0].target, Fav::Row(PLAYER_INVINCIBLE));
        assert_eq!(m.binds.rows[0].key, Some(74));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn removed_cash_row_ini_keys_load_without_crash() {
        let path = std::env::temp_dir().join(format!(
            "modmenu-player-removed-cash-{}.ini",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        std::fs::write(
            &path,
            "[Player]\r\nCashRemove = 1\r\nCashSet = 1\r\nBankSet = 1\r\n[Keybinds]\r\nrow:Player.CashRemove = key:G\r\n",
        )
        .unwrap();
        let mut m = Menu::fake();
        TAB.load(&mut m, &path);
        assert_eq!(m.tabs.player.values[CASH_REMOVE], None);
        assert_eq!(m.tabs.player.values[CASH_SET], None);
        assert_eq!(m.tabs.player.values[BANK_SET], None);
        assert_eq!(m.tabs.player.values[CASH_ADD], Some(0.));
        assert_eq!(m.tabs.player.values[BANK_ADD], Some(0.));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn wanted_level_is_not_persisted_and_stale_ini_value_is_ignored() {
        assert!(!player_saved(PLAYER_WANTED_LEVEL));
        assert!(player_saved(PLAYER_NO_POLICE));
        assert!(is_resettable_row(PLAYER_WANTED_LEVEL));

        let mut m = Menu::fake();
        m.tabs.player.values[PLAYER_WANTED_LEVEL] = Some(3.);
        m.tabs.player.dirty[PLAYER_WANTED_LEVEL] = Some(3.);
        let mut ini = String::new();
        TAB.save(&m, &mut ini);
        assert!(!ini.contains("WantedLevel"), "{ini}");
        assert!(!TAB.dirty(&m), "WantedLevel must not mark the tab dirty/saved");

        let path = std::env::temp_dir().join(format!(
            "modmenu-player-wanted-session-{}.ini",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        std::fs::write(&path, "[Player]\r\nWantedLevel = 3\r\n").unwrap();
        let mut loaded = Menu::fake();
        TAB.load(&mut loaded, &path);
        let _ = std::fs::remove_file(&path);
        assert_eq!(loaded.tabs.player.values[PLAYER_WANTED_LEVEL], Some(0.));
    }

    #[test]
    fn preset_resets_only_options_it_does_not_contain() {
        let path = std::env::temp_dir().join(format!(
            "modmenu-player-missing-{}.ini",
            std::process::id()
        ));
        std::fs::write(&path, "[Player]\r\nSuperJump = 1\r\nJumpHeight = nope\r\n").unwrap();
        let missing = missing_defaults(&path);
        let _ = std::fs::remove_file(&path);
        assert!(!missing.iter().any(|v| v.0 == SUPER_JUMP));
        assert!(!missing.iter().any(|v| v.0 == PLAYER_WANTED_LEVEL));
        assert!(missing.contains(&(PLAYER_INVINCIBLE, 0.)));
        assert!(missing.contains(&(JUMP_HEIGHT, 5.)));
        for i in (0..ROW_COUNT).filter(|&i| player_saved(i) && i != SUPER_JUMP) {
            assert!(missing.iter().any(|v| v.0 == i), "{} has no default", ROWS[i].0);
        }
    }

    #[test]
    fn vehicle_surf_row() {
        let i = STAY_ON_VEHICLES;
        assert_eq!(i, 245);
        assert!(FOOT_ROWS.windows(2).any(|w| w == [NEVER_RAGDOLL, i]));
        assert!(is_switch(i) && is_resettable_row(i) && player_saved(i));
        assert_eq!(TAB.decode_row("Player", "StayOnVehicles"), Some(i));
        let mut m = Menu::fake();
        m.tabs.player.values[i] = Some(1.);
        TAB.reset_defaults(&mut m);
        assert_eq!(m.tabs.player.values[i], Some(0.));
        use crate::i18n::{Language, tr};
        for lang in Language::ALL {
            let label = tr(lang, ROWS[i].1);
            match lang {
                Language::En => assert_eq!(label, "No Ragdoll on Top of Vehicles"),
                Language::De => assert_eq!(label, "Kein Umfallen auf Fahrzeugen"),
                _ => assert!(!label.is_empty() && label != ROWS[i].1),
            }
        }
    }

    #[test]
    fn new_saved_rows_roundtrip_ini() {
        let mut m = Menu::fake();
        for (i, v) in [
            (EVERYONE_IGNORES, 1.),
            (JUMP_HEIGHT, 12.),
            (EXPLOSIVE_LANDING, 1.),
            (STAY_ON_VEHICLES, 1.),
        ] {
            m.tabs.player.values[i] = Some(v);
            m.tabs.player.dirty[i] = Some(v);
        }
        let mut ini = String::new();
        TAB.save(&m, &mut ini);
        assert!(ini.contains("EveryoneIgnoresYou = 1"));
        assert!(ini.contains("JumpHeight = 12"));
        assert!(ini.contains("ExplosiveLanding = 1"));
        let mut loaded = Menu::fake();
        for line in ini.lines() {
            let Some((key, val)) = line.split_once(" = ") else { continue };
            let Ok(v) = val.trim().parse::<f64>() else { continue };
            let Some(i) = (18..ROW_COUNT)
                .find(|&i| player_saved(i) && ROWS[i].0.eq_ignore_ascii_case(key.trim()))
            else {
                continue;
            };
            loaded.tabs.player.values[i] = load_player_setting(i, v);
        }
        assert_eq!(loaded.tabs.player.values[EVERYONE_IGNORES], Some(1.));
        assert_eq!(loaded.tabs.player.values[JUMP_HEIGHT], Some(12.));
        assert_eq!(loaded.tabs.player.values[EXPLOSIVE_LANDING], Some(1.));
        assert_eq!(loaded.tabs.player.values[STAY_ON_VEHICLES], Some(1.));
        engine::set_stay_on_vehicles(false);
        // Restore the process-wide engine state the loader touched.
        crate::player_plus::set_everyone_ignores(false);
        crate::player_plus::set_jump_height(5);
        crate::player_plus::set_explosive_landing(false);
    }

    #[test]
    fn protagonist_criminal_profile_and_relationship_pages_navigate_and_behave() {
        let _guard = relationship::TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        relationship::clear_test_state();
        let mut m = Menu::fake();
        m.page = PLAYER_PAGE;
        assert_eq!(m.count(), SUBPAGES.len());

        // Protagonist subpage (row 6).
        m.row = 6;
        assert_eq!(m.row_view(6).label, "Protagonist");
        m.press(ENTER);
        assert_eq!(m.page, PROTAGONIST_PAGE);
        assert_eq!(m.breadcrumb(), "MODS / PLAYER / PROTAGONIST");
        assert_eq!(m.count(), PROTAGONIST_ROWS.len());
        assert!(m.row_view(0).read_only);
        assert!(m.row_view(1).read_only);
        assert_eq!(m.row_view(0).label, "Active Protagonist");
        assert_eq!(m.row_view(1).label, "Partner Status");
        assert_eq!(m.row_view(2).label, "Refresh Status");
        assert_eq!(m.row_view(3).label, "Swap to Partner");
        assert_eq!(m.row_view(4).label, "Switch to Jason");
        assert_eq!(m.row_view(5).label, "Switch to Lucia");
        m.press(crate::keys::BACK);
        assert_eq!((m.page, m.row), (PLAYER_PAGE, 6));

        // Criminal Profile subpage (row 7).
        m.row = 7;
        assert_eq!(m.row_view(7).label, "Criminal Profile");
        m.press(ENTER);
        assert_eq!(m.page, CRIMINAL_PROFILE_PAGE);
        assert_eq!(m.breadcrumb(), "MODS / PLAYER / CRIMINAL PROFILE");
        assert_eq!(m.count(), CRIMINAL_PROFILE_ROWS.len());
        assert!(m.row_view(0).read_only);
        assert!(m.row_view(1).read_only);
        assert_eq!(m.row_view(0).label, "Jason Profile");
        assert_eq!(m.row_view(1).label, "Lucia Profile");
        // Cycle Character and Target Profile.
        interact_row(&mut m, CRIMINAL_CHARACTER, RIGHT);
        assert_eq!(m.tabs.player.values[CRIMINAL_CHARACTER], Some(1.));
        interact_row(&mut m, CRIMINAL_CHARACTER, RIGHT);
        assert_eq!(m.tabs.player.values[CRIMINAL_CHARACTER], Some(2.));
        interact_row(&mut m, CRIMINAL_CHARACTER, RIGHT);
        assert_eq!(m.tabs.player.values[CRIMINAL_CHARACTER], Some(0.));
        interact_row(&mut m, CRIMINAL_TIER, RIGHT);
        assert_eq!(m.tabs.player.values[CRIMINAL_TIER], Some(1.));
        interact_row(&mut m, CRIMINAL_LOCK, ENTER);
        assert_eq!(m.tabs.player.values[CRIMINAL_LOCK], Some(1.));
        m.press(crate::keys::BACK);
        assert_eq!((m.page, m.row), (PLAYER_PAGE, 7));

        // Relationship subpage (row 8).
        m.row = 8;
        assert_eq!(m.row_view(8).label, "Relationship");
        m.press(ENTER);
        assert_eq!(m.page, RELATIONSHIP_PAGE);
        assert_eq!(m.breadcrumb(), "MODS / PLAYER / RELATIONSHIP");
        assert_eq!(m.count(), RELATIONSHIP_ROWS.len());
        assert_eq!(RELATIONSHIP_ROWS.len(), 5);
        assert!(m.row_view(0).read_only);
        assert_eq!(m.row_view(0).label, "Current Relationship");
        assert_eq!(m.row_view(1).label, "Read Relationship");
        assert_eq!(m.row_view(2).label, "Target Value");
        assert_eq!(m.row_view(3).label, "Apply Relationship");
        assert_eq!(m.row_view(4).label, "Lock Relationship Level");
        assert_eq!(m.tabs.player.values[RELATIONSHIP_TARGET], Some(50.));
        assert_eq!(step(RELATIONSHIP_TARGET, 50., true), 55.);
        assert_eq!(step(RELATIONSHIP_TARGET, 100., true), 100.);
        assert_eq!(step(RELATIONSHIP_TARGET, 0., false), 0.);
        assert_eq!(fraction(RELATIONSHIP_TARGET, 50.), 0.5);
        assert_eq!(display(RELATIONSHIP_TARGET, 75.), "75");

        // Lock Relationship Level is one Switch row with 3s double-press confirmation to turn on,
        // and immediate turn off.
        let lock_row = RELATIONSHIP_ROWS
            .iter()
            .position(|&id| id == RELATIONSHIP_LOCK)
            .unwrap();
        assert!(is_switch(RELATIONSHIP_LOCK));
        assert!(!is_action(RELATIONSHIP_LOCK));
        assert!(matches!(
            m.row_view(lock_row).widget,
            Widget::Switch { on: false }
        ));
        assert_eq!(TAB.subtitle(&m, lock_row), None);
        // First press arms confirmation; switch remains Off and confirm hint appears.
        interact_row(&mut m, RELATIONSHIP_LOCK, ENTER);
        assert!(matches!(
            m.row_view(lock_row).widget,
            Widget::Switch { on: false }
        ));
        assert_eq!(TAB.subtitle(&m, lock_row), Some("Press again to lock"));
        // Left while armed cancels confirmation.
        interact_row(&mut m, RELATIONSHIP_LOCK, crate::keys::LEFT);
        assert_eq!(TAB.subtitle(&m, lock_row), None);
        // Double press turns On.
        interact_row(&mut m, RELATIONSHIP_LOCK, ENTER);
        assert_eq!(TAB.subtitle(&m, lock_row), Some("Press again to lock"));
        interact_row(&mut m, RELATIONSHIP_LOCK, ENTER);
        assert!(matches!(
            m.row_view(lock_row).widget,
            Widget::Switch { on: true }
        ));
        assert_eq!(TAB.subtitle(&m, lock_row), None);
        // Turning Off takes a single press (no confirm prompt).
        interact_row(&mut m, RELATIONSHIP_LOCK, ENTER);
        assert!(matches!(
            m.row_view(lock_row).widget,
            Widget::Switch { on: false }
        ));
        assert_eq!(TAB.subtitle(&m, lock_row), None);

        // Action selectors persist; session actions, readbacks and lock flags do not.
        for id in [CRIMINAL_CHARACTER, CRIMINAL_TIER, RELATIONSHIP_TARGET] {
            assert!(player_saved(id), "row {id} selector should persist");
        }
        for id in PROTAGONIST_CURRENT..=RELATIONSHIP_LOCK {
            if matches!(id, CRIMINAL_CHARACTER | CRIMINAL_TIER | RELATIONSHIP_TARGET) {
                continue;
            }
            assert!(!player_saved(id), "row {id} must not persist to INI");
            let token = TAB.encode_row(id).expect("row token");
            assert_eq!(token, format!("row:Player.{}", ROWS[id].0));
            assert_eq!(TAB.decode_row("Player", ROWS[id].0), Some(id));
        }
        assert_eq!(TAB.decode_row("Player", "UnlockRelationshipLevel"), None);
        for (local, token) in [
            (LOCAL_PROTAGONIST, "Protagonist"),
            (LOCAL_CRIMINAL_PROFILE, "CriminalProfile"),
            (LOCAL_RELATIONSHIP, "Relationship"),
        ] {
            assert_eq!(TAB.encode_page(local), Some(token));
            assert_eq!(
                TAB.decode_page(token),
                Some(crate::core::tab::DecodedFav::Page(local))
            );
        }

        // Reset restores selectors and lock state.
        m.tabs.player.values[RELATIONSHIP_TARGET] = Some(90.);
        m.tabs.player.values[CRIMINAL_LOCK] = Some(1.);
        m.tabs.player.values[CRIMINAL_CHARACTER] = Some(2.);
        m.tabs.player.values[CRIMINAL_TIER] = Some(3.);
        TAB.reset_defaults(&mut m);
        assert_eq!(m.tabs.player.values[RELATIONSHIP_TARGET], Some(50.));
        assert_eq!(m.tabs.player.values[CRIMINAL_LOCK], Some(0.));
        assert_eq!(m.tabs.player.values[CRIMINAL_CHARACTER], Some(0.));
        assert_eq!(m.tabs.player.values[CRIMINAL_TIER], Some(0.));

        // Before native init, refresh marks all new rows unavailable.
        TAB.refresh(&mut m);
        for id in PROTAGONIST_CURRENT..=RELATIONSHIP_LOCK {
            assert_eq!(m.tabs.player.values[id], None, "row {id} should gate on natives");
            assert!(!row_view_for(&m, id).available);
        }
    }

    #[test]
    fn relationship_lock_switch_follows_live_readback() {
        let _guard = relationship::TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut m = Menu::fake();
        m.page = RELATIONSHIP_PAGE;
        let lock_row = RELATIONSHIP_ROWS
            .iter()
            .position(|&id| id == RELATIONSHIP_LOCK)
            .unwrap();

        // Readback unavailable -> row is Not Available (never a guess).
        relationship::set_test_state(relationship::Snapshot::default(), true, true);
        TAB.refresh(&mut m);
        assert_eq!(m.tabs.player.values[RELATIONSHIP_LOCK], None);
        let view = m.row_view(lock_row);
        assert!(!view.available);
        assert!(matches!(view.widget, Widget::Switch { .. }));

        // Live readback unlocked -> Switch Off.
        relationship::set_test_state(
            relationship::Snapshot { valid: true, value: 65, tier: 2, locked: false },
            true,
            true,
        );
        TAB.refresh(&mut m);
        assert_eq!(m.tabs.player.values[RELATIONSHIP_LOCK], Some(0.));
        let view = m.row_view(lock_row);
        assert!(view.available);
        assert!(matches!(view.widget, Widget::Switch { on: false }));

        // Live readback locked -> Switch On.
        relationship::set_test_state(
            relationship::Snapshot { valid: true, value: 65, tier: 2, locked: true },
            true,
            true,
        );
        TAB.refresh(&mut m);
        assert_eq!(m.tabs.player.values[RELATIONSHIP_LOCK], Some(1.));
        let view = m.row_view(lock_row);
        assert!(view.available);
        assert!(matches!(view.widget, Widget::Switch { on: true }));

        // Live readback locked when unlock is unsupported -> Not Available.
        relationship::set_test_state(
            relationship::Snapshot { valid: true, value: 65, tier: 2, locked: true },
            true,
            false,
        );
        TAB.refresh(&mut m);
        assert_eq!(m.tabs.player.values[RELATIONSHIP_LOCK], None);
        assert!(!m.row_view(lock_row).available);

        relationship::clear_test_state();
    }

    #[test]
    fn relationship_target_stays_editable_while_locked_and_apply_is_queued() {
        let _guard = relationship::TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut m = Menu::fake();
        m.page = RELATIONSHIP_PAGE;
        m.tabs.player.values[RELATIONSHIP_TARGET] = Some(50.);
        relationship::set_test_state(
            relationship::Snapshot { valid: true, value: 100, tier: 2, locked: true },
            true,
            true,
        );
        TAB.refresh(&mut m);
        assert_eq!(m.tabs.player.values[RELATIONSHIP_TARGET], Some(50.));
        assert_eq!(m.tabs.player.values[RELATIONSHIP_APPLY], Some(0.));
        assert_eq!(m.tabs.player.values[RELATIONSHIP_LOCK], Some(1.));
        let target_row = RELATIONSHIP_ROWS
            .iter()
            .position(|&id| id == RELATIONSHIP_TARGET)
            .unwrap();
        let apply_row = RELATIONSHIP_ROWS
            .iter()
            .position(|&id| id == RELATIONSHIP_APPLY)
            .unwrap();
        let lock_row = RELATIONSHIP_ROWS
            .iter()
            .position(|&id| id == RELATIONSHIP_LOCK)
            .unwrap();
        assert!(matches!(
            m.row_view(lock_row).widget,
            Widget::Switch { on: true }
        ));
        let target = m.row_view(target_row);
        assert!(target.available);
        assert!(!target.read_only);
        assert!(matches!(target.widget, Widget::Slider { .. }));
        let apply = m.row_view(apply_row);
        assert!(apply.available);
        assert!(!apply.read_only);
        assert!(matches!(apply.widget, Widget::Action { .. }));

        // Target Value remains editable while the live readback says locked.
        interact_row(&mut m, RELATIONSHIP_TARGET, RIGHT);
        assert_eq!(m.tabs.player.values[RELATIONSHIP_TARGET], Some(55.));
        interact_row(&mut m, RELATIONSHIP_TARGET, crate::keys::LEFT);
        assert_eq!(m.tabs.player.values[RELATIONSHIP_TARGET], Some(50.));
        // Apply is queued regardless of lock state (request_apply no longer refuses on lock).
        assert!(relationship::request_apply(0));

        // Turning the lock off is still a single press without confirmation.
        interact_row(&mut m, RELATIONSHIP_LOCK, ENTER);
        assert!(matches!(
            m.row_view(lock_row).widget,
            Widget::Switch { on: false }
        ));
        assert_eq!(TAB.subtitle(&m, lock_row), None);

        relationship::clear_test_state();
    }

    #[test]
    fn body_shape_control_table_legacy_aliases_and_metadata() {
        assert_eq!(ROW_COUNT, 246);
        assert_eq!(SHAPE_CONTROLS.len(), 36);
        let mut unique = std::collections::BTreeSet::new();
        assert!(SHAPE_CONTROLS.iter().all(|&id| unique.insert(id)));
        for (idx, control) in crate::physique::CONTROLS.iter().enumerate() {
            let row = SHAPE_CONTROLS[idx];
            assert_eq!(ROWS[row].1, control.label);
            assert_eq!(shape_row(row), Some(ShapeRow::Control(idx)));
            assert!(player_saved(row));
            assert!(is_resettable_row(row));
            assert_eq!(row_owner_token(row), Some("Player"));
            assert_eq!(TAB.decode_row("Player", ROWS[row].0), Some(row));
            assert_eq!(
                TAB.encode_row(row).as_deref(),
                Some(format!("row:Player.{}", ROWS[row].0).as_str())
            );
            assert_eq!(default_values()[row], Some(0.));
        }
        // Legacy aliases keep their original row ids, INI keys and control IDs.
        assert_eq!(SHAPE_CONTROLS[10], ABDOMEN);
        assert_eq!(ROWS[ABDOMEN], ("Abdomen", "Belly Roundness"));
        assert_eq!(crate::physique::CONTROLS[10].more, 0xa1aede2a);
        assert_eq!(SHAPE_CONTROLS[15], HIP_SPAN);
        assert_eq!(ROWS[HIP_SPAN], ("HipSpan", "Hip Width"));
        assert_eq!(crate::physique::CONTROLS[15].more, 0x6c83d62b);
        assert_eq!(SHAPE_CONTROLS[16], HIP_LEVEL);
        assert_eq!(ROWS[HIP_LEVEL], ("HipLevel", "Hip Height"));
        assert_eq!(crate::physique::CONTROLS[16].more, 0xa64a2b22);
        assert_eq!(SHAPE_CONTROLS[7], CHEST_LEVEL);
        assert_eq!(ROWS[CHEST_LEVEL], ("ChestLevel", "Chest Height"));
        assert_eq!(crate::physique::CONTROLS[7].more, 0xa064c82b);
        assert_eq!(ROWS[PHYSIQUE], ("Physique", "Body Muscle"));
        assert_eq!(ROWS[PHYSIQUE_WEIGHT], ("PhysiqueWeight", "Body Fat"));
        assert_eq!(shape_row(PHYSIQUE), Some(ShapeRow::Macro(crate::physique::KIND_MUSCLE)));
        assert_eq!(shape_row(PHYSIQUE_WEIGHT), Some(ShapeRow::Macro(crate::physique::KIND_FAT)));
        for key in ["Physique", "PhysiqueWeight", "Abdomen", "HipSpan", "HipLevel", "ChestLevel"] {
            let id = TAB.decode_row("Player", key).unwrap();
            assert_eq!(TAB.encode_row(id).as_deref(), Some(format!("row:Player.{key}").as_str()));
        }
        // Fine Tune aggregate rows, ranks, build and actions.
        for region in 0..crate::physique::REGION_COUNT {
            for &row in &FINE_TUNE_ROWS[region] {
                assert!(shape_row(row).is_some());
                assert!(player_saved(row));
                assert!(is_resettable_row(row));
                assert_eq!(default_values()[row], Some(0.));
                assert_eq!(row_owner_token(row), Some("Player"));
            }
            let reset = FINE_TUNE_RESET_ROWS[region];
            assert!(is_action(reset));
            assert!(!player_saved(reset));
            assert_eq!(default_values()[reset], Some(0.));
            assert_eq!(ROWS[reset].1, format!("Reset {}", crate::physique::REGION_NAMES[region]));
            let adv = REGION_RESET_ROWS[region];
            assert!(is_action(adv));
            assert!(!player_saved(adv));
            assert_eq!(ROWS[adv].1, "Reset This Region");
            assert_eq!(TAB.decode_row("Player", ROWS[adv].0), Some(adv));
        }
        for &row in RANK_ROWS.iter().chain(&[APPLY_BUILD, RESTORE_RANKS]) {
            assert!(!player_saved(row));
            assert_eq!(default_values()[row], Some(0.));
            assert!(shape_row(row).is_none());
            assert_eq!(row_owner_token(row), Some("Player"));
        }
        assert!(!is_action(APPLY_BUILD));
        assert_eq!(ROWS[APPLY_BUILD], ("ApplyBuild", "Apply Build"));
        assert_eq!(TAB.encode_row(APPLY_BUILD).as_deref(), Some("row:Player.ApplyBuild"));
        assert!(is_action(RESTORE_RANKS));
        for row in [RESET_PHYSIQUE, RANDOM_BODY, RESET_BODY, RESET_EVERYTHING]
            .into_iter()
            .chain(RESET_CHEST..=RESET_REGION_BACK_NECK)
        {
            assert!(is_action(row), "row {row}");
            assert!(!player_saved(row));
            assert_eq!(default_values()[row], Some(0.));
            assert_eq!(row_owner_token(row), Some("Player"));
            assert_eq!(TAB.decode_row("Player", ROWS[row].0), Some(row));
        }
        for row in [PHYSIQUE_APPLY, PHYSIQUE_RESTORE] {
            assert!(is_action(row));
            assert!(!player_saved(row));
        }
        // New sliders report offsets and bounds like the legacy rows.
        for (row, min) in [
            (CHEST_MUSCLE, -40.),
            (CHEST_FAT, -100.),
            (BREAST_SIZE, -100.),
            (FINE_TUNE_ARMS_MUSCLE, -40.),
            (FINE_TUNE_BACK_FAT, -100.),
        ] {
            assert_eq!(fraction(row, min), 0.);
            assert_eq!(fraction(row, 0.), 0.5);
            assert_eq!(fraction(row, 50.), 0.75);
            assert_eq!(fraction(row, 100.), 1.);
            assert_eq!(step(row, 0., true), 5.);
            assert_eq!(step(row, 0., false), -5.);
            assert_eq!(step(row, min, false), min);
            assert_eq!(step(row, 100., true), 100.);
            assert_eq!(display(row, 0.), "0%");
            assert_eq!(display(row, 5.), "+5%");
        }
        let m = Menu::fake();
        assert!(matches!(row_view_for(&m, CHEST_FAT).widget, Widget::Slider { show_handle: true, .. }));
        let strength = row_view_for(&m, STRENGTH);
        assert_eq!(strength.label, "Strength");
        assert_eq!(strength.widget_text_for_test(), Some("0 / 10".into()));
        assert_eq!(step(STRENGTH, 9., true), 10.);
        assert_eq!(step(STRENGTH, 0., false), 0.);
        assert_eq!(fraction(STRENGTH, 5.), 0.5);
        assert_eq!(display(STRENGTH, 5.), "5 / 10");
        let build = row_view_for(&m, APPLY_BUILD);
        assert_eq!(build.label, "Apply Build");
        assert_eq!(build.widget_text_for_test(), Some("Slender".into()));
        let muscle = row_view_for(&m, FINE_TUNE_ARMS_MUSCLE);
        assert_eq!(muscle.label, "Muscle");
        assert_eq!(muscle.i18n_key, Some("Body / Muscle"));
        let fat = row_view_for(&m, FINE_TUNE_ARMS_FAT);
        assert_eq!(fat.label, "Fat");
        assert_eq!(fat.i18n_key, Some("Body / Fat"));
        assert_eq!(BUILDS.len(), 5);
        let mut names = std::collections::BTreeSet::new();
        for (name, muscle, fat) in BUILDS {
            assert!(names.insert(name));
            assert!((-40..=100).contains(&muscle));
            assert!((-100..=100).contains(&fat));
        }
    }

    #[test]
    fn body_shape_pages_layout_and_navigation() {
        let mut m = Menu::fake();
        // Body Shape hub: Physique, Size & Stance, Soft Body & Effects only.
        m.page = BODY_PAGE;
        let hub = [
            ("Physique", PHYSIQUE_PAGE),
            ("Size & Stance", SIZE_STANCE_PAGE),
            ("Soft Body & Effects", SOFT_BODY_PAGE),
        ];
        assert_eq!(m.count(), hub.len());
        assert_eq!(m.count(), 3);
        assert!(m.count() <= 6);
        for (row, (label, target)) in hub.into_iter().enumerate() {
            m.row = row;
            let view = m.row_view(row);
            assert_eq!(view.label, label);
            assert!(matches!(view.widget, Widget::Link));
            assert_eq!(m.focused_fav_target(), Some(Fav::Page(target)));
            m.press(ENTER);
            assert_eq!(m.page, target);
            assert_eq!(m.parent_of(target), (BODY_PAGE, row));
            assert_eq!(
                m.breadcrumb(),
                format!("MODS / PLAYER / LOOK / BODY SHAPE / {}", label.to_uppercase())
            );
            m.press(crate::keys::BACK);
            assert_eq!((m.page, m.row), (BODY_PAGE, row));
        }
        let hub_labels: Vec<String> = (0..m.count()).map(|r| m.row_view(r).label.clone()).collect();
        for banned in ["Fine Tune", "Advanced Body Shape", "Bounce", "Training Ranks"] {
            assert!(!hub_labels.iter().any(|label| label == banned), "hub has {banned}: {hub_labels:?}");
        }

        // Physique page: 6 rows with Fine Tune and Advanced Body Shape links.
        m.page = PHYSIQUE_PAGE;
        assert_eq!(m.count(), PHYSIQUE_ITEMS.len());
        assert_eq!(m.count(), 6);
        assert!(m.count() <= 8);
        let phys_labels = [
            "Strength",
            "Body Muscle",
            "Body Fat",
            "Fine Tune",
            "Advanced Body Shape",
            "Reset Physique",
        ];
        for (row, label) in phys_labels.into_iter().enumerate() {
            assert_eq!(m.row_view(row).label, label, "physique row {row}");
        }
        for banned in ["Apply Build", "Training Ranks", "Bounce"] {
            assert!(
                (0..m.count()).all(|r| m.row_view(r).label != banned),
                "physique should not show {banned}"
            );
        }
        assert_eq!(m.index(0), STRENGTH);
        assert_eq!(m.index(1), PHYSIQUE);
        assert_eq!(m.index(2), PHYSIQUE_WEIGHT);
        assert_eq!(m.index(3), usize::MAX);
        assert_eq!(m.index(4), usize::MAX);
        assert_eq!(m.index(5), RESET_PHYSIQUE);
        assert!(matches!(m.row_view(0).widget, Widget::Slider { .. }));
        assert!(matches!(m.row_view(1).widget, Widget::Slider { .. }));
        assert!(matches!(m.row_view(2).widget, Widget::Slider { .. }));
        assert!(matches!(m.row_view(3).widget, Widget::Link));
        assert!(matches!(m.row_view(4).widget, Widget::Link));
        assert!(matches!(m.row_view(5).widget, Widget::Action { verb: "Reset" }));
        assert_eq!(m.fav_target_at(3), Some(Fav::Page(FINE_TUNE_PAGE)));
        assert_eq!(m.fav_target_at(4), Some(Fav::Page(ADVANCED_BODY_PAGE)));
        assert_eq!(m.fav_target_at(5), Some(Fav::Row(RESET_PHYSIQUE)));
        assert_eq!(TAB.parent(&m, LOCAL_PHYSIQUE), Parent::Local { page: LOCAL_BODY, row: 0 });
        assert_eq!(TAB.parent(&m, LOCAL_FINE_TUNE), Parent::Local { page: LOCAL_PHYSIQUE, row: 3 });
        assert_eq!(TAB.parent(&m, LOCAL_ADVANCED_BODY), Parent::Local { page: LOCAL_PHYSIQUE, row: 4 });
        assert_eq!(m.breadcrumb(), "MODS / PLAYER / LOOK / BODY SHAPE / PHYSIQUE");
        // Fine Tune and Advanced Body Shape open from Physique rows 3/4 and Back restores them.
        for (row, target, crumb) in [
            (3usize, FINE_TUNE_PAGE, "MODS / PLAYER / LOOK / BODY SHAPE / PHYSIQUE / FINE TUNE"),
            (4, ADVANCED_BODY_PAGE, "MODS / PLAYER / LOOK / BODY SHAPE / PHYSIQUE / ADVANCED BODY SHAPE"),
        ] {
            m.page = PHYSIQUE_PAGE;
            m.row = row;
            assert_eq!(m.focused_fav_target(), Some(Fav::Page(target)));
            m.press(ENTER);
            assert_eq!(m.page, target);
            assert_eq!(m.parent_of(target), (PHYSIQUE_PAGE, row));
            assert_eq!(m.breadcrumb(), crumb);
            m.press(crate::keys::BACK);
            assert_eq!((m.page, m.row), (PHYSIQUE_PAGE, row));
        }

        // Fine Tune hub and region pages live under Physique / Fine Tune.
        m.page = FINE_TUNE_PAGE;
        assert_eq!(m.count(), 6);
        assert_eq!(m.breadcrumb(), "MODS / PLAYER / LOOK / BODY SHAPE / PHYSIQUE / FINE TUNE");
        for (region, name) in crate::physique::REGION_NAMES.into_iter().enumerate() {
            m.row = region;
            assert_eq!(m.row_view(region).label, name);
            assert_eq!(
                m.focused_fav_target(),
                Some(Fav::Page(crate::tabs::PLAYER_BASE + LOCAL_REGION_FINE_BASE + region))
            );
            m.press(ENTER);
            let page = crate::tabs::PLAYER_BASE + LOCAL_REGION_FINE_BASE + region;
            assert_eq!(m.page, page);
            assert_eq!(m.count(), 3);
            assert_eq!(m.row_view(0).label, "Muscle");
            assert_eq!(m.row_view(0).i18n_key, Some("Body / Muscle"));
            assert_eq!(m.row_view(1).label, "Fat");
            assert_eq!(m.row_view(1).i18n_key, Some("Body / Fat"));
            assert_eq!(m.row_view(2).label, format!("Reset {name}"));
            assert!(matches!(m.row_view(2).widget, Widget::Action { verb: "Reset" }));
            assert_eq!(TAB.parent(&m, LOCAL_REGION_FINE_BASE + region), Parent::Local { page: LOCAL_FINE_TUNE, row: region });
            assert_eq!(
                m.breadcrumb(),
                format!("MODS / PLAYER / LOOK / BODY SHAPE / PHYSIQUE / FINE TUNE / {}", name.to_uppercase())
            );
            m.press(crate::keys::BACK);
            assert_eq!((m.page, m.row), (FINE_TUNE_PAGE, region));
        }

        // Advanced Body Shape hub and Body Regions details.
        m.page = ADVANCED_BODY_PAGE;
        assert_eq!(m.count(), 8);
        let adv_labels = [
            "Body Fat",
            "Body Muscle",
            "Body Size",
            "Stand Straight When Taller",
            "Body Regions",
            "Face Shape",
            "Clothes Fit",
            "Randomize & Reset",
        ];
        for (row, label) in adv_labels.into_iter().enumerate() {
            assert_eq!(m.row_view(row).label, label, "advanced row {row}");
        }
        assert!((0..m.count()).all(|r| m.row_view(r).label != "Bounce"));
        assert_eq!(m.index(0), PHYSIQUE_WEIGHT);
        assert_eq!(m.index(1), PHYSIQUE);
        assert_eq!(m.index(2), BODY_SIZE);
        assert_eq!(m.index(3), STAND_STRAIGHT);
        for row in 4..8 {
            assert_eq!(m.index(row), usize::MAX, "advanced link row {row}");
        }
        assert!(matches!(m.row_view(2).widget, Widget::Slider { .. }));
        assert!(matches!(m.row_view(3).widget, Widget::Switch { on: true }));
        for row in 4..8 {
            assert!(matches!(m.row_view(row).widget, Widget::Link), "advanced row {row}");
        }
        assert_eq!(m.breadcrumb(), "MODS / PLAYER / LOOK / BODY SHAPE / PHYSIQUE / ADVANCED BODY SHAPE");
        for (row, target, crumb) in [
            (4usize, BODY_REGIONS_PAGE, "MODS / PLAYER / LOOK / BODY SHAPE / PHYSIQUE / ADVANCED BODY SHAPE / BODY REGIONS"),
            (5, FACE_SHAPE_PAGE, "MODS / PLAYER / LOOK / BODY SHAPE / PHYSIQUE / ADVANCED BODY SHAPE / FACE SHAPE"),
            (6, CLOTHES_FIT_PAGE, "MODS / PLAYER / LOOK / BODY SHAPE / PHYSIQUE / ADVANCED BODY SHAPE / CLOTHES FIT"),
            (7, RANDOMIZE_RESET_PAGE, "MODS / PLAYER / LOOK / BODY SHAPE / PHYSIQUE / ADVANCED BODY SHAPE / RANDOMIZE & RESET"),
        ] {
            m.page = ADVANCED_BODY_PAGE;
            m.row = row;
            assert_eq!(m.focused_fav_target(), Some(Fav::Page(target)));
            m.press(ENTER);
            assert_eq!(m.page, target);
            assert_eq!(m.parent_of(target), (ADVANCED_BODY_PAGE, row));
            assert_eq!(m.breadcrumb(), crumb);
            m.press(crate::keys::BACK);
            assert_eq!((m.page, m.row), (ADVANCED_BODY_PAGE, row));
        }
        m.page = RANDOMIZE_RESET_PAGE;
        assert_eq!(m.count(), 6);
        assert_eq!(
            (0..6).map(|r| m.row_view(r).label.clone()).collect::<Vec<_>>(),
            ["Random Body", "Random Face", "Reset Body", "Reset Everything", "Apply Body Shape", "Restore Body Shape"]
        );
        assert!(matches!(m.row_view(1).widget, Widget::Action { verb: "Apply" }));
        assert!(matches!(m.row_view(2).widget, Widget::Action { verb: "Reset" }));
        assert!(matches!(m.row_view(3).widget, Widget::Action { verb: "Reset" }));
        assert!(matches!(m.row_view(4).widget, Widget::Action { verb: "Apply" }));
        assert!(matches!(m.row_view(5).widget, Widget::Action { verb: "Restore" }));
        assert_eq!(TAB.parent(&m, LOCAL_RANDOMIZE_RESET), Parent::Local { page: LOCAL_ADVANCED_BODY, row: 7 });

        // Face Shape hub, six sections and Clothes Fit pages.
        m.page = FACE_SHAPE_PAGE;
        assert_eq!(m.count(), 8);
        assert_eq!(m.breadcrumb(), "MODS / PLAYER / LOOK / BODY SHAPE / PHYSIQUE / ADVANCED BODY SHAPE / FACE SHAPE");
        for (i, name) in crate::body_pose::FACE_SECTION_NAMES.iter().enumerate() {
            assert_eq!(m.row_view(i).label, *name);
            assert!(matches!(m.row_view(i).widget, Widget::Link));
            let target = crate::tabs::PLAYER_BASE + LOCAL_FACE_SECTION_BASE + i;
            m.row = i;
            assert_eq!(m.focused_fav_target(), Some(Fav::Page(target)));
            m.press(ENTER);
            assert_eq!(m.page, target);
            assert_eq!(m.parent_of(target), (FACE_SHAPE_PAGE, i));
            let expected = crate::body_pose::FACE_CONTROLS
                .iter()
                .filter(|c| c.section == i)
                .count();
            assert_eq!(m.count(), expected);
            assert_eq!(TAB.parent(&m, LOCAL_FACE_SECTION_BASE + i), Parent::Local { page: LOCAL_FACE_SHAPE, row: i });
            let rows = player_rows(LOCAL_FACE_SECTION_BASE + i).unwrap();
            for (r, &row_id) in rows.iter().enumerate() {
                let idx = row_id - FACE_ROW_BASE;
                assert_eq!(m.row_view(r).label, crate::body_pose::FACE_CONTROLS[idx].label);
                assert!(matches!(m.row_view(r).widget, Widget::Slider { .. }));
            }
            m.press(crate::keys::BACK);
            assert_eq!((m.page, m.row), (FACE_SHAPE_PAGE, i));
        }
        m.page = FACE_SHAPE_PAGE;
        assert_eq!(m.row_view(6).label, "Random Face");
        assert_eq!(m.row_view(7).label, "Reset Face");
        assert!(matches!(m.row_view(6).widget, Widget::Action { verb: "Apply" }));
        assert!(matches!(m.row_view(7).widget, Widget::Action { verb: "Reset" }));
        assert_eq!(m.fav_target_at(6), Some(Fav::Row(RANDOM_FACE)));
        assert_eq!(m.fav_target_at(7), Some(Fav::Row(RESET_FACE)));

        m.page = CLOTHES_FIT_PAGE;
        assert_eq!(m.count(), 9);
        for (i, label) in crate::body_pose::FIT_LABELS.iter().enumerate() {
            assert_eq!(m.row_view(i).label, *label);
            assert!(matches!(m.row_view(i).widget, Widget::Slider { .. }));
        }
        assert_eq!(m.row_view(8).label, "Reset Clothes Fit");
        assert!(matches!(m.row_view(8).widget, Widget::Action { verb: "Reset" }));
        assert_eq!(TAB.parent(&m, LOCAL_CLOTHES_FIT), Parent::Local { page: LOCAL_ADVANCED_BODY, row: 6 });

        m.page = ADVANCED_BODY_PAGE;
        m.row = 4;
        m.press(ENTER);
        assert_eq!(m.page, BODY_REGIONS_PAGE);
        assert_eq!(m.count(), 6);
        assert_eq!(m.parent_of(BODY_REGIONS_PAGE), (ADVANCED_BODY_PAGE, 4));
        assert_eq!(m.count(), 6);
        let expected_counts = [9usize, 6, 8, 5, 9, 5];
        for (region, name) in crate::physique::REGION_NAMES.into_iter().enumerate() {
            m.page = BODY_REGIONS_PAGE;
            m.row = region;
            assert_eq!(m.row_view(region).label, name);
            m.press(ENTER);
            let page = crate::tabs::PLAYER_BASE + LOCAL_REGION_ADV_BASE + region;
            assert_eq!(m.page, page);
            assert_eq!(m.count(), expected_counts[region]);
            assert!(m.count() <= 9);
            let rows = player_rows(LOCAL_REGION_ADV_BASE + region).unwrap();
            for (idx, &row_id) in rows[..rows.len() - 1].iter().enumerate() {
                let control_idx = SHAPE_CONTROLS.iter().position(|&id| id == row_id).unwrap();
                assert_eq!(m.row_view(idx).label, crate::physique::CONTROLS[control_idx].label);
                assert!(matches!(m.row_view(idx).widget, Widget::Slider { .. }));
            }
            assert_eq!(m.row_view(m.count() - 1).label, "Reset This Region");
            assert!(matches!(m.row_view(m.count() - 1).widget, Widget::Action { verb: "Reset" }));
            assert_eq!(
                TAB.parent(&m, LOCAL_REGION_ADV_BASE + region),
                Parent::Local { page: LOCAL_BODY_REGIONS, row: region }
            );
            assert_eq!(
                m.breadcrumb(),
                format!("MODS / PLAYER / LOOK / BODY SHAPE / PHYSIQUE / ADVANCED BODY SHAPE / BODY REGIONS / {}", name.to_uppercase())
            );
            m.press(crate::keys::BACK);
            assert_eq!(m.page, BODY_REGIONS_PAGE);
            assert_eq!(m.row, region);
        }

        // Size & Stance and Soft Body & Effects pages keep their existing rows.
        m.page = SIZE_STANCE_PAGE;
        assert_eq!(m.count(), 2);
        assert_eq!(m.row_view(0).label, "Size");
        assert_eq!(m.row_view(1).label, "Stance");
        m.page = SOFT_BODY_PAGE;
        assert_eq!(m.count(), 4);
        assert_eq!(
            (0..4).map(|r| m.row_view(r).label.clone()).collect::<Vec<_>>(),
            ["Chest Physics", "Butt Physics", "Opacity", "Clean Up"]
        );

        // Removed Bounce and Training Ranks pages stay unreachable/hidden.
        assert!(!TAB.pages().iter().any(|p| matches!(p.name, "Bounce" | "Training Ranks")));
        for (local, old_token) in [
            (LOCAL_TRAINING_RANKS, "TrainingRanks"),
            (LOCAL_BOUNCE, "LookBounce"),
        ] {
            let global = crate::tabs::PLAYER_BASE + local;
            m.page = global;
            assert_eq!(m.count(), 0, "removed page {local}");
            assert!(m.entries().is_empty(), "removed page {local}");
            assert_eq!(m.row_view(0).label, "", "removed page {local}");
            assert_eq!(TAB.encode_page(local), None, "removed page {local}");
            assert_eq!(TAB.decode_page(old_token), None, "removed token {old_token}");
            assert_eq!(decode_page_token(old_token), None, "removed token {old_token}");
            assert_eq!(TAB.parent(&m, local), Parent::Home, "removed page {local}");
        }
        assert_eq!(Fav::decode("page:TrainingRanks"), None);
        assert_eq!(Fav::decode("page:LookBounce"), None);
        // No reachable page links to or returns focus to a removed page.
        for local in 0..FIRST_CLOTHING {
            if removed_page(local) {
                continue;
            }
            m.page = crate::tabs::PLAYER_BASE + local;
            for row in 0..m.count() {
                if let Some(Fav::Page(target)) = m.fav_target_at(row)
                    && target >= crate::tabs::PLAYER_BASE
                    && target < crate::tabs::PLAYER_BASE + FIRST_CLOTHING
                {
                    assert!(
                        !removed_page(target - crate::tabs::PLAYER_BASE),
                        "reachable page {local} row {row} links to removed page"
                    );
                }
            }
            if let Parent::Local { page, .. } = TAB.parent(&m, local) {
                assert!(!removed_page(page), "reachable page {local} parent is removed page {page}");
            }
        }

        // New pages stay within a clean row budget and have stable page tokens.
        for local in std::iter::once(LOCAL_BODY)
            .chain(LOCAL_PHYSIQUE..FIRST_CLOTHING)
            .filter(|&local| !removed_page(local))
        {
            m.page = crate::tabs::PLAYER_BASE + local;
            assert!(m.count() <= 9, "local page {local} rows {}", m.count());
        }
        for (local, token) in [
            (LOCAL_BODY, "LookBodyShape"),
            (LOCAL_PHYSIQUE, "LookPhysique"),
            (LOCAL_FINE_TUNE, "LookFineTune"),
            (LOCAL_ADVANCED_BODY, "LookAdvancedBody"),
            (LOCAL_BODY_REGIONS, "BodyRegions"),
            (LOCAL_SIZE_STANCE, "SizeStance"),
            (LOCAL_SOFT_BODY, "SoftBody"),
            (LOCAL_REGION_FINE_BASE, "FineTuneChest"),
            (LOCAL_REGION_FINE_BASE + 5, "FineTuneBack"),
            (LOCAL_REGION_ADV_BASE, "BodyRegionChest"),
            (LOCAL_REGION_ADV_BASE + 5, "BodyRegionBack"),
            (LOCAL_RANDOMIZE_RESET, "LookRandomizeReset"),
            (LOCAL_FACE_SHAPE, "LookFaceShape"),
            (LOCAL_FACE_SECTION_BASE, "FaceHead"),
            (LOCAL_FACE_SECTION_BASE + 5, "FaceTeethNeck"),
            (LOCAL_CLOTHES_FIT, "LookClothesFit"),
        ] {
            assert_eq!(TAB.encode_page(local), Some(token));
            assert_eq!(
                TAB.decode_page(token),
                Some(crate::core::tab::DecodedFav::Page(local))
            );
            assert_eq!(Fav::decode(&format!("page:{token}")), Some(Fav::Page(crate::tabs::PLAYER_BASE + local)));
        }
    }

    #[test]
    fn body_shape_sliders_builds_resets_and_ranks_behave() {
        let mut m = Menu::fake();
        interact_row(&mut m, PHYSIQUE, RIGHT);
        assert_eq!(m.tabs.player.values[PHYSIQUE], Some(5.));
        for (idx, control) in crate::physique::CONTROLS.iter().enumerate() {
            let want = if control.kind == crate::physique::KIND_MUSCLE { 5. } else { 0. };
            assert_eq!(m.tabs.player.values[SHAPE_CONTROLS[idx]], Some(want), "{}", control.label);
        }
        for rows in FINE_TUNE_ROWS {
            assert_eq!(m.tabs.player.values[rows[0]], Some(5.));
            assert_eq!(m.tabs.player.values[rows[1]], Some(0.));
        }
        interact_row(&mut m, PHYSIQUE_WEIGHT, crate::keys::LEFT);
        assert_eq!(m.tabs.player.values[PHYSIQUE_WEIGHT], Some(-5.));
        for (idx, control) in crate::physique::CONTROLS.iter().enumerate() {
            let want = if control.kind == crate::physique::KIND_FAT { -5. } else if control.kind == crate::physique::KIND_MUSCLE { 5. } else { 0. };
            assert_eq!(m.tabs.player.values[SHAPE_CONTROLS[idx]], Some(want), "{}", control.label);
        }
        for rows in FINE_TUNE_ROWS {
            assert_eq!(m.tabs.player.values[rows[1]], Some(-5.));
        }
        // A region slider sets only its region's controls of that kind.
        interact_row(&mut m, FINE_TUNE_ARMS_MUSCLE, RIGHT);
        for (idx, control) in crate::physique::CONTROLS.iter().enumerate() {
            if control.kind == crate::physique::KIND_MUSCLE && control.group == 4 {
                assert_eq!(m.tabs.player.values[SHAPE_CONTROLS[idx]], Some(10.), "{}", control.label);
            }
        }
        assert_eq!(m.tabs.player.values[CHEST_MUSCLE], Some(5.));
        let current = levels_from_values(&m.tabs.player.values);
        assert_eq!(
            m.tabs.player.values[PHYSIQUE],
            Some(crate::physique::macro_level(&current, crate::physique::KIND_MUSCLE).unwrap().round())
        );
        // An individual control updates its region average and global macro.
        interact_row(&mut m, CHEST_FAT, crate::keys::LEFT);
        assert_eq!(m.tabs.player.values[CHEST_FAT], Some(-10.));
        assert_eq!(m.tabs.player.values[FINE_TUNE_CHEST_FAT], Some(-10.));
        let current = levels_from_values(&m.tabs.player.values);
        assert_eq!(
            m.tabs.player.values[PHYSIQUE_WEIGHT],
            Some(crate::physique::macro_level(&current, crate::physique::KIND_FAT).unwrap().round())
        );
        // Shape controls stay independent.
        interact_row(&mut m, BREAST_SIZE, RIGHT);
        assert_eq!(m.tabs.player.values[BREAST_SIZE], Some(5.));

        // Apply Build cycles with LEFT/RIGHT and applies muscle+fat only on ENTER.
        interact_row(&mut m, APPLY_BUILD, RIGHT);
        assert_eq!(m.tabs.player.values[APPLY_BUILD], Some(1.));
        assert_eq!(row_view_for(&m, APPLY_BUILD).widget_text_for_test(), Some("Toned".into()));
        interact_row(&mut m, APPLY_BUILD, ENTER);
        for (idx, control) in crate::physique::CONTROLS.iter().enumerate() {
            let want = match control.kind {
                crate::physique::KIND_MUSCLE => 25.,
                crate::physique::KIND_FAT => -15.,
                _ => m.tabs.player.values[SHAPE_CONTROLS[idx]].unwrap(),
            };
            assert_eq!(m.tabs.player.values[SHAPE_CONTROLS[idx]], Some(want), "{}", control.label);
        }
        assert_eq!(m.tabs.player.values[BREAST_SIZE], Some(5.));
        assert_eq!(m.tabs.player.values[PHYSIQUE], Some(25.));
        assert_eq!(m.tabs.player.values[PHYSIQUE_WEIGHT], Some(-15.));
        for rows in FINE_TUNE_ROWS {
            assert_eq!(m.tabs.player.values[rows[0]], Some(25.));
            assert_eq!(m.tabs.player.values[rows[1]], Some(-15.));
        }
        interact_row(&mut m, APPLY_BUILD, crate::keys::LEFT);
        interact_row(&mut m, APPLY_BUILD, crate::keys::LEFT);
        assert_eq!(m.tabs.player.values[APPLY_BUILD], Some(4.));
        assert_eq!(row_view_for(&m, APPLY_BUILD).widget_text_for_test(), Some("Broad".into()));

        // Reset Physique clears muscle and fat, keeping shape edits.
        interact_row(&mut m, RESET_PHYSIQUE, ENTER);
        assert_eq!(m.tabs.player.values[BREAST_SIZE], Some(5.));
        for (idx, control) in crate::physique::CONTROLS.iter().enumerate() {
            if control.kind != crate::physique::KIND_SHAPE {
                assert_eq!(m.tabs.player.values[SHAPE_CONTROLS[idx]], Some(0.), "{}", control.label);
            }
        }
        assert_eq!(m.tabs.player.values[PHYSIQUE], Some(0.));
        assert_eq!(m.tabs.player.values[PHYSIQUE_WEIGHT], Some(0.));
        for rows in FINE_TUNE_ROWS {
            assert_eq!(m.tabs.player.values[rows[0]], Some(0.));
            assert_eq!(m.tabs.player.values[rows[1]], Some(0.));
        }

        // Fine Tune region reset clears that region's muscle and fat only.
        interact_row(&mut m, FINE_TUNE_CHEST_MUSCLE, RIGHT);
        interact_row(&mut m, FINE_TUNE_CHEST_FAT, RIGHT);
        interact_row(&mut m, FINE_TUNE_LEGS_FAT, RIGHT);
        assert_eq!(m.tabs.player.values[CHEST_MUSCLE], Some(5.));
        assert_eq!(m.tabs.player.values[CHEST_FAT], Some(5.));
        assert_eq!(m.tabs.player.values[FINE_TUNE_LEGS_FAT], Some(5.));
        assert_eq!(m.tabs.player.values[THIGH_FAT], Some(5.));
        interact_row(&mut m, RESET_CHEST, ENTER);
        assert_eq!(m.tabs.player.values[CHEST_MUSCLE], Some(0.));
        assert_eq!(m.tabs.player.values[CHEST_FAT], Some(0.));
        assert_eq!(m.tabs.player.values[BREAST_SIZE], Some(5.));
        assert_eq!(m.tabs.player.values[FINE_TUNE_LEGS_FAT], Some(5.));
        assert_eq!(m.tabs.player.values[THIGH_FAT], Some(5.));

        // Advanced region reset clears every control in that region.
        interact_row(&mut m, CHEST_MUSCLE, RIGHT);
        assert_eq!(m.tabs.player.values[CHEST_MUSCLE], Some(5.));
        assert_eq!(m.tabs.player.values[BREAST_SIZE], Some(5.));
        interact_row(&mut m, RESET_REGION_CHEST, ENTER);
        for idx in crate::physique::controls_in_region(0, None) {
            assert_eq!(m.tabs.player.values[SHAPE_CONTROLS[idx]], Some(0.));
        }
        assert_eq!(m.tabs.player.values[THIGH_FAT], Some(5.), "other regions stay");

        // Restore Body Shape clears every shape level and releases the rows.
        interact_row(&mut m, PHYSIQUE, RIGHT);
        interact_row(&mut m, PHYSIQUE_RESTORE, ENTER);
        for row in shape_rows_all() {
            assert_eq!(m.tabs.player.values[row], Some(0.), "row {row}");
            assert_eq!(m.tabs.player.dirty[row], Some(0.), "row {row}");
        }

        // Reset Body / Reset Everything clear body controls and restore Size.
        interact_row(&mut m, PHYSIQUE, RIGHT);
        interact_row(&mut m, BREAST_SIZE, RIGHT);
        m.tabs.player.values[SIZE] = Some(130.);
        m.tabs.player.dirty[SIZE] = Some(130.);
        interact_row(&mut m, RESET_BODY, ENTER);
        for row in shape_rows_all() {
            assert_eq!(m.tabs.player.values[row], Some(0.), "reset body row {row}");
        }
        assert_eq!(m.tabs.player.values[SIZE], Some(100.));
        assert_eq!(m.tabs.player.dirty[SIZE], Some(100.));
        interact_row(&mut m, PHYSIQUE, RIGHT);
        m.tabs.player.values[SIZE] = Some(140.);
        m.tabs.player.dirty[SIZE] = Some(140.);
        interact_row(&mut m, RESET_EVERYTHING, ENTER);
        for row in shape_rows_all() {
            assert_eq!(m.tabs.player.values[row], Some(0.), "reset everything row {row}");
        }
        assert_eq!(m.tabs.player.values[SIZE], Some(100.));
        assert_eq!(m.tabs.player.dirty[SIZE], Some(100.));

        // Random Body stays inside bounds and on 5% steps.
        interact_row(&mut m, RANDOM_BODY, ENTER);
        for (idx, control) in crate::physique::CONTROLS.iter().enumerate() {
            let value = m.tabs.player.values[SHAPE_CONTROLS[idx]].unwrap();
            let v = value as i16;
            let (lo, hi) = crate::physique::bounds(idx);
            assert!((lo..=hi).contains(&v), "{} = {v}", control.label);
            assert_eq!(v % 5, 0, "{} = {v}", control.label);
        }

        // Attribute ranks: session-only sliders with readback text.
        assert!(!player_saved(STRENGTH));
        assert!(!player_saved(RESTORE_RANKS));
        assert_eq!(m.tabs.player.values[STRENGTH], Some(0.));
        interact_row(&mut m, STRENGTH, RIGHT);
        assert_eq!(m.tabs.player.values[STRENGTH], Some(1.));
        assert_eq!(row_view_for(&m, STRENGTH).widget_text_for_test(), Some("1 / 10".into()));
        interact_row(&mut m, STRENGTH, crate::keys::LEFT);
        interact_row(&mut m, STRENGTH, crate::keys::LEFT);
        assert_eq!(m.tabs.player.values[STRENGTH], Some(0.));
        interact_row(&mut m, GRIT, crate::keys::LEFT);
        assert_eq!(m.tabs.player.values[GRIT], Some(0.));
        interact_row(&mut m, STAMINA, RIGHT);
        interact_row(&mut m, MELEE_STAMINA, RIGHT);
        assert_eq!(m.tabs.player.values[STAMINA], Some(1.));
        assert_eq!(m.tabs.player.values[MELEE_STAMINA], Some(1.));
        interact_row(&mut m, RESTORE_RANKS, ENTER);
        // Rank rows and build/actions never reach ModMenu.ini.
        for row in RANK_ROWS.iter().chain(&[RESTORE_RANKS, APPLY_BUILD, RESET_PHYSIQUE, RANDOM_BODY, RESET_BODY, RESET_EVERYTHING]) {
            m.tabs.player.dirty[*row] = Some(1.);
        }
        let mut ini = String::new();
        TAB.save(&m, &mut ini);
        for key in ["Strength", "Stamina", "MeleeStamina", "Grit", "RestoreRanks", "ApplyBuild", "ResetPhysique", "RandomBody", "ResetBody", "ResetEverything"] {
            assert!(!ini.contains(key), "session-only key {key} in {ini}");
        }
    }

    #[test]
    fn body_shape_ini_roundtrip_and_legacy_load_precedence() {
        // New persisted rows round-trip and clamp through ModMenu.ini.
        let mut m = Menu::fake();
        for (row, value) in [
            (CHEST_FAT, 15.),
            (SHOULDER_MUSCLE, -20.),
            (FINE_TUNE_ARMS_MUSCLE, 10.),
            (PHYSIQUE, 25.),
            (PHYSIQUE_WEIGHT, -35.),
            (ABDOMEN, 10.),
            (HIP_SPAN, 5.),
            (HIP_LEVEL, -15.),
            (CHEST_LEVEL, 85.),
        ] {
            m.tabs.player.values[row] = Some(value);
            m.tabs.player.dirty[row] = Some(value);
        }
        let mut ini = String::new();
        TAB.save(&m, &mut ini);
        for line in [
            "ChestFat = 15",
            "ShoulderMuscle = -20",
            "FineTuneArmsMuscle = 10",
            "Physique = 25",
            "PhysiqueWeight = -35",
            "Abdomen = 10",
            "HipSpan = 5",
            "HipLevel = -15",
            "ChestLevel = 85",
        ] {
            assert!(ini.contains(line), "missing {line} in {ini}");
        }
        let path = std::env::temp_dir().join(format!(
            "modmenu-player-bodyshape-roundtrip-{}.ini",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        std::fs::write(&path, &ini).unwrap();
        let mut loaded = Menu::fake();
        TAB.load(&mut loaded, &path);
        assert_eq!(loaded.tabs.player.values[CHEST_FAT], Some(15.));
        assert_eq!(loaded.tabs.player.values[SHOULDER_MUSCLE], Some(-20.));
        assert_eq!(loaded.tabs.player.values[FINE_TUNE_ARMS_MUSCLE], Some(10.));
        assert_eq!(loaded.tabs.player.values[PHYSIQUE], Some(25.));
        assert_eq!(loaded.tabs.player.values[PHYSIQUE_WEIGHT], Some(-35.));
        assert_eq!(loaded.tabs.player.values[ABDOMEN], Some(10.));
        assert_eq!(loaded.tabs.player.values[HIP_SPAN], Some(5.));
        assert_eq!(loaded.tabs.player.values[HIP_LEVEL], Some(-15.));
        assert_eq!(loaded.tabs.player.values[CHEST_LEVEL], Some(85.));
        std::fs::write(
            &path,
            "[Player]\r\nChestFat = 999\r\nShoulderMuscle = -999\r\nBreastSize = -999\r\nPhysique = 500\r\nHipLevel = -999\r\n",
        )
        .unwrap();
        let mut clamped = Menu::fake();
        TAB.load(&mut clamped, &path);
        assert_eq!(clamped.tabs.player.values[CHEST_FAT], Some(100.));
        assert_eq!(clamped.tabs.player.values[SHOULDER_MUSCLE], Some(-40.));
        assert_eq!(clamped.tabs.player.values[BREAST_SIZE], Some(-100.));
        assert_eq!(clamped.tabs.player.values[PHYSIQUE], Some(100.));
        assert_eq!(clamped.tabs.player.values[HIP_LEVEL], Some(-100.));
        let _ = std::fs::remove_file(&path);

        // Old six-row ini semantics: macros fill kind controls, individual legacy
        // controls win, and shape edits stay independent.
        let mut values = default_values();
        let mut loaded = [false; ROW_COUNT];
        values[PHYSIQUE] = Some(25.);
        loaded[PHYSIQUE] = true;
        values[PHYSIQUE_WEIGHT] = Some(-35.);
        loaded[PHYSIQUE_WEIGHT] = true;
        values[ABDOMEN] = Some(10.);
        loaded[ABDOMEN] = true;
        values[HIP_SPAN] = Some(5.);
        loaded[HIP_SPAN] = true;
        values[HIP_LEVEL] = Some(-15.);
        loaded[HIP_LEVEL] = true;
        values[CHEST_LEVEL] = Some(85.);
        loaded[CHEST_LEVEL] = true;
        let levels = shape_levels_from_loaded(&values, &loaded);
        for (idx, control) in crate::physique::CONTROLS.iter().enumerate() {
            let expected = match control.kind {
                crate::physique::KIND_MUSCLE => 25,
                crate::physique::KIND_FAT => -35,
                _ => match idx {
                    7 => 85,
                    10 => 10,
                    15 => 5,
                    16 => -15,
                    _ => 0,
                },
            };
            assert_eq!(levels[idx], expected, "{}", control.label);
        }
        // Explicit individual rows override the macro.
        values[CHEST_MUSCLE] = Some(15.);
        loaded[CHEST_MUSCLE] = true;
        let levels = shape_levels_from_loaded(&values, &loaded);
        assert_eq!(levels[1], 15);
        assert_eq!(levels[9], 25);
        // Region rows act as fallback for controls without individual keys.
        let mut values = default_values();
        let mut loaded = [false; ROW_COUNT];
        values[FINE_TUNE_ARMS_MUSCLE] = Some(40.);
        loaded[FINE_TUNE_ARMS_MUSCLE] = true;
        values[FINE_TUNE_ARMS_FAT] = Some(-20.);
        loaded[FINE_TUNE_ARMS_FAT] = true;
        let levels = shape_levels_from_loaded(&values, &loaded);
        for (idx, control) in crate::physique::CONTROLS.iter().enumerate() {
            let expected = if control.group == 4 && control.kind == crate::physique::KIND_MUSCLE {
                40
            } else if control.group == 4 && control.kind == crate::physique::KIND_FAT {
                -20
            } else {
                0
            };
            assert_eq!(levels[idx], expected, "{}", control.label);
        }
        // Reset to Defaults returns the new persisted shape rows to 0.
        let mut m = Menu::fake();
        for row in [CHEST_FAT, SHOULDER_MUSCLE, FINE_TUNE_ARMS_MUSCLE, PHYSIQUE] {
            m.tabs.player.values[row] = Some(25.);
        }
        TAB.reset_defaults(&mut m);
        for row in shape_rows_all() {
            assert_eq!(m.tabs.player.values[row], Some(0.), "reset row {row}");
        }
    }

    #[test]
    fn body_shape_rows_become_unavailable_without_live_module() {
        let mut m = Menu::fake();
        TAB.refresh(&mut m);
        for row in shape_rows_all() {
            assert_eq!(m.tabs.player.values[row], None, "row {row}");
            assert!(!row_view_for(&m, row).available, "row {row}");
        }
        for row in RANK_ROWS {
            assert_eq!(m.tabs.player.values[row], None);
            assert!(!row_view_for(&m, row).available);
        }
        for row in [
            APPLY_BUILD,
            RESTORE_RANKS,
            RESET_PHYSIQUE,
            RANDOM_BODY,
            RESET_BODY,
            RESET_EVERYTHING,
            PHYSIQUE_APPLY,
            PHYSIQUE_RESTORE,
        ]
        .into_iter()
        .chain(FINE_TUNE_RESET_ROWS)
        .chain(REGION_RESET_ROWS)
        {
            assert_eq!(m.tabs.player.values[row], None, "row {row}");
            assert!(!row_view_for(&m, row).available, "row {row}");
        }
        for row in [CHEST_FAT, STRENGTH, APPLY_BUILD, RESET_PHYSIQUE, RANDOM_BODY] {
            interact_row(&mut m, row, RIGHT);
            interact_row(&mut m, row, ENTER);
            assert_eq!(m.tabs.player.values[row], None, "row {row} stays unavailable");
        }
        // A non-zero persisted shape control keeps the shared fiber alive until reset.
        let mut m = Menu::fake();
        assert!(!TAB.needs_fiber(&m));
        m.tabs.player.values[SHOULDER_MUSCLE] = Some(5.);
        assert!(TAB.needs_fiber(&m));
        m.tabs.player.values[SHOULDER_MUSCLE] = Some(0.);
        assert!(!TAB.needs_fiber(&m));
        TAB.refresh(&mut m);
        // Part 2 pose rows are gated on the skeleton hook's verified availability.
        for &row in &FACE_ROWS {
            assert_eq!(m.tabs.player.values[row], None, "face row {row}");
            assert!(!row_view_for(&m, row).available, "face row {row}");
        }
        for row in FIT_ROWS
            .into_iter()
            .chain(BOUNCE_ROWS)
            .chain([STAND_STRAIGHT, RANDOM_FACE, RESET_FACE, RESET_CLOTHES_FIT, BOUNCE_OFF])
        {
            assert_eq!(m.tabs.player.values[row], None, "pose row {row}");
            assert!(!row_view_for(&m, row).available, "pose row {row}");
        }
        // Body Size mirrors the existing Size availability.
        assert_eq!(m.tabs.player.values[BODY_SIZE], m.tabs.player.values[SIZE]);
    }

    #[test]
    fn body_shape_part2_controls_ini_actions_and_resets() {
        let mut m = Menu::fake();
        // Metadata, tokens and legacy aliases for the appended Part 2 rows.
        assert_eq!(ROWS.len(), ROW_COUNT);
        assert!((FACE_ROW_BASE..ROW_COUNT).all(|i| ROWS[i].0.len() > 3 && !ROWS[i].1.is_empty()));
        for (row, key) in [
            (FACE_ROW_BASE, "FaceHeadWidth"),
            (FACE_ROW_BASE + 20, "FacePupilSize"),
            (FIT_ROW_BASE, "FitChest"),
            (FIT_ROW_BASE + 7, "FitArmLength"),
            (BOUNCE_ROW_BASE, "BounceBreast"),
            (BOUNCE_ROW_BASE + 3, "BounceSettling"),
            (STAND_STRAIGHT, "StandStraight"),
            (BODY_SIZE, "BodySize"),
        ] {
            assert_eq!(ROWS[row].0, key, "row {row}");
            assert!(player_saved(row), "row {row} should persist");
            assert!(is_resettable_row(row), "row {row} should reset");
            assert_eq!(row_owner_token(row), Some("Player"));
            assert_eq!(TAB.decode_row("Player", key), Some(row));
            assert_eq!(TAB.encode_row(row).as_deref(), Some(format!("row:Player.{key}").as_str()));
        }
        for row in [RANDOM_FACE, RESET_FACE, RESET_CLOTHES_FIT, BOUNCE_OFF] {
            assert!(is_action(row), "row {row}");
            assert!(!player_saved(row));
            assert_eq!(default_values()[row], Some(0.));
            assert_eq!(row_owner_token(row), Some("Player"));
            assert_eq!(TAB.decode_row("Player", ROWS[row].0), Some(row));
        }
        assert!(is_switch(STAND_STRAIGHT));
        assert!(!is_switch(BODY_SIZE));
        assert_eq!(default_values()[STAND_STRAIGHT], Some(1.));
        assert_eq!(default_values()[BODY_SIZE], Some(100.));
        for (i, &label) in crate::body_pose::FIT_LABELS.iter().enumerate() {
            assert_eq!(ROWS[FIT_ROW_BASE + i].1, label);
            let lo = crate::body_pose::FIT_LO[i] as f64;
            assert_eq!(step(FIT_ROW_BASE + i, 0., true), 0.5);
            assert_eq!(step(FIT_ROW_BASE + i, 0., false), (-0.5f64).clamp(lo, 10.));
            assert_eq!(step(FIT_ROW_BASE + i, lo, false), lo);
            assert_eq!(display(FIT_ROW_BASE + i, 0.), "0 cm");
            assert_eq!(display(FIT_ROW_BASE + i, 2.5), "+2.5 cm");
        }
        // Face rows step 5% and clamp -100..100.
        for &row in &FACE_ROWS {
            assert_eq!(step(row, 0., true), 5.);
            assert_eq!(step(row, -100., false), -100.);
            assert_eq!(display(row, 0.), "0%");
            assert_eq!(display(row, 15.), "+15%");
        }
        // Bounce defaults 0/0/50/50, amplitudes step 10, softness/settling step 5.
        for (i, &row) in BOUNCE_ROWS.iter().enumerate() {
            let hi = crate::body_pose::BOUNCE_MAX[i] as f64;
            let d = crate::body_pose::BOUNCE_DEFAULTS[i] as f64;
            assert_eq!(default_values()[row], Some(d));
            assert_eq!(step(row, 0., true), if i < 2 { 10. } else { 5. });
            assert_eq!(step(row, hi, true), hi);
            assert_eq!(display(row, d), format!("{d:.0}%"));
        }

        // Interactions on face, fit, bounce, stand and Body Size.
        interact_row(&mut m, FACE_ROW_BASE, RIGHT);
        assert_eq!(m.tabs.player.values[FACE_ROW_BASE], Some(5.));
        interact_row(&mut m, FACE_ROW_BASE, crate::keys::LEFT);
        assert_eq!(m.tabs.player.values[FACE_ROW_BASE], Some(0.));
        interact_row(&mut m, FIT_ROW_BASE + 1, RIGHT);
        assert_eq!(m.tabs.player.values[FIT_ROW_BASE + 1], Some(0.5));
        interact_row(&mut m, BOUNCE_ROW_BASE + 2, RIGHT);
        assert_eq!(m.tabs.player.values[BOUNCE_ROW_BASE + 2], Some(55.));
        interact_row(&mut m, BOUNCE_ROW_BASE + 3, crate::keys::LEFT);
        assert_eq!(m.tabs.player.values[BOUNCE_ROW_BASE + 3], Some(45.));
        interact_row(&mut m, STAND_STRAIGHT, ENTER);
        assert_eq!(m.tabs.player.values[STAND_STRAIGHT], Some(0.));
        interact_row(&mut m, STAND_STRAIGHT, RIGHT);
        assert_eq!(m.tabs.player.values[STAND_STRAIGHT], Some(1.));
        interact_row(&mut m, BODY_SIZE, RIGHT);
        assert_eq!(m.tabs.player.values[BODY_SIZE], Some(110.));
        assert_eq!(m.tabs.player.values[SIZE], Some(110.));
        assert_eq!(m.tabs.player.dirty[BODY_SIZE], Some(110.));
        assert_eq!(m.tabs.player.dirty[SIZE], Some(110.));
        assert_eq!(row_view_for(&m, BODY_SIZE).widget_text_for_test(), Some("110%".into()));
        interact_row(&mut m, SIZE, crate::keys::LEFT);
        assert_eq!(m.tabs.player.values[BODY_SIZE], Some(100.));
        assert_eq!(m.tabs.player.values[SIZE], Some(100.));

        // Random Face is deterministic per seed shape (bounded/snapped/respects flags).
        let vals = crate::body_pose::random_face_values(7);
        for (i, &row) in FACE_ROWS.iter().enumerate() {
            assert_eq!(vals[i] % 5.0, 0.0, "face {i}");
            if !crate::body_pose::FACE_CONTROLS[i].random {
                assert_eq!(vals[i], 0.0);
            }
        }
        interact_row(&mut m, RANDOM_FACE, ENTER);
        let first: Vec<Option<f64>> = FACE_ROWS.iter().map(|&r| m.tabs.player.values[r]).collect();
        assert!(first.iter().all(|v| v.is_some()));
        for (i, &row) in FACE_ROWS.iter().enumerate() {
            let v = m.tabs.player.values[row].unwrap();
            assert!((-60.0..=60.0).contains(&v), "face {i} = {v}");
            assert_eq!(v % 5.0, 0.0, "face {i} = {v}");
            assert!(m.tabs.player.dirty[row].is_some());
        }
        interact_row(&mut m, RESET_FACE, ENTER);
        for &row in &FACE_ROWS {
            assert_eq!(m.tabs.player.values[row], Some(0.));
        }
        interact_row(&mut m, FIT_ROW_BASE, RIGHT);
        interact_row(&mut m, RESET_CLOTHES_FIT, ENTER);
        for &row in &FIT_ROWS {
            assert_eq!(m.tabs.player.values[row], Some(0.));
        }
        interact_row(&mut m, BOUNCE_OFF, ENTER);
        for (i, &row) in BOUNCE_ROWS.iter().enumerate() {
            assert_eq!(
                m.tabs.player.values[row],
                Some(crate::body_pose::BOUNCE_DEFAULTS[i] as f64)
            );
        }

        // Reset Body keeps face/fit/bounce but resets Size/Body Size and Stand Straight.
        interact_row(&mut m, FACE_ROW_BASE + 3, RIGHT);
        interact_row(&mut m, FIT_ROW_BASE + 2, RIGHT);
        interact_row(&mut m, BOUNCE_ROW_BASE, RIGHT);
        interact_row(&mut m, STAND_STRAIGHT, crate::keys::LEFT);
        m.tabs.player.values[SIZE] = Some(130.);
        m.tabs.player.values[BODY_SIZE] = Some(130.);
        interact_row(&mut m, PHYSIQUE, RIGHT);
        interact_row(&mut m, RESET_BODY, ENTER);
        for row in shape_rows_all() {
            assert_eq!(m.tabs.player.values[row], Some(0.), "reset body row {row}");
        }
        assert_eq!(m.tabs.player.values[SIZE], Some(100.));
        assert_eq!(m.tabs.player.values[BODY_SIZE], Some(100.));
        assert_eq!(m.tabs.player.values[STAND_STRAIGHT], Some(1.));
        assert_eq!(m.tabs.player.values[FACE_ROW_BASE + 3], Some(5.));
        assert_eq!(m.tabs.player.values[FIT_ROW_BASE + 2], Some(0.5));
        assert_eq!(m.tabs.player.values[BOUNCE_ROW_BASE], Some(10.));
        // Reset Everything also clears face/fit and returns bounce to defaults.
        interact_row(&mut m, RESET_EVERYTHING, ENTER);
        for &row in FACE_ROWS.iter().chain(FIT_ROWS.iter()) {
            assert_eq!(m.tabs.player.values[row], Some(0.), "reset everything row {row}");
        }
        for (i, &row) in BOUNCE_ROWS.iter().enumerate() {
            assert_eq!(
                m.tabs.player.values[row],
                Some(crate::body_pose::BOUNCE_DEFAULTS[i] as f64)
            );
        }
        assert_eq!(m.tabs.player.values[STAND_STRAIGHT], Some(1.));
        assert_eq!(m.tabs.player.values[SIZE], Some(100.));
        assert_eq!(m.tabs.player.values[BODY_SIZE], Some(100.));

        // INI round-trip, clamping and legacy Size / BodySize alias syncing.
        m.tabs.player.dirty.fill(None);
        for (row, value) in [
            (FACE_ROW_BASE, 25.),
            (FACE_ROW_BASE + 20, -30.),
            (FIT_ROW_BASE + 5, 1.5),
            (BOUNCE_ROW_BASE, 35.),
            (BOUNCE_ROW_BASE + 2, 60.),
            (STAND_STRAIGHT, 0.),
            (BODY_SIZE, 120.),
            (SIZE, 120.),
        ] {
            m.tabs.player.values[row] = Some(value);
            m.tabs.player.dirty[row] = Some(value);
        }
        let mut ini = String::new();
        TAB.save(&m, &mut ini);
        for line in [
            "FaceHeadWidth = 25",
            "FacePupilSize = -30",
            "FitBust = 1.5",
            "BounceBreast = 35",
            "BounceSoftness = 60",
            "StandStraight = 0",
            "BodySize = 120",
            "Size = 120",
        ] {
            assert!(ini.contains(line), "missing {line} in {ini}");
        }
        let path = std::env::temp_dir().join(format!(
            "modmenu-player-bodyshape-part2-roundtrip-{}.ini",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        std::fs::write(&path, &ini).unwrap();
        let mut loaded = Menu::fake();
        TAB.load(&mut loaded, &path);
        assert_eq!(loaded.tabs.player.values[FACE_ROW_BASE], Some(25.));
        assert_eq!(loaded.tabs.player.values[FACE_ROW_BASE + 20], Some(-30.));
        assert_eq!(loaded.tabs.player.values[FIT_ROW_BASE + 5], Some(1.5));
        assert_eq!(loaded.tabs.player.values[BOUNCE_ROW_BASE], Some(35.));
        assert_eq!(loaded.tabs.player.values[BOUNCE_ROW_BASE + 2], Some(60.));
        assert_eq!(loaded.tabs.player.values[STAND_STRAIGHT], Some(0.));
        assert_eq!(loaded.tabs.player.values[SIZE], Some(120.));
        assert_eq!(loaded.tabs.player.values[BODY_SIZE], Some(120.));
        // Out-of-range Part 2 values are clamped on load.
        std::fs::write(
            &path,
            "[Player]\r\nFaceHeadWidth = 999\r\nFacePupilSize = -999\r\nFitChest = -99\r\nFitArmLength = 99\r\nBounceBreast = 999\r\nBounceSoftness = -50\r\nStandStraight = 7\r\n",
        )
        .unwrap();
        let mut clamped = Menu::fake();
        TAB.load(&mut clamped, &path);
        assert_eq!(clamped.tabs.player.values[FACE_ROW_BASE], Some(100.));
        assert_eq!(clamped.tabs.player.values[FACE_ROW_BASE + 20], Some(-100.));
        assert_eq!(clamped.tabs.player.values[FIT_ROW_BASE], Some(-6.));
        assert_eq!(clamped.tabs.player.values[FIT_ROW_BASE + 7], Some(10.));
        assert_eq!(clamped.tabs.player.values[BOUNCE_ROW_BASE], Some(200.));
        assert_eq!(clamped.tabs.player.values[BOUNCE_ROW_BASE + 2], Some(0.));
        assert_eq!(clamped.tabs.player.values[STAND_STRAIGHT], Some(1.));
        // Legacy Size key alone populates both slider aliases.
        std::fs::write(&path, "[Player]\r\nSize = 140\r\n").unwrap();
        let mut legacy = Menu::fake();
        TAB.load(&mut legacy, &path);
        assert_eq!(legacy.tabs.player.values[SIZE], Some(140.));
        assert_eq!(legacy.tabs.player.values[BODY_SIZE], Some(140.));
        let _ = std::fs::remove_file(&path);

        // Reset to Defaults restores Part 2 persisted rows.
        let mut m = Menu::fake();
        for row in [FACE_ROW_BASE, FIT_ROW_BASE, BOUNCE_ROW_BASE, STAND_STRAIGHT, BODY_SIZE] {
            m.tabs.player.values[row] = Some(33.);
        }
        TAB.reset_defaults(&mut m);
        assert_eq!(m.tabs.player.values[FACE_ROW_BASE], Some(0.));
        assert_eq!(m.tabs.player.values[FIT_ROW_BASE], Some(0.));
        assert_eq!(
            m.tabs.player.values[BOUNCE_ROW_BASE],
            Some(crate::body_pose::BOUNCE_DEFAULTS[0] as f64)
        );
        assert_eq!(m.tabs.player.values[STAND_STRAIGHT], Some(1.));
        assert_eq!(m.tabs.player.values[BODY_SIZE], Some(100.));

        // needs_fiber sees Part 2 activity.
        let mut m = Menu::fake();
        assert!(!TAB.needs_fiber(&m));
        m.tabs.player.values[FACE_ROW_BASE] = Some(5.);
        assert!(TAB.needs_fiber(&m));
        m.tabs.player.values[FACE_ROW_BASE] = Some(0.);
        m.tabs.player.values[BOUNCE_ROW_BASE] = Some(10.);
        assert!(TAB.needs_fiber(&m));
        m.tabs.player.values[BOUNCE_ROW_BASE] = Some(0.);
        m.tabs.player.values[SIZE] = Some(120.);
        m.tabs.player.values[STAND_STRAIGHT] = Some(1.);
        assert!(TAB.needs_fiber(&m));
        m.tabs.player.values[STAND_STRAIGHT] = Some(0.);
        m.tabs.player.values[SIZE] = Some(100.);
        m.tabs.player.values[BODY_SIZE] = Some(100.);
        assert!(!TAB.needs_fiber(&m));
        // Keybinds on Part 2 rows also keep the fiber active.
        m.load_binds(vec![("row:Player.StandStraight".into(), "key:H".into())]);
        assert!(TAB.needs_fiber(&m));
    }
}
