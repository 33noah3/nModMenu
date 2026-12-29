use crate::{
    core::tab::*,
    keys::{ENTER, LEFT, RIGHT},
    menu::{Fav, Menu},
    tabs, vehicle_preview as preview,
    vehicle_tools::{self, Action, Toggle},
};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use vehicle_tools::garage::{self, Tool};
mod extras;
mod saved;
const NEW_PAGE: usize = LOCAL_CURRENT;
const NEW_ROW: usize = TOOL_BASE + OPT_COUNT;
pub(crate) const CLEAN_STOLEN_ROW: usize = NEW_ROW + Tool::Theft as usize;
const SAVE_ROW_ID: usize = NEW_ROW + Tool::Save as usize;
const SAVE_CONFIRM_TIMEOUT: Duration = Duration::from_secs(3);
const SAVE_CONFIRM_PROMPT: &str = "Press again to confirm (changes save)";
static SAVE_CONFIRM_CANCEL: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct SaveConfirm {
    armed_at: Option<Instant>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ConfirmStep {
    Armed,
    Confirmed,
    Cancelled,
}

impl SaveConfirm {
    pub fn is_armed(&self, now: Instant) -> bool {
        self.armed_at
            .is_some_and(|t| now.saturating_duration_since(t) < SAVE_CONFIRM_TIMEOUT)
    }

    pub fn cancel(&mut self) {
        self.armed_at = None;
    }

    pub fn expire_if_needed(&mut self, now: Instant) {
        if !self.is_armed(now) {
            self.armed_at = None;
        }
    }

    pub fn on_key(&mut self, key: u32, now: Instant) -> ConfirmStep {
        if key != ENTER {
            self.armed_at = None;
            return ConfirmStep::Cancelled;
        }
        if self.is_armed(now) {
            self.armed_at = None;
            ConfirmStep::Confirmed
        } else {
            self.armed_at = Some(now);
            ConfirmStep::Armed
        }
    }
}

fn is_save_focused(m: &Menu) -> bool {
    m.page != crate::menu::HOME_PAGE && m.index(m.row) == SAVE_ROW_ID
}

fn retired_garage_tool(t: Tool) -> bool {
    matches!(
        t,
        Tool::Claim
            | Tool::Inspect
            | Tool::Strip1
            | Tool::Strip2
            | Tool::Strip3
            | Tool::Strip4
            // Cycle Body Color (Paint) and Engine Power (Performance) are
            // retired from the UI; enum/ALL positions stay stable.
            | Tool::Rainbow
            | Tool::Power
    )
}

/// Workshop tool owned by a visible row id. Retired tools keep their enum and
/// ALL index (so every other row id stays stable) but are no longer shown,
/// searched, favorited or keybindable.
fn garage_tool(id: usize) -> Option<Tool> {
    garage::ALL
        .get(id.checked_sub(NEW_ROW)?)
        .copied()
        .filter(|t| !retired_garage_tool(*t))
}

fn ownership_save_row() -> usize {
    rows(LOCAL_OWNERSHIP)
        .position(|i| i == Gar(Tool::Save))
        .unwrap_or(0)
}
fn toggle_row(opt: usize) -> usize {
    rows(LOCAL_TOGGLES)
        .position(|i| i == Opt(opt))
        .unwrap_or(0)
}
/// Shown as the focused-row note on the Nitro switch.

// --- Local pages (namespaced to global ids by the registry) ---
const LOCAL_VEHICLES: usize = 0;
const LOCAL_CATEGORY_BASE: usize = 1;
const CATEGORY_COUNT: usize = 16;
const LOCAL_SPAWN: usize = LOCAL_CATEGORY_BASE + CATEGORY_COUNT;
const LOCAL_CURRENT: usize = LOCAL_SPAWN + 1;
const LOCAL_TOGGLES: usize = LOCAL_SPAWN + 2;
const LOCAL_WORKSHOP: usize = LOCAL_SPAWN + 3;
const LOCAL_PAINT: usize = LOCAL_SPAWN + 4;
const LOCAL_NEON: usize = LOCAL_SPAWN + 5;
const LOCAL_CUSTOMIZE: usize = LOCAL_SPAWN + 6;
const LOCAL_PERFORMANCE: usize = LOCAL_SPAWN + 7;
const LOCAL_OWNERSHIP: usize = LOCAL_SPAWN + 8;
const LOCAL_SAVED: usize = LOCAL_SPAWN + 9;
const LOCAL_SAVED_SAVE_AS: usize = LOCAL_SPAWN + 10;
const LOCAL_SAVED_RENAME: usize = LOCAL_SPAWN + 11;
const LOCAL_SAVED_DELETE: usize = LOCAL_SPAWN + 12;

/// One line of a table page. Row ids/tokens never depend on the page.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Item {
    Header(&'static str),
    Opt(usize),
    Gar(Tool),
    Link(usize),
}
use Item::*;
const MAIN: &[Item] = &[
    Header("Vehicle"),
    Opt(OPT_BRING_LAST),
    Link(LOCAL_SPAWN),
    Link(LOCAL_CURRENT),
    Link(LOCAL_TOGGLES),
    Link(LOCAL_WORKSHOP),
    Link(LOCAL_SAVED),
    Header("Last Vehicle"),
    Gar(Tool::Explode),
    Header("Garage"),
    Link(LOCAL_OWNERSHIP),
];
const CURRENT: &[Item] = &[
    Opt(OPT_REPAIR),
    Opt(OPT_FLIP),
    Opt(OPT_WASH),
    Opt(OPT_STOP),
    Opt(OPT_ENGINE),
    Opt(OPT_LIGHTS),
    Opt(OPT_DOORS),
    Opt(OPT_INDICATORS),
    Opt(OPT_LOCK),
    Gar(Tool::Tank),
    Gar(Tool::Route),
    Gar(Tool::Remove),
];
const TOGGLES: &[Item] = &[
    Opt(OPT_NO_DAMAGE),
    Opt(OPT_INVINCIBLE_ENGINE),
    Opt(OPT_AUTO_REPAIR),
    Opt(OPT_KEEP_CLEAN),
    Opt(OPT_KEEP_ENGINE),
    Opt(OPT_NO_GRAVITY),
    Gar(Tool::Endless),
    Gar(Tool::Tyres),
    Gar(Tool::Belt),
    Gar(Tool::Bike),
    Opt(OPT_NITRO),
    Opt(OPT_BULLETPROOF_TYRES),
];
const WORKSHOP: &[Item] = &[
    Link(LOCAL_PAINT),
    Link(LOCAL_NEON),
    Link(LOCAL_CUSTOMIZE),
    Link(LOCAL_PERFORMANCE),
];
const PAINT: &[Item] = &[Gar(Tool::Primary), Gar(Tool::Secondary)];
const NEON: &[Item] = &[Gar(Tool::Glow)];
const CUSTOMIZE: &[Item] = &[
    Gar(Tool::Livery),
    Gar(Tool::Extras),
    Gar(Tool::Cabin),
    Gar(Tool::Dirt),
];
const PERFORMANCE: &[Item] = &[
    Gar(Tool::Horn),
    Gar(Tool::Boost),
    Gar(Tool::Limit),
    Gar(Tool::Max),
];
const OWNERSHIP: &[Item] = &[Gar(Tool::Theft), Gar(Tool::Wanted), Gar(Tool::Save)];

fn page_items(page: usize) -> &'static [Item] {
    match page {
        LOCAL_VEHICLES => MAIN,
        LOCAL_CURRENT => CURRENT,
        LOCAL_TOGGLES => TOGGLES,
        LOCAL_WORKSHOP => WORKSHOP,
        LOCAL_PAINT => PAINT,
        LOCAL_NEON => NEON,
        LOCAL_CUSTOMIZE => CUSTOMIZE,
        LOCAL_PERFORMANCE => PERFORMANCE,
        LOCAL_OWNERSHIP => OWNERSHIP,
        LOCAL_SAVED | LOCAL_SAVED_SAVE_AS | LOCAL_SAVED_RENAME | LOCAL_SAVED_DELETE => &[],
        _ => &[],
    }
}
fn is_table(page: usize) -> bool {
    page == LOCAL_VEHICLES
        || ((NEW_PAGE..PAGE_COUNT).contains(&page) && !saved::is_page(page))
}
fn rows(page: usize) -> impl Iterator<Item = Item> {
    page_items(page).iter().copied().filter(|i| !matches!(i, Header(_)))
}
fn item_at(page: usize, row: usize) -> Option<Item> {
    rows(page).nth(row)
}
fn parent_page(page: usize) -> usize {
    if (LOCAL_PAINT..=LOCAL_PERFORMANCE).contains(&page) {
        LOCAL_WORKSHOP
    } else {
        LOCAL_VEHICLES
    }
}
/// Row of the link to `page` inside its parent page.
fn link_row(page: usize) -> usize {
    rows(parent_page(page)).position(|i| i == Link(page)).unwrap_or(0)
}
const PAGES: &[PageDef] = &[
    PageDef::new("Vehicles", "MODS / VEHICLES", false),
    // (category pages follow; Saved Vehicles pages are appended after Ownership
    // so existing local page ids, row ids and favorite tokens stay stable.)
    PageDef::new("Super", "MODS / SUPER", false),
    PageDef::new("Sports", "MODS / SPORTS", false),
    PageDef::new("Sports Classics", "MODS / SPORTS CLASSICS", false),
    PageDef::new("Muscle", "MODS / MUSCLE", false),
    PageDef::new("Coupes & Sedans", "MODS / COUPES & SEDANS", false),
    PageDef::new("SUVs & Pickups", "MODS / SUVS & PICKUPS", false),
    PageDef::new("Off-Road", "MODS / OFF-ROAD", false),
    PageDef::new(
        "Motorcycles & Bicycles",
        "MODS / MOTORCYCLES & BICYCLES",
        false,
    ),
    PageDef::new("Vans & Buses", "MODS / VANS & BUSES", false),
    PageDef::new("Industrial & Utility", "MODS / INDUSTRIAL & UTILITY", false),
    PageDef::new("Emergency & Military", "MODS / EMERGENCY & MILITARY", false),
    PageDef::new("Police & Service", "MODS / POLICE & SERVICE", false),
    PageDef::new("Boats", "MODS / BOATS", false),
    PageDef::new("Helicopters", "MODS / HELICOPTERS", false),
    PageDef::new("Planes", "MODS / PLANES", false),
    PageDef::new("Special Versions", "MODS / SPECIAL VERSIONS", false),
    PageDef::new("Spawn Vehicle", "MODS / VEHICLES / SPAWN", false),
    PageDef::new("Current Vehicle", "MODS / VEHICLES / CURRENT VEHICLE", false),
    PageDef::new("Toggles", "MODS / VEHICLES / TOGGLES", false),
    PageDef::new("Workshop", "MODS / VEHICLES / WORKSHOP", false),
    PageDef::new("Paint", "MODS / VEHICLES / WORKSHOP / PAINT", false),
    PageDef::new("Neon Lights", "MODS / VEHICLES / WORKSHOP / NEON LIGHTS", false),
    PageDef::new("Customize", "MODS / VEHICLES / WORKSHOP / CUSTOMIZE", false),
    PageDef::new("Performance", "MODS / VEHICLES / WORKSHOP / PERFORMANCE", false),
    PageDef::new("Ownership", "MODS / VEHICLES / OWNERSHIP", false),
    PageDef::new("Saved Vehicles", "MODS / VEHICLES / SAVED VEHICLES", false),
    PageDef::new(
        "Save Current As...",
        "MODS / VEHICLES / SAVED VEHICLES / SAVE CURRENT AS",
        false,
    ),
    PageDef::new(
        "Rename a Slot...",
        "MODS / VEHICLES / SAVED VEHICLES / RENAME A SLOT",
        false,
    ),
    PageDef::new(
        "Delete a Slot...",
        "MODS / VEHICLES / SAVED VEHICLES / DELETE A SLOT",
        false,
    ),
];

pub const PAGE_COUNT: usize = PAGES.len();
pub const SPAWN_PAGE: usize = tabs::VEHICLES_BASE + LOCAL_SPAWN;

// --- Tool rows (labels/hints are our own; option order follows the menu) ---
pub const OPT_REPAIR: usize = 0;
pub const OPT_FLIP: usize = 1;
pub const OPT_WASH: usize = 2;
pub const OPT_STOP: usize = 3;
pub const OPT_ENGINE: usize = 4;
pub const OPT_LIGHTS: usize = 5;
pub const OPT_DOORS: usize = 6;
pub const OPT_INDICATORS: usize = 7;
pub const OPT_LOCK: usize = 8;
pub const OPT_NO_DAMAGE: usize = 9;
pub const OPT_AUTO_REPAIR: usize = 10;
pub const OPT_KEEP_CLEAN: usize = 11;
pub const OPT_KEEP_ENGINE: usize = 12;
pub const OPT_NO_GRAVITY: usize = 13;
pub const OPT_BRING_LAST: usize = 14;
pub const OPT_NITRO: usize = 15;
pub const OPT_BULLETPROOF_TYRES: usize = 16;
pub const OPT_INVINCIBLE_ENGINE: usize = 17;
pub const OPT_COUNT: usize = 18;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ToolKind {
    Action,
    Choice,
    Switch,
}

