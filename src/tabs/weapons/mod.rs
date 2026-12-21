//! Weapons tab: Home > Weapons, Armory/categories, Loadout, Ammo, Damage, Tools.
//! Game access lives in the `crate::weapons::game` service and table in `data`.
#![allow(dead_code)]

use crate::core::tab::{
    BuildPreview, DecodedFav, Entry, HomeEntry, HomeStyle, PageDef, Parent, PreviewCard, RowView,
    Shot, Tab, Widget,
};
use crate::keys::{ENTER, LEFT, RIGHT};
use crate::menu::{Fav, Menu};
use crate::weapons::data::{self, CATEGORIES, WEAPONS};
use crate::weapons::game::attachments::{self, Action as Attach, View, build::Build};
use std::path::Path;
pub(crate) mod bench;
pub(crate) use bench::{bench_tab, switch_bench_tab};
mod library;
mod mounts;

// --- Local pages (namespaced to global ids by the registry) ---
const LOCAL_WEAPONS: usize = 0;
const LOCAL_ARMORY: usize = 1;
const LOCAL_CATEGORY_BASE: usize = 2;
const LOCAL_LOADOUT: usize = 10;
const LOCAL_ATTACHMENTS: usize = 11;
// Attachment sub-pages, one per `data::GROUPS` entry.
const LOCAL_ATTACH_GROUP_BASE: usize = 12;
const LOCAL_GORE: usize = LOCAL_ATTACH_GROUP_BASE + data::GROUPS.len();
pub const PAGE_COUNT: usize = bench::DELETE + 1;
// Gore subpage and rows live after the existing page/row spaces so old tokens keep working.
pub const GORE_PAGE: usize = crate::tabs::WEAPONS_BASE + LOCAL_GORE;

pub const WEAPONS_PAGE: usize = crate::tabs::WEAPONS_BASE + LOCAL_WEAPONS;
pub const ARMORY_PAGE: usize = crate::tabs::WEAPONS_BASE + LOCAL_ARMORY;
pub const CATEGORY_BASE: usize = crate::tabs::WEAPONS_BASE + LOCAL_CATEGORY_BASE;
pub const LOADOUT_PAGE: usize = crate::tabs::WEAPONS_BASE + LOCAL_LOADOUT;
pub const LAST_WEAPONS_PAGE: usize = crate::tabs::WEAPONS_BASE + LOCAL_ATTACHMENTS;
pub const LAST_GROUP_PAGE: usize = GORE_PAGE;

// Option rows (virtual indices from OPT_BASE on).
pub const OPT_FULLY_KITTED: usize = 0;
pub const OPT_KIT_OUT: usize = 1;
pub const OPT_STRIP_ATTACHMENTS: usize = 2;
pub const OPT_FINISH: usize = 3;
pub const OPT_REFILL_AMMO: usize = 4;
pub const OPT_DROP_WEAPON: usize = 5;
pub const OPT_CLEAR_INVENTORY: usize = 6;
pub const OPT_ENDLESS_AMMO: usize = 7;
pub const OPT_NO_RELOAD: usize = 8;
pub const OPT_EXPLOSIVE_ROUNDS: usize = 9;
pub const OPT_INCENDIARY_ROUNDS: usize = 10;
pub const OPT_ONE_SHOT: usize = 11;
pub const OPT_MELEE_BOOST: usize = 12;
pub const OPT_WARP_SHOT: usize = 13;
pub const OPT_AUTO_SUPPRESSOR: usize = 14;
pub const OPT_WEAPONS_ANYWHERE: usize = 15;
pub const OPT_COUNT: usize = 16;
pub const OPT_BASE: usize = crate::tabs::ROW_BASE_WEAPONS;
pub const WEAPON_BASE: usize = OPT_BASE + OPT_COUNT;
// Reserve unique layer IDs for dynamic switches. Favorites use the local label.
pub const ROW_COUNT_BASE: usize = OPT_COUNT + WEAPONS.len() + data::COMPONENTS.len();
pub const GORE_ROW_COUNT: usize = 14;
pub const GORE_BASE: usize = OPT_BASE + ROW_COUNT_BASE;
pub const ROW_COUNT: usize = ROW_COUNT_BASE + GORE_ROW_COUNT + bench::ROWS;
pub const PLACEHOLDER_INDEX: usize = usize::MAX - 1;

const GORE_MASTER: usize = 0;
const GORE_EXPLOSIONS: usize = 1;
const GORE_VEHICLES: usize = 2;
const GORE_GUNSHOTS: usize = 3;
const GORE_GUNSHOT_CHANCE: usize = 4;
const GORE_FULL_LIMBS: usize = 5;
const GORE_POST_MORTEM: usize = 6;
const GORE_THRESHOLD: usize = 7;
const GORE_SURVIVE: usize = 8;
const GORE_PROTECT: usize = 9;
const GORE_BLOOD: usize = 10;
const GORE_KILLCAM: usize = 11;
const GORE_SLOWMO: usize = 12;
const GORE_COOLDOWN: usize = 13;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum GoreKind {
    Switch,
    Slider,
    Choice,
}

const GORE_KINDS: [GoreKind; GORE_ROW_COUNT] = [
    GoreKind::Switch,
    GoreKind::Switch,
    GoreKind::Switch,
    GoreKind::Switch,
    GoreKind::Slider,
    GoreKind::Switch,
    GoreKind::Switch,
    GoreKind::Slider,
    GoreKind::Slider,
    GoreKind::Switch,
    GoreKind::Switch,
    GoreKind::Choice,
    GoreKind::Slider,
    GoreKind::Slider,
];

pub const GORE_LABELS: [&str; GORE_ROW_COUNT] = [
    "Dismemberment",
    "Explosions",
    "Vehicle Impacts",
    "Gunshots",
    "Gunshot Chance",
    "Full Limbs",
    "Post-Mortem Cuts",
    "Damage Threshold",
    "Survive Hand/Foot Loss",
    "Protect Partner & Story Cast",
    "Blood Pools",
    "Kill Cam",
    "Kill Cam Speed",
    "Kill Cam Cooldown",
];