pub const TOOL_LABELS: [&str; OPT_COUNT] = [
    "Repair",
    "Flip Upright",
    "Wash",
    "Hard Stop",
    "Engine",
    "Lights",
    "Doors",
    "Indicators",
    "Lock Doors",
    "No Vehicle Damage",
    "Auto Repair",
    "Keep Clean",
    "Keep Engine Running",
    "No Vehicle Gravity",
    "Bring Last Vehicle",
    "Nitro",
    "Bulletproof Tyres",
    "Invincible Engine",
];

pub const TOOL_KEYS: [&str; OPT_COUNT] = [
    "Repair",
    "FlipUpright",
    "Wash",
    "StopDead",
    "Engine",
    "Lights",
    "Doors",
    "Indicators",
    "LockDoors",
    "NoVehicleDamage",
    "AutoRepair",
    "KeepClean",
    "KeepEngineRunning",
    "NoVehicleGravity",
    "BringLastVehicle",
    "Nitro",
    "BulletproofTyres",
    "InvincibleEngine",
];

pub const TOOL_KINDS: [ToolKind; OPT_COUNT] = [
    ToolKind::Action,
    ToolKind::Action,
    ToolKind::Action,
    ToolKind::Action,
    ToolKind::Choice,
    ToolKind::Choice,
    ToolKind::Choice,
    ToolKind::Choice,
    ToolKind::Choice,
    ToolKind::Switch,
    ToolKind::Switch,
    ToolKind::Switch,
    ToolKind::Switch,
    ToolKind::Switch,
    ToolKind::Action,
    ToolKind::Switch,
    ToolKind::Switch,
    ToolKind::Switch,
];

pub const ENGINE_NAMES: [&str; 2] = ["On", "Off"];
pub const LIGHTS_NAMES: [&str; 4] = ["Auto", "Off", "On", "High Beam"];
pub const DOORS_NAMES: [&str; 6] = [
    "Open All",
    "Close All",
    "Driver",
    "Passenger",
    "Hood",
    "Trunk",
];
pub const INDICATORS_NAMES: [&str; 4] = ["Off", "Left", "Right", "Hazards"];
pub const LOCK_NAMES: [&str; 2] = ["Unlocked", "Locked"];

const TOGGLE_OPTS: [usize; 8] = [
    OPT_NO_DAMAGE,
    OPT_AUTO_REPAIR,
    OPT_KEEP_CLEAN,
    OPT_KEEP_ENGINE,
    OPT_NO_GRAVITY,
    OPT_NITRO,
    OPT_BULLETPROOF_TYRES,
    OPT_INVINCIBLE_ENGINE,
];

pub const ROW_COUNT: usize = 1 + LIST.len() + OPT_COUNT + garage::ALL.len();
const SWITCH: usize = tabs::ROW_BASE_VEHICLES;
const FIRST: usize = SWITCH + 1;
const TOOL_BASE: usize = FIRST + LIST.len();
const PLACEHOLDER_INDEX: usize = usize::MAX - 1;

type Vehicle = (usize, &'static str, &'static str, Option<u64>);
const LIST: &[Vehicle] = include!("catalog.in");

/// (page, title, game recipe) for rows that are a version of another row's car.
/// Rows without an entry spawn the plain model.
const VERSIONS: &[(usize, &str, u32)] = &[
    (1, "Coquette (Wrapped)", 0x6440A6CB),
    (1, "Tempesta (Black)", 0x691E2C3B),
    (1, "Tempesta (Wrapped)", 0x61AD595A),
    (11, "Gruppe Sechs Stockade", 0x526BC3A0),
    (12, "Ambulance (Version 2)", 0xFA358EC9),
    (12, "Coast Guard Granger 3600LX", 0x09BB8533),
    (12, "Lifeguard Verus", 0xD7248959),
    (12, "Military Patriot", 0xA2F424DE),
    (12, "Police Bison 1800", 0x2F56BEA2),
    (12, "Police Blast", 0x825481B7),
    (12, "Police Buffalo", 0x845C4327),
    (12, "Police Buffalo Classic", 0x1FD2CC6C),
    (12, "Police Buzzard", 0x5630C72C),
    (12, "Police Como", 0x157486C9),
    (12, "Police Coquette", 0xA5088879),
    (12, "Police Garda", 0xC2198D73),
    (12, "Police Gauntlet", 0x829DF565),
    (12, "Police Granger", 0xF6263CCA),
    (12, "Police Landstalker", 0x82D4A58C),
    (12, "Police Lowline", 0x8FAD92A8),
    (12, "Police Lurepredator (boat)", 0x40A6F545),
    (12, "Police Montagne", 0xB6213FB3),
    (12, "Police Rhode", 0xAD63973A),
    (12, "Police Riot", 0xB7543BE8),
    (12, "Police Stanier", 0x7F8AE636),
    (12, "Police Verus", 0xB129588A),
    (12, "Taxi Minivan", 0x1E3584FF),
    (12, "Taxi Stanier", 0x56C55834),
    (12, "Valiant Tempesta (Police)", 0x1F500350),
    (16, "Bus (Version 2)", 0x36F0ACD4),
    (16, "Packer (Version 2)", 0xDC734F41),
    (16, "Scorcher (Version 2)", 0x07A85E2C),
];
fn version(v: &Vehicle) -> u32 {
    VERSIONS
        .iter()
        .find(|e| (e.0, e.1) == (v.0, v.2))
        .map_or(0, |e| e.2)
}
/// Whether `recipe` is one of the versions the rows above build.
pub(crate) fn is_version(recipe: u32) -> bool {
    VERSIONS.iter().any(|e| e.2 == recipe)
}

fn vehicles(page: usize) -> std::ops::Range<usize> {
    LIST.partition_point(|v| v.0 < page)..LIST.partition_point(|v| v.0 <= page)
}
fn vehicle(id: usize) -> Option<&'static Vehicle> {
    LIST.get(id.checked_sub(FIRST)?)
}
fn tool_opt(id: usize) -> Option<usize> {
    let opt = id.checked_sub(TOOL_BASE)?;
    (opt < OPT_COUNT).then_some(opt)
}
fn hash(v: &Vehicle) -> u64 {
    v.3.unwrap_or_else(|| preview::model_hash(v.1))
}
fn focus(m: &Menu) -> Option<&'static Vehicle> {
    if let Some(Fav::Row(id)) = m.focused_fav_target() {
        vehicle(id)
    } else {
        None
    }
}

fn toggle_of(opt: usize) -> Option<Toggle> {
    match opt {
        OPT_NO_DAMAGE => Some(Toggle::NoVehicleDamage),
        OPT_AUTO_REPAIR => Some(Toggle::AutoRepair),
        OPT_KEEP_CLEAN => Some(Toggle::KeepClean),
        OPT_KEEP_ENGINE => Some(Toggle::KeepEngineRunning),
        OPT_NO_GRAVITY => Some(Toggle::NoVehicleGravity),
        OPT_INVINCIBLE_ENGINE => Some(Toggle::InvincibleEngine),
        _ => None,
    }
}

fn action_for(opt: usize, choice: i32) -> Action {
    match opt {
        OPT_REPAIR => Action::Repair,
        OPT_FLIP => Action::FlipUpright,
        OPT_WASH => Action::Wash,
        OPT_STOP => Action::StopDead,
        OPT_ENGINE => Action::Engine(choice == 0),
        OPT_LIGHTS => Action::Lights(choice.clamp(0, 3) as u8),
        OPT_DOORS => Action::Doors(choice.clamp(0, 5) as u8),
        OPT_INDICATORS => Action::Indicators(choice.clamp(0, 3) as u8),
        OPT_LOCK => Action::Lock(choice == 1),
        OPT_BRING_LAST => Action::BringLastVehicle,
        _ => Action::Repair,
    }
}

fn tool_available(m: &Menu, opt: usize) -> bool {
    if !m.live {
        return true;
    }
    match opt {
        OPT_REPAIR => vehicle_tools::action_available(Action::Repair),
        OPT_FLIP => vehicle_tools::action_available(Action::FlipUpright),
        OPT_WASH => vehicle_tools::action_available(Action::Wash),
        OPT_STOP => vehicle_tools::action_available(Action::StopDead),
        OPT_ENGINE => vehicle_tools::action_available(Action::Engine(true)),
        OPT_LIGHTS => vehicle_tools::action_available(Action::Lights(0)),
        OPT_DOORS => vehicle_tools::action_available(Action::Doors(0)),
        OPT_INDICATORS => vehicle_tools::action_available(Action::Indicators(0)),
        OPT_LOCK => vehicle_tools::action_available(Action::Lock(false)),
        OPT_NO_DAMAGE => vehicle_tools::toggle_available(Toggle::NoVehicleDamage),
        OPT_AUTO_REPAIR => vehicle_tools::toggle_available(Toggle::AutoRepair),
        OPT_KEEP_CLEAN => vehicle_tools::toggle_available(Toggle::KeepClean),
        OPT_KEEP_ENGINE => vehicle_tools::toggle_available(Toggle::KeepEngineRunning),
        OPT_NO_GRAVITY => vehicle_tools::toggle_available(Toggle::NoVehicleGravity),
        OPT_INVINCIBLE_ENGINE => vehicle_tools::toggle_available(Toggle::InvincibleEngine),
        OPT_BRING_LAST => vehicle_tools::action_available(Action::BringLastVehicle),
        OPT_NITRO => extras::nitro_available(),
        OPT_BULLETPROOF_TYRES => extras::bulletproof_tyres_available(),
        _ => false,
    }
}

fn choice_len(opt: usize) -> usize {
    match opt {
        OPT_ENGINE => ENGINE_NAMES.len(),
        OPT_LIGHTS => LIGHTS_NAMES.len(),
        OPT_DOORS => DOORS_NAMES.len(),
        OPT_INDICATORS => INDICATORS_NAMES.len(),
        OPT_LOCK => LOCK_NAMES.len(),
        _ => 1,
    }
}

fn choice_text(opt: usize, v: f64) -> String {
    let idx = v.round().max(0.0) as usize;
    let names: &[&str] = match opt {
        OPT_ENGINE => &ENGINE_NAMES,
        OPT_LIGHTS => &LIGHTS_NAMES,
        OPT_DOORS => &DOORS_NAMES,
        OPT_INDICATORS => &INDICATORS_NAMES,
        OPT_LOCK => &LOCK_NAMES,
        _ => &[],
    };
    names.get(idx).copied().unwrap_or("").into()
}

fn default_values() -> [f64; OPT_COUNT] {
    let mut v = [0.0; OPT_COUNT];
    v[OPT_DOORS] = 1.0; // Close All
    v
}

#[derive(Clone, PartialEq, Debug)]
pub struct State {
    garage: [usize; garage::ALL.len()],
    inside: bool,
    dirty: bool,
    pub values: [f64; OPT_COUNT],
    save_confirm: SaveConfirm,
    owner_status: Option<&'static str>,
    saved: saved::UiState,
}
impl Default for State {
    fn default() -> Self {
        Self {
            garage: [0; garage::ALL.len()],
            inside: true,
            dirty: false,
            values: default_values(),
            save_confirm: SaveConfirm::default(),
            owner_status: None,
            saved: saved::UiState::default(),
        }
    }
}

fn sync_toggles(state: &State) {
    for opt in TOGGLE_OPTS {
        let on = state.values[opt] != 0.0;
        match opt {
            OPT_NITRO => extras::set_nitro(on),
            OPT_BULLETPROOF_TYRES => extras::set_bulletproof_tyres(on),
            _ => {
                if let Some(t) = toggle_of(opt) {
                    vehicle_tools::set_toggle(t, on);
                }
            }
        }
    }
}

fn parse_switch(raw: &str) -> Option<bool> {
    let t = raw.trim();
    match t.to_ascii_lowercase().as_str() {
        "1" | "true" | "on" | "yes" => Some(true),
        "0" | "false" | "off" | "no" => Some(false),
        _ => t
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .map(|v| v != 0.0),
    }
}

/// True while the Saved Vehicles inline rename field is open (sound cue helper).
pub(crate) fn is_renaming(m: &Menu) -> bool {
    m.tabs.vehicles.saved.rename.is_some()
}

pub struct VehiclesTab;
pub static TAB: VehiclesTab = VehiclesTab;
impl Tab for VehiclesTab {
    fn id(&self) -> &'static str {
        "vehicles"
    }
    fn pages(&self) -> &'static [PageDef] {
        PAGES
    }
    fn text_input(&self) -> bool {
        saved::renaming_active()
    }
    fn type_key(&self, m: &mut Menu, key: u32) -> bool {
        saved::type_key(m, key)
    }
    fn refresh(&self, m: &mut Menu) {
        saved::sync_state(m);
    }
    fn home(&self) -> Option<HomeEntry> {
        Some(HomeEntry {
            label: "Vehicles",
            target_page: LOCAL_VEHICLES,
            style: HomeStyle::Normal,
            favoritable: true,
        })
    }
    fn count(&self, m: &Menu, page: usize) -> usize {
        match page {
            p if saved::is_page(p) => saved::count(m, p),
            p if is_table(p) => rows(p).count(),
            LOCAL_SPAWN => 1 + CATEGORY_COUNT,
            _ => vehicles(page).len(),
        }
    }
    fn entries(&self, m: &Menu, page: usize) -> Vec<Entry> {
        match page {
            p if saved::is_page(p) => saved::entries(m, p),
            p if is_table(p) => {
                let mut n = 0;
                page_items(p)
                    .iter()
                    .map(|i| match i {
                        Header(h) => Entry::Header(h),
                        _ => {
                            n += 1;
                            Entry::Row(n - 1)
                        }
                    })
                    .collect()
            }
            LOCAL_SPAWN => {
                let mut out = vec![
                    Entry::Header("Settings"),
                    Entry::Row(0),
                    Entry::Header("Categories"),
                ];
                for r in 1..=CATEGORY_COUNT {
                    out.push(Entry::Row(r));
                }
                out
            }
            _ => (0..vehicles(page).len()).map(Entry::Row).collect(),
        }
    }
    fn index(&self, m: &Menu, page: usize, row: usize) -> usize {
        match page {
            p if saved::is_page(p) => {
                saved::row_id_for(m, p, row).unwrap_or(PLACEHOLDER_INDEX)
            }
            p if is_table(p) => match item_at(p, row) {
                Some(Opt(o)) => TOOL_BASE + o,
                Some(Gar(t)) => NEW_ROW + t as usize,
                _ => PLACEHOLDER_INDEX,
            },
            LOCAL_SPAWN => {
                if row == 0 {
                    SWITCH
                } else {
                    PLACEHOLDER_INDEX
                }
            }
            _ => FIRST + vehicles(page).start + row,
        }
    }
    fn owns_row(&self, id: usize) -> bool {
        saved::owns_row(id)
            || garage_tool(id).is_some()
            || id == SWITCH
            || tool_opt(id).is_some()
            || vehicle(id).is_some()
    }
    fn row_label(&self, id: usize) -> Option<&'static str> {
        if saved::owns_row(id) {
            return saved::row_label(id);
        }
        if let Some(t) = garage_tool(id) {
            return Some(t.label());
        }
        if id == SWITCH {
            Some("Spawn Inside")
        } else if let Some(opt) = tool_opt(id) {
            Some(TOOL_LABELS[opt])
        } else {
            Some(vehicle(id)?.2)
        }
    }
    fn row_view_by_id(&self, m: &Menu, id: usize) -> Option<RowView> {
        if saved::owns_row(id) {
            return saved::row_view_by_id(m, id);
        }
        if id == SWITCH {
            return Some(RowView::new(
                "Spawn Inside",
                Widget::Switch {
                    on: m.tabs.vehicles.inside,
                },
                preview::seat_available(),
            ));
        }
        if let Some(opt) = tool_opt(id) {
            let label = TOOL_LABELS[opt];
            let v = m.tabs.vehicles.values[opt];
            let widget = if opt == OPT_ENGINE {
                // Stored as 0 = On, 1 = Off (legacy choice order); the switch
                // shows the real state and Enter toggles it.
                Widget::Switch { on: v == 0.0 }
            } else {
                match TOOL_KINDS[opt] {
                    ToolKind::Action => Widget::Action {
                        verb: if opt == OPT_BRING_LAST {
                            "Bring"
                        } else {
                            "Apply"
                        },
                    },
                    ToolKind::Choice => Widget::Choice {
                        text: choice_text(opt, v),
                    },
                    ToolKind::Switch => Widget::Switch { on: v != 0.0 },
                }
            };
            return Some(RowView::new(label, widget, tool_available(m, opt)));
        }
        if let Some(t) = garage_tool(id) {
            let i = m.tabs.vehicles.garage[t as usize];
            let available = !m.live
                || (t.available() && (t != Tool::Extras || garage::extras_supported_here()));
            if t == Tool::Save {
                let armed = available
                    && m.tabs.vehicles.save_confirm.is_armed(Instant::now())
                    && !SAVE_CONFIRM_CANCEL.load(Ordering::Acquire)
                    && is_save_focused(m);
                let (label, verb) = if armed {
                    (SAVE_CONFIRM_PROMPT, "Confirm")
                } else {
                    (t.label(), "Apply")
                };
                return Some(RowView::new(label, Widget::Action { verb }, available));
            }
            let widget = if t.switch() {
                Widget::Switch { on: i != 0 }
            } else if t == Tool::Inspect {
                Widget::Action { verb: "Inspect" }
            } else if t.count() == 0 {
                Widget::Action { verb: "Apply" }
            } else {
                Widget::Choice { text: t.text(i) }
            };
            return Some(RowView::new(t.label(), widget, available));
        }
        let v = vehicle(id)?;
        Some(RowView::new(v.2, Widget::Action { verb: "Spawn" }, true))
    }
    fn row_view(&self, m: &Menu, page: usize, row: usize) -> RowView {
        match page {
            p if saved::is_page(p) => saved::row_view(m, p, row),
            p if is_table(p) => match item_at(p, row) {
                Some(Link(l)) => RowView::new(PAGES[l].name, Widget::Link, true),
                Some(_) => self.row_view_by_id(m, self.index(m, p, row)).unwrap(),
                None => RowView::new("", Widget::Plain, true),
            },
            LOCAL_SPAWN => {
                if row == 0 {
                    self.row_view_by_id(m, SWITCH).unwrap()
                } else {
                    RowView::new(PAGES.get(row).map_or("", |p| p.name), Widget::Link, true)
                }
            }
            _ => self
                .row_view_by_id(m, self.index(m, page, row))
                .unwrap_or_else(|| RowView::new("", Widget::Plain, true)),
        }
    }
    fn is_action(&self, _m: &Menu, id: usize) -> bool {
        saved::is_action(id)
            || garage_tool(id).is_some_and(|t| t.count() == 0)
            || vehicle(id).is_some()
            || tool_opt(id).is_some_and(|opt| TOOL_KINDS[opt] == ToolKind::Action)
    }
    fn value_at(&self, m: &Menu, id: usize) -> Option<f64> {
        if saved::owns_row(id) {
            return Some(0.0);
        }
        if id == SWITCH {
            return Some(m.tabs.vehicles.inside as u8 as f64);
        }
        if let Some(t) = garage_tool(id) {
            return Some(m.tabs.vehicles.garage[t as usize] as f64);
        }
        let opt = tool_opt(id)?;
        if !tool_available(m, opt) {
            return None;
        }
        Some(match TOOL_KINDS[opt] {
            ToolKind::Action => 0.0,
            _ => m.tabs.vehicles.values[opt],
        })
    }
    fn fav_target(&self, m: &Menu, page: usize, row: usize) -> Option<Fav> {
        match page {
            p if saved::is_page(p) => saved::fav_target(m, p, row),
            p if is_table(p) => match item_at(p, row)? {
                Link(l) => Some(Fav::Page(tabs::VEHICLES_BASE + l)),
                _ => Some(Fav::Row(self.index(m, p, row))),
            },
            LOCAL_SPAWN => {
                if row == 0 {
                    Some(Fav::Row(SWITCH))
                } else if row <= CATEGORY_COUNT {
                    Some(Fav::Page(tabs::VEHICLES_BASE + row))
                } else {
                    None
                }
            }
            _ => Some(Fav::Row(self.index(m, page, row))),
        }
    }
    fn favoritable(&self, m: &Menu, page: usize, row: usize) -> bool {
        if saved::is_page(page) {
            saved::favoritable(m, page, row)
        } else {
            true
        }
    }
    fn encode_page(&self, page: usize) -> Option<&'static str> {
        Some(PAGES.get(page)?.name)
    }
    fn decode_page(&self, t: &str) -> Option<DecodedFav> {
        // Rows of the removed "Fuel & Engine" / "Safety & Assists" pages moved to Toggles.
        let t = match t {
            "Fuel & Engine" | "Safety & Assists" => "Toggles",
            t => t,
        };
        PAGES.iter().position(|p| p.name == t).map(DecodedFav::Page)
    }
    fn encode_row(&self, id: usize) -> Option<String> {
        if saved::owns_row(id) {
            return saved::encode_row(id);
        }
        if id == SWITCH {
            return Some("row:Vehicles.SpawnInside".into());
        }
        if let Some(opt) = tool_opt(id) {
            return Some(format!("row:Vehicles.{}", TOOL_KEYS[opt]));
        }
        if let Some(t) = garage_tool(id) {
            return Some(format!("row:Vehicles.Workshop{t:?}"));
        }
        let v = vehicle(id)?;
        // Several named versions share the same underlying model.
        if LIST.iter().filter(|x| x.1 == v.1).count() > 1 {
            Some(format!("row:Vehicles.{}:{}:{}", v.1, v.0, v.2))
        } else {
            Some(format!("row:Vehicles.{}", v.1))
        }
    }
    fn decode_row(&self, owner: &str, key: &str) -> Option<usize> {
        if owner != "Vehicles" {
            return None;
        }
        if let Some(id) = saved::decode_row(owner, key) {
            return Some(id);
        }
        if key == "SpawnInside" {
            return Some(SWITCH);
        }
        if let Some(opt) = TOOL_KEYS.iter().position(|&k| k == key) {
            return Some(TOOL_BASE + opt);
        }
        if let Some(k) = key.strip_prefix("Workshop") {
            return garage::ALL
                .iter()
                .enumerate()
                .find(|(_, t)| !retired_garage_tool(**t) && format!("{t:?}") == k)
                .map(|(i, _)| NEW_ROW + i);
        }
        let model = key.split(':').next()?;
        LIST.iter().enumerate().find_map(|(i, v)| {
            (v.1 == model && (key == model || key == format!("{}:{}:{}", v.1, v.0, v.2)))
                .then_some(FIRST + i)
        })
    }
    fn favorite_row_ids(&self) -> Vec<usize> {
        let garage = garage::ALL
            .iter()
            .enumerate()
            .filter(|(_, t)| !retired_garage_tool(**t))
            .map(|(i, _)| NEW_ROW + i);
        let mut out: Vec<usize> = (SWITCH..NEW_ROW).chain(garage).collect();
        out.extend(saved::favorite_row_ids());
        out
    }
    fn subtitle<'a>(&self, m: &'a Menu, row: usize) -> Option<&'a str> {
        if m.page == tabs::VEHICLES_BASE + LOCAL_SAVED {
            return saved::subtitle(m, row);
        }
        if m.page == tabs::VEHICLES_BASE + LOCAL_OWNERSHIP
            && item_at(LOCAL_OWNERSHIP, row) == Some(Gar(Tool::Theft))
        {
            return garage::clean_subtitle();
        }
        if m.page == tabs::VEHICLES_BASE + LOCAL_OWNERSHIP
            && row == ownership_save_row()
            && m.tabs.vehicles.owner_status.is_some()
        {
            return m.tabs.vehicles.owner_status;
        }
        None
    }
    fn press(&self, m: &mut Menu, tab: usize, page: usize, key: u32) {
        match page {
            p if saved::is_page(p) => saved::press(m, tab, p, key),
            p if is_table(p) => {
                if let Some(Link(l)) = item_at(p, m.row) {
                    if key == ENTER {
                        m.nav.push((m.page, m.row));
                        m.page = tabs::global_page(tab, l);
                        m.row = 0;
                        m.top = 0;
                    }
                } else {
                    let id = self.index(m, page, m.row);
                    if id != PLACEHOLDER_INDEX {
                        self.interact_row(m, id, key);
                    }
                }
            }
            LOCAL_SPAWN => {
                if m.row == 0 {
                    self.interact_row(m, SWITCH, key);
                } else if key == ENTER && m.row <= CATEGORY_COUNT {
                    m.nav.push((m.page, m.row));
                    m.page = tabs::global_page(tab, m.row);
                    m.row = 0;
                    m.top = 0;
                }
            }
            _ => {
                let id = self.index(m, page, m.row);
                if id != PLACEHOLDER_INDEX {
                    self.interact_row(m, id, key);
                }
            }
        }
    }
    fn parent(&self, m: &Menu, page: usize) -> Parent {
        match page {
            LOCAL_VEHICLES => Parent::Home,
            LOCAL_SAVED => Parent::Local {
                page: LOCAL_VEHICLES,
                row: link_row(LOCAL_SAVED),
            },
            LOCAL_SAVED_SAVE_AS | LOCAL_SAVED_RENAME | LOCAL_SAVED_DELETE => Parent::Local {
                page: LOCAL_SAVED,
                row: saved::link_row(m, page),
            },
            NEW_PAGE..PAGE_COUNT => Parent::Local {
                page: parent_page(page),
                row: link_row(page),
            },
            LOCAL_SPAWN => Parent::Local {
                page: LOCAL_VEHICLES,
                row: link_row(LOCAL_SPAWN),
            },
            // Keep the breadcrumb "MODS / VEHICLES / <Category>"; the Spawn
            // page is still returned to through the nav stack.
            _ => Parent::Local {
                page: LOCAL_VEHICLES,
                row: link_row(LOCAL_SPAWN),
            },
        }
    }
    fn interact_row(&self, m: &mut Menu, id: usize, key: u32) {
        if id != SAVE_ROW_ID {
            m.tabs.vehicles.save_confirm.cancel();
            SAVE_CONFIRM_CANCEL.store(false, Ordering::Release);
        }
        if saved::owns_row(id) {
            saved::interact_row(m, id, key);
            return;
        }
        if let Some(t) = garage_tool(id) {
            if t == Tool::Save {
                m.tabs.vehicles.owner_status = None;
                if SAVE_CONFIRM_CANCEL.swap(false, Ordering::AcqRel) {
                    m.tabs.vehicles.save_confirm.cancel();
                }
                if m.live && !t.available() {
                    m.tabs.vehicles.save_confirm.cancel();
                    crate::log(
                        "Vehicles/Ownership action=make_it_mine result=unavailable (missing routines or natives)",
                    );
                    return;
                }
                match m.tabs.vehicles.save_confirm.on_key(key, Instant::now()) {
                    ConfirmStep::Armed => {
                        if m.live {
                            crate::log(
                                "Vehicles/Ownership confirm=armed (press again within 3s to change save)",
                            );
                        }
                    }
                    ConfirmStep::Confirmed => {
                        if m.live {
                            garage::request(Tool::Save, 0);
                        }
                    }
                    ConfirmStep::Cancelled => {}
                }
                return;
            }
            let n = t.count();
            let switch = t.switch();
            let value = &mut m.tabs.vehicles.garage[t as usize];
            let old = *value;
            let next = match key {
                ENTER if switch => 1 - old,
                ENTER => old,
                LEFT | RIGHT if switch => usize::from(key == RIGHT),
                LEFT if n > 0 => (old + n - 1) % n,
                RIGHT if n > 0 => (old + 1) % n,
                _ => return,
            };
            if switch && next == old {
                return;
            }
            let ready = t.available()
                && (t != Tool::Extras || !m.live || garage::extras_supported_here());
            if !m.live || ready {
                *value = next;
            }
            if m.live && ready && matches!(key, ENTER | LEFT | RIGHT) {
                garage::request(t, next)
            }
            return;
        }

        if id == SWITCH {
            if !preview::seat_available() {
                crate::log("Vehicles/Spawn Inside unavailable");
                return;
            }
            let state = &mut m.tabs.vehicles;
            state.inside = !state.inside;
            state.dirty = true;
            crate::log(format!(
                "Vehicles/Spawn Inside SET_PED_INTO_VEHICLE enabled={}",
                state.inside
            ));
            return;
        }
        if let Some(opt) = tool_opt(id) {
            if !tool_available(m, opt) {
                return;
            }
            let live = m.live;
            if opt == OPT_ENGINE {
                let state = &mut m.tabs.vehicles;
                let on = state.values[opt] == 0.0;
                let next_on = match key {
                    ENTER => !on,
                    RIGHT => true,
                    LEFT => false,
                    _ => return,
                };
                if next_on != on {
                    state.values[opt] = if next_on { 0.0 } else { 1.0 };
                    if live {
                        vehicle_tools::request(Action::Engine(next_on));
                    }
                }
                return;
            }
            match TOOL_KINDS[opt] {
                ToolKind::Action => {
                    if key == ENTER && live {
                        vehicle_tools::request(action_for(opt, 0));
                    }
                }
                ToolKind::Switch => {
                    let state = &mut m.tabs.vehicles;
                    let cur = state.values[opt] != 0.0;
                    let next = match key {
                        ENTER => !cur,
                        RIGHT => true,
                        LEFT => false,
                        _ => return,
                    };
                    if next != cur {
                        state.values[opt] = if next { 1.0 } else { 0.0 };
                        state.dirty = true;
                        sync_toggles(state);
                    }
                }
                ToolKind::Choice => {
                    let n = choice_len(opt) as i32;
                    let state = &mut m.tabs.vehicles;
                    let cur = state.values[opt].round() as i32;
                    match key {
                        LEFT | RIGHT => {
                            let next = (cur + if key == RIGHT { 1 } else { -1 }).rem_euclid(n);
                            if next as f64 != state.values[opt] {
                                state.values[opt] = next as f64;
                                if live {
                                    vehicle_tools::request(action_for(opt, next));
                                }
                            }
                        }
                        ENTER => {
                            if live {
                                vehicle_tools::request(action_for(opt, cur));
                            }
                        }
                        _ => {}
                    }
                }
            }
            return;
        }
        if key == ENTER
            && let Some(v) = vehicle(id)
        {
            let inside = m.tabs.vehicles.inside;
            preview::spawn(hash(v), v.2, version(v), inside);
        }
    }
    fn changed(&self, a: &Menu, b: &Menu) -> bool {
        a.tabs.vehicles != b.tabs.vehicles
    }
    fn dirty(&self, m: &Menu) -> bool {
        m.tabs.vehicles.dirty
    }
    fn clear_dirty(&self, m: &mut Menu) {
        m.tabs.vehicles.dirty = false;
    }
    fn load(&self, m: &mut Menu, path: &Path) {
        let mut state = State::default();
        if let Ok(Some(v)) = crate::ini::read_key(path, "Vehicles", "SpawnInside") {
            state.inside = v != "0" && !v.eq_ignore_ascii_case("false");
        }
        match crate::ini::section_values(path, "Vehicles") {
            Ok(entries) => {
                for (k, val) in entries {
                    let Some(&opt) = TOGGLE_OPTS
                        .iter()
                        .find(|&&o| TOOL_KEYS[o].eq_ignore_ascii_case(k.trim()))
                    else {
                        continue;
                    };
                    if let Some(on) = parse_switch(&val) {
                        state.values[opt] = if on { 1.0 } else { 0.0 };
                    }
                }
            }
            Err(e) => crate::log(format!("ModMenu.ini [Vehicles]: {e}")),
        }
        state.dirty = false;
        m.tabs.vehicles = state;
        sync_toggles(&m.tabs.vehicles);
    }
    fn reset_defaults(&self, m: &mut Menu) {
        m.tabs.vehicles = State::default();
        sync_toggles(&m.tabs.vehicles);
        saved::on_reset(m);
        let stops_queued = if m.live {
            vehicle_tools::cancel_pending_actions();
            garage::reset_defaults()
        } else {
            0
        };
        crate::log(format!(
            "ui: reset tab=vehicles keys=SpawnInside,NoVehicleDamage,AutoRepair,KeepClean,KeepEngineRunning,NoVehicleGravity,Nitro,BulletproofTyres,InvincibleEngine values=default spawn_inside={} toggles=off held_tools_stops_queued={stops_queued} saved_vehicles=kept live={} not_ready=none result=ok",
            m.tabs.vehicles.inside,
            if m.live { "applied" } else { "static" }
        ));
    }
    fn save(&self, m: &Menu, s: &mut String) {
        let state = &m.tabs.vehicles;
        if !state.dirty {
            return;
        }
        crate::ini::patch(
            s,
            "Vehicles",
            "SpawnInside",
            if state.inside { "1" } else { "0" },
        );
        for opt in TOGGLE_OPTS {
            crate::ini::patch(
                s,
                "Vehicles",
                TOOL_KEYS[opt],
                if state.values[opt] != 0.0 { "1" } else { "0" },
            );
        }
    }
    fn poll_session(&self, m: &mut Menu) {
        if let Some(msg) = garage::owner::take_status() {
            m.tabs.vehicles.owner_status = Some(msg);
        }
        saved::sync_state(m);
        if SAVE_CONFIRM_CANCEL.swap(false, Ordering::AcqRel) || !is_save_focused(m) {
            m.tabs.vehicles.save_confirm.cancel();
        } else {
            m.tabs.vehicles.save_confirm.expire_if_needed(Instant::now());
        }
    }
    fn poll_idle(&self) {
        // UI-thread recovery if a fault stopped the script fiber mid-spawn or
        // mid-restore: clear stale jobs so reason=busy cannot persist forever.
        crate::vehicle_saved::watchdog();
        preview::watchdog();
    }
    fn on_open(&self, m: &mut Menu) {
        // No 3D world preview any more (user 2026-12-15): rows without a game picture show nothing.
        m.tabs.vehicles.save_confirm.cancel();
        SAVE_CONFIRM_CANCEL.store(false, Ordering::Release);
        saved::on_open(m);
        preview::hide();
    }
    fn after_key(&self, m: &Menu, key: u32, closed: bool) {
        if closed || key != ENTER || !is_save_focused(m) {
            SAVE_CONFIRM_CANCEL.store(true, Ordering::Release);
        }
        #[cfg(feature = "vehpreview")]
        if !closed && m.source_row(tabs::VEHICLE_PREVIEW_BASE).is_some() {
            return;
        }
        let _ = (m, key, closed);
        preview::hide()
    }
    fn on_overlay_closed(&self) {
        SAVE_CONFIRM_CANCEL.store(true, Ordering::Release);
        saved::on_overlay_closed_global();
        preview::hide()
    }
    fn preview_card(&self, m: &Menu) -> Option<PreviewCard> {
        let v = focus(m)?;
        let h = hash(v);
        Some(PreviewCard {
            image_key: crate::thumbs::cache::has_thumb(h, v.1).then_some(h),
            model_name: v.1,
            title: v.2,
            subtitle: PAGES.get(v.0).map_or("Vehicles", |p| p.name),
            action: if m.tabs.vehicles.inside { "SPAWN + DRIVE" } else { "SPAWN" },
        })
    }
    fn init_fiber(
        &self,
        vh: windows::Win32::Foundation::HMODULE,
        _base: usize,
        _image_size: usize,
    ) {
        unsafe {
            vehicle_tools::init(vh);
            extras::init(vh);
        }
        #[cfg(not(feature = "vehpreview"))]
        unsafe {
            preview::init(vh)
        }
    }
    fn tick(&self, _base: usize) {
        unsafe {
            vehicle_tools::tick();
            extras::tick();
        }
        #[cfg(not(feature = "vehpreview"))]
        unsafe {
            preview::tick()
        }
        unsafe {
            crate::vehicle_saved::tick();
        }
    }
    fn shots(&self) -> Vec<Shot> {
        fn at(m: &mut Menu, local: usize, row: usize) {
            crate::thumbs::cache::clear_overrides();
            m.page = tabs::VEHICLES_BASE + local;
            m.row = row;
            m.top = 0;
        }
        vec![
            Shot { name: "vehicles", setup: |m| at(m, LOCAL_VEHICLES, 0) },
            Shot { name: "vehicles-current", setup: |m| at(m, LOCAL_CURRENT, 0) },
            Shot {
                name: "vehicles-current-actions",
                setup: |m| {
                    m.tabs.vehicles.values[OPT_ENGINE] = 1.0;
                    at(m, LOCAL_CURRENT, 4);
                },
            },
            Shot {
                name: "vehicles-toggles",
                setup: |m| {
                    m.tabs.vehicles.values[OPT_NO_DAMAGE] = 1.0;
                    m.tabs.vehicles.values[OPT_KEEP_CLEAN] = 1.0;
                    at(m, LOCAL_TOGGLES, 0);
                },
            },
            Shot { name: "vehicles-workshop", setup: |m| at(m, LOCAL_WORKSHOP, 0) },
            Shot { name: "vehicles-paint", setup: |m| at(m, LOCAL_PAINT, 0) },
            Shot { name: "vehicles-neon", setup: |m| at(m, LOCAL_NEON, 0) },
            Shot { name: "vehicles-customize", setup: |m| at(m, LOCAL_CUSTOMIZE, 0) },
            Shot { name: "vehicles-performance", setup: |m| at(m, LOCAL_PERFORMANCE, 0) },
            Shot {
                name: "vehicles-ownership",
                setup: |m| {
                    SAVE_CONFIRM_CANCEL.store(false, Ordering::Release);
                    m.tabs.vehicles.save_confirm.cancel();
                    at(m, LOCAL_OWNERSHIP, ownership_save_row());
                },
            },
            Shot {
                name: "vehicles-ownership-confirm",
                setup: |m| {
                    SAVE_CONFIRM_CANCEL.store(false, Ordering::Release);
                    at(m, LOCAL_OWNERSHIP, ownership_save_row());
                    m.tabs.vehicles.save_confirm.on_key(ENTER, Instant::now());
                },
            },
            Shot {
                name: "vehicles-spawn",
                setup: |m| {
                    crate::thumbs::cache::clear_overrides();
                    m.page = SPAWN_PAGE;
                    m.tabs.vehicles.inside = true;
                    m.row = 0;
                    m.top = 0;
                },
            },
            Shot {
                name: "vehicles-super",
                setup: |m| {
                    crate::thumbs::cache::clear_overrides();
                    m.page = tabs::VEHICLES_BASE + 1;
                    m.row = 1;
                    m.top = 0;
                },
            },
            Shot {
                name: "vehicles-thumb",
                setup: |m| {
                    crate::thumbs::cache::clear_overrides();
                    if let Ok(jpg) = crate::thumbs::wic::generate_sample_thumb_jpeg() {
                        crate::thumbs::cache::set_override(preview::model_hash("emerus"), jpg);
                    }
                    m.page = tabs::VEHICLES_BASE + 1;
                    m.row = 1;
                    m.top = 0;
                },
            },
            Shot {
                name: "vehicles-police",
                setup: |m| {
                    crate::thumbs::cache::clear_overrides();
                    m.page = tabs::VEHICLES_BASE + 12;
                    m.row = 0;
                    m.top = 0;
                },
            },
            Shot {
                name: "vehicles-suvs",
                setup: |m| {
                    crate::thumbs::cache::clear_overrides();
                    m.page = tabs::VEHICLES_BASE + 6;
                    m.row = 5; // Bison
                    m.top = 0;
                },
            },
            Shot {
                name: "vehicles-motorcycles",
                setup: |m| {
                    crate::thumbs::cache::clear_overrides();
                    m.page = tabs::VEHICLES_BASE + 8;
                    m.row = 3; // Avarus
                    m.top = 0;
                },
            },
            Shot {
                name: "vehicles-emergency",
                setup: |m| {
                    crate::thumbs::cache::clear_overrides();
                    m.page = tabs::VEHICLES_BASE + 11;
                    m.row = 0; // Ambulance
                    m.top = 0;
                },
            },
            Shot {
                name: "vehicles-boats",
                setup: |m| {
                    crate::thumbs::cache::clear_overrides();
                    m.page = tabs::VEHICLES_BASE + 13;
                    m.row = 6; // Clarion
                    m.top = 0;
                },
            },
            Shot {
                name: "vehicles-helicopters",
                setup: |m| {
                    crate::thumbs::cache::clear_overrides();
                    m.page = tabs::VEHICLES_BASE + 14;
                    m.row = 0; // Buzzard
                    m.top = 0;
                },
            },
            Shot {
                name: "vehicles-planes",
                setup: |m| {
                    crate::thumbs::cache::clear_overrides();
                    m.page = tabs::VEHICLES_BASE + 15;
                    m.row = 3; // Dodo
                    m.top = 0;
                },
            },
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_version_belongs_to_one_catalogue_row() {
        for &(page, title, recipe) in VERSIONS {
            let rows: Vec<_> = LIST.iter().filter(|v| v.0 == page && v.2 == title).collect();
            assert_eq!(rows.len(), 1, "{title}");
            assert_eq!(version(rows[0]), recipe, "{title}");
        }
        assert_eq!(LIST.iter().filter(|v| version(v) != 0).count(), VERSIONS.len());
    }
    #[test]
    fn stolen_vehicle_label_and_statuses_are_translated() {
        use crate::i18n::{Language, tr};
        for lang in Language::ALL {
            if lang != Language::En {
                for key in [
                    Tool::Theft.label(),
                    "Get in a vehicle first",
                    "Vehicle cleaned",
                    "Vehicle already clean",
                    "Tracker removal unconfirmed",
                    "Vehicle cleanup incomplete",
                ] {
                    assert_ne!(tr(lang, key), key, "{} {key}", lang.code());
                }
            }
        }
    }

    #[test]
    fn search_indexes_all_workshop_pages_and_rows() {
        let mut m = Menu::fake();
        m.row = m.home_index("Search");
        m.press(ENTER);
        for c in b"VEHICLES" {
            assert!(m.type_key(*c as u32));
        }
        let pages = (NEW_PAGE..PAGE_COUNT).map(|p| Fav::Page(tabs::VEHICLES_BASE + p));
        let visible = garage::ALL.iter().filter(|t| !retired_garage_tool(**t)).count();
        let controls = garage::ALL
            .iter()
            .enumerate()
            .filter(|(_, t)| !retired_garage_tool(**t))
            .map(|(i, _)| Fav::Row(NEW_ROW + i));
        for target in pages.chain(controls) {
            let hits: Vec<_> = (1..m.count())
                .filter(|&r| m.fav_target_at(r) == Some(target))
                .collect();
            assert_eq!(hits.len(), 1, "{target:?}");
            m.row = hits[0];
            m.press(crate::keys::FAV);
            assert!(m.is_favorited(target));
        }
        m.page = tabs::FAVORITES_BASE;
        assert_eq!(m.count(), PAGE_COUNT - NEW_PAGE + visible);
    }

    #[test]
    fn every_tool_appears_exactly_once() {
        let mut seen: Vec<Item> = Vec::new();
        for p in LOCAL_VEHICLES..PAGE_COUNT {
            seen.extend(rows(p).filter(|i| !matches!(i, Link(_))));
        }
        for t in garage::ALL.into_iter().filter(|t| !retired_garage_tool(*t)) {
            assert_eq!(seen.iter().filter(|&&i| i == Gar(t)).count(), 1, "{t:?}");
        }
        // Retired tools keep their enum / ALL positions (stable ids) but are
        // not shown, searched, favorited or keybindable any more.
        let retired = [
            Tool::Claim,
            Tool::Inspect,
            Tool::Strip1,
            Tool::Strip2,
            Tool::Strip3,
            Tool::Strip4,
            Tool::Power,
            Tool::Rainbow,
        ];
        for t in retired {
            assert!(retired_garage_tool(t));
            assert_eq!(seen.iter().filter(|&&i| i == Gar(t)).count(), 0, "{t:?}");
        }
        assert!(!retired_garage_tool(Tool::Glow));
        assert_eq!(Tool::Rainbow as usize, 2);
        assert_eq!(Tool::Power as usize, 14);
        assert_eq!(
            rows(LOCAL_PAINT).collect::<Vec<_>>(),
            [Gar(Tool::Primary), Gar(Tool::Secondary)]
        );
        assert_eq!(
            rows(LOCAL_PERFORMANCE).collect::<Vec<_>>(),
            [Gar(Tool::Horn), Gar(Tool::Boost), Gar(Tool::Limit), Gar(Tool::Max)]
        );
        assert_eq!(Tool::Limit.text(0), "0 km/h");
        for (o, label) in TOOL_LABELS.iter().enumerate() {
            assert_eq!(seen.iter().filter(|&&i| i == Opt(o)).count(), 1, "{label}");
        }
        assert_eq!(
            seen.len(),
            garage::ALL.iter().filter(|t| !retired_garage_tool(**t)).count() + TOOL_LABELS.len()
        );
        // Every static sub-page is linked from exactly one parent.
        for p in NEW_PAGE..PAGE_COUNT {
            if saved::is_page(p) {
                continue;
            }
            let links = (LOCAL_VEHICLES..PAGE_COUNT)
                .flat_map(rows)
                .filter(|&i| i == Link(p))
                .count();
            assert_eq!(links, 1, "{}", PAGES[p].name);
        }
        let main_rows: Vec<Item> = rows(LOCAL_VEHICLES).collect();
        for p in [LOCAL_SAVED, LOCAL_SAVED_SAVE_AS, LOCAL_SAVED_RENAME, LOCAL_SAVED_DELETE] {
            assert!(PAGES[p].name.len() > 0);
        }
        assert_eq!(
            main_rows.iter().filter(|&&i| i == Link(LOCAL_SAVED)).count(),
            1
        );
    }

    #[test]
    fn workshop_back_returns_to_parent_page() {
        let mut m = Menu::fake();
        m.page = tabs::VEHICLES_BASE;
        m.row = link_row(LOCAL_WORKSHOP);
        assert_eq!(m.row_view(m.row).label, "Workshop");
        m.press(ENTER);
        assert_eq!(m.page, tabs::VEHICLES_BASE + LOCAL_WORKSHOP);
        m.row = link_row(LOCAL_PERFORMANCE);
        m.press(ENTER);
        assert_eq!(m.page, tabs::VEHICLES_BASE + LOCAL_PERFORMANCE);
        assert_eq!(m.count(), 4);
        let labels: Vec<_> = (0..m.count()).map(|r| m.row_view(r).label).collect();
        assert_eq!(
            labels,
            ["Boost on Horn", "Speed Boost", "Speed Limit", "Max Performance"]
        );
        assert_eq!(m.row_view(2).widget_text().as_deref(), Some("0 km/h"));
        m.press(crate::keys::BACK);
        assert_eq!(
            (m.page, m.row),
            (tabs::VEHICLES_BASE + LOCAL_WORKSHOP, link_row(LOCAL_PERFORMANCE))
        );
        m.press(crate::keys::BACK);
        assert_eq!(
            (m.page, m.row),
            (tabs::VEHICLES_BASE, link_row(LOCAL_WORKSHOP))
        );
    }

    #[test]
    fn rows_route_tokens_and_old_pages_resolve() {
        let mut m = Menu::fake();
        for p in NEW_PAGE..PAGE_COUNT {
            if saved::is_page(p) {
                continue;
            }
            m.page = tabs::VEHICLES_BASE + p;
            for row in 0..m.count() {
                match item_at(p, row).unwrap() {
                    Gar(t) => {
                        let id = NEW_ROW + t as usize;
                        assert_eq!(m.index(row), id);
                        assert_eq!(m.row_view(row).label, t.label());
                        let fav = Fav::Row(id);
                        assert_eq!(Fav::decode(&fav.encode().unwrap()), Some(fav));
                    }
                    Opt(o) => assert_eq!(m.index(row), TOOL_BASE + o),
                    Link(l) => {
                        let f = Fav::Page(tabs::VEHICLES_BASE + l);
                        assert_eq!(m.fav_target_at(row), Some(f.clone()));
                        assert_eq!(Fav::decode(&f.encode().unwrap()), Some(f));
                    }
                    Header(_) => unreachable!(),
                }
            }
        }
        // Tokens saved by older builds still resolve.
        for (old, new) in [
            ("Paint", LOCAL_PAINT),
            ("Neon Lights", LOCAL_NEON),
            ("Customize", LOCAL_CUSTOMIZE),
            ("Performance", LOCAL_PERFORMANCE),
            ("Ownership", LOCAL_OWNERSHIP),
            ("Fuel & Engine", LOCAL_TOGGLES),
            ("Safety & Assists", LOCAL_TOGGLES),
        ] {
            assert_eq!(
                Fav::decode(&format!("page:{old}")),
                Some(Fav::Page(tabs::VEHICLES_BASE + new)),
                "{old}"
            );
        }
        assert_eq!(
            Fav::decode("row:Vehicles.WorkshopTank"),
            Some(Fav::Row(NEW_ROW + Tool::Tank as usize))
        );
        for (name, local) in [
            ("Saved Vehicles", LOCAL_SAVED),
            ("Save Current As...", LOCAL_SAVED_SAVE_AS),
            ("Rename a Slot...", LOCAL_SAVED_RENAME),
            ("Delete a Slot...", LOCAL_SAVED_DELETE),
        ] {
            let f = Fav::Page(tabs::VEHICLES_BASE + local);
            assert_eq!(Fav::decode(&format!("page:{name}")), Some(f));
        }
    }
    #[test]
    fn catalog_and_favorites() {
        assert_eq!(LIST.len(), 326);
        assert_eq!(PAGES.len(), NEW_PAGE + 12);
        assert_eq!(SPAWN_PAGE, tabs::VEHICLES_BASE + 17);
        for p in 1..=CATEGORY_COUNT {
            let rows = &LIST[vehicles(p)];
            assert!(!rows.is_empty());
            assert!(
                rows.windows(2)
                    .all(|w| w[0].2.to_lowercase() <= w[1].2.to_lowercase())
            );
            let fav = Fav::Page(tabs::VEHICLES_BASE + p);
            let token = fav.encode().unwrap();
            assert_eq!(token, format!("page:{}", PAGES[p].name));
            assert_eq!(Fav::decode(&token), Some(fav));
        }
        for (i, v) in LIST.iter().enumerate() {
            let f = Fav::Row(FIRST + i);
            assert_eq!(Fav::decode(&f.encode().unwrap()), Some(f));
            if v.1 == "blast" {
                assert_eq!(hash(v), 0xFDA9_BEA1_D416_F987)
            }
        }
        assert_eq!(hash(&(1, "x", "x", Some(42))), 42);
        // Existing spawn switch and the new tool rows keep stable tokens.
        assert_eq!(
            Fav::decode("row:Vehicles.SpawnInside"),
            Some(Fav::Row(SWITCH))
        );
        assert_eq!(
            Fav::decode("row:Vehicles.StopDead"),
            Some(Fav::Row(TOOL_BASE + OPT_STOP))
        );
        assert_eq!(TOOL_LABELS[OPT_STOP], "Hard Stop");
        for opt in 0..OPT_COUNT {
            let f = Fav::Row(TOOL_BASE + opt);
            assert_eq!(
                f.encode().as_deref(),
                Some(format!("row:Vehicles.{}", TOOL_KEYS[opt]).as_str())
            );
            assert_eq!(
                Fav::decode(&format!("row:Vehicles.{}", TOOL_KEYS[opt])),
                Some(f)
            );
        }
    }
    #[test]
    fn structure_headers_and_widgets() {
        let mut m = Menu::fake();
        m.page = tabs::VEHICLES_BASE;
        assert_eq!(m.count(), 8);
        let layout = m.entries();
        let headers: Vec<&str> = layout
            .iter()
            .filter_map(|e| match e {
                Entry::Header(h) => Some(*h),
                Entry::Row(_) => None,
            })
            .collect();
        assert_eq!(headers, ["Vehicle", "Last Vehicle", "Garage"]);
        let main = [
            ("Bring Last Vehicle", false),
            ("Spawn Vehicle", true),
            ("Current Vehicle", true),
            ("Toggles", true),
            ("Workshop", true),
            ("Saved Vehicles", true),
            ("Explode Last Vehicle", false),
            ("Ownership", true),
        ];
        for (i, (label, link)) in main.iter().enumerate() {
            let v = m.row_view(i);
            assert_eq!(v.label, *label);
            assert_eq!(matches!(v.widget, Widget::Link), *link, "{label}");
        }
        assert!(matches!(m.row_view(0).widget, Widget::Action { verb: "Bring" }));
        assert_eq!(m.fav_target_at(0), Some(Fav::Row(TOOL_BASE + OPT_BRING_LAST)));
        assert_eq!(m.fav_target_at(1), Some(Fav::Page(SPAWN_PAGE)));
        assert_eq!(m.fav_target_at(5), Some(Fav::Page(tabs::VEHICLES_BASE + LOCAL_SAVED)));
        assert_eq!(
            m.fav_target_at(6),
            Some(Fav::Row(NEW_ROW + Tool::Explode as usize))
        );

        m.page = tabs::VEHICLES_BASE + LOCAL_CURRENT;
        assert_eq!(m.count(), 12);
        let labels = [
            "Repair",
            "Flip Upright",
            "Wash",
            "Hard Stop",
            "Engine",
            "Lights",
            "Doors",
            "Indicators",
            "Lock Doors",
            "Fill Tanks",
            "Waypoint Driving",
            "Delete Current Vehicle",
        ];
        for (i, label) in labels.iter().enumerate() {
            let v = m.row_view(i);
            assert_eq!(v.label, *label);
            assert!(v.available);
            if ["Repair", "Flip Upright", "Wash", "Hard Stop"].contains(label) {
                assert!(matches!(v.widget, Widget::Action { .. }), "{label}");
            } else if ["Lights", "Doors", "Indicators", "Lock Doors"].contains(label) {
                assert!(matches!(v.widget, Widget::Choice { .. }), "{label}");
            }
        }
        m.page = tabs::VEHICLES_BASE + LOCAL_TOGGLES;
        assert_eq!(m.count(), 12);
        assert_eq!(m.row_view(0).label, "No Vehicle Damage");
        assert!(matches!(m.row_view(0).widget, Widget::Switch { .. }));
        assert_eq!(m.row_view(1).label, "Invincible Engine");
        assert!(matches!(m.row_view(1).widget, Widget::Switch { on: false }));
        assert_eq!(m.row_view(10).label, "Nitro");
        assert!(matches!(m.row_view(10).widget, Widget::Switch { on: false }));
        assert_eq!(m.row_view(11).label, "Bulletproof Tyres");
        assert!(matches!(m.row_view(11).widget, Widget::Switch { on: false }));
        m.page = tabs::VEHICLES_BASE + LOCAL_CURRENT;
        // Engine is an On/Off row: default 0.0 means On and renders as a switch.
        let engine = m.row_view(4);
        assert_eq!(engine.label, "Engine");
        assert!(matches!(engine.widget, Widget::Switch { on: true }));
        assert_eq!(engine.widget_text(), Some("On".into()));
        assert_eq!(choice_text(OPT_ENGINE, 0.0), "On");
        assert_eq!(choice_text(OPT_LIGHTS, 0.0), "Auto");
        assert_eq!(choice_text(OPT_DOORS, 1.0), "Close All");
        assert_eq!(choice_text(OPT_INDICATORS, 0.0), "Off");
        assert_eq!(choice_text(OPT_LOCK, 0.0), "Unlocked");
        assert_eq!(choice_text(OPT_LOCK, 1.0), "Locked");

        // Spawn page keeps the switch and all category page names.
        m.page = SPAWN_PAGE;
        assert_eq!(m.count(), 1 + CATEGORY_COUNT);
        let layout = m.entries();
        let headers: Vec<&str> = layout
            .iter()
            .filter_map(|e| match e {
                Entry::Header(h) => Some(*h),
                Entry::Row(_) => None,
            })
            .collect();
        assert_eq!(headers, ["Settings", "Categories"]);
        assert_eq!(m.row_view(0).label, "Spawn Inside");
        assert!(matches!(m.row_view(0).widget, Widget::Switch { on: true }));
        assert_eq!(m.row_view(1).label, "Super");
        assert!(matches!(m.row_view(1).widget, Widget::Link));
        assert_eq!(m.row_view(CATEGORY_COUNT).label, "Special Versions");
        for p in 1..=CATEGORY_COUNT {
            assert_eq!(m.row_view(p).label, PAGES[p].name);
            assert_eq!(m.fav_target_at(p), Some(Fav::Page(tabs::VEHICLES_BASE + p)));
        }
        assert_eq!(m.fav_target_at(0), Some(Fav::Row(SWITCH)));
    }
    #[test]
    fn browse_and_back() {
        let mut m = Menu::fake();
        m.page = tabs::VEHICLES_BASE;
        m.row = 1;
        m.press(ENTER);
        assert_eq!(m.page, SPAWN_PAGE);
        m.row = 1;
        m.press(ENTER);
        assert_eq!(m.page_name(), "Super");
        assert!(focus(&m).is_some());
        m.press(crate::keys::BACK);
        assert_eq!((m.page, m.row), (SPAWN_PAGE, 1));
        m.press(crate::keys::BACK);
        assert_eq!((m.page, m.row), (tabs::VEHICLES_BASE, 1));
        // Saved Vehicles link opens its page and Back returns to the link row.
        m.row = 5;
        m.press(ENTER);
        assert_eq!(m.page, tabs::VEHICLES_BASE + LOCAL_SAVED);
        m.press(crate::keys::BACK);
        assert_eq!((m.page, m.row), (tabs::VEHICLES_BASE, 5));
        // Last category too (old row 16).
        m.row = 1;
        m.press(ENTER);
        m.row = CATEGORY_COUNT;
        m.press(ENTER);
        assert_eq!(m.page_name(), "Special Versions");
        m.press(crate::keys::BACK);
        assert_eq!((m.page, m.row), (SPAWN_PAGE, CATEGORY_COUNT));
    }
    #[test]
    fn choices_cycle_and_toggles_persist() {
        let mut m = Menu::fake();
        m.page = tabs::VEHICLES_BASE + LOCAL_CURRENT;
        m.row = 4; // Engine
        m.press(LEFT);
        assert_eq!(m.tabs.vehicles.values[OPT_ENGINE], 1.0);
        assert_eq!(m.row_view(4).widget_text(), Some("Off".into()));
        m.press(RIGHT);
        assert_eq!(m.tabs.vehicles.values[OPT_ENGINE], 0.0);
        m.row = 6; // Doors: default Close All
        m.press(RIGHT);
        assert_eq!(m.tabs.vehicles.values[OPT_DOORS], 2.0);
        assert_eq!(choice_text(OPT_DOORS, 2.0), "Driver");
        // Toggles are switches; RIGHT/LEFT/ENTER change and mark dirty.
        m.page = tabs::VEHICLES_BASE + LOCAL_TOGGLES;
        m.row = 0; // No Vehicle Damage
        m.press(RIGHT);
        m.row = 2; // Auto Repair
        m.press(ENTER);
        m.row = 3; // Keep Clean
        m.press(ENTER);
        assert_eq!(m.tabs.vehicles.values[OPT_NO_DAMAGE], 1.0);
        assert_eq!(m.tabs.vehicles.values[OPT_AUTO_REPAIR], 1.0);
        assert_eq!(m.tabs.vehicles.values[OPT_KEEP_CLEAN], 1.0);
        assert!(m.tabs.vehicles.dirty);
        m.press(LEFT);
        assert_eq!(m.tabs.vehicles.values[OPT_KEEP_CLEAN], 0.0);
        assert_eq!(m.row_view(0).widget_text(), Some("On".into()));
        // Choices are not persisted; toggles are.
        let mut ini = String::new();
        TAB.save(&m, &mut ini);
        assert!(ini.contains("NoVehicleDamage = 1"));
        assert!(ini.contains("AutoRepair = 1"));
        assert!(ini.contains("KeepClean = 0"));
        assert!(ini.contains("SpawnInside = 1"));
        assert!(!ini.contains("\nEngine ="));
        assert!(!ini.contains("Lights ="));
        // Save to a temp ini and load back.
        let path =
            std::env::temp_dir().join(format!("modmenu-vehicles-test-{}.ini", std::process::id()));
        let _ = std::fs::remove_file(&path);
        crate::ini::update(&path, |s| TAB.save(&m, s)).unwrap();
        let mut m2 = Menu::fake();
        m2.live = false;
        TAB.load(&mut m2, &path);
        assert_eq!(m2.tabs.vehicles.values[OPT_NO_DAMAGE], 1.0);
        assert_eq!(m2.tabs.vehicles.values[OPT_AUTO_REPAIR], 1.0);
        assert_eq!(m2.tabs.vehicles.values[OPT_KEEP_CLEAN], 0.0);
        assert_eq!(m2.tabs.vehicles.values[OPT_KEEP_ENGINE], 0.0);
        assert_eq!(m2.tabs.vehicles.values[OPT_NO_GRAVITY], 0.0);
        assert!(m2.tabs.vehicles.inside);
        assert!(!m2.tabs.vehicles.dirty);
        let _ = std::fs::remove_file(&path);
    }
    #[test]
    fn garage_two_state_rows_use_switch_and_enter_toggles() {
        let mut m = Menu::fake();
        m.live = false;
        for (i, &t) in garage::ALL.iter().enumerate() {
            if retired_garage_tool(t) {
                continue;
            }
            let id = NEW_ROW + i;
            let view = TAB.row_view_by_id(&m, id).expect("garage view");
            if t.switch() {
                assert!(matches!(view.widget, Widget::Switch { .. }), "{t:?}");
                assert_eq!(t.text(0), "Off", "{t:?}");
                assert_eq!(t.text(1), "On", "{t:?}");
                let before = m.tabs.vehicles.garage[i];
                TAB.interact_row(&mut m, id, ENTER);
                let after = m.tabs.vehicles.garage[i];
                assert_eq!(after, 1 - before, "{t:?}");
                let expect = if after != 0 { "On" } else { "Off" };
                assert_eq!(
                    TAB.row_view_by_id(&m, id).unwrap().widget_text(),
                    Some(expect.into()),
                    "{t:?}"
                );
                TAB.interact_row(&mut m, id, ENTER);
                assert_eq!(m.tabs.vehicles.garage[i], before, "{t:?}");
            } else if t.count() > 0 && !matches!(t, Tool::Inspect | Tool::Save) {
                assert!(matches!(view.widget, Widget::Choice { .. }), "{t:?}");
            }
        }
        // The two-state choices that are not Off/On keep the arrow cycler.
        for &t in &[Tool::Glow, Tool::Route, Tool::Extras, Tool::Limit] {
            let view = TAB.row_view_by_id(&m, NEW_ROW + t as usize).unwrap();
            assert!(matches!(view.widget, Widget::Choice { .. }), "{t:?}");
        }
        // Enter on a multi-value Choice does not toggle it.
        let limit = NEW_ROW + Tool::Limit as usize;
        let before = m.tabs.vehicles.garage[Tool::Limit as usize];
        TAB.interact_row(&mut m, limit, ENTER);
        assert_eq!(m.tabs.vehicles.garage[Tool::Limit as usize], before);
    }

    #[test]
    fn choice_rows_cycle_on_left_right() {
        let mut m = Menu::fake();
        m.live = false;
        for &t in &[
            Tool::Livery,
            Tool::Extras,
            Tool::Boost,
            Tool::Limit,
            Tool::Route,
        ] {
            assert!(t.count() > 1 || t == Tool::Extras, "{t:?}");
            let id = NEW_ROW + t as usize;
            m.tabs.vehicles.garage[t as usize] = 0;
            TAB.interact_row(&mut m, id, RIGHT);
            assert_eq!(m.tabs.vehicles.garage[t as usize], 1, "{t:?}");
            TAB.interact_row(&mut m, id, LEFT);
            assert_eq!(m.tabs.vehicles.garage[t as usize], 0, "{t:?}");
        }
    }

    #[test]
    fn engine_row_switch_enter_toggles_and_directions_keep_meaning() {
        let mut m = Menu::fake();
        m.live = false;
        m.page = tabs::VEHICLES_BASE + LOCAL_CURRENT;
        m.row = 4; // Engine
        assert_eq!(m.row_view(4).widget_text(), Some("On".into()));
        assert!(matches!(m.row_view(4).widget, Widget::Switch { on: true }));
        m.press(ENTER);
        assert_eq!(m.tabs.vehicles.values[OPT_ENGINE], 1.0);
        assert_eq!(m.row_view(4).widget_text(), Some("Off".into()));
        assert!(matches!(m.row_view(4).widget, Widget::Switch { on: false }));
        m.press(ENTER);
        assert_eq!(m.tabs.vehicles.values[OPT_ENGINE], 0.0);
        assert_eq!(m.row_view(4).widget_text(), Some("On".into()));
        m.press(LEFT);
        assert_eq!(m.tabs.vehicles.values[OPT_ENGINE], 1.0);
        m.press(RIGHT);
        assert_eq!(m.tabs.vehicles.values[OPT_ENGINE], 0.0);
    }

    #[test]
    fn switch_rows_keep_ini_roundtrip_and_tokens_unchanged() {
        let mut m = Menu::fake();
        m.live = false;
        // Toggle new workshop switches in preview: they are session state only.
        for t in [
            Tool::Tyres,
            Tool::Belt,
            Tool::Bike,
            Tool::Wanted,
            Tool::Cabin,
        ] {
            let id = NEW_ROW + t as usize;
            TAB.interact_row(&mut m, id, ENTER);
            assert_eq!(m.tabs.vehicles.garage[t as usize], 1, "{t:?}");
            assert_eq!(
                Fav::decode(&Fav::Row(id).encode().unwrap()),
                Some(Fav::Row(id)),
                "{t:?}"
            );
        }
        // Persisted switches still round-trip through the same ini keys.
        m.tabs.vehicles.values[OPT_KEEP_CLEAN] = 1.0;
        m.tabs.vehicles.values[OPT_KEEP_ENGINE] = 1.0;
        m.tabs.vehicles.dirty = true;
        let mut ini = String::new();
        TAB.save(&m, &mut ini);
        assert!(ini.contains("KeepClean = 1"));
        assert!(ini.contains("KeepEngineRunning = 1"));
        for absent in ["Strip1 =", "Drift =", "SpawnMax =", "\nEngine ="] {
            assert!(!ini.contains(absent), "{absent}");
        }
        assert!(
            !ini.lines().any(|l| l.trim_start().starts_with("Tyres =")),
            "{ini}"
        );
        let path = std::env::temp_dir().join(format!(
            "modmenu-vehicles-switch-roundtrip-{}.ini",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        crate::ini::update(&path, |s| TAB.save(&m, s)).unwrap();
        let mut m2 = Menu::fake();
        m2.live = false;
        TAB.load(&mut m2, &path);
        assert_eq!(m2.tabs.vehicles.values[OPT_KEEP_CLEAN], 1.0);
        assert_eq!(m2.tabs.vehicles.values[OPT_KEEP_ENGINE], 1.0);
        assert_eq!(m2.tabs.vehicles.garage[Tool::Strip1 as usize], 0);
        // Retired Strip rows are not shown, labelled or favoritable; the
        // enum/ALL positions stay stable for later row ids.
        assert_eq!(Tool::Strip1 as usize, 4);
        assert_eq!(Tool::Glow as usize, 3);
        assert_eq!(Fav::decode("row:Vehicles.WorkshopStrip1"), None);
        assert_eq!(Fav::decode("row:Vehicles.WorkshopStrip4"), None);
        assert_eq!(Fav::decode("row:Vehicles.WorkshopPower"), None);
        assert_eq!(Fav::decode("row:Vehicles.WorkshopRainbow"), None);
        assert_eq!(TAB.row_view_by_id(&m, NEW_ROW + Tool::Power as usize), None);
        assert_eq!(TAB.row_view_by_id(&m, NEW_ROW + Tool::Rainbow as usize), None);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn load_accepts_switch_spellings() {
        let path =
            std::env::temp_dir().join(format!("modmenu-vehicles-load-{}.ini", std::process::id()));
        let _ = std::fs::remove_file(&path);
        crate::ini::update(&path, |s| {
            s.push_str(
                "[Vehicles]\nSpawnInside = false\nNoVehicleDamage = 1\nAutoRepair = true\nKeepClean = off\nKeepEngineRunning = on\nNoVehicleGravity = 0\n",
            );
        })
        .unwrap();
        let mut m = Menu::fake();
        TAB.load(&mut m, &path);
        assert!(!m.tabs.vehicles.inside);
        assert_eq!(m.tabs.vehicles.values[OPT_NO_DAMAGE], 1.0);
        assert_eq!(m.tabs.vehicles.values[OPT_AUTO_REPAIR], 1.0);
        assert_eq!(m.tabs.vehicles.values[OPT_KEEP_CLEAN], 0.0);
        assert_eq!(m.tabs.vehicles.values[OPT_KEEP_ENGINE], 1.0);
        assert_eq!(m.tabs.vehicles.values[OPT_NO_GRAVITY], 0.0);
        assert!(!m.tabs.vehicles.dirty);
        let _ = std::fs::remove_file(&path);
    }
    #[test]
    fn save_confirm_flow_arms_confirms_times_out_and_cancels() {
        let mut c = SaveConfirm::default();
        let t0 = Instant::now();
        assert!(!c.is_armed(t0));

        // Single ENTER press arms, does not execute.
        assert_eq!(c.on_key(ENTER, t0), ConfirmStep::Armed);
        assert!(c.is_armed(t0));
        assert!(c.is_armed(t0 + Duration::from_millis(2900)));

        // Second ENTER within 3 s confirms and disarms.
        assert_eq!(
            c.on_key(ENTER, t0 + Duration::from_secs(2)),
            ConfirmStep::Confirmed
        );
        assert!(!c.is_armed(t0 + Duration::from_secs(2)));

        // Timeout (> 3 s) cancels: pressing ENTER after 3 s only arms again, never confirms.
        assert_eq!(c.on_key(ENTER, t0), ConfirmStep::Armed);
        assert!(!c.is_armed(t0 + Duration::from_secs(3)));
        assert_eq!(
            c.on_key(ENTER, t0 + Duration::from_secs(4)),
            ConfirmStep::Armed
        );

        // Any other key cancels immediately.
        assert_eq!(c.on_key(LEFT, t0 + Duration::from_secs(4)), ConfirmStep::Cancelled);
        assert!(!c.is_armed(t0 + Duration::from_secs(4)));
        assert_eq!(c.on_key(ENTER, t0 + Duration::from_secs(4)), ConfirmStep::Armed);
        assert_eq!(c.on_key(RIGHT, t0 + Duration::from_secs(4)), ConfirmStep::Cancelled);
        assert!(!c.is_armed(t0 + Duration::from_secs(4)));

        // Menu integration: first press shows prompt, leaving the row hides/cancels it.
        SAVE_CONFIRM_CANCEL.store(false, Ordering::Release);
        let mut m = Menu::fake();
        m.page = tabs::VEHICLES_BASE + LOCAL_OWNERSHIP;
        let save_row = 2;
        m.row = save_row;
        assert_eq!(m.row_view(save_row).label, "Make It Mine (changes save)");
        m.press(ENTER);
        assert_eq!(m.row_view(save_row).label, SAVE_CONFIRM_PROMPT);
        m.press(crate::keys::UP);
        TAB.poll_session(&mut m);
        m.press(crate::keys::DOWN);
        assert_eq!(m.row_view(save_row).label, "Make It Mine (changes save)");
    }

    #[test]
    fn ownership_rows_map_to_requests_and_retired_rows_are_dropped() {
        use crate::vehicle_tools::garage::{OwnershipRoute, ownership_route};
        let ownership_page = LOCAL_OWNERSHIP;
        let expected = [
            (Tool::Theft, OwnershipRoute::Native(Tool::Theft)),
            (Tool::Wanted, OwnershipRoute::Native(Tool::Wanted)),
            (Tool::Save, OwnershipRoute::Save),
        ];
        let m = Menu::fake();
        assert_eq!(TAB.count(&m, ownership_page), 3);
        for (row, (tool, route)) in expected.iter().enumerate() {
            let id = TAB.index(&m, ownership_page, row);
            assert_eq!(garage_tool(id), Some(*tool), "row {row}");
            assert_eq!(TAB.row_label(id), Some(tool.label()), "row {row}");
            assert_eq!(ownership_route(*tool), Some(*route), "row {row}");
        }
        // Retired tools keep their enum / ALL positions (stable ids) but are
        // not owned, labelled, encoded or decoded any more.
        for t in [Tool::Claim, Tool::Inspect] {
            let id = NEW_ROW + t as usize;
            assert!(!TAB.owns_row(id), "{t:?}");
            assert_eq!(TAB.row_label(id), None, "{t:?}");
            assert!(TAB.row_view_by_id(&m, id).is_none(), "{t:?}");
            assert_eq!(Fav::Row(id).encode(), None, "{t:?}");
            assert_eq!(
                Fav::decode(&format!("row:Vehicles.Workshop{t:?}")),
                None,
                "{t:?}"
            );
        }
        // Row ids are positions in Tool; favourites and binds are saved as name tokens, never numbers.
        assert_eq!(NEW_ROW + Tool::Save as usize, SAVE_ROW_ID);
        assert_eq!(Tool::Claim as usize, 19);
        assert_eq!(Tool::Inspect as usize, 22);
        assert_eq!(Tool::Save as usize, 23);
        assert_eq!(Tool::Explode as usize, 25);
        assert_eq!(Tool::Route as usize, 29);
        for t in [Tool::Primary, Tool::Glow, Tool::Livery, Tool::Tank, Tool::Route] {
            assert_eq!(ownership_route(t), None, "{t:?}");
        }
    }

    #[test]
    fn retired_ownership_favorites_and_binds_are_dropped_gracefully() {
        let livery = Fav::Row(NEW_ROW + Tool::Livery as usize);
        let favs = crate::menu::decode_favorites(
            "row:Vehicles.WorkshopRemote,row:Vehicles.WorkshopClaim,row:Vehicles.WorkshopInspect,row:Vehicles.WorkshopLivery",
        );
        assert_eq!(favs, vec![livery]);
        assert_eq!(Fav::decode("row:Vehicles.WorkshopRemote"), None);
        let mut m = Menu::fake();
        m.load_binds(vec![
            ("row:Vehicles.WorkshopRemote".into(), "key:R".into()),
            ("row:Vehicles.WorkshopClaim".into(), "key:J".into()),
            ("row:Vehicles.WorkshopInspect".into(), "key:N".into()),
            ("row:Vehicles.WorkshopLivery".into(), "key:M".into()),
        ]);
        assert_eq!(m.binds.rows.len(), 1, "binds={:?}", m.binds.rows);
        assert_eq!(m.binds.rows[0].target, livery);
        assert!(m.binds.get(Fav::Row(NEW_ROW + Tool::Claim as usize)).is_none());
        assert!(m.binds.get(Fav::Row(NEW_ROW + Tool::Inspect as usize)).is_none());
        assert!(m.binds.get(livery).is_some(), "binds={:?}", m.binds.rows);
        // The retired labels are not owned/labelled anywhere any more.
        for row in 0..TAB.count(&m, LOCAL_OWNERSHIP) {
            let label = TAB.row_view(&m, LOCAL_OWNERSHIP, row).label;
            assert!(!label.contains("Mark Owned") && !label.contains("Inspect Garage"), "{label}");
        }
        // Removed Last Vehicle Lock is gone from every page and token namespace.
        for page in 0..PAGE_COUNT {
            if !is_table(page) && page != LOCAL_VEHICLES {
                continue;
            }
            for row in 0..TAB.count(&m, page) {
                let label = TAB.row_view(&m, page, row).label;
                assert_ne!(label, "Last Vehicle Lock", "page {page} row {row}");
            }
        }
        assert!(!TAB.owns_row(NEW_ROW + 22));
    }

    #[test]
    fn ownership_status_messages_are_mapped_and_translated() {
        use crate::i18n::{Language, tr};
        use crate::vehicle_tools::garage::{owner, STATUS_MSG_LIST};
        assert_eq!(
            owner::failure_status("no free garage spot to park existing active car; nothing changed"),
            "Garage full: free a garage spot first"
        );
        assert_eq!(
            owner::failure_status("no free personal vehicle slot under personal storage; nothing changed"),
            "Garage full: free a garage spot first"
        );
        assert_eq!(
            owner::failure_status("player is on foot; enter a vehicle as driver first"),
            "Get in a vehicle as driver first"
        );
        assert_eq!(owner::failure_status("must be in the driver seat"), "Must be in the driver seat");
        assert_eq!(
            owner::failure_status("mission vehicle refused"),
            "Mission vehicle cannot be changed"
        );
        assert_eq!(
            owner::failure_status("vehicle is already active personal car (car_id=0x1234)"),
            "Vehicle is already your active personal car"
        );
        assert_eq!(
            owner::failure_status("some later write error"),
            "Make It Mine failed: see ModMenu.log"
        );
        for lang in Language::ALL {
            for msg in STATUS_MSG_LIST {
                let shown = tr(lang, msg);
                assert!(!shown.is_empty(), "{lang:?} {msg}");
                if lang != Language::En {
                    assert_ne!(shown, msg, "{lang:?} missing translation for {msg}");
                }
            }
        }
        // The message is shown as the Save row's subtitle on the Ownership page.
        let mut m = Menu::fake();
        m.page = tabs::VEHICLES_BASE + LOCAL_OWNERSHIP;
        let row = ownership_save_row();
        assert_eq!(row, 2);
        assert_eq!(TAB.subtitle(&m, row), None);
        m.tabs.vehicles.owner_status = Some("Garage full: free a garage spot first");
        assert_eq!(TAB.subtitle(&m, row), Some("Garage full: free a garage spot first"));
        assert_eq!(TAB.subtitle(&m, 0), None);
        assert_eq!(TAB.row_label(CLEAN_STOLEN_ROW), Some("Clean Stolen Vehicle"));
        assert_eq!(TAB.index(&m, LOCAL_OWNERSHIP, 0), CLEAN_STOLEN_ROW);
        // Neon page now shows only Underglow; retired Strip rows are absent.
        m.page = tabs::VEHICLES_BASE + LOCAL_NEON;
        assert_eq!(TAB.count(&m, LOCAL_NEON), 1);
        assert_eq!(TAB.row_view(&m, LOCAL_NEON, 0).label, "Underglow");
        assert_eq!(TAB.subtitle(&m, 0), None);
        for row in 1..=4 {
            assert_eq!(TAB.subtitle(&m, row), None);
        }
        for t in [Tool::Strip1, Tool::Strip2, Tool::Strip3, Tool::Strip4] {
            assert!(retired_garage_tool(t), "{t:?}");
            assert!(!TAB.owns_row(NEW_ROW + t as usize), "{t:?}");
            assert_eq!(TAB.row_label(NEW_ROW + t as usize), None, "{t:?}");
            assert_eq!(
                Fav::decode(&format!("row:Vehicles.Workshop{t:?}")),
                None,
                "{t:?}"
            );
        }
    }

    #[test]
    fn preview_card_keeps_frame_without_thumb() {
        let h = preview::model_hash("furia");
        crate::thumbs::cache::remove_override(h);
        let mut m = Menu::fake();
        m.page = tabs::VEHICLES_BASE + 1;
        m.row = 2; // Furia
        let placeholder = crate::tabs::preview_card(&m).expect("card without picture");
        assert_eq!(placeholder.image_key, None);
        let h_no_thumb = crate::ui::height(&m);

        let jpg = crate::thumbs::wic::generate_sample_thumb_jpeg().unwrap();
        crate::thumbs::cache::set_override(h, jpg);
        let card = crate::tabs::preview_card(&m).expect("card with thumb");
        assert_eq!(card.image_key, Some(h));
        assert_eq!(card.model_name, "furia");
        assert_eq!(card.title, "Furia");
        assert_eq!(card.subtitle, "Super");
        assert_eq!(
            card,
            PreviewCard {
                image_key: card.image_key,
                ..placeholder
            }
        );
        assert_eq!(crate::ui::height(&m), h_no_thumb);
        crate::thumbs::cache::remove_override(h);
    }

    #[test]
    fn nitro_and_bulletproof_tyres_roundtrip_rows_tokens_and_reset() {
        let mut m = Menu::fake();
        m.live = false;
        m.page = tabs::VEHICLES_BASE + LOCAL_TOGGLES;
        m.row = 10;
        assert_eq!(m.row_view(10).label, "Nitro");
        assert!(matches!(m.row_view(10).widget, Widget::Switch { on: false }));
        assert_eq!(TAB.subtitle(&m, 10), None);
        assert_eq!(TAB.subtitle(&m, 0), None);
        m.press(ENTER);
        assert_eq!(m.tabs.vehicles.values[OPT_NITRO], 1.0);
        assert!(matches!(m.row_view(10).widget, Widget::Switch { on: true }));
        m.row = 11;
        assert_eq!(m.row_view(11).label, "Bulletproof Tyres");
        m.press(RIGHT);
        assert_eq!(m.tabs.vehicles.values[OPT_BULLETPROOF_TYRES], 1.0);
        assert!(m.tabs.vehicles.dirty);
        for (opt, key) in [(OPT_NITRO, "Nitro"), (OPT_BULLETPROOF_TYRES, "BulletproofTyres")] {
            let id = TOOL_BASE + opt;
            assert_eq!(TAB.index(&m, LOCAL_TOGGLES, 9 + (opt - OPT_NITRO) + 1), id);
            assert!(TAB.owns_row(id));
            assert_eq!(TAB.row_label(id), Some(TOOL_LABELS[opt]));
            assert_eq!(TAB.encode_row(id), Some(format!("row:Vehicles.{key}")));
            assert_eq!(TAB.decode_row("Vehicles", key), Some(id));
            assert_eq!(Fav::decode(&format!("row:Vehicles.{key}")), Some(Fav::Row(id)));
            assert_eq!(TAB.value_at(&m, id), Some(1.0));
            assert!(!TAB.is_action(&m, id));
        }
        m.load_binds(vec![
            ("row:Vehicles.Nitro".into(), "key:G".into()),
            ("row:Vehicles.BulletproofTyres".into(), "key:H".into()),
        ]);
        assert!(m.binds.get(Fav::Row(TOOL_BASE + OPT_NITRO)).is_some());
        assert!(m.binds.get(Fav::Row(TOOL_BASE + OPT_BULLETPROOF_TYRES)).is_some());
        m.interact_bound_row(TOOL_BASE + OPT_NITRO, ENTER, "key");
        assert_eq!(m.tabs.vehicles.values[OPT_NITRO], 0.0);

        let mut ini = String::new();
        m.tabs.vehicles.values[OPT_NITRO] = 1.0;
        TAB.save(&m, &mut ini);
        assert!(ini.contains("Nitro = 1"), "{ini}");
        assert!(ini.contains("BulletproofTyres = 1"), "{ini}");
        let path = std::env::temp_dir().join(format!(
            "modmenu-vehicles-extras-roundtrip-{}.ini",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        crate::ini::update(&path, |s| TAB.save(&m, s)).unwrap();
        let mut m2 = Menu::fake();
        m2.live = false;
        TAB.load(&mut m2, &path);
        assert_eq!(m2.tabs.vehicles.values[OPT_NITRO], 1.0);
        assert_eq!(m2.tabs.vehicles.values[OPT_BULLETPROOF_TYRES], 1.0);
        assert_eq!(m2.tabs.vehicles.values[OPT_NO_DAMAGE], 0.0);
        assert!(!m2.tabs.vehicles.dirty);
        TAB.reset_defaults(&mut m2);
        assert_eq!(m2.tabs.vehicles.values[OPT_NITRO], 0.0);
        assert_eq!(m2.tabs.vehicles.values[OPT_BULLETPROOF_TYRES], 0.0);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn invincible_engine_row_page_ini_reset_tokens_and_search() {
        let mut m = Menu::fake();
        m.live = false;
        // Directly below No Vehicle Damage on Toggles; appended id, default off, no description.
        assert_eq!(OPT_INVINCIBLE_ENGINE, OPT_COUNT - 1);
        assert_eq!(rows(LOCAL_TOGGLES).nth(1), Some(Opt(OPT_INVINCIBLE_ENGINE)));
        assert_eq!(rows(LOCAL_TOGGLES).next(), Some(Opt(OPT_NO_DAMAGE)));
        assert_eq!(TOOL_KINDS[OPT_INVINCIBLE_ENGINE], ToolKind::Switch);
        assert_eq!(TOOL_LABELS[OPT_INVINCIBLE_ENGINE], "Invincible Engine");
        assert_eq!(TOOL_KEYS[OPT_INVINCIBLE_ENGINE], "InvincibleEngine");
        assert_eq!(m.tabs.vehicles.values[OPT_INVINCIBLE_ENGINE], 0.0);
        m.page = tabs::VEHICLES_BASE + LOCAL_TOGGLES;
        assert_eq!(TAB.subtitle(&m, 1), None);
        // Old ids are unchanged; saved favourites and binds are tokens, not numbers.
        assert_eq!(OPT_BULLETPROOF_TYRES, 16);
        assert_eq!(TAB.encode_row(TOOL_BASE + OPT_INVINCIBLE_ENGINE), Some("row:Vehicles.InvincibleEngine".into()));
        assert_eq!(Fav::decode("row:Vehicles.InvincibleEngine"), Some(Fav::Row(TOOL_BASE + OPT_INVINCIBLE_ENGINE)));
        assert_eq!(Fav::decode("row:Vehicles.NoVehicleDamage"), Some(Fav::Row(TOOL_BASE + OPT_NO_DAMAGE)));
        assert_eq!(Fav::decode("row:Vehicles.BulletproofTyres"), Some(Fav::Row(TOOL_BASE + OPT_BULLETPROOF_TYRES)));
        m.load_binds(vec![("row:Vehicles.InvincibleEngine".into(), "key:J".into())]);
        assert!(m.binds.get(Fav::Row(TOOL_BASE + OPT_INVINCIBLE_ENGINE)).is_some());
        m.interact_bound_row(TOOL_BASE + OPT_INVINCIBLE_ENGINE, ENTER, "key");
        assert_eq!(m.tabs.vehicles.values[OPT_INVINCIBLE_ENGINE], 1.0);
        assert!(m.tabs.vehicles.dirty);
        // ini round trip, then reset.
        let path = std::env::temp_dir().join(format!("modmenu-vehicles-ie-{}.ini", std::process::id()));
        let _ = std::fs::remove_file(&path);
        crate::ini::update(&path, |s| TAB.save(&m, s)).unwrap();
        assert!(std::fs::read_to_string(&path).unwrap().contains("InvincibleEngine = 1"));
        let mut m2 = Menu::fake();
        m2.live = false;
        TAB.load(&mut m2, &path);
        assert_eq!(m2.tabs.vehicles.values[OPT_INVINCIBLE_ENGINE], 1.0);
        assert_eq!(m2.tabs.vehicles.values[OPT_NO_DAMAGE], 0.0);
        TAB.reset_defaults(&mut m2);
        assert_eq!(m2.tabs.vehicles.values[OPT_INVINCIBLE_ENGINE], 0.0);
        let _ = std::fs::remove_file(&path);
        // Search finds the row exactly once.
        let mut m = Menu::fake();
        m.row = m.home_index("Search");
        m.press(ENTER);
        for c in b"INVINCIBLE ENGINE" {
            assert!(m.type_key(*c as u32));
        }
        let target = Fav::Row(TOOL_BASE + OPT_INVINCIBLE_ENGINE);
        assert_eq!((1..m.count()).filter(|&r| m.fav_target_at(r) == Some(target)).count(), 1);
    }

    #[test]
    fn removed_reduced_grip_and_max_power_on_spawn_are_gone_and_old_entries_ignored() {
        let mut m = Menu::fake();
        m.live = false;
        for page in LOCAL_VEHICLES..PAGE_COUNT {
            m.page = tabs::VEHICLES_BASE + page;
            for r in 0..m.count() {
                let l = m.row_view(r).label;
                assert!(l != "Reduced Grip" && l != "Max Power on Spawn", "{l} on page {page}");
            }
        }
        for gone in ["WorkshopDrift", "WorkshopSpawnMax"] {
            assert_eq!(Fav::decode(&format!("row:Vehicles.{gone}")), None, "{gone}");
        }
        let mut m = Menu::fake();
        m.row = m.home_index("Search");
        m.press(ENTER);
        for c in b"GRIP" {
            assert!(m.type_key(*c as u32));
        }
        assert!((1..m.count()).all(|r| m.row_view(r).label != "Reduced Grip"));
        // Old binds and ini keys are skipped; neighbours still load.
        m.load_binds(vec![
            ("row:Vehicles.WorkshopDrift".into(), "key:J".into()),
            ("row:Vehicles.WorkshopSpawnMax".into(), "key:K".into()),
            ("row:Vehicles.Nitro".into(), "key:G".into()),
        ]);
        assert!(m.binds.get(Fav::Row(TOOL_BASE + OPT_NITRO)).is_some());
        let path = std::env::temp_dir().join(format!("modmenu-vehicles-removed-{}.ini", std::process::id()));
        let _ = std::fs::remove_file(&path);
        crate::ini::update(&path, |s| {
            s.push_str("[Vehicles]\nDrift = 1\nSpawnMax = 1\nNoVehicleDamage = 1\nNitro = 1\n");
        })
        .unwrap();
        let mut m2 = Menu::fake();
        m2.live = false;
        TAB.load(&mut m2, &path);
        assert_eq!(m2.tabs.vehicles.values[OPT_NO_DAMAGE], 1.0);
        assert_eq!(m2.tabs.vehicles.values[OPT_NITRO], 1.0);
        assert!(!m2.tabs.vehicles.dirty);
        let mut out = String::new();
        m2.tabs.vehicles.dirty = true;
        TAB.save(&m2, &mut out);
        assert!(!out.contains("Drift") && !out.contains("SpawnMax"), "{out}");
        let _ = std::fs::remove_file(&path);
    }
}

#[cfg(test)]
trait WidgetText {
    fn widget_text(&self) -> Option<String>;
}
#[cfg(test)]
impl WidgetText for RowView {
    fn widget_text(&self) -> Option<String> {
        match &self.widget {
            Widget::Choice { text } => Some(text.clone()),
            Widget::Switch { on } => Some(if *on { "On" } else { "Off" }.into()),
            _ => None,
        }
    }
}