pub const GORE_KEYS: [&str; GORE_ROW_COUNT] = [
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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OptKind {
    Switch,
    Action,
    Choice,
}

pub const OPT_LABELS: [&str; OPT_COUNT] = [
    "Fully Kitted",
    "Kit Out",
    "Strip Attachments",
    "Finish",
    "Refill Ammo",
    "Drop Weapon in Hand",
    "Clear Inventory",
    "Endless Ammo",
    "No Reload",
    "Explosive Rounds",
    "Incendiary Rounds",
    "One-Shot Takedown",
    "Melee Boost",
    "Warp Shot",
    "Auto Suppressor",
    "Weapons Anywhere",
];

pub const OPT_KEYS: [&str; OPT_COUNT] = [
    "FullyKitted",
    "KitOut",
    "StripAttachments",
    "Finish",
    "RefillAmmo",
    "DropWeaponInHand",
    "ClearInventory",
    "EndlessAmmo",
    "NoReload",
    "ExplosiveRounds",
    "IncendiaryRounds",
    "OneShotTakedown",
    "MeleeBoost",
    "WarpShot",
    "AutoSuppressor",
    "WeaponsAnywhere",
];

/// Menu labels for the component presets in finish_meta.
pub const FINISH_NAMES: [&str; crate::weapons::finish_meta::COUNT] = [
    "Standard",
    "Graphite",
    "Silver",
    "Gold",
    "Bronze",
    "Emerald",
    "Crimson",
    "Midnight",
];

pub const OPT_KINDS: [OptKind; OPT_COUNT] = [
    OptKind::Switch,
    OptKind::Action,
    OptKind::Action,
    OptKind::Choice,
    OptKind::Action,
    OptKind::Action,
    OptKind::Action,
    OptKind::Switch,
    OptKind::Switch,
    OptKind::Switch,
    OptKind::Switch,
    OptKind::Switch,
    OptKind::Switch,
    OptKind::Switch,
    OptKind::Switch,
    OptKind::Switch,
];

pub fn is_persisted(opt: usize) -> bool {
    matches!(
        opt,
        OPT_FULLY_KITTED
            | OPT_FINISH
            | OPT_ENDLESS_AMMO
            | OPT_NO_RELOAD
            | OPT_EXPLOSIVE_ROUNDS
            | OPT_INCENDIARY_ROUNDS
            | OPT_ONE_SHOT
            | OPT_MELEE_BOOST
            | OPT_WARP_SHOT
            | OPT_AUTO_SUPPRESSOR
            | OPT_WEAPONS_ANYWHERE
    )
}

#[derive(Clone, PartialEq, Debug)]
pub struct State {
    bench: bench::State,
    held: View,
    finish: Option<usize>,
    pub values: [f64; OPT_COUNT],
    pub dirty: u32,
    /// Runtime capability/validation generation, so the UI repaints when
    /// weapon validation finishes after the menu was first drawn.
    pub rev: u32,
    /// A persisted option changed since the last INI save.
    pub ui_dirty: bool,
    /// Weapons > Gore settings (persisted under [Weapons] as Gore* keys).
    pub gore: crate::gore::Config,
    /// Gore settings changed since the last INI save.
    pub gore_dirty: bool,
}

impl Default for State {
    fn default() -> Self {
        let values = [0.0; OPT_COUNT];
        Self {
            values,
            bench: bench::State::default(),
            dirty: 0,
            rev: 0,
            held: View::default(),
            finish: None,
            ui_dirty: false,
            gore: crate::gore::Config::DEFAULT,
            gore_dirty: false,
        }
    }
}

impl State {
    pub fn set(&mut self, opt: usize, v: f64) {
        if opt < OPT_COUNT {
            self.values[opt] = v;
            if is_persisted(opt) {
                self.dirty |= 1u32 << opt;
            }
        }
    }
    pub fn clear_dirty(&mut self) {
        self.dirty = 0;
        self.ui_dirty = false;
        self.gore_dirty = false;
    }
}

const GROUP_TOKENS: [&str; data::GROUPS.len()] = [
    "Weapons.Attachments.Suppressor",
    "Weapons.Attachments.Muzzle",
    "Weapons.Attachments.Optic",
    "Weapons.Attachments.Magazine",
    "Weapons.Attachments.Grip",
    "Weapons.Attachments.Light",
    "Weapons.Attachments.Barrel",
    "Weapons.Attachments.Stock",
    "Weapons.Attachments.Handguard",
    "Weapons.Attachments.IronSight",
    "Weapons.Attachments.Receiver",
    "Weapons.Attachments.Trigger",
    "Weapons.Attachments.Bolt",
    "Weapons.Attachments.Slide",
    "Weapons.Attachments.Magwell",
    "Weapons.Attachments.Saddle",
    "Weapons.Attachments.Forend",
    "Weapons.Attachments.Other",
];
fn group_of_local(page: usize) -> Option<usize> {
    (LOCAL_ATTACH_GROUP_BASE..LOCAL_ATTACH_GROUP_BASE + data::GROUPS.len())
        .contains(&page)
        .then(|| page - LOCAL_ATTACH_GROUP_BASE)
}
/// Groups the held weapon actually has, in `GROUPS` order.
fn present_groups(v: View) -> Vec<usize> {
    attachment_rows(v).into_iter().map(|r| r.group).collect()
}

// A group page can cover several independent mounts (e.g. grip and foregrip).
#[derive(Clone, Copy)]
struct AttachmentRow {
    group: usize,
    slot: u32,
    number: usize,
}

fn attachment_rows(v: View) -> Vec<AttachmentRow> {
    let mut rows = Vec::new();
    for &i in v.choices() {
        let c = &data::COMPONENTS[i];
        let group = data::group_of(c);
        if !rows.iter().any(|r: &AttachmentRow| r.group == group && r.slot == c.slot) {
            rows.push(AttachmentRow { group, slot: c.slot, number: 0 });
        }
    }
    rows.sort_by_key(|r| r.group);
    for group in rows.chunk_by_mut(|a, b| a.group == b.group) {
        if group.len() > 1 {
            for (i, row) in group.iter_mut().enumerate() {
                row.number = i + 1;
            }
        }
    }
    rows
}

impl AttachmentRow {
    fn label(self) -> String {
        data::slot_label(self.group, self.slot, self.number)
    }

    fn cycle(self, v: View, right: bool) -> Option<Attach> {
        let from = v.fitted(self.group, self.slot);
        let mut options = Vec::new();
        for p in group_positions(v, self.group) {
            let part = &data::COMPONENTS[v.choices()[p]];
            if part.slot == self.slot {
                options.push(part.hash);
            }
        }
        // A stock muzzle device means no suppressor. Toggling the suppressor
        // off restores that device through the existing factory fallback.
        if !options.contains(&data::stock_part(v.hash, self.slot)) {
            options.insert(0, 0);
        }
        let n = options.len();
        let next = match options.iter().position(|&h| h == from) {
            Some(i) if right => (i + 1) % n,
            Some(i) => (i + n - 1) % n,
            None if right => 0,
            None => n - 1,
        };
        let to = options[next];
        (from != to).then_some(Attach::Cycle {
            group: self.group, slot: self.slot, right, from, to,
        })
    }
}

/// Bit positions (indices into `View::choices`) of the held weapon's parts in a group.
fn group_positions(v: View, g: usize) -> Vec<usize> {
    v.choices()
        .iter()
        .enumerate()
        .filter(|&(_, &i)| data::group_of(&data::COMPONENTS[i]) == g)
        .map(|(p, _)| p)
        .collect()
}

const PAGES: &[PageDef] = &[
    PageDef::new("Weapons", "MODS / WEAPONS", false),
    PageDef::new("Armory", "MODS / ARMORY", false),
    PageDef::new("Handguns", "MODS / HANDGUNS", false),
    PageDef::new("SMGs", "MODS / SMGS", false),
    PageDef::new("Rifles", "MODS / RIFLES", false),
    PageDef::new("Shotguns", "MODS / SHOTGUNS", false),
    PageDef::new("Marksman", "MODS / MARKSMAN", false),
    PageDef::new("Heavy", "MODS / HEAVY", false),
    PageDef::new("Throwables", "MODS / THROWABLES", false),
    PageDef::new("Melee", "MODS / MELEE", false),
    PageDef::new("Loadout", "MODS / LOADOUT", false),
    PageDef::new("Attachments", "LOADOUT / ATTACHMENTS", false),
    PageDef::new("Suppressor", "ATTACHMENTS / SUPPRESSOR", false),
    PageDef::new("Muzzle", "ATTACHMENTS / MUZZLE", false),
    PageDef::new("Optic", "ATTACHMENTS / OPTIC", false),
    PageDef::new("Magazine", "ATTACHMENTS / MAGAZINE", false),
    PageDef::new("Grip", "ATTACHMENTS / GRIP", false),
    PageDef::new("Light", "ATTACHMENTS / LIGHT", false),
    PageDef::new("Barrel", "ATTACHMENTS / BARREL", false),
    PageDef::new("Stock", "ATTACHMENTS / STOCK", false),
    PageDef::new("Handguard", "ATTACHMENTS / HANDGUARD", false),
    PageDef::new("Iron Sight", "ATTACHMENTS / IRON SIGHT", false),
    PageDef::new("Receiver", "ATTACHMENTS / RECEIVER", false),
    PageDef::new("Trigger", "ATTACHMENTS / TRIGGER", false),
    PageDef::new("Bolt", "ATTACHMENTS / BOLT", false),
    PageDef::new("Slide", "ATTACHMENTS / SLIDE", false),
    PageDef::new("Magwell", "ATTACHMENTS / MAGWELL", false),
    PageDef::new("Saddle", "ATTACHMENTS / SADDLE", false),
    PageDef::new("Forend", "ATTACHMENTS / FOREND", false),
    PageDef::new("Other", "ATTACHMENTS / OTHER", false),
    PageDef::new("Gore", "MODS / GORE", false),
    PageDef::new("Modify & Store", "WEAPONS / MODIFY & STORE", false),
    PageDef::new("Armory", "MODIFY & STORE / ARMORY", false),
    PageDef::new("Workbench", "WEAPONS / WORKBENCH", false),
    PageDef::new("Attachments", "WORKBENCH / ATTACHMENTS", false),
    PageDef::new("Weapon Presets", "WEAPONS / WEAPON PRESETS", false),
    PageDef::new("Manage", "WEAPON PRESETS / MANAGE", false),
    PageDef::new("Delete?", "MANAGE / DELETE", false),
];

// Every eight-row viewport contains exactly two section headers. Keep the
// three groups evenly spaced so the fixed-height panel never leaves a gap.
const WEAPONS_LAYOUT: &[Entry] = &[
    // Equipment rows: 0 Modify & Store, 1 Loadout/Equipment, 2 Weapon Presets, 3 Armory.
    Entry::Header("Equipment"),
    Entry::Row(0),
    Entry::Row(1),
    Entry::Row(2),
    Entry::Row(3),
    Entry::Header("Ammo"),
    Entry::Row(4),
    Entry::Row(5),
    Entry::Row(6),
    Entry::Row(7),
    Entry::Header("Effects"),
    Entry::Row(8),
    Entry::Row(9),
    Entry::Row(10),
    Entry::Row(11),
];
// Melee Boost row removed (Sandbox Super Punch replaces it); OPT id kept for old INIs.
const WEAPONS_ROWS: usize = 12;
const WEAPONS_GORE_ROW: usize = 11;

fn weapons_main_row(row: usize) -> usize {
    match row {
        4 => OPT_BASE + OPT_ENDLESS_AMMO,
        5 => OPT_BASE + OPT_NO_RELOAD,
        6 => OPT_BASE + OPT_EXPLOSIVE_ROUNDS,
        7 => OPT_BASE + OPT_INCENDIARY_ROUNDS,
        8 => OPT_BASE + OPT_ONE_SHOT,
        9 => OPT_BASE + OPT_WARP_SHOT,
        10 => OPT_BASE + OPT_WEAPONS_ANYWHERE,
        _ => PLACEHOLDER_INDEX,
    }
}

// --- Local page helpers ---
fn is_local_category(page: usize) -> bool {
    (LOCAL_CATEGORY_BASE..LOCAL_CATEGORY_BASE + CATEGORIES.len()).contains(&page)
}
fn category_of_local(page: usize) -> Option<usize> {
    is_local_category(page).then(|| page - LOCAL_CATEGORY_BASE)
}
fn is_global_weapons_page(page: usize) -> bool {
    (WEAPONS_PAGE..WEAPONS_PAGE + PAGE_COUNT).contains(&page)
}
fn local_of_global(page: usize) -> Option<usize> {
    is_global_weapons_page(page).then(|| page - crate::tabs::WEAPONS_BASE)
}
fn global_of_local(local: usize) -> usize {
    crate::tabs::WEAPONS_BASE + local
}
fn local_page_name(page: usize) -> Option<&'static str> {
    match page {
        LOCAL_WEAPONS => Some("Weapons"),
        LOCAL_ARMORY => Some("Armory"),
        LOCAL_LOADOUT => Some("Loadout"),
        LOCAL_ATTACHMENTS => Some("Attachments"),
        LOCAL_GORE => Some("Gore"),
        bench::PICK..=bench::DELETE => Some(PAGES[page].name),
        _ if group_of_local(page).is_some() => Some(data::GROUPS[page - LOCAL_ATTACH_GROUP_BASE]),
        _ => category_of_local(page).map(|c| CATEGORIES[c].name),
    }
}

pub fn workbench_page(page: usize) -> bool {
    local_of_global(page).is_some_and(|p| p >= bench::PICK)
}
pub fn presets_page(page: usize) -> bool { page == global_of_local(bench::SAVED) }
pub fn bench_message(m: &Menu) -> Option<&'static str> { bench::message(m) }
/// Local bench page kind for the full-client workbench chrome.
pub(crate) fn bench_local(page: usize) -> Option<usize> { local_of_global(page) }
/// True when the Modify page is showing the Design tab (Finish palette).
pub(crate) fn bench_design_mode(m: &Menu) -> bool { bench::design_mode(m) }
/// True when the active Design tab has finish metadata for the current weapon.
pub(crate) fn bench_design_supported(m: &Menu) -> bool { bench::design_supported(m) }
/// Focused finish index in Design mode, when finishes are supported.
pub(crate) fn bench_design_selected(m: &Menu) -> Option<usize> { bench::design_selected(m) }
/// True when a key press changed the visible Modify Components/Design tab.
pub(crate) fn bench_subtab_changed(before: &Menu, after: &Menu) -> bool {
    before.page == after.page && bench_tab(before.page) == 1
        && bench::design_mode(before) != bench::design_mode(after)
}
/// Global page id for a local bench page (tests/previews).
pub(crate) fn bench_page_global(local: usize) -> usize { global_of_local(local) }
/// Selects the category shown on the summary screen (tests/previews).
pub(crate) fn bench_set_category(m: &mut Menu, category: usize) {
    m.tabs.weapons.bench.category = category;
}
/// Weapon indices inside the focused category on the summary screen (MODELS).
pub(crate) fn bench_summary_weapons(m: &Menu) -> Vec<usize> { bench::summary_weapons(m) }
/// Focused category index on the summary screen.
pub(crate) fn bench_summary_category(m: &Menu) -> usize { bench::summary_category(m) }

/// Cue for switching between weapon cards on the Armory/Models summary.
/// Emits the same horizontal cycle cue as other item/category changes once per
/// real card change; initial open, single-card collections and no-op presses
/// stay silent.
pub(crate) fn summary_cycle_cue(before: &Menu, after: &Menu, key: u32) -> Option<crate::sound::Cue> {
    if before.page != after.page
        || local_of_global(before.page) != Some(bench::MODELS)
        || !matches!(key, LEFT | RIGHT)
    {
        return None;
    }
    let n = bench::summary_weapons(before).len();
    if n <= 1 {
        return None;
    }
    let from = before.row.min(n - 1);
    let to = after.row.min(n - 1);
    (from != to).then_some(crate::sound::Cue::Change)
}
/// Category index under the cursor on the Armory browse screen, if the cursor
/// is on a category rather than "Weapon in Hand".
pub(crate) fn bench_pick_category(m: &Menu) -> Option<usize> { bench::pick_category(m) }
/// Available weapon count per visible category for browse descriptions.
pub(crate) fn bench_category_weapons(m: &Menu, category: usize) -> Vec<usize> {
    let _ = m;
    bench::category_weapons_for(category)
}

fn preview3d_build(m: &Menu) -> Option<Build> {
    if !m.live || !workbench_page(m.page) {
        return None;
    }
    let local = local_of_global(m.page)?;
    let b = bench::current_build(m, local)?;
    (b.view.hash != 0 && WEAPONS.iter().any(|w| w.hash == b.view.hash)).then_some(b)
}

/// True while the workbench centre stage is rendered by the live game object;
/// otherwise the existing 2D art/callout stage is drawn.
pub fn preview3d_stage(m: &Menu) -> bool {
    preview3d_build(m).is_some_and(crate::weapons::preview3d::stage_available)
}

/// Per-UI-frame camera sampling and mailbox publish for the 3D stage. Returns
/// true when the 3D/fallback stage mode changed and the UI must repaint.
pub fn preview3d_frame(m: &mut Menu, dt_ms: f32, pad: crate::input_block::XInputGamepad) -> bool {
    if m.live && local_of_global(m.page).is_some_and(|p| p >= bench::PICK) {
        // Lazy, frame-budgeted warmup while the Modify & Store workbench is
        // visible: thumbnails, original art, attachment icons and pak metadata.
        crate::weapons::thumbs::warm_workbench();
    }
    let build = preview3d_build(m);
    let pad = if m.typing() || m.binds.capture.is_some() { Default::default() } else { pad };
    crate::weapons::preview3d::ui_step(
        build.is_some(), build.unwrap_or_default(), dt_ms, pad, &mut m.using_pad,
    )
}
pub fn is_weapons_page(page: usize) -> bool {
    is_global_weapons_page(page)
}
pub fn is_category_page(page: usize) -> bool {
    local_of_global(page).is_some_and(is_local_category)
}
pub fn category_of_page(page: usize) -> Option<usize> {
    local_of_global(page).and_then(category_of_local)
}
pub fn page_name(page: usize) -> Option<&'static str> {
    local_of_global(page).and_then(local_page_name)
}
pub fn page_token(page: usize) -> Option<&'static str> {
    let local = local_of_global(page)?;
    match local {
        LOCAL_WEAPONS => Some("Weapons"),
        LOCAL_ARMORY => Some("Armory"),
        LOCAL_LOADOUT => Some("Weapons.Loadout"),
        LOCAL_ATTACHMENTS => Some("Weapons.Attachments"),
        LOCAL_GORE => Some("Weapons.Gore"),
        bench::PICK..=bench::DELETE => Some(bench::TOKENS[local - bench::PICK]),
        _ if group_of_local(local).is_some() => Some(GROUP_TOKENS[local - LOCAL_ATTACH_GROUP_BASE]),
        _ => match category_of_local(local)? {
            0 => Some("Armory.Handguns"),
            1 => Some("Armory.SMGs"),
            2 => Some("Armory.Rifles"),
            3 => Some("Armory.Shotguns"),
            4 => Some("Armory.Marksman"),
            5 => Some("Armory.Heavy"),
            6 => Some("Armory.Throwables"),
            _ => Some("Armory.Melee"),
        },
    }
}
fn decode_local_page_token(token: &str) -> Option<usize> {
    if let Some(i) = bench::TOKENS.iter().position(|&s| s == token) { return Some(bench::PICK + i); }
    match token {
        "Weapons" => Some(LOCAL_WEAPONS),
        "Armory" => Some(LOCAL_ARMORY),
        "Armory.Handguns" => Some(LOCAL_CATEGORY_BASE),
        "Armory.SMGs" => Some(LOCAL_CATEGORY_BASE + 1),
        "Armory.Rifles" => Some(LOCAL_CATEGORY_BASE + 2),
        "Armory.Shotguns" => Some(LOCAL_CATEGORY_BASE + 3),
        "Armory.Marksman" => Some(LOCAL_CATEGORY_BASE + 4),
        "Armory.Heavy" => Some(LOCAL_CATEGORY_BASE + 5),
        "Armory.Throwables" => Some(LOCAL_CATEGORY_BASE + 6),
        "Armory.Melee" => Some(LOCAL_CATEGORY_BASE + 7),
        "Weapons.Loadout" => Some(LOCAL_LOADOUT),
        "Weapons.Attachments" => Some(LOCAL_ATTACHMENTS),
        "Weapons.Gore" => Some(LOCAL_GORE),
        _ => GROUP_TOKENS
            .iter()
            .position(|t| *t == token)
            .map(|g| LOCAL_ATTACH_GROUP_BASE + g),
    }
}
pub fn decode_page_token(token: &str) -> Option<usize> {
    decode_local_page_token(token).map(global_of_local)
}

// --- Availability ---
fn f() -> u32 {
    crate::weapons::game::flags()
}
pub fn opt_available(opt: usize, live: bool) -> bool {
    if !live {
        return matches!(
            opt,
            OPT_FULLY_KITTED | OPT_KIT_OUT | OPT_STRIP_ATTACHMENTS | OPT_FINISH
                | OPT_REFILL_AMMO
                | OPT_DROP_WEAPON
                | OPT_CLEAR_INVENTORY
                | OPT_ENDLESS_AMMO
                | OPT_NO_RELOAD
                | OPT_EXPLOSIVE_ROUNDS
                | OPT_INCENDIARY_ROUNDS
                | OPT_ONE_SHOT_TAKEDOWN
                | OPT_WARP_SHOT
                | OPT_AUTO_SUPPRESSOR
                | OPT_WEAPONS_ANYWHERE
        );
    }
    let flags = f();
    match opt {
        OPT_FULLY_KITTED | OPT_AUTO_SUPPRESSOR => attachments::supported(),
        OPT_KIT_OUT | OPT_STRIP_ATTACHMENTS => !attachments::view().choices().is_empty(),
        OPT_MELEE_BOOST => false,
        OPT_FINISH => attachments::supported() && crate::weapons::finish_meta::supported(attachments::view().hash),
        OPT_REFILL_AMMO => flags & crate::weapons::game::F_REFILL != 0,
        OPT_DROP_WEAPON => flags & crate::weapons::game::F_DROP != 0,
        OPT_CLEAR_INVENTORY => flags & crate::weapons::game::F_CLEAR != 0,
        OPT_ENDLESS_AMMO => flags & crate::weapons::game::F_INFINITE != 0,
        OPT_NO_RELOAD => flags & crate::weapons::game::F_NORELOAD != 0,
        OPT_EXPLOSIVE_ROUNDS | OPT_INCENDIARY_ROUNDS => flags & crate::weapons::game::F_ROUNDS != 0,
        OPT_ONE_SHOT_TAKEDOWN => flags & crate::weapons::game::F_DAMAGE != 0,
        OPT_WARP_SHOT => flags & crate::weapons::game::F_WARP != 0,
        OPT_WEAPONS_ANYWHERE => flags & crate::weapons::game::F_ANYWHERE != 0,
        _ => false,
    }
}
const OPT_ONE_SHOT_TAKEDOWN: usize = OPT_ONE_SHOT;

pub fn weapon_available(weapon: usize, live: bool) -> bool {
    if weapon >= WEAPONS.len() {
        return false;
    }
    if !live {
        return true;
    }
    crate::weapons::game::weapon_valid(weapon)
}
fn category_weapons_live(cat: usize, live: bool) -> Vec<usize> {
    let c = CATEGORIES[cat].id;
    data::weapons_in(c)
        .into_iter()
        .filter(|&w| weapon_available(w, live))
        .collect()
}
pub fn visible_categories(m: &Menu) -> Vec<usize> {
    (0..CATEGORIES.len())
        .filter(|&c| !category_weapons_live(c, m.live).is_empty())
        .collect()
}
fn category_rows(m: &Menu) -> usize {
    let len = visible_categories(m).len();
    if len == 0 { 0 } else { len }
}
pub fn category_weapons(m: &Menu, page: usize) -> Vec<usize> {
    local_of_global(page)
        .and_then(category_of_local)
        .map(|c| category_weapons_live(c, m.live))
        .unwrap_or_default()
}
fn held(m: &Menu) -> View {
    if m.live || m.tabs.weapons.held.hash != 0 {
        return m.tabs.weapons.held;
    }
    let mut v = View { hash: 0x5875B5DC, bits: 1 };
    for (p, &i) in v.choices().iter().enumerate() {
        let c = &data::COMPONENTS[i];
        if data::stock_part(v.hash, c.slot) == c.hash {
            v.bits |= 1 << p;
        }
    }
    v
}

static LAST_PREVIEW_LOG: std::sync::Mutex<Option<(u32, u64, Option<usize>)>> =
    std::sync::Mutex::new(None);

fn focused_attachment(m: &Menu, local: usize, v: View) -> Option<(usize, u32)> {
    if local == LOCAL_ATTACHMENTS {
        attachment_rows(v).get(m.row).map(|r| (r.group, r.slot))
    } else if let Some(g) = group_of_local(local) {
        let slot = group_positions(v, g)
            .get(m.row)
            .map_or(0, |&p| data::COMPONENTS[v.choices()[p]].slot);
        Some((g, slot))
    } else {
        None
    }
}

fn active_finish_label(m: &Menu) -> Option<&'static str> {
    let idx = if m.live {
        m.tabs.weapons.finish
    } else {
        m.tabs.weapons.finish.or_else(|| {
            let v = m.tabs.weapons.values[OPT_FINISH].round() as usize;
            (v > 0).then_some(v)
        })
    };
    idx.filter(|&i| i > 0)
        .and_then(|i| FINISH_NAMES.get(i).copied())
}
fn count_local(m: &Menu, page: usize) -> usize {
    match page {
        LOCAL_WEAPONS => WEAPONS_ROWS,
        LOCAL_ARMORY => category_rows(m) + 2,
        LOCAL_LOADOUT => 7,
        LOCAL_ATTACHMENTS => present_groups(held(m)).len().max(1),
        LOCAL_GORE => GORE_ROW_COUNT,
        bench::PICK..=bench::DELETE => bench::count(m, page),
        _ if group_of_local(page).is_some() => {
            group_positions(held(m), page - LOCAL_ATTACH_GROUP_BASE).len().max(1)
        }
        _ if is_local_category(page) => category_weapons(m, global_of_local(page)).len().max(1),
        _ => 0,
    }
}
pub fn count(m: &Menu) -> usize {
    local_of_global(m.page)
        .map(|p| count_local(m, p))
        .unwrap_or(0)
}
fn index_local(page: usize, row: usize, m: &Menu) -> usize {
    match page {
        LOCAL_ARMORY => match row {
            0 => OPT_BASE + OPT_FULLY_KITTED,
            1 => OPT_BASE + OPT_AUTO_SUPPRESSOR,
            _ => PLACEHOLDER_INDEX,
        },
        LOCAL_WEAPONS => weapons_main_row(row),
        bench::PICK..=bench::DELETE => bench::row_id(page, row),
        LOCAL_GORE => {
            if row < GORE_ROW_COUNT {
                GORE_BASE + row
            } else {
                PLACEHOLDER_INDEX
            }
        }
        // Group parts are contextual: core resolves their favourites by page and label.
        _ if group_of_local(page).is_some() => {
            group_positions(held(m), page - LOCAL_ATTACH_GROUP_BASE)
                .get(row)
                .map_or(PLACEHOLDER_INDEX, |&p| row_total() + held(m).choices()[p])
        }
        LOCAL_LOADOUT if row == 3 => PLACEHOLDER_INDEX,
        LOCAL_LOADOUT => OPT_BASE + OPT_KIT_OUT + row.min(6) - usize::from(row > 3),
        _ if is_local_category(page) => {
            let rows = category_weapons(m, global_of_local(page));
            if rows.is_empty() {
                PLACEHOLDER_INDEX
            } else {
                WEAPON_BASE + rows[row.min(rows.len() - 1)]
            }
        }
        _ => PLACEHOLDER_INDEX,
    }
}
fn subpage_local(m: &Menu, page: usize, row: usize) -> Option<usize> {
    match page {
        LOCAL_LOADOUT if row == 3 => Some(LOCAL_ATTACHMENTS),
        // Equipment order: Modify & Store, Loadout/Equipment, Weapon Presets, Armory.
        LOCAL_WEAPONS => match row {
            0 => Some(bench::PICK),
            1 => Some(LOCAL_LOADOUT),
            2 => Some(bench::SAVED),
            3 => Some(LOCAL_ARMORY),
            WEAPONS_GORE_ROW => Some(LOCAL_GORE),
            _ => None,
        },
        LOCAL_ARMORY => row.checked_sub(2).and_then(|i| {
            let cats = visible_categories(m);
            cats.get(i).map(|&c| LOCAL_CATEGORY_BASE + c)
        }),
        LOCAL_ATTACHMENTS => present_groups(held(m)).get(row).map(|&g| LOCAL_ATTACH_GROUP_BASE + g),
        _ => None,
    }
}
pub fn subpage_target(m: &Menu, page: usize, row: usize) -> Option<usize> {
    let local = local_of_global(page)?;
    subpage_local(m, local, row).map(global_of_local)
}
fn entries_local(m: &Menu, page: usize) -> Vec<Entry> {
    match page {
        LOCAL_WEAPONS => WEAPONS_LAYOUT.to_vec(),
        bench::PICK..=bench::DELETE => (0..bench::count(m, page)).map(Entry::Row).collect(),
        LOCAL_ARMORY => {
            // Standalone equipping options stay at the very top; categories follow.
            (0..count_local(m, page)).map(Entry::Row).collect()
        }
        LOCAL_GORE => (0..GORE_ROW_COUNT).map(Entry::Row).collect(),
        _ if page == LOCAL_ATTACHMENTS || group_of_local(page).is_some() => {
            (0..count_local(m, page)).map(Entry::Row).collect()
        }
        LOCAL_LOADOUT => vec![
            Entry::Header("Weapon in Hand"),
            Entry::Row(0),
            Entry::Row(1),
            Entry::Row(2),
            Entry::Row(3),
            Entry::Row(4),
            Entry::Header("Inventory"),
            Entry::Row(5),
            Entry::Row(6),
        ],
        _ if is_local_category(page) => {
            let n = count_local(m, page);
            (0..n).map(Entry::Row).collect()
        }
        _ => Vec::new(),
    }
}

// --- Values, labels, row traits ---
fn gore_row_of(i: usize) -> Option<usize> {
    (GORE_BASE..GORE_BASE + GORE_ROW_COUNT).contains(&i).then(|| i - GORE_BASE)
}
fn is_gore_row(i: usize) -> bool {
    gore_row_of(i).is_some()
}
fn gore_value(cfg: &crate::gore::Config, row: usize) -> u8 {
    match row {
        GORE_MASTER => u8::from(cfg.enabled),
        GORE_EXPLOSIONS => u8::from(cfg.explosions),
        GORE_VEHICLES => u8::from(cfg.vehicles),
        GORE_GUNSHOTS => u8::from(cfg.gunshots),
        GORE_GUNSHOT_CHANCE => cfg.gunshot_chance_pct,
        GORE_FULL_LIMBS => u8::from(cfg.full_limbs),
        GORE_POST_MORTEM => u8::from(cfg.post_mortem),
        GORE_THRESHOLD => cfg.threshold_pct,
        GORE_SURVIVE => cfg.survive_hand_foot_pct,
        GORE_PROTECT => u8::from(cfg.protect_story),
        GORE_BLOOD => u8::from(cfg.blood_pools),
        GORE_KILLCAM => cfg.kill_cam as u8,
        GORE_SLOWMO => cfg.slowmo_pct,
        GORE_COOLDOWN => cfg.cooldown_secs,
        _ => 0,
    }
}
fn gore_step(value: u8, min: u8, max: u8, step: u8, up: bool) -> u8 {
    if up {
        value.saturating_add(step).min(max)
    } else {
        value.saturating_sub(step).max(min)
    }
}
fn gore_view(m: &Menu, row: usize) -> RowView {
    let cfg = &m.tabs.weapons.gore;
    let widget = match GORE_KINDS[row] {
        GoreKind::Switch => Widget::Switch { on: gore_value(cfg, row) != 0 },
        GoreKind::Choice => {
            let idx = (gore_value(cfg, row) as usize).min(crate::gore::KillCam::LABELS.len() - 1);
            Widget::Choice { text: crate::gore::KillCam::LABELS[idx].to_string() }
        }
        GoreKind::Slider => {
            let (value, min, max, unit) = match row {
                GORE_GUNSHOT_CHANCE => (
                    cfg.gunshot_chance_pct,
                    crate::gore::GUNSHOT_CHANCE_MIN,
                    crate::gore::GUNSHOT_CHANCE_MAX,
                    "%",
                ),
                GORE_THRESHOLD => (
                    cfg.threshold_pct,
                    crate::gore::THRESHOLD_MIN,
                    crate::gore::THRESHOLD_MAX,
                    "%",
                ),
                GORE_SURVIVE => (
                    cfg.survive_hand_foot_pct,
                    crate::gore::SURVIVE_MIN,
                    crate::gore::SURVIVE_MAX,
                    "%",
                ),
                GORE_SLOWMO => (
                    cfg.slowmo_pct,
                    crate::gore::SLOWMO_MIN,
                    crate::gore::SLOWMO_MAX,
                    "%",
                ),
                _ => (
                    cfg.cooldown_secs,
                    crate::gore::COOLDOWN_MIN,
                    crate::gore::COOLDOWN_MAX,
                    " s",
                ),
            };
            let fraction = if max > min {
                f32::from(value - min) / f32::from(max - min)
            } else {
                0.0
            };
            Widget::Slider {
                fraction: fraction.clamp(0.0, 1.0),
                text: format!("{value}{unit}"),
                show_handle: true,
            }
        }
    };
    RowView::new(GORE_LABELS[row], widget, true)
}
pub fn row_key(i: usize) -> Option<&'static str> {
    if let Some(row) = gore_row_of(i) {
        GORE_KEYS.get(row).copied()
    } else if (OPT_BASE..WEAPON_BASE).contains(&i) {
        OPT_KEYS.get(i - OPT_BASE).copied()
    } else if i >= WEAPON_BASE && i != PLACEHOLDER_INDEX {
        WEAPONS.get(i - WEAPON_BASE).map(|w| w.key)
    } else {
        None
    }
}
pub fn row_total() -> usize {
    WEAPON_BASE + WEAPONS.len()
}
pub fn row_label(i: usize) -> &'static str {
    if let Some(row) = gore_row_of(i) {
        GORE_LABELS[row]
    } else if (OPT_BASE..WEAPON_BASE).contains(&i) {
        OPT_LABELS[i - OPT_BASE]
    } else if i >= WEAPON_BASE && i != PLACEHOLDER_INDEX {
        WEAPONS.get(i - WEAPON_BASE).map(|w| w.name).unwrap_or("Unknown")
    } else {
        "No weapons confirmed"
    }
}
pub fn is_weapon_row(i: usize) -> bool {
    i >= WEAPON_BASE && i != PLACEHOLDER_INDEX && i - WEAPON_BASE < WEAPONS.len()
}
pub fn is_switch(i: usize) -> bool {
    if (OPT_BASE..WEAPON_BASE).contains(&i) {
        OPT_KINDS[i - OPT_BASE] == OptKind::Switch
    } else {
        false
    }
}
pub fn is_action(i: usize) -> bool {
    if (OPT_BASE..WEAPON_BASE).contains(&i) {
        OPT_KINDS[i - OPT_BASE] == OptKind::Action
    } else {
        is_weapon_row(i)
    }
}
pub fn is_choice(i: usize) -> bool {
    if (OPT_BASE..WEAPON_BASE).contains(&i) {
        OPT_KINDS[i - OPT_BASE] == OptKind::Choice
    } else {
        false
    }
}
pub fn choice_label(i: usize, v: f64) -> &'static str {
    if i == OPT_BASE + OPT_FINISH {
        if v < 0.0 { return "Custom"; }
        let idx = v.round().clamp(0.0, 7.0) as usize;
        FINISH_NAMES.get(idx).copied().unwrap_or("Standard")
    } else {
        ""
    }
}
pub fn value_at(m: &Menu, i: usize) -> Option<f64> {
    if let Some(row) = gore_row_of(i) {
        return Some(gore_value(&m.tabs.weapons.gore, row) as f64);
    }
    if (OPT_BASE..WEAPON_BASE).contains(&i) {
        let opt = i - OPT_BASE;
        if opt_available(opt, m.live) {
            if m.live && opt == OPT_FINISH {
                return Some(m.tabs.weapons.finish.map_or(-1.0, |v| v as f64));
            }
            Some(m.tabs.weapons.values[opt])
        } else {
            None
        }
    } else if i >= WEAPON_BASE && i != PLACEHOLDER_INDEX {
        let w = i - WEAPON_BASE;
        if weapon_available(w, m.live) {
            Some(0.0)
        } else {
            None
        }
    } else {
        None
    }
}
pub fn home_status(m: &Menu) -> bool {
    let s = &m.tabs.weapons;
    [
        OPT_ENDLESS_AMMO,
        OPT_NO_RELOAD,
        OPT_EXPLOSIVE_ROUNDS,
        OPT_INCENDIARY_ROUNDS,
        OPT_ONE_SHOT,
        OPT_WARP_SHOT,
        OPT_WEAPONS_ANYWHERE,
    ]
    .into_iter()
    .any(|o| s.values[o] != 0.0)
}
pub fn page_status(m: &Menu, page: usize) -> bool {
    if page == WEAPONS_PAGE {
        home_status(m)
    } else {
        false
    }
}

// --- Persistence ([Weapons] in ModMenu.ini) ---
fn encode_opt(opt: usize, v: f64) -> String {
    match OPT_KINDS[opt] {
        OptKind::Switch => if v != 0.0 { "true" } else { "false" }.into(),
        OptKind::Choice => (v.round() as i64).to_string(),
        OptKind::Action => String::new(),
    }
}
pub fn patch_ini(state: &State, s: &mut String) {
    // Remove retired keys on the next save, preserving unrelated sections.
    let mut weapons = false;
    *s = s.split_inclusive('\n').filter(|line| {
        let t = line.trim();
        if t.starts_with('[') {
            weapons = t.eq_ignore_ascii_case("[Weapons]");
        }
        let retired = weapons
            && t.split_once('=').is_some_and(|(k, _)| {
                let k = k.trim();
                k.eq_ignore_ascii_case("MaxAmmo") || k.eq_ignore_ascii_case("DamageBoost")
            });
        !retired
    }).collect();
    for opt in 0..OPT_COUNT {
        if is_persisted(opt) && state.dirty & (1u32 << opt) != 0 {
            let value = encode_opt(opt, state.values[opt]);
            crate::ini::patch(s, "Weapons", OPT_KEYS[opt], &value);
        }
    }
}
fn parse_value(opt: usize, raw: &str, state: &mut State) {
    let t = raw.trim();
    match OPT_KINDS[opt] {
        OptKind::Switch => match t.to_ascii_lowercase().as_str() {
            "true" | "on" | "1" => state.values[opt] = 1.0,
            "false" | "off" | "0" => state.values[opt] = 0.0,
            _ => {}
        },
        OptKind::Choice => {
            if let Ok(v) = t.parse::<i64>() {
                let max = if opt == OPT_FINISH {
                    FINISH_NAMES.len() as i64 - 1
                } else {
                    0
                };
                state.values[opt] = v.clamp(0, max) as f64;
            }
        }
        OptKind::Action => {}
    }
}
pub fn load(m: &mut Menu, path: &Path) {
    let mut state = State::default();
    for opt in 0..OPT_COUNT {
        if !is_persisted(opt) {
            continue;
        }
        if let Ok(Some(raw)) = crate::ini::read_key(path, "Weapons", OPT_KEYS[opt]) {
            parse_value(opt, &raw, &mut state);
        }
    }
    state.gore = crate::gore::load_ini(path);
    state.gore_dirty = false;
    state.dirty = 0;
    state.ui_dirty = crate::ini::read_key(path, "Weapons", "MaxAmmo")
        .ok()
        .flatten()
        .is_some()
        || crate::ini::read_key(path, "Weapons", "DamageBoost")
            .ok()
            .flatten()
            .is_some();
    m.tabs.weapons = state;
    sync(&m.tabs.weapons);
}
pub fn refresh(m: &mut Menu) {
    if !m.live {
        return;
    }
    (m.tabs.weapons.held, m.tabs.weapons.finish) = attachments::readback();
    bench::refresh(m);
    if let Some(local) = local_of_global(m.page).filter(|&p| p == LOCAL_ATTACHMENTS || group_of_local(p).is_some()) {
        m.row = m.row.min(count_local(m, local) - 1);
        m.top = m.top.min(m.row);
    }
    let rev = crate::weapons::game::flags().wrapping_shl(16) ^ crate::weapons::game::table_rev();
    if m.tabs.weapons.rev != rev {
        m.tabs.weapons.rev = rev;
    }
}
pub fn sync(state: &State) {
    attachments::fully(state.values[OPT_FULLY_KITTED] != 0.0);
    crate::weapons::game::set_endless(state.values[OPT_ENDLESS_AMMO] != 0.0);
    crate::weapons::game::set_no_reload(state.values[OPT_NO_RELOAD] != 0.0);
    crate::weapons::game::set_explosive(state.values[OPT_EXPLOSIVE_ROUNDS] != 0.0);
    crate::weapons::game::set_incendiary(state.values[OPT_INCENDIARY_ROUNDS] != 0.0);
    crate::weapons::game::set_warp(state.values[OPT_WARP_SHOT] != 0.0);
    crate::weapons::game::set_one_shot(state.values[OPT_ONE_SHOT] != 0.0);
    crate::weapons::game::set_anywhere(state.values[OPT_WEAPONS_ANYWHERE] != 0.0);
    attachments::auto_suppressor(state.values[OPT_AUTO_SUPPRESSOR] != 0.0);
    crate::gore::set_config(state.gore);
}

// --- Navigation and interaction ---
pub fn rotate_category(m: &mut Menu, right: bool) {
    let Some(cur) = local_of_global(m.page).and_then(category_of_local) else {
        return;
    };
    let mut pool = visible_categories(m);
    if pool.is_empty() {
        pool = (0..CATEGORIES.len()).collect();
    }
    let pos = pool.iter().position(|&c| c == cur).unwrap_or(0);
    let n = pool.len();
    let next = if right { (pos + 1) % n } else { (pos + n - 1) % n };
    m.page = global_of_local(LOCAL_CATEGORY_BASE + pool[next]);
    m.row = 0;
    m.top = 0;
}
fn gore_interact_row(m: &mut Menu, row: usize, key: u32) {
    if row >= GORE_ROW_COUNT {
        return;
    }
    let old = m.tabs.weapons.gore;
    {
        let cfg = &mut m.tabs.weapons.gore;
        match GORE_KINDS[row] {
            GoreKind::Switch => {
                let cur = gore_value(cfg, row) != 0;
                let next = match key {
                    ENTER => !cur,
                    RIGHT => true,
                    LEFT => false,
                    _ => return,
                };
                match row {
                    GORE_MASTER => cfg.enabled = next,
                    GORE_EXPLOSIONS => cfg.explosions = next,
                    GORE_VEHICLES => cfg.vehicles = next,
                    GORE_GUNSHOTS => cfg.gunshots = next,
                    GORE_FULL_LIMBS => cfg.full_limbs = next,
                    GORE_POST_MORTEM => cfg.post_mortem = next,
                    GORE_PROTECT => cfg.protect_story = next,
                    GORE_BLOOD => cfg.blood_pools = next,
                    _ => return,
                }
            }
            GoreKind::Choice => {
                if !matches!(key, LEFT | RIGHT | ENTER) {
                    return;
                }
                let n = crate::gore::KillCam::LABELS.len();
                let cur = (cfg.kill_cam as usize).min(n - 1);
                let next = if key == LEFT { (cur + n - 1) % n } else { (cur + 1) % n };
                cfg.kill_cam = match next {
                    0 => crate::gore::KillCam::Off,
                    1 => crate::gore::KillCam::SlowMotion,
                    _ => crate::gore::KillCam::Cinematic,
                };
            }
            GoreKind::Slider => {
                if !matches!(key, LEFT | RIGHT) {
                    return;
                }
                let up = key == RIGHT;
                match row {
                    GORE_GUNSHOT_CHANCE => {
                        cfg.gunshot_chance_pct = gore_step(
                            cfg.gunshot_chance_pct,
                            crate::gore::GUNSHOT_CHANCE_MIN,
                            crate::gore::GUNSHOT_CHANCE_MAX,
                            crate::gore::GUNSHOT_CHANCE_STEP,
                            up,
                        );
                    }
                    GORE_THRESHOLD => {
                        cfg.threshold_pct = gore_step(
                            cfg.threshold_pct,
                            crate::gore::THRESHOLD_MIN,
                            crate::gore::THRESHOLD_MAX,
                            crate::gore::THRESHOLD_STEP,
                            up,
                        );
                    }
                    GORE_SURVIVE => {
                        cfg.survive_hand_foot_pct = gore_step(
                            cfg.survive_hand_foot_pct,
                            crate::gore::SURVIVE_MIN,
                            crate::gore::SURVIVE_MAX,
                            crate::gore::SURVIVE_STEP,
                            up,
                        );
                    }
                    GORE_SLOWMO => {
                        cfg.slowmo_pct = gore_step(
                            cfg.slowmo_pct,
                            crate::gore::SLOWMO_MIN,
                            crate::gore::SLOWMO_MAX,
                            crate::gore::SLOWMO_STEP,
                            up,
                        );
                    }
                    GORE_COOLDOWN => {
                        cfg.cooldown_secs = gore_step(
                            cfg.cooldown_secs,
                            crate::gore::COOLDOWN_MIN,
                            crate::gore::COOLDOWN_MAX,
                            crate::gore::COOLDOWN_STEP,
                            up,
                        );
                    }
                    _ => return,
                }
            }
        }
    }
    if m.tabs.weapons.gore != old {
        m.tabs.weapons.gore_dirty = true;
        sync(&m.tabs.weapons);
    }
}

pub fn interact(m: &mut Menu, i: usize, k: u32) {
    use crate::keys::ENTER;
    if i == PLACEHOLDER_INDEX {
        return;
    }
    if let Some(row) = gore_row_of(i) {
        gore_interact_row(m, row, k);
        return;
    }
    if i >= WEAPON_BASE {
        let w = i - WEAPON_BASE;
        if w >= WEAPONS.len() || !weapon_available(w, m.live) {
            return;
        }
        if k == ENTER {
            crate::weapons::game::request_equip(WEAPONS[w].hash);
        }
        return;
    }
    if !(OPT_BASE..WEAPON_BASE).contains(&i) {
        return;
    }
    let opt = i - OPT_BASE;
    if !opt_available(opt, m.live) {
        return;
    }
    match OPT_KINDS[opt] {
        OptKind::Switch => {
            let v = m.tabs.weapons.values[opt];
            let next = match k {
                ENTER => if v != 0.0 { 0.0 } else { 1.0 },
                RIGHT => 1.0,
                LEFT => 0.0,
                _ => return,
            };
            if next != v {
                m.tabs.weapons.set(opt, next);
                if is_persisted(opt) {
                    m.tabs.weapons.ui_dirty = true;
                }
                sync(&m.tabs.weapons);
            }
        }
        OptKind::Action => {
            if k != ENTER {
                return;
            }
            match opt {
                OPT_KIT_OUT => attachments::request(held(m).hash, Attach::Kit),
                OPT_STRIP_ATTACHMENTS => attachments::request(held(m).hash, Attach::Strip),
                OPT_REFILL_AMMO => crate::weapons::game::request_refill(),
                OPT_DROP_WEAPON => crate::weapons::game::request_drop(),
                OPT_CLEAR_INVENTORY => crate::weapons::game::request_clear(),
                _ => {}
            }
        }
        OptKind::Choice => {
            if opt != OPT_FINISH {
                return;
            }
            let n = FINISH_NAMES.len();
            let current = if m.live {
                m.tabs.weapons.finish
            } else {
                Some(m.tabs.weapons.values[opt] as usize)
            };
            let next = match k {
                RIGHT => current.map_or(0, |i| (i + 1) % n),
                LEFT => current.map_or(n - 1, |i| (i + n - 1) % n),
                ENTER => match current { Some(i) => i, None => return },
                _ => return,
            };
            if m.live {
                // Keep the selected Finish as the persisted [Weapons] value too.
                if m.tabs.weapons.values[opt] != next as f64 {
                    m.tabs.weapons.set(opt, next as f64);
                    m.tabs.weapons.ui_dirty = true;
                }
                attachments::request(held(m).hash, Attach::Finish(next));
            } else {
                m.tabs.weapons.set(opt, next as f64);
                m.tabs.weapons.ui_dirty = true;
            }
        }
    }
}
fn view_for(m: &Menu, i: usize) -> RowView {
    let label = row_label(i);
    if m.live && (i == OPT_BASE + OPT_KIT_OUT || i == OPT_BASE + OPT_STRIP_ATTACHMENTS)
        && held(m).choices().is_empty()
    {
        let hint = if held(m).hash == 0 { "Hold the weapon" } else { "No attachments" };
        return RowView::new(format!("{label} - {hint}"), Widget::Plain, false);
    }
    let value = value_at(m, i);
    let available = value.is_some();
    let v = value.unwrap_or(0.0);
    let widget = if i >= WEAPON_BASE {
        Widget::Action { verb: "Equip" }
    } else if i >= OPT_BASE {
        match OPT_KINDS[i - OPT_BASE] {
            OptKind::Switch => Widget::Switch { on: v != 0.0 },
            OptKind::Action => Widget::Action { verb: "Apply" },
            OptKind::Choice => Widget::Choice {
                text: choice_label(i, v).to_string(),
            },
        }
    } else {
        Widget::Switch { on: false }
    };
    RowView::new(label, widget, available)
}

/// True while the workbench inline name/preset input is open (sound cue helper).
pub(crate) fn bench_input_active(m: &Menu) -> bool {
    m.tabs.weapons.bench.input.is_some()
}

pub static TAB: WeaponsTab = WeaponsTab;
pub struct WeaponsTab;

impl Tab for WeaponsTab {
    fn id(&self) -> &'static str {
        "weapons"
    }
    fn pages(&self) -> &'static [PageDef] {
        PAGES
    }
    fn page_key_name(&self, local: usize) -> &'static str {
        if local >= bench::PICK { bench::TOKENS[local - bench::PICK] } else { PAGES[local].name }
    }
    fn on_open(&self, m: &mut Menu) { bench::on_open(m); }
    fn typing(&self, m: &Menu) -> bool { m.tabs.weapons.bench.input.is_some() }
    fn type_key(&self, m: &mut Menu, key: u32) -> bool { bench::type_key(m, key) }
    fn subtitle<'a>(&self, m: &'a Menu, row: usize) -> Option<&'a str> { bench::subtitle(m, row) }
    fn navigate(&self, m: &mut Menu, page: usize, key: u32) -> bool {
        bench::navigate_design(m, page, key)
    }
    fn on_back(&self, m: &mut Menu) {
        m.tabs.weapons.bench.design = false;
        m.tabs.weapons.bench.components_row = 0;
    }
    fn favoritable(&self, _m: &Menu, page: usize, _row: usize) -> bool { page < bench::PICK }
    fn home(&self) -> Option<HomeEntry> {
        Some(HomeEntry {
            label: "Weapons",
            target_page: LOCAL_WEAPONS,
            style: HomeStyle::Normal,
            favoritable: true,
        })
    }
    fn home_status(&self, m: &Menu) -> Option<bool> {
        Some(home_status(m))
    }
    fn count(&self, m: &Menu, page: usize) -> usize {
        count_local(m, page)
    }
    fn entries(&self, m: &Menu, page: usize) -> Vec<Entry> {
        entries_local(m, page)
    }
    fn row_view(&self, m: &Menu, page: usize, row: usize) -> RowView {
        if page >= bench::PICK { return bench::view(m, page, row); }
        if page == LOCAL_GORE {
            return gore_view(m, row.min(GORE_ROW_COUNT - 1));
        }
        if let Some(g) = group_of_local(page) {
            let v = held(m);
            if let Some(&p) = group_positions(v, g).get(row) {
                let on = v.bits & (1 << p) != 0;
                return RowView::new(data::COMPONENTS[v.choices()[p]].name, Widget::Switch { on }, true);
            }
        }
        if page == LOCAL_ATTACHMENTS {
            let v = held(m);
            if let Some(r) = attachment_rows(v).get(row) {
                let text = attachments::part_name(v.fitted(r.group, r.slot)).into();
                return RowView::new(r.label(), Widget::Choice { text }, true);
            }
        }
        if page == LOCAL_ATTACHMENTS || group_of_local(page).is_some()
        {
            let hint = if held(m).hash == 0 { "Hold the weapon" } else { "No attachments" };
            return RowView::new(hint, Widget::EmptyHint, false);
        }
        if let Some(target) = subpage_local(m, page, row) {
            return RowView::new(
                local_page_name(target).unwrap_or(""),
                Widget::Link,
                true,
            );
        }
        let i = index_local(page, row, m);
        if i == PLACEHOLDER_INDEX {
            return RowView::new(row_label(i), Widget::EmptyHint, false);
        }
        view_for(m, i)
    }
    fn row_view_by_id(&self, m: &Menu, row_id: usize) -> Option<RowView> {
        if let Some((page,row)) = bench::decode(row_id) { return Some(bench::view(m,page,row)); }
        if let Some(row) = gore_row_of(row_id) {
            return Some(gore_view(m, row));
        }
        self.owns_row(row_id).then(|| view_for(m, row_id))
    }
    fn preview_card(&self, m: &Menu) -> Option<PreviewCard> {
        let i = current_row_index(m)?;
        if !is_weapon_row(i) {
            return None;
        }
        let w = i - WEAPON_BASE;
        let weapon = WEAPONS.get(w)?;
        if !weapon_available(w, m.live) {
            return None;
        }
        let image_key = crate::weapons::thumbs::prepare_override(weapon.hash, weapon.key)
            .then_some(weapon.hash as u64);
        let subtitle = CATEGORIES
            .iter()
            .find(|c| c.id == weapon.category)
            .map_or("Weapons", |c| c.name);
        Some(PreviewCard {
            image_key,
            model_name: weapon.key,
            title: weapon.name,
            subtitle,
            action: "EQUIP",
        })
    }
    fn build_preview(&self, m: &Menu) -> Option<BuildPreview> {
        let local = local_of_global(m.page)?;
        if local >= bench::PICK { return bench::preview(m, local); }
        if local != LOCAL_ATTACHMENTS && group_of_local(local).is_none() {
            return None;
        }
        let v = held(m);
        if v.hash == 0 || v.choices().is_empty() {
            return None;
        }
        let weapon = WEAPONS.iter().find(|w| w.hash == v.hash)?;
        let category = CATEGORIES
            .iter()
            .find(|c| c.id == weapon.category)
            .map_or("Weapons", |c| c.name);
        let image_key = crate::weapons::thumbs::prepare_override(weapon.hash, weapon.key)
            .then_some(weapon.hash as u64);
        let focused = focused_attachment(m, local, v);
        let finish_label = active_finish_label(m);
        let (panel, custom_count) = crate::weapons::preview::compose(
            weapon,
            category,
            v,
            focused,
            finish_label,
            image_key,
            crate::weapons::thumbs::prepare_attach_icon,
        );
        if m.live {
            let key = (v.hash, v.bits, m.tabs.weapons.finish);
            let mut last = LAST_PREVIEW_LOG.lock().unwrap_or_else(|e| e.into_inner());
            if *last != Some(key) {
                *last = Some(key);
                crate::log(format!(
                    "weapons: action=attach_preview weapon=0x{:08X} fitted={} icons={} thumb={}",
                    v.hash,
                    custom_count,
                    if crate::weapons::thumbs::attach_icons_loaded() { "pak" } else { "fallback" },
                    if image_key.is_some() { "yes" } else { "no" },
                ));
            }
        }
        Some(panel)
    }
    fn on_overlay_closed(&self) {
        *LAST_PREVIEW_LOG.lock().unwrap_or_else(|e| e.into_inner()) = None;
        crate::weapons::preview3d::ui_session_end();
    }
    fn after_key(&self, m: &Menu, key: u32, _closed: bool) {
        if workbench_page(m.page) && key == 82 {
            crate::weapons::preview3d::request_reset();
        }
    }
    fn index(&self, m: &Menu, page: usize, row: usize) -> usize {
        index_local(page, row, m)
    }
    fn fav_target(&self, m: &Menu, page: usize, row: usize) -> Option<Fav> {
        if group_of_local(page).is_some() { return None; }
        if let Some(target) = subpage_local(m, page, row) {
            Some(Fav::Page(global_of_local(target)))
        } else {
            let i = index_local(page, row, m);
            (i != PLACEHOLDER_INDEX).then_some(Fav::Row(i))
        }
    }
    fn owns_row(&self, row_id: usize) -> bool {
        bench::decode(row_id).is_some() || (OPT_BASE..row_total()).contains(&row_id)
            || (GORE_BASE..GORE_BASE + GORE_ROW_COUNT).contains(&row_id)
    }
    fn value_at(&self, m: &Menu, row_id: usize) -> Option<f64> {
        value_at(m, row_id)
    }
    fn row_label(&self, row_id: usize) -> Option<&'static str> {
        if let Some((page,_)) = bench::decode(row_id) { return Some(PAGES[page].name); }
        if (OPT_BASE..row_total()).contains(&row_id)
            || (GORE_BASE..GORE_BASE + GORE_ROW_COUNT).contains(&row_id)
            || row_id == PLACEHOLDER_INDEX
        {
            Some(row_label(row_id))
        } else {
            None
        }
    }
    fn is_action(&self, m: &Menu, row_id: usize) -> bool {
        if let Some((page,row)) = bench::decode(row_id) {
            return matches!(bench::view(m,page,row).widget, Widget::Action{..});
        }
        is_action(row_id)
    }
    fn interact_row(&self, m: &mut Menu, row_id: usize, key: u32) {
        if let Some((page,row)) = bench::decode(row_id) {
            if m.page==global_of_local(page) && m.row==row { bench::press(m,page,key); }
            return;
        }
        if is_gore_row(row_id) {
            if let Some(row) = gore_row_of(row_id) {
                gore_interact_row(m, row, key);
            }
            return;
        }
        interact(m, row_id, key);
    }
    fn press(&self, m: &mut Menu, tab: usize, page: usize, k: u32) {
        if page >= bench::PICK { return bench::press(m, page, k); }
        if page == LOCAL_GORE {
            let row = m.row.min(GORE_ROW_COUNT - 1);
            gore_interact_row(m, row, k);
            return;
        }
        if let Some(g) = group_of_local(page) {
            let v = held(m);
            if let Some(&p) = group_positions(v, g).get(m.row) {
                let on = v.bits & (1 << p) != 0;
                if m.live && (k == ENTER || (k == LEFT && on) || (k == RIGHT && !on)) {
                    attachments::request(v.hash, Attach::Toggle(data::COMPONENTS[v.choices()[p]].hash));
                }
            }
            return;
        }
        if page == LOCAL_ATTACHMENTS && matches!(k, LEFT | RIGHT) {
            let v = held(m);
            if let Some(action) = attachment_rows(v).get(m.row).and_then(|r| r.cycle(v, k == RIGHT)) {
                if m.live {
                    attachments::request(v.hash, action);
                }
            }
            return;
        }
        if let Some(target) = subpage_local(m, page, m.row) {
            if k == ENTER {
                m.nav.push((m.page, m.row));
                m.page = crate::tabs::global_page(tab, target);
                m.row = 0;
                m.top = 0;
            }
            return;
        }
        if is_local_category(page) && matches!(k, LEFT | RIGHT) {
            if k == LEFT {
                rotate_category(m, false);
            } else if let Some(&w) = category_weapons(m,m.page).get(m.row) {
                bench::start(m,w);
            }
            return;
        }
        let i = index_local(page, m.row, m);
        if i != PLACEHOLDER_INDEX {
            interact(m, i, k);
        }
    }
    fn parent(&self, m: &Menu, page: usize) -> Parent {
        match page {
            LOCAL_WEAPONS => Parent::Home,
            bench::PICK..=bench::DELETE => bench::parent(page),
            LOCAL_ATTACHMENTS => Parent::Local { page: LOCAL_LOADOUT, row: 3 },
            LOCAL_GORE => Parent::Local {
                page: LOCAL_WEAPONS,
                row: WEAPONS_GORE_ROW,
            },
            _ if group_of_local(page).is_some() => Parent::Local {
                page: LOCAL_ATTACHMENTS,
                row: present_groups(held(m))
                    .iter()
                    .position(|&g| g == page - LOCAL_ATTACH_GROUP_BASE)
                    .unwrap_or(0),
            },
            LOCAL_ARMORY => Parent::Local {
                page: LOCAL_WEAPONS,
                row: 3,
            },
            LOCAL_LOADOUT => Parent::Local {
                page: LOCAL_WEAPONS,
                row: 1,
            },
            _ => {
                if let Some(c) = category_of_local(page) {
                    let row = visible_categories(m)
                        .iter()
                        .position(|&x| x == c)
                        .map_or(0, |i| i + 2);
                    Parent::Local {
                        page: LOCAL_ARMORY,
                        row,
                    }
                } else {
                    Parent::Home
                }
            }
        }
    }
    fn encode_page(&self, local: usize) -> Option<&'static str> {
        page_token(global_of_local(local))
    }
    fn decode_page(&self, token: &str) -> Option<DecodedFav> {
        decode_local_page_token(token).map(DecodedFav::Page)
    }
    fn encode_row(&self, row_id: usize) -> Option<String> {
        if !self.owns_row(row_id) {
            return None;
        }
        Some(format!("row:Weapons.{}", row_key(row_id)?))
    }
    fn decode_row(&self, owner: &str, key: &str) -> Option<usize> {
        if owner != "Weapons" {
            return None;
        }
        (OPT_BASE..row_total())
            .chain(GORE_BASE..GORE_BASE + GORE_ROW_COUNT)
            .find(|&i| row_key(i) == Some(key))
    }
    fn favorite_row_ids(&self) -> Vec<usize> {
        (OPT_BASE..row_total())
            .chain(GORE_BASE..GORE_BASE + GORE_ROW_COUNT)
            .collect()
    }
    fn refresh(&self, m: &mut Menu) {
        refresh(m);
    }
    fn changed(&self, before: &Menu, after: &Menu) -> bool {
        let a = &after.tabs.weapons;
        let b = &before.tabs.weapons;
        a.bench != b.bench
            || a.values != b.values
            || a.dirty != b.dirty
            || a.rev != b.rev
            || a.gore != b.gore
            || a.gore_dirty != b.gore_dirty
    }
    fn load_priority(&self) -> u8 {
        3
    }
    fn save_priority(&self) -> u8 {
        2
    }
    fn load(&self, m: &mut Menu, path: &Path) {
        load(m, path);
    }
    fn save(&self, m: &Menu, s: &mut String) {
        if m.tabs.weapons.ui_dirty {
            patch_ini(&m.tabs.weapons, s);
        }
        if m.tabs.weapons.gore_dirty {
            crate::gore::patch_ini(&m.tabs.weapons.gore, s);
        }
    }
    fn reset_defaults(&self, m: &mut Menu) {
        let d = State::default();
        m.tabs.weapons.bench.input = None;
        m.tabs.weapons.values = d.values;
        m.tabs.weapons.dirty = 0;
        m.tabs.weapons.ui_dirty = false;
        m.tabs.weapons.gore = d.gore;
        m.tabs.weapons.gore_dirty = false;
        sync(&m.tabs.weapons);
        attachments::reset_pending();
        crate::log(
            "ui: reset tab=weapons keys=Finish,EndlessAmmo,NoReload,ExplosiveRounds,IncendiaryRounds,OneShotTakedown,MeleeBoost,WarpShot,AutoSuppressor,WeaponsAnywhere,GoreEnabled,GoreExplosions,GoreVehicles,GoreGunshots,GoreGunshotChance,GoreFullLimbs,GorePostMortem,GoreDamageThreshold,GoreSurviveHandFoot,GoreProtectStory,GoreBloodPools,GoreKillCam,GoreKillCamSpeed,GoreKillCamCooldown values=default switches=off auto_suppressor=off finish=Standard gore=off pending_attachment_requests=cleared not_ready=none result=ok",
        );
    }
    fn dirty(&self, m: &Menu) -> bool {
        m.tabs.weapons.ui_dirty || m.tabs.weapons.gore_dirty
    }
    fn clear_dirty(&self, m: &mut Menu) {
        m.tabs.weapons.clear_dirty();
    }
    fn init_fiber(
        &self,
        vh: windows::Win32::Foundation::HMODULE,
        base: usize,
        image_size: usize,
    ) {
        unsafe {
            crate::weapons::game::init(vh, base, image_size);
            crate::gore::init(vh, base, image_size);
        }
    }
    fn tick(&self, base: usize) {
        unsafe {
            crate::weapons::game::tick(base);
        }
        crate::gore::tick(base);
    }
    fn needs_fiber(&self, m: &Menu) -> bool {
        m.tabs.weapons.gore.enabled
    }
    fn shots(&self) -> Vec<Shot> {
        let mut shots = vec![
            Shot {
                name: "weapons",
                setup: |m| {
                    m.page = WEAPONS_PAGE;
                    m.row = 0;
                },
            },
            Shot {
                name: "weapons-middle",
                setup: |m| {
                    m.page = WEAPONS_PAGE;
                    m.top = 2;
                    m.row = 9;
                },
            },
            Shot {
                name: "weapons-scrolled",
                setup: |m| {
                    m.page = WEAPONS_PAGE;
                    m.top = 4;
                    m.row = 11;
                },
            },
            Shot {
                name: "armory",
                setup: |m| {
                    m.page = ARMORY_PAGE;
                    m.top = 0;
                    m.row = 0;
                },
            },
            Shot {
                name: "handguns",
                setup: |m| {
                    m.page = CATEGORY_BASE;
                    m.row = 1;
                },
            },
            Shot {
                name: "weapons-no-image",
                setup: |m| {
                    m.page = CATEGORY_BASE;
                    m.row = 5; // Standard Pistol
                },
            },
            Shot {
                name: "weapons-thumb",
                setup: |m| {
                    m.page = CATEGORY_BASE + 2;
                    m.row = 4;
                },
            },
            Shot {
                name: "attachments",
                setup: |m| {
                    m.page = LAST_WEAPONS_PAGE;
                    m.row = 0;
                },
            },
            Shot {
                name: "attachments-group",
                setup: |m| {
                    m.page = WEAPONS_PAGE + LOCAL_ATTACH_GROUP_BASE + 2; // Optic
                    m.row = 1;
                },
            },
            Shot {
                name: "attachments-kitted",
                setup: |m| {
                    let duke = 0x298D_4E30u32;
                    let choices = View { hash: duke, bits: 0 }.choices();
                    let mut bits = 0u64;
                    let mut seen = std::collections::HashSet::new();
                    for (p, &idx) in choices.iter().enumerate() {
                        let c = &data::COMPONENTS[idx];
                        if c.hash != data::stock_part(duke, c.slot) && seen.insert(c.slot) {
                            bits |= 1u64 << p;
                        }
                    }
                    m.tabs.weapons.held = View { hash: duke, bits };
                    m.tabs.weapons.finish = Some(3); // Gold
                    m.page = LAST_WEAPONS_PAGE;
                    m.row = 2; // Optic
                },
            },
            Shot {
                name: "armory-auto-suppressor",
                setup: |m| {
                    m.page = ARMORY_PAGE;
                    m.top = 0;
                    m.row = 1;
                },
            },
            Shot {
                name: "loadout",
                setup: |m| {
                    m.page = LOADOUT_PAGE;
                    m.tabs.weapons.values[OPT_FINISH] = 2.0;
                    m.row = 5;
                },
            },
        ];
        shots.extend(bench::shots());
        shots
    }
}

/// Unused by core UI, kept for any external callers.
pub fn current_row_index(m: &Menu) -> Option<usize> {
    let local = local_of_global(m.page)?;
    let i = index_local(local, m.row, m);
    (i != PLACEHOLDER_INDEX).then_some(i)
}
pub fn current_row_is_action(m: &Menu) -> bool {
    current_row_index(m).is_some_and(|i| is_action(i) && value_at(m, i).is_some())
}

#[cfg(test)]
mod tests;
