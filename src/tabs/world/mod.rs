//! World controls. Only the script fiber consumes commands and owns game objects.
pub(crate) mod clear;
mod density;
pub(crate) mod esp;
mod filters;
pub(crate) mod flood;
mod game;
pub(crate) use game::sandbox_guards;
pub(crate) mod missions;
mod modes;
mod weather_catalog;
use crate::{
    core::tab::*,
    keys::{ENTER, LEFT, RIGHT},
    menu::{Fav, Menu},
    tabs,
};
use Op::*;
use std::sync::Mutex;
use windows::Win32::Foundation::HMODULE;

const PAGES: &[PageDef] = &[
    PageDef::new("World", "MODS / WORLD", false),
    PageDef::new("Time", "WORLD / TIME", false),
    PageDef::new("Weather", "WORLD / WEATHER", false),
    PageDef::new("NPCs", "WORLD / NPCs", false),
    PageDef::new("Bodyguards", "WORLD / BODYGUARDS", false),
    PageDef::new(
        "Traffic & Population",
        "WORLD / TRAFFIC & POPULATION",
        false,
    ),
    PageDef::new("Physics", "WORLD / PHYSICS", false),
    PageDef::new("ESP", "WORLD / ESP", false),
    PageDef::new("Clean Up", "WORLD / CLEAN UP", false),
    PageDef::new("Sky", "WORLD / WEATHER / SKY", false),
    PageDef::new("Effects", "WORLD / WEATHER / EFFECTS", false),
    PageDef::new("Filters", "WORLD / FILTERS", false),
    PageDef::new("Missions", "MODS / MISSIONS", false),
    PageDef::new("Chapter 1", "MISSIONS / CHAPTER 1", false),
    PageDef::new("Chapter 2", "MISSIONS / CHAPTER 2", false),
    PageDef::new("Chapter 3", "MISSIONS / CHAPTER 3", false),
    PageDef::new("Chapter 4", "MISSIONS / CHAPTER 4", false),
    PageDef::new("Chapter 5", "MISSIONS / CHAPTER 5", false),
    PageDef::new("Other Missions", "MISSIONS / OTHER MISSIONS", false),
    PageDef::new("Mission", "MISSIONS / MISSION", false),
];
pub const PAGE_COUNT: usize = PAGES.len();
const WEATHER_PAGE: usize = 2;
const PHYSICS_PAGE: usize = 6;
const ESP_PAGE: usize = 7;
const CLEANUP_PAGE: usize = 8;
const SKY_PAGE: usize = 9;
const EFFECTS_PAGE: usize = 10;
const FILTERS_PAGE: usize = 11;
const FILTER_LINK_ROW: usize = 7;
// NPCs page (Model + Spawn NPC) hidden for now, user 2026-12-18; the Spawner covers it.
const LINKS: [&str; 9] = [
    "Time",
    "Weather",
    "Bodyguards",
    "Traffic & Population",
    "Physics",
    "ESP",
    "Clean Up",
    "Filters",
    "Spawner",
];
const LINK_PAGES: [usize; 8] = [1, 2, 4, 5, 6, 7, 8, FILTERS_PAGE];
const WEATHER_LINKS: [&str; 2] = ["Sky", "Effects"];
const WEATHER_LINK_PAGES: [usize; 2] = [SKY_PAGE, EFFECTS_PAGE];
fn page_links(p: usize) -> Option<&'static [&'static str]> {
    match p {
        0 => Some(&LINKS),
        WEATHER_PAGE => Some(&WEATHER_LINKS),
        _ => None,
    }
}
fn link_target(p: usize, r: usize) -> Option<usize> {
    match p {
        0 if r == LINKS.len() - 1 => Some(tabs::spawner::root()),
        0 => LINK_PAGES.get(r).map(|p| tabs::WORLD_BASE + p),
        WEATHER_PAGE => WEATHER_LINK_PAGES.get(r).map(|p| tabs::WORLD_BASE + p),
        _ => None,
    }
}
// Section headers per page: (title, first row). Rows keep their order.
fn section_starts(p: usize) -> &'static [(&'static str, usize)] {
    match p {
        0 => &[("Environment", 0), ("People & Traffic", 2), ("Tools", 4), ("Create", 8)],
        1 => &[("Clock", 0), ("Time of Day", 2), ("Time Flow", 6)],
        4 => &[("Setup", 0), ("Actions", 4)],
        5 => &[("Density", 0), ("Chaos", 2)],
        CLEANUP_PAGE => &[("Clean Up", 0), ("Map", 2)],
        _ => &[],
    }
}
const GUARD_WEAPONS: [&str; 6] = [
    "Duke 1922", "AdB PD-90", "Service Assault Rifle", "Field Shotgun", "Fairview FF-50", "Unarmed",
];

fn guard_weapon(index: usize) -> Option<u32> {
    let name = GUARD_WEAPONS[index];
    crate::weapons::data::WEAPONS.iter().find(|w| w.name == name).map(|w| w.hash)
}

fn model_index(i: usize) -> usize {
    i.min(MODELS.len() - 1)
}

const MODELS: [(&str, &str); 2] = [
    ("Male", "a_m_m_aa_corporate_formal_mixed_high_00"),
    ("Female", "a_f_m_aa_corporate_formal_mixed_high_00"),
];
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
enum Op {
    Hour,
    Minute,
    Morning,
    Noon,
    Evening,
    Night,
    Freeze,
    Rate,
    Sky,
    Persist,
    Clear,
    Model,
    Spawn,
    GuardModel,
    Count,
    Equipment,
    Immune,
    Recruit,
    Dismiss,
    Traffic,
    People,
    Gravity,
    Speed,
    Reset,
    SeaLevel,
    ClearRadius,
    ClearArea,
    EspEnabled,
    EspShow,
    EspRange,
    EspHealthBar,
    EspLabels,
    EspColour,
    FreezeTraffic,
    RiotMode,
    RevealMap,
    WeatherGroup,
    Rain,
    Wind,
    Snow,
    SnowDay,
    Lightning,
    WeatherReset,
    NightVision,
    ThermalVision,
    Blackout,
    ScreenFilter,
}
const OPS: &[Op] = &[
    Hour, Minute, Morning, Noon, Evening, Night, Freeze, Rate, Sky, Persist, Clear, Model, Spawn, GuardModel, Count, Equipment, Immune, Recruit, Dismiss, Traffic,
    People, Gravity, Speed, Reset, SeaLevel, ClearRadius, ClearArea,
    EspEnabled, EspShow, EspRange, EspHealthBar, EspLabels, EspColour,
    FreezeTraffic, RiotMode, RevealMap, WeatherGroup, Rain, Wind, Snow, SnowDay, Lightning, WeatherReset,
    NightVision, ThermalVision, Blackout, ScreenFilter,
];
const LABEL: [&str; OPS.len()] = [
    "Hour",
    "Minute",
    "Morning  07:00",
    "Noon  12:00",
    "Evening  18:00",
    "Night  00:00",
    "Freeze Time",
    "Clock Speed",
    "Weather Type",
    "Keep Weather",
    "Release Weather",
    "Character",
    "Spawn NPC",
    "Guard Model",
    "Group Size",
    "Equipment",
    "Invincible Guards",
    "Recruit Guards",
    "Dismiss All",
    "Traffic",
    "Population",
    "Gravity",
    "Game Speed",
    "Reset World",
    "Sea Level",
    "Clear Area Radius",
    "Clear Nearby Area",
    "ESP",
    "Show",
    "Range",
    "Health Bar",
    "Labels",
    "Colour",
    "Freeze Traffic & Peds",
    "Riot Mode",
    "Reveal Map (saved in game)",
    "Category",
    "Rain",
    "Wind",
    "Snow",
    "Snow Day",
    "Lightning Strike",
    "Back to Normal Weather",
    "Night Vision",
    "Thermal Vision",
    "Blackout",
    "Screen Filter",
];
pub(super) const WEATHER_GROUPS: [&str; 7] = [
    "Main", "Classic", "Winter", "Spring", "Summer", "Autumn", "Mission",
];
pub(super) const RAIN_CHOICES: [&str; 6] = [
    "Weather Decides",
    "None",
    "Drizzle",
    "Light Rain",
    "Rain",
    "Heavy Rain",
];
pub(super) const WIND_CHOICES: [&str; 6] = [
    "Weather Decides",
    "Calm",
    "Breeze",
    "Windy",
    "Strong",
    "Gale",
];
pub(super) const SNOW_CHOICES: [&str; 6] = [
    "Off",
    "Flurries",
    "Light Snow",
    "Medium Snow",
    "Heavy Snow",
    "Blizzard",
];
const ESP_START: usize = EspEnabled as usize;
const ESP_OPS: [Op; 6] = [
    EspEnabled,
    EspShow,
    EspRange,
    EspHealthBar,
    EspLabels,
    EspColour,
];
const FILTER_OPS: [Op; 4] = [NightVision, ThermalVision, Blackout, ScreenFilter];
fn esp_n(op: Op) -> usize {
    match op {
        EspEnabled | EspHealthBar => 2,
        EspShow => esp::SHOWS.len(),
        EspRange => esp::RANGES.len(),
        EspLabels => esp::LABELS.len(),
        EspColour => esp::COLOURS.len(),
        _ => 0,
    }
}
const TIME_ROWS: [Op; 8] = [Hour, Minute, Morning, Noon, Evening, Night, Freeze, Rate];
// World > Weather is a hub: Sky holds the weather choice/state, Effects holds
// the weather modifiers. Release Weather (Clear) stays a stable hidden Op; the
// Keep Weather switch off performs the same release. Snow and Snow Day are
// hidden legacy Ops too: the build has no native snow precipitation/ground
// snow (only hail pellets), so the honest Effects page exposes Rain, Wind and
// Lightning until a real snow code patch is approved.
const SKY_ROWS: [Op; 4] = [WeatherGroup, Sky, Persist, WeatherReset];
const EFFECTS_ROWS: [Op; 3] = [Rain, Wind, Lightning];
#[allow(dead_code)]
const NPC_ROWS: [Op; 2] = [Model, Spawn];
const GUARD_ROWS: [Op; 6] = [GuardModel, Count, Equipment, Immune, Recruit, Dismiss];
const TRAFFIC_ROWS: [Op; 4] = [Traffic, People, FreezeTraffic, RiotMode];
// Sea Level and Reset World moved here from the hub; Clean Up has its own page.
const PHYSICS_ROWS: [Op; 4] = [Gravity, Speed, SeaLevel, Reset];
const CLEANUP_ROWS: [Op; 3] = [ClearRadius, ClearArea, RevealMap];
const PAGE_ROWS: [&[Op]; FILTERS_PAGE + 1] = [
    &[],
    &TIME_ROWS,
    &[],
    &[], // hidden NPCs page, NPC_ROWS kept for re-enabling
    &GUARD_ROWS,
    &TRAFFIC_ROWS,
    &PHYSICS_ROWS,
    &ESP_OPS,
    &CLEANUP_ROWS,
    &SKY_ROWS,
    &EFFECTS_ROWS,
    &FILTER_OPS,
];
fn page_ops(p: usize) -> &'static [Op] {
    PAGE_ROWS.get(p).copied().unwrap_or(&[])
}
const BASE: usize = tabs::ROW_BASE_WORLD;
pub const ROW_COUNT: usize = OPS.len();
/// Remaining saved options: (row, ini key, lowest value, highest value).
const SAVED_MORE: [(Op, &str, usize, usize); 14] = [
    (Freeze, "FreezeTime", 0, 1),
    (Rate, "ClockSpeed", 0, 4),
    (Speed, "GameSpeed", 1, 4),
    (SeaLevel, "SeaLevel", 0, flood::CHOICES.len() - 1),
    (Persist, "KeepWeather", 0, u32::MAX as usize),
    (Rain, "Rain", 0, RAIN_CHOICES.len() - 1),
    (Wind, "Wind", 0, WIND_CHOICES.len() - 1),
    (FreezeTraffic, "FreezeTraffic", 0, 1),
    (RiotMode, "RiotMode", 0, 1),
    (ClearRadius, "ClearRadius", 0, clear::RADIUS_CHOICES.len() - 1),
    (GuardModel, "GuardModel", 0, MODELS.len() - 1),
    (Count, "GuardCount", 0, 3),
    (Equipment, "GuardEquipment", 0, GUARD_WEAPONS.len() - 1),
    (Immune, "GuardInvincible", 0, 1),
];
#[derive(Clone, PartialEq)]
pub struct State {
    values: [usize; ROW_COUNT],
    saved_density: [usize; 2],
    saved_esp: [usize; 6],
    saved_filters: [usize; 4],
    saved_more: [usize; SAVED_MORE.len()],
    /// Hash of the weather held by Keep Weather, 0 = off. `Sky` is only an
    /// index into a list the game provides late, so the hash is what is saved.
    kept_weather: u32,
    ready: [bool; ROW_COUNT],
    skies: Vec<(u32, String)>,
    guards: usize,
    pub(super) reveal_armed: bool,
}
impl std::ops::Index<Op> for State {
    type Output = usize;
    fn index(&self, op: Op) -> &usize {
        &self.values[op as usize]
    }
}
impl std::ops::IndexMut<Op> for State {
    fn index_mut(&mut self, op: Op) -> &mut usize {
        &mut self.values[op as usize]
    }
}
impl Default for State {
    fn default() -> Self {
        let mut s = Self {
            values: [0; ROW_COUNT],
            saved_density: [1, 1],
            saved_esp: esp::DEFAULTS,
            saved_filters: [0; 4],
            saved_more: [0; SAVED_MORE.len()],
            kept_weather: 0,
            ready: [false; ROW_COUNT],
            skies: Vec::new(),
            guards: 0,
            reveal_armed: false,
        };
        s[Hour] = 12;
        s[Traffic] = 1;
        s[People] = 1;
        s[Speed] = 4;
        s[SeaLevel] = flood::DEFAULT_CHOICE;
        s[ClearRadius] = clear::DEFAULT_RADIUS;
        for (i, &v) in esp::DEFAULTS.iter().enumerate() {
            s.values[ESP_START + i] = v;
        }
        s.saved_more = s.more_values();
        s
    }
}
impl State {
    fn reset_to_defaults(&mut self, clock: Option<(usize, usize)>, guards: usize) {
        let skies = std::mem::take(&mut self.skies);
        let ready = self.ready;
        *self = Self::default();
        self.skies = skies;
        self.ready = ready;
        self.guards = guards;
        if let Some((h, m)) = clock {
            self[Hour] = h;
            self[Minute] = m;
        }
    }
    fn switches(&self) -> [usize; 2] {
        [self[Traffic], self[People]]
    }
    /// Value written to the ini: the weather hash for Keep Weather, else the row value.
    fn stored(&self, op: Op) -> usize {
        if op == Persist { self.kept_weather as usize } else { self[op] }
    }
    fn set_stored(&mut self, op: Op, value: usize) {
        if op == Persist {
            self.kept_weather = value as u32;
        } else {
            self[op] = value;
        }
    }
    fn more_values(&self) -> [usize; SAVED_MORE.len()] {
        SAVED_MORE.map(|(op, ..)| self.stored(op))
    }
    fn filter_values(&self) -> [usize; 4] {
        [
            self[NightVision],
            self[ThermalVision],
            self[Blackout],
            self[ScreenFilter],
        ]
    }
    fn esp_slice(&self) -> [usize; 6] {
        let mut out = [0; 6];
        for (i, slot) in out.iter_mut().enumerate() {
            *slot = self.values[ESP_START + i];
        }
        out
    }
    pub(crate) fn esp_settings(&self) -> esp::EspSettings {
        esp::EspSettings::from_slice(&self.esp_slice())
    }
    fn view(&self, op: Op) -> RowView {
        let i = self[op];
        let choice = |text: String| Widget::Choice { text };
        let widget = match op {
            Freeze
            | Persist
            | Immune
            | Traffic
            | People
            | EspEnabled
            | EspHealthBar
            | FreezeTraffic
            | RiotMode
            | NightVision
            | ThermalVision
            | Blackout => Widget::Switch { on: i != 0 },
            Hour | Minute => choice(format!("{i:02}")),
            Rate => choice(["Normal", "2x", "4x", "0.25x", "0.5x"][i].into()),
            Sky => choice(self.skies.get(i).map(|v| v.1.clone()).unwrap_or_default()),
            WeatherGroup => choice(WEATHER_GROUPS[i % WEATHER_GROUPS.len()].into()),
            Rain => choice(RAIN_CHOICES[i % RAIN_CHOICES.len()].into()),
            Wind => choice(WIND_CHOICES[i % WIND_CHOICES.len()].into()),
            Snow => choice(SNOW_CHOICES[i % SNOW_CHOICES.len()].into()),
            Model | GuardModel => choice(MODELS[model_index(i)].0.into()),
            Count => choice((i + 1).to_string()),
            Equipment => choice(GUARD_WEAPONS[i].into()),
            Speed => Widget::Slider {
                fraction: i as f32 / 4.,
                text: format!("{}%", i * 25),
                show_handle: true,
            },
            Gravity => choice(["Normal", "Level 1", "Level 2", "Level 3"][i].into()),
            SeaLevel => choice(flood::CHOICES[i].0.into()),
            ClearRadius => choice(clear::RADIUS_CHOICES[i].0.into()),
            EspShow => choice(esp::SHOWS[i % esp::SHOWS.len()].into()),
            EspRange => choice(esp::RANGES[i % esp::RANGES.len()].0.into()),
            EspLabels => choice(esp::LABELS[i % esp::LABELS.len()].into()),
            EspColour => choice(esp::COLOURS[i % esp::COLOURS.len()].into()),
            ScreenFilter => choice(filters::choice_label(i).into()),
            _ => Widget::Action {
                verb: match op {
                    Spawn | Recruit => "SPAWN",
                    Dismiss | Clear => "RELEASE",
                    Reset => "RESET",
                    ClearArea => "CLEAR",
                    _ => "APPLY",
                },
            },
        };
        let mut label = if op == RevealMap && self.reveal_armed {
            "Reveal Map (press again)".to_string()
        } else {
            LABEL[op as usize].to_string()
        };
        if op == Dismiss {
            label.push_str(&format!(" ({})", self.guards));
        }
        RowView::new(label, widget, self.ready[op as usize])
    }
    fn sky_members(&self) -> Vec<usize> {
        let group = self[WeatherGroup];
        (0..self.skies.len())
            .filter(|&i| game::weather_group_of(self.skies[i].0) == group)
            .collect()
    }
    fn edit(&mut self, op: Op, key: u32) -> bool {
        if !self.ready[op as usize] || !matches!(key, LEFT | RIGHT | ENTER) {
            return false;
        }
        if op == Sky {
            if key == ENTER {
                return true;
            }
            let members = self.sky_members();
            if members.is_empty() {
                return false;
            }
            let pos = members.iter().position(|&i| i == self[Sky]).unwrap_or(0);
            let n = members.len();
            self[Sky] = members[(pos + if key == LEFT { n - 1 } else { 1 }) % n];
            return true;
        }
        if matches!(op, NightVision | ThermalVision) {
            let (night, thermal) = filters::toggle_vision(
                if op == NightVision {
                    filters::Vision::Night
                } else {
                    filters::Vision::Thermal
                },
                self[NightVision] != 0,
                self[ThermalVision] != 0,
            );
            self[NightVision] = usize::from(night);
            self[ThermalVision] = usize::from(thermal);
            return true;
        }
        let n = match op {
            Hour => 24,
            Minute => 60,
            Freeze
            | Persist
            | Immune
            | Traffic
            | People
            | EspEnabled
            | EspHealthBar
            | FreezeTraffic
            | RiotMode
            | Blackout => 2,
            Equipment => GUARD_WEAPONS.len(),
            Rate => 5,
            WeatherGroup => WEATHER_GROUPS.len(),
            Rain => RAIN_CHOICES.len(),
            Wind => WIND_CHOICES.len(),
            Snow => SNOW_CHOICES.len(),
            Count | Gravity => 4,
            SeaLevel => flood::CHOICES.len(),
            ClearRadius => clear::RADIUS_CHOICES.len(),
            EspShow | EspRange | EspLabels | EspColour => esp_n(op),
            ScreenFilter => filters::CHOICE_COUNT,
            Model | GuardModel => MODELS.len(),
            Speed => {
                self[op] = if key == LEFT {
                    self[op].saturating_sub(1).max(1)
                } else if key == ENTER {
                    4
                } else {
                    (self[op] + 1).min(4)
                };
                return true;
            }
            _ => return key == ENTER,
        };
        if n == 0 {
            return false;
        }
        if matches!(op, Model | GuardModel) {
            self[op] = model_index(self[op]);
        }
        self[op] = (self[op] + if key == LEFT { n - 1 } else { 1 }) % n;
        if op == WeatherGroup {
            if let Some(first) = self.sky_members().first().copied() {
                self[Sky] = first;
            }
        }
        true
    }
}
// Preserve the People key used by existing favourites and accept the display name too.
fn density_settings(entries: &[(String, String)]) -> [usize; 2] {
    let mut values = [1, 1];
    for (key, value) in entries {
        let on = usize::from(value.trim_end_matches('%').trim().parse::<f64>() != Ok(0.0));
        if key.eq_ignore_ascii_case("Traffic") {
            values[0] = on;
        } else if key.eq_ignore_ascii_case("People") || key.eq_ignore_ascii_case("Population") {
            values[1] = on;
        }
    }
    values
}

static UI: Mutex<Option<State>> = Mutex::new(None);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Input {
    User(u32),
    Restore(usize),
}
static QUEUE: Mutex<std::collections::VecDeque<(Op, Input)>> =
    Mutex::new(std::collections::VecDeque::new());

/// Queues a Reset World after dropping older queued edits so none can re-apply a mod
/// after the reset. The script fiber processes it even before the UI has `ready` flags.
pub(crate) fn request_reset() -> bool {
    let mut q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    q.clear();
    q.push_back((Reset, Input::User(ENTER)));
    true
}

/// Every saved option, defaults included, so a preset can switch an option off;
/// the fiber ignores values it already has.
fn restore_inputs(s: &State) -> Vec<(Op, Input)> {
    [Traffic, People]
        .into_iter()
        .chain(ESP_OPS)
        .chain(FILTER_OPS)
        .chain(SAVED_MORE.map(|v| v.0))
        .map(|op| (op, Input::Restore(s.stored(op))))
        .collect()
}

fn retry_world_reset() -> Result<(), &'static str> {
    if !game::fiber_started() {
        return Err("fiber_not_started");
    }
    request_reset();
    Ok(())
}
pub struct WorldTab;
pub static TAB: WorldTab = WorldTab;
fn op_at(id: usize) -> Option<Op> {
    OPS.get(id.checked_sub(BASE)?).copied()
}
impl Tab for WorldTab {
    fn id(&self) -> &'static str {
        "world"
    }
    fn pages(&self) -> &'static [PageDef] {
        PAGES
    }
    fn home(&self) -> Option<HomeEntry> {
        Some(HomeEntry {
            label: "World",
            target_page: 0,
            style: HomeStyle::Normal,
            favoritable: true,
        })
    }
    fn home_extra(&self) -> Option<HomeEntry> {
        Some(HomeEntry {
            label: "Missions",
            target_page: missions::ROOT,
            style: HomeStyle::Normal,
            favoritable: true,
        })
    }
    fn entries(&self, m: &Menu, p: usize) -> Vec<Entry> {
        let sections = section_starts(p);
        let mut out = Vec::new();
        for r in 0..self.count(m, p) {
            if let Some((h, _)) = sections.iter().find(|(_, start)| *start == r) {
                out.push(Entry::Header(h));
            }
            out.push(Entry::Row(r));
        }
        out
    }
    fn count(&self, _: &Menu, p: usize) -> usize {
        if missions::owns(p) {
            missions::count(p)
        } else if let Some(links) = page_links(p) {
            links.len()
        } else {
            page_ops(p).len()
        }
    }
    fn index(&self, _: &Menu, p: usize, r: usize) -> usize {
        if page_links(p).is_some() || missions::owns(p) {
            usize::MAX
        } else {
            page_ops(p)
                .get(r)
                .map(|op| BASE + *op as usize)
                .unwrap_or(usize::MAX)
        }
    }
    fn row_view(&self, m: &Menu, p: usize, r: usize) -> RowView {
        if missions::owns(p) {
            return missions::row_view(p, r);
        }
        if let Some(links) = page_links(p) {
            return RowView::new(links.get(r).copied().unwrap_or(""), Widget::Link, true);
        }
        self.row_view_by_id(m, self.index(m, p, r)).unwrap()
    }
    fn row_view_by_id(&self, m: &Menu, id: usize) -> Option<RowView> {
        Some(m.tabs.world.view(op_at(id)?))
    }
    fn owns_row(&self, id: usize) -> bool {
        op_at(id).is_some()
    }
    fn row_label(&self, id: usize) -> Option<&'static str> {
        Some(LABEL[op_at(id)? as usize])
    }
    fn value_at(&self, m: &Menu, id: usize) -> Option<f64> {
        Some(m.tabs.world[op_at(id)?] as f64)
    }
    fn is_action(&self, _: &Menu, id: usize) -> bool {
        matches!(
            op_at(id),
            Some(
                Morning
                    | Noon
                    | Evening
                    | Night
                    | Clear
                    | Spawn
                    | Recruit
                    | Dismiss
                    | Reset
                    | ClearArea
                    | RevealMap
                    | SnowDay
                    | Lightning
                    | WeatherReset
            )
        )
    }
    fn favoritable(&self, _: &Menu, p: usize, r: usize) -> bool {
        !missions::owns(p) || missions::favoritable(p, r)
    }
    fn fav_target(&self, m: &Menu, p: usize, r: usize) -> Option<Fav> {
        if missions::owns(p) {
            return missions::fav_target(p, r);
        }
        if let Some(global) = link_target(p, r) {
            Some(Fav::Page(global))
        } else {
            Some(Fav::Row(self.index(m, p, r)))
        }
    }
    fn encode_page(&self, p: usize) -> Option<&'static str> {
        Some(PAGES.get(p)?.name)
    }
    fn decode_page(&self, t: &str) -> Option<DecodedFav> {
        PAGES.iter().position(|v| v.name == t).map(DecodedFav::Page)
    }
    fn encode_row(&self, id: usize) -> Option<String> {
        Some(format!("row:World.{:?}", op_at(id)?))
    }
    fn decode_row(&self, o: &str, k: &str) -> Option<usize> {
        if o != "World" {
            return None;
        }
        // Old Mode keybinds map to the new ESP On/Off row; old Release Weather
        // row tokens map to the Keep Weather switch (off performs the release).
        let k = match k {
            "EspMode" => "EspEnabled",
            "Clear" => "Persist",
            // Snow/Snow Day rows were removed (no real snow in this build);
            // drop their old favorites/keybinds safely instead of pointing at
            // a hidden row that could still trigger the hail path.
            "Snow" | "SnowDay" => return None,
            _ => k,
        };
        OPS.iter()
            .position(|v| format!("{v:?}") == k)
            .map(|i| BASE + i)
    }
    fn favorite_row_ids(&self) -> Vec<usize> {
        (BASE..BASE + ROW_COUNT)
            .filter(|&id| !matches!(op_at(id), Some(Clear | Model | Spawn | Snow | SnowDay)))
            .collect()
    }
    fn parent(&self, _: &Menu, p: usize) -> Parent {
        match p {
            0 => Parent::Home,
            _ if missions::owns(p) => missions::parent(p),
            WEATHER_PAGE => Parent::Local { page: 0, row: 1 },
            SKY_PAGE => Parent::Local {
                page: WEATHER_PAGE,
                row: 0,
            },
            EFFECTS_PAGE => Parent::Local {
                page: WEATHER_PAGE,
                row: 1,
            },
            FILTERS_PAGE => Parent::Local {
                page: 0,
                row: FILTER_LINK_ROW,
            },
            _ => Parent::Local {
                page: 0,
                row: LINK_PAGES.iter().position(|&q| q == p).unwrap_or(0),
            },
        }
    }
    fn press(&self, m: &mut Menu, _tab: usize, p: usize, key: u32) {
        if missions::owns(p) {
            return missions::press(m, p, key);
        }
        if page_links(p).is_some() {
            if key == ENTER
                && let Some(target) = link_target(p, m.row)
            {
                m.nav.push((m.page, m.row));
                m.page = target;
                m.row = 0;
                m.top = 0;
            }
            return;
        }
        self.interact_row(m, self.index(m, p, m.row), key);
    }
    fn interact_row(&self, m: &mut Menu, id: usize, key: u32) {
        if let Some(op) = op_at(id) {
            let mut q = QUEUE.lock().unwrap();
            if q.len() < 32 && m.tabs.world.edit(op, key) {
                let s = &mut m.tabs.world;
                if matches!(op, Sky | Persist) {
                    // A hotkey saves right away, before the fiber reports back.
                    let picked = s.skies.get(s[Sky]).map_or(0, |v| v.0);
                    s.kept_weather = if s[Persist] != 0 { picked } else { 0 };
                }
                q.push_back((op, Input::User(key)));
            } else if key == ENTER {
                crate::log(format!("world {op:?} queue unavailable or busy"))
            }
        }
    }
    /// Releases holds and restores the world defaults. UI state is reset immediately,
    /// and a live session always queues the fiber reset without waiting for `ready`.
    fn reset_defaults(&self, m: &mut Menu) {
        let guards_released = m.tabs.world.guards;
        let live = m.live;
        m.tabs.world.reset_to_defaults(None, 0);
        let mut not_ready = String::from("none");
        if live {
            request_reset();
            if !game::fiber_started() {
                not_ready = "world:fiber_not_started".into();
                crate::tabs::settings::add_reset_retry(
                    "world",
                    "reset",
                    "fiber_not_started",
                    retry_world_reset,
                );
            }
        }
        crate::log(format!(
            "ui: reset tab=world keys=Traffic,People,EspEnabled,EspShow,EspRange,EspHealthBar,EspLabels,EspColour,NightVision,ThermalVision,Blackout,ScreenFilter,{} values=default density=normal esp=off filters=off guards_released={guards_released} live={} not_ready=[{not_ready}] result=ok",
            SAVED_MORE.map(|(_, key, ..)| key).join(","),
            if live { "fiber_reset_queued" } else { "static" }
        ));
    }
    fn load(&self, m: &mut Menu, path: &std::path::Path) {
        let Ok(entries) = crate::ini::section_values(path, "World") else { return };
        let s = &mut m.tabs.world;
        s.saved_density = density_settings(&entries);
        let mut loaded_esp = esp::DEFAULTS;
        for (key, value) in &entries {
            if let Some((slot, idx)) = esp::parse_ini(key, value) {
                loaded_esp[slot] = idx;
            }
        }
        // Existing legacy tokens keep loading; corrupt/unknown ESP values stay default.
        let esp_changed = ESP_OPS
            .iter()
            .enumerate()
            .any(|(i, op)| s[*op] != loaded_esp[i]);
        if esp_changed {
            crate::log(format!(
                "world esp: load parser=ini {}",
                esp::EspSettings::from_slice(&loaded_esp).describe()
            ));
        }
        let loaded_filters = filters::parse_ini(&entries);
        let loaded_filter_values = loaded_filters.values();
        if loaded_filter_values != s.filter_values() {
            crate::log(format!(
                "world filters: load parser=ini night={} thermal={} blackout={} screen={} filter={}",
                usize::from(loaded_filters.night),
                usize::from(loaded_filters.thermal),
                usize::from(loaded_filters.blackout),
                loaded_filters.screen,
                filters::choice_label(loaded_filters.screen),
            ));
        }
        for (op, value) in [Traffic, People].into_iter().zip(s.saved_density) {
            s[op] = value;
        }
        for (op, value) in ESP_OPS.into_iter().zip(loaded_esp) {
            s[op] = value;
        }
        for (op, value) in FILTER_OPS.into_iter().zip(loaded_filter_values) {
            s[op] = value;
        }
        let defaults = State::default().more_values();
        for (i, (op, key, low, high)) in SAVED_MORE.into_iter().enumerate() {
            let value = entries
                .iter()
                .rev()
                .find(|(k, _)| k.eq_ignore_ascii_case(key))
                .and_then(|(_, v)| v.trim().parse().ok())
                .filter(|v| (low..=high).contains(v))
                .unwrap_or(defaults[i]);
            s.set_stored(op, value);
        }
        s.saved_esp = loaded_esp;
        s.saved_filters = loaded_filter_values;
        s.saved_more = s.more_values();
        if m.live {
            QUEUE.lock().unwrap().extend(restore_inputs(s));
        }
    }
    fn dirty(&self, m: &Menu) -> bool {
        m.tabs.world.switches() != m.tabs.world.saved_density
            || m.tabs.world.esp_slice() != m.tabs.world.saved_esp
            || m.tabs.world.filter_values() != m.tabs.world.saved_filters
            || m.tabs.world.more_values() != m.tabs.world.saved_more
    }
    fn clear_dirty(&self, m: &mut Menu) {
        m.tabs.world.saved_density = m.tabs.world.switches();
        m.tabs.world.saved_esp = m.tabs.world.esp_slice();
        m.tabs.world.saved_filters = m.tabs.world.filter_values();
        m.tabs.world.saved_more = m.tabs.world.more_values();
    }
    fn save(&self, m: &Menu, text: &mut String) {
        if self.dirty(m) {
            crate::ini::remove(text, "World", "Population");
            for (key, value) in ["Traffic", "People"].into_iter().zip(m.tabs.world.switches()) {
                crate::ini::patch(text, "World", key, &value.to_string());
            }
            let esp = m.tabs.world.esp_slice();
            for (key, value) in esp::KEYS.into_iter().zip(esp) {
                crate::ini::patch(text, "World", key, &value.to_string());
            }
            for (key, value) in filters::KEYS
                .into_iter()
                .zip(m.tabs.world.filter_values())
            {
                crate::ini::patch(text, "World", key, &value.to_string());
            }
            for (op, key, ..) in SAVED_MORE {
                crate::ini::patch(text, "World", key, &m.tabs.world.stored(op).to_string());
            }
        }
    }
    fn refresh(&self, m: &mut Menu) {
        missions::refresh(m);
        if !QUEUE.lock().unwrap().is_empty() {
            return;
        }
        if let Some(s) = UI.lock().unwrap().as_ref() {
            let saved = m.tabs.world.saved_density;
            let saved_esp = m.tabs.world.saved_esp;
            let saved_filters = m.tabs.world.saved_filters;
            let saved_more = m.tabs.world.saved_more;
            m.tabs.world = s.clone();
            m.tabs.world.saved_density = saved;
            m.tabs.world.saved_esp = saved_esp;
            m.tabs.world.saved_filters = saved_filters;
            m.tabs.world.saved_more = saved_more;
        }
    }
    fn changed(&self, a: &Menu, b: &Menu) -> bool {
        a.tabs.world != b.tabs.world
    }
    fn init_fiber(&self, vh: HMODULE, base: usize, size: usize) {
        game::init(vh, base, size);
        flood::init(base, size);
        clear::init(vh, base, size);
        esp::set_base(base);
        missions::set_base(base);
    }
    fn tick(&self, _: usize) {
        flood::tick();
        clear::tick();
        missions::tick();
        game::tick()
    }
    fn overlay_active(&self, m: &Menu) -> bool {
        m.tabs.world.esp_settings().active()
    }
    fn needs_fiber(&self, m: &Menu) -> bool {
        if missions::wants_fiber() {
            return true;
        }
        if m.tabs.world.esp_settings().active()
            || m.tabs.world[NightVision] != 0
            || m.tabs.world[ThermalVision] != 0
            || m.tabs.world[Blackout] != 0
            || m.tabs.world[ScreenFilter] != 0
            || m.tabs.world.switches().contains(&0)
            || m.tabs.world.more_values() != State::default().more_values()
        {
            return true;
        }
        m.binds.rows.iter().any(|b| match b.target {
            Fav::Row(id) => ESP_OPS
                .iter()
                .chain(FILTER_OPS.iter())
                .any(|op| id == BASE + *op as usize),
            _ => false,
        })
    }
    fn overlay_layer(&self, m: &Menu, w: f32, h: f32) -> Option<crate::core::ui::Layer> {
        let settings = m.tabs.world.esp_settings();
        let start = std::time::Instant::now();
        let layer = esp::build_layer(&settings, w, h);
        crate::core::perf::record_esp(start.elapsed().as_micros() as u64);
        layer
    }
    fn shots(&self) -> Vec<Shot> {
        fn setup(m: &mut Menu, p: usize) {
            m.page = tabs::WORLD_BASE + p;
            m.row = 0;
            m.top = 0;
            let mut s = State::default();
            s.ready.fill(true);
            s.ready[Gravity as usize] = false;
            s.skies.push((0, "Rain".into()));
            m.tabs.world = s;
        }
        fn weather_skies(s: &mut State) {
            use crate::vehicle_tools::garage::owner::joaat;
            // Main (0), Classic (1), Winter (2), Summer (4) fixtures.
            s.skies = vec![
                (joaat("AM_Sunny"), "Sunny".into()),
                (joaat("SUNNY"), "Sunny".into()),
                (joaat("AM_Sunny_W"), "Sunny".into()),
                (joaat("AM_Sunny_Su"), "Sunny".into()),
            ];
            s[Sky] = 0;
        }
        vec![
            Shot {
                name: "world",
                setup: |m| setup(m, 0),
            },
            Shot {
                name: "world-cleanup",
                setup: |m| setup(m, CLEANUP_PAGE),
            },
            Shot {
                name: "world-cleanup-de",
                setup: |m| {
                    setup(m, CLEANUP_PAGE);
                    m.language = crate::i18n::Language::De;
                    m.tabs.world[ClearRadius] = clear::RADIUS_CHOICES.len() - 1;
                    m.row = 1;
                },
            },
            Shot {
                name: "world-clear-500",
                setup: |m| {
                    setup(m, CLEANUP_PAGE);
                    m.tabs.world[ClearRadius] = clear::RADIUS_CHOICES.len() - 1;
                    m.row = 1;
                },
            },
            Shot {
                name: "world-time",
                setup: |m| setup(m, 1),
            },
            Shot {
                name: "world-weather",
                setup: |m| setup(m, WEATHER_PAGE),
            },
            Shot {
                name: "world-weather-de",
                setup: |m| {
                    setup(m, WEATHER_PAGE);
                    m.language = crate::i18n::Language::De;
                },
            },
            Shot {
                name: "world-weather-sky",
                setup: |m| {
                    setup(m, SKY_PAGE);
                    weather_skies(&mut m.tabs.world);
                    m.row = 1;
                },
            },
            Shot {
                name: "world-weather-sky-de",
                setup: |m| {
                    setup(m, SKY_PAGE);
                    m.language = crate::i18n::Language::De;
                    weather_skies(&mut m.tabs.world);
                    m.tabs.world[WeatherGroup] = 2;
                    m.tabs.world[Sky] = 2;
                    m.tabs.world[Persist] = 1;
                    m.row = 1;
                },
            },
            Shot {
                name: "world-weather-effects",
                setup: |m| {
                    setup(m, EFFECTS_PAGE);
                    m.tabs.world[Rain] = 4;
                    m.tabs.world[Wind] = 3;
                    m.row = 0;
                },
            },
            Shot {
                name: "world-weather-effects-de",
                setup: |m| {
                    setup(m, EFFECTS_PAGE);
                    m.language = crate::i18n::Language::De;
                    m.tabs.world[Rain] = 2;
                    m.tabs.world[Wind] = 4;
                    m.row = 2;
                },
            },
            Shot {
                name: "world-npcs",
                setup: |m| setup(m, 3),
            },
            Shot {
                name: "world-guards",
                setup: |m| setup(m, 4),
            },
            Shot {
                name: "world-traffic",
                setup: |m| setup(m, 5),
            },
            Shot {
                name: "world-physics",
                setup: |m| setup(m, 6),
            },
            Shot {
                name: "world-esp",
                setup: |m| {
                    setup(m, ESP_PAGE);
                    m.tabs.world[EspEnabled] = 1;
                    m.tabs.world[EspShow] = 2;
                    m.tabs.world[EspRange] = 2;
                    m.tabs.world[EspHealthBar] = 1;
                    m.tabs.world[EspLabels] = 2;
                    m.tabs.world[EspColour] = 0;
                    m.row = 2;
                },
            },
            Shot {
                name: "world-esp-de",
                setup: |m| {
                    setup(m, ESP_PAGE);
                    m.language = crate::i18n::Language::De;
                    m.tabs.world[EspEnabled] = 1;
                    m.tabs.world[EspShow] = 2;
                    m.tabs.world[EspRange] = 2;
                    m.tabs.world[EspHealthBar] = 1;
                    m.tabs.world[EspLabels] = 2;
                    m.tabs.world[EspColour] = 0;
                    m.row = 2;
                },
            },
            Shot {
                name: "world-filters",
                setup: |m| {
                    setup(m, FILTERS_PAGE);
                    m.tabs.world[NightVision] = 1;
                    m.tabs.world[Blackout] = 1;
                    m.tabs.world[ScreenFilter] = 3;
                    m.row = 3;
                },
            },
            Shot {
                name: "world-filters-de",
                setup: |m| {
                    setup(m, FILTERS_PAGE);
                    m.language = crate::i18n::Language::De;
                    m.tabs.world[ThermalVision] = 1;
                    m.tabs.world[ScreenFilter] = 1;
                    m.row = 2;
                },
            },
            Shot {
                name: "world-missions",
                setup: |m| {
                    setup(m, missions::ROOT);
                    missions::preview_finished();
                },
            },
            Shot {
                name: "world-missions-de",
                setup: |m| {
                    setup(m, missions::ROOT);
                    missions::preview_finished();
                    m.language = crate::i18n::Language::De;
                    m.row = 2;
                },
            },
            Shot {
                name: "world-missions-chapter",
                setup: |m| {
                    setup(m, missions::ROOT + 2);
                    missions::preview_finished();
                    m.row = 3;
                },
            },
            Shot {
                name: "world-missions-mission",
                setup: |m| {
                    setup(m, missions::ROOT + 7);
                    missions::preview_finished();
                    missions::preview_select(3);
                    m.row = 2;
                },
            },
        ]
    }
    fn frame_shots(&self) -> Vec<FrameShot> {
        vec![
            FrameShot {
                name: "esp-frame-menu",
                width: 1280,
                height: 720,
                build: esp::mock_frame_menu,
            },
            FrameShot {
                name: "esp-frame-relationship",
                width: 1280,
                height: 720,
                build: esp::mock_frame_relationship,
            },
        ]
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn available() -> State {
        let mut s = State::default();
        s.ready.fill(true);
        s
    }
    #[test]
    fn guard_choices_match_catalog_and_clamp_old_models() {
        use crate::weapons::data::{Category::*, WEAPONS};
        assert_eq!(MODELS.map(|m| m.0), ["Male", "Female"]);
        assert_eq!([0, 1, 2, 3].map(model_index), [0, 1, 1, 1]);
        assert_eq!(guard_weapon(State::default()[Equipment]), Some(0x63701876));
        for (i, category) in [Handguns, Smgs, Rifles, Shotguns, Marksman].into_iter().enumerate() {
            assert!(WEAPONS.iter().any(|w| Some(w.hash) == guard_weapon(i) && w.category == category));
        }
        assert_eq!(guard_weapon(5), None);
        let mut state = available();
        assert!(state.edit(Equipment, LEFT));
        assert_eq!(GUARD_WEAPONS[state[Equipment]], "Unarmed");
        assert!(state.edit(Equipment, RIGHT));
        assert_eq!(GUARD_WEAPONS[state[Equipment]], "Duke 1922");
        assert_eq!(TAB.decode_row("World", "Equipment"), Some(BASE + Equipment as usize));
    }
    #[test]
    fn pages_cover_every_row_once() {
        let m = Menu::fake();
        let mut ids = vec![];
        for p in 0..PAGE_COUNT {
            for r in 0..TAB.count(&m, p) {
                let _ = TAB.row_view(&m, p, r);
                if let Some(id) = TAB.current_row_id(&m, p, r) {
                    ids.push(id)
                }
            }
        }
        ids.sort();
        assert_eq!(ids, TAB.favorite_row_ids());
    }
    #[test]
    fn unavailable_controls_fail_closed() {
        for op in OPS {
            assert!(!State::default().edit(*op, ENTER));
        }
    }
    #[test]
    fn freeze_and_clock_wrap() {
        let mut s = available();
        s[Hour] = 23;
        s.edit(Hour, RIGHT);
        s.edit(Minute, LEFT);
        assert_eq!((s[Hour], s[Minute]), (0, 59));
        s.edit(Freeze, ENTER);
        assert_eq!(s[Freeze], 1);
    }
    #[test]
    fn nonzero_speed() {
        let mut s = available();
        for _ in 0..10 {
            s.edit(Speed, LEFT);
        }
        assert_eq!(s[Speed], 1);
        s.edit(Speed, ENTER);
        assert_eq!(s[Speed], 4);
    }
    #[test]
    fn density_switches_and_legacy_settings() {
        let mut s = available();
        assert_eq!(s.switches(), [1, 1]);
        let m = Menu::fake();
        let labels: Vec<String> = (0..TAB.count(&m, 5))
            .map(|r| TAB.row_view(&m, 5, r).label)
            .collect();
        assert_eq!(labels, ["Traffic", "Population", "Freeze Traffic & Peds", "Riot Mode"]);
        for op in [Traffic, People] {
            assert!(matches!(s.view(op).widget, Widget::Switch { on: true }));
            for key in [LEFT, RIGHT, ENTER] {
                assert!(s.edit(op, key));
                assert_eq!(s[op], 0);
                assert!(s.edit(op, key));
                assert_eq!(s.switches(), [1, 1]);
            }
        }
        for key in ["Random", "Parked", "Scenario"] {
            assert_eq!(TAB.decode_row("World", key), None);
            assert_eq!(density_settings(&[(key.into(), "0".into())]), [1, 1]);
        }
        assert_eq!(TAB.decode_row("World", "People"), Some(BASE + People as usize));
        for v in 0..=4 {
            let entries = [("Traffic".into(), v.to_string()), ("People".into(), format!("{}%", v * 25))];
            assert_eq!(density_settings(&entries), [usize::from(v != 0); 2]);
        }
    }
    #[test]
    fn density_ini_round_trip() {
        let path = std::env::temp_dir().join(format!("world-{}.ini", std::process::id()));
        let mut text = "[World]\nTraffic = 0\nPopulation = 25%\nScenario = 0\nParked = 0\n".to_string();
        std::fs::write(&path, &text).unwrap();
        let mut m = Menu::fake();
        TAB.load(&mut m, &path);
        assert_eq!(m.tabs.world.switches(), [0, 1]);
        assert!(!TAB.dirty(&m));
        m.tabs.world.ready.fill(true);
        assert!(m.tabs.world.edit(People, RIGHT));
        TAB.save(&m, &mut text);
        std::fs::write(&path, text).unwrap();
        TAB.load(&mut m, &path);
        assert_eq!(m.tabs.world.switches(), [0, 0]);
        std::fs::remove_file(path).unwrap();
    }
    #[test]
    fn every_other_world_option_round_trips_and_starts_the_fiber() {
        let path = std::env::temp_dir().join(format!("world-more-{}.ini", std::process::id()));
        for (op, key, low, high) in SAVED_MORE {
            let mut m = Menu::fake();
            assert!(!TAB.dirty(&m) && !TAB.needs_fiber(&m));
            let default = m.tabs.world.stored(op);
            let value = if default == low { high } else { low };
            m.tabs.world.set_stored(op, value);
            assert!(TAB.dirty(&m), "{key}");
            let mut text = String::new();
            TAB.save(&m, &mut text);
            std::fs::write(&path, &text).unwrap();
            let mut loaded = Menu::fake();
            TAB.load(&mut loaded, &path);
            assert_eq!(loaded.tabs.world.stored(op), value, "{key}");
            assert!(!TAB.dirty(&loaded), "{key}");
            // The option applies at game start, not only once the menu was opened.
            assert!(TAB.needs_fiber(&loaded), "{key}");
            std::fs::write(&path, format!("[World]\n{key} = 99999999999\n")).unwrap();
            TAB.load(&mut loaded, &path);
            assert_eq!(loaded.tabs.world.stored(op), default, "{key}");
        }
        std::fs::remove_file(path).unwrap();
    }
    #[test]
    fn loading_queues_switched_off_options_too() {
        let mut s = State::default();
        assert!(restore_inputs(&s).contains(&(EspEnabled, Input::Restore(0))));
        assert!(restore_inputs(&s).contains(&(NightVision, Input::Restore(0))));
        assert!(restore_inputs(&s).contains(&(Traffic, Input::Restore(s[Traffic]))));
        s[EspEnabled] = 1;
        assert!(restore_inputs(&s).contains(&(EspEnabled, Input::Restore(1))));
    }
    #[test]
    fn reset_to_defaults_clears_world_settings_and_keeps_support_data() {
        let mut s = available();
        s.skies.push((0, "Rain".into()));
        s[Hour] = 23;
        s[Minute] = 58;
        s[Freeze] = 1;
        s[Rate] = 3;
        s[Sky] = 0;
        s[Persist] = 1;
        s[Model] = 2;
        s[GuardModel] = 3;
        s[Count] = 3;
        s[Equipment] = 1;
        s[Immune] = 1;
        s[Traffic] = 0;
        s[People] = 0;
        s[Gravity] = 3;
        s[Speed] = 1;
        s.guards = 4;
        s.reset_to_defaults(Some((9, 41)), 2);
        assert_eq!((s[Hour], s[Minute]), (9, 41));
        assert_eq!(
            (
                s[Freeze], s[Rate], s[Sky], s[Persist], s[Model],
                s[GuardModel], s[Count], s[Equipment], s[Immune], s[Gravity]
            ),
            (0, 0, 0, 0, 0, 0, 0, 0, 0, 0)
        );
        assert_eq!((s[Traffic], s[People], s[Speed]), (1, 1, 4));
        assert_eq!(s.skies.len(), 1);
        assert!(s.ready.iter().all(|&v| v));
        assert_eq!(s.guards, 2);
    }
    #[test]
    fn keep_weather_toggles() {
        let mut s = available();
        assert!(matches!(s.view(Persist).widget, Widget::Switch { on: false }));
        assert!(s.edit(Persist, ENTER));
        assert_eq!(s[Persist], 1);
        assert!(matches!(s.view(Persist).widget, Widget::Switch { on: true }));
        // One switch: turning it off is the old Release Weather action.
        assert!(s.edit(Persist, ENTER));
        assert_eq!(s[Persist], 0);
        assert!(matches!(s.view(Persist).widget, Widget::Switch { on: false }));
    }
    #[test]
    fn esp_page_rows_choices_and_stable_tokens() {
        let m = Menu::fake();
        let labels: Vec<String> = (0..TAB.count(&m, ESP_PAGE))
            .map(|r| TAB.row_view(&m, ESP_PAGE, r).label)
            .collect();
        assert_eq!(
            labels,
            ["ESP", "Show", "Range", "Health Bar", "Labels", "Colour"]
        );
        let entries = TAB.entries(&m, ESP_PAGE);
        assert!(
            !entries
                .iter()
                .any(|e| matches!(e, Entry::Header("Filters"))),
            "filters section must not remain on ESP"
        );
        for (id, op) in ESP_OPS.iter().enumerate() {
            assert_eq!(TAB.index(&m, ESP_PAGE, id), BASE + *op as usize);
            assert_eq!(
                TAB.decode_row("World", &format!("{op:?}")),
                Some(BASE + *op as usize)
            );
        }
        // Legacy Mode keybind token maps to the new ESP On/Off row.
        assert_eq!(TAB.decode_row("World", "EspMode"), Some(BASE + EspEnabled as usize));
        for old in ["EspBoxStyle", "EspBoxProportions", "EspColours", "EspTheme"] {
            assert_eq!(TAB.decode_row("World", old), None, "{old}");
        }
        let mut s = available();
        assert!(matches!(s.view(EspEnabled).widget, Widget::Switch { on: false }));
        assert!(matches!(s.view(EspHealthBar).widget, Widget::Switch { on: true }));
        assert!(matches!(s.view(EspShow).widget, Widget::Choice { .. }));
        assert_eq!(s.esp_settings().show_label(), "People & Vehicles");
        assert_eq!(s.esp_settings().range_label(), "100 m");
        assert_eq!(s.esp_settings().labels_label(), "Name & Distance");
        assert_eq!(s.esp_settings().colour_label(), "Menu");
        assert!(!s.esp_settings().active());
        assert!(s.edit(EspEnabled, ENTER));
        assert_eq!(s[EspEnabled], 1);
        assert!(s.esp_settings().active());
        assert!(s.edit(EspRange, LEFT));
        assert_eq!(s[EspRange], 1);
        assert!(s.edit(EspRange, RIGHT));
        assert_eq!(s[EspRange], 2);
        assert!(s.edit(EspHealthBar, ENTER));
        assert!(!s.esp_settings().health_bar_on());
        assert!(s.edit(EspShow, RIGHT));
        assert_eq!(s[EspShow], 0);
        assert_eq!(s.esp_settings().show_label(), "People");
        assert!(s.edit(EspColour, RIGHT));
        assert_eq!(s[EspColour], 1);
        let mut m = Menu::fake();
        assert!(!TAB.overlay_active(&m));
        assert!(!TAB.needs_fiber(&m));
        m.tabs.world[EspEnabled] = 1;
        assert!(TAB.overlay_active(&m));
        assert!(TAB.needs_fiber(&m));
        let mut m = Menu::fake();
        let token = Fav::Row(BASE + EspEnabled as usize).encode().unwrap();
        m.load_binds(vec![(token, "key:G".into())]);
        assert!(!TAB.overlay_active(&m));
        assert!(TAB.needs_fiber(&m));
    }
    #[test]
    fn esp_ini_round_trip_ignores_old_keys() {
        let path = std::env::temp_dir().join(format!("world-esp-{}.ini", std::process::id()));
        let mut text = "[World]\nEspEnabled = 1\nEspShow = 1\nEspRange = 99\nEspHealthBar = 0\nEspLabels = 1\nEspColour = 2\nEspMode = 3\nEspBoxStyle = 2\nEspBoxProportions = 1\nEspColours = 2\nEspTheme = 2\nUnknown = 5\n".to_string();
        std::fs::write(&path, &text).unwrap();
        let mut m = Menu::fake();
        TAB.load(&mut m, &path);
        assert_eq!(m.tabs.world.esp_slice(), [1, 1, 4, 0, 1, 2]);
        let s = m.tabs.world.esp_settings();
        assert_eq!((s.enabled, s.show, s.range, s.health_bar, s.labels, s.colour), (1, 1, 4, 0, 1, 2));
        assert!(!TAB.dirty(&m));
        m.tabs.world.ready.fill(true);
        assert!(m.tabs.world.edit(EspShow, LEFT));
        assert_eq!(m.tabs.world[EspShow], 0);
        assert!(TAB.dirty(&m));
        TAB.save(&m, &mut text);
        assert!(text.contains("EspShow = 0"), "{text}");
        assert!(text.contains("EspEnabled = 1"), "{text}");
        assert!(text.contains("EspColour = 2"), "{text}");
        assert!(text.contains("EspMode = 3"), "old keys stay untouched: {text}");
        std::fs::write(&path, &text).unwrap();
        let mut reload = Menu::fake();
        TAB.load(&mut reload, &path);
        let s = reload.tabs.world.esp_settings();
        assert_eq!((s.enabled, s.show, s.range, s.health_bar, s.labels, s.colour), (1, 0, 4, 0, 1, 2));
        let _ = std::fs::remove_file(path);
    }
    #[test]
    fn esp_old_mode_hotkey_toggles_enabled() {
        use crate::core::binds::Input;
        let mut m = Menu::fake();
        m.tabs.world.ready.fill(true);
        let legacy = "row:World.EspMode".to_string();
        let show_row = Fav::Row(BASE + EspShow as usize).encode().unwrap();
        m.load_binds(vec![(legacy, "key:G".into()), (show_row, "key:H".into())]);
        assert_eq!(m.binds.get(Fav::Row(BASE + EspEnabled as usize)).unwrap().key, Some(71));
        QUEUE.lock().unwrap().clear();
        assert!(m.fire(Input::Key(71), false));
        assert_eq!(m.tabs.world[EspEnabled], 1);
        assert!(m.fire(Input::Key(71), false));
        assert_eq!(m.tabs.world[EspEnabled], 0);
        // Show has its own bind and cycles People -> Vehicles -> People & Vehicles.
        assert!(m.fire(Input::Key(72), false));
        assert_eq!(m.tabs.world[EspShow], 0);
        assert!(m.fire(Input::Key(72), false));
        assert_eq!(m.tabs.world[EspShow], 1);
        assert!(m.fire(Input::Key(72), false));
        assert_eq!(m.tabs.world[EspShow], 2);
        QUEUE.lock().unwrap().clear();
    }
    #[test]
    fn reset_world_restores_esp_defaults() {
        let mut s = available();
        s[EspEnabled] = 1;
        s[EspShow] = 0;
        s[EspRange] = 4;
        s[EspHealthBar] = 0;
        s[EspLabels] = 0;
        s[EspColour] = 2;
        s.reset_to_defaults(None, 0);
        assert_eq!(s.esp_slice(), esp::DEFAULTS);
        assert_eq!(s.esp_settings(), esp::EspSettings::default());
        assert!(s.ready[EspEnabled as usize]);
    }
    fn page_labels(m: &Menu, p: usize) -> Vec<String> {
        (0..TAB.count(m, p))
            .map(|r| TAB.row_view(m, p, r).label)
            .collect()
    }
    #[test]
    fn hub_has_only_subcategory_links_and_moved_rows_live_on_new_pages() {
        let m = Menu::fake();
        assert_eq!(TAB.count(&m, 0), LINKS.len());
        for r in 0..LINKS.len() {
            let view = TAB.row_view(&m, 0, r);
            assert_eq!(view.label, LINKS[r]);
            assert!(matches!(view.widget, Widget::Link), "{}", view.label);
            assert_eq!(TAB.current_row_id(&m, 0, r), None);
            assert_eq!(TAB.fav_target(&m, 0, r), Some(Fav::Page(if r == LINKS.len() - 1 { tabs::spawner::root() } else { tabs::WORLD_BASE + LINK_PAGES[r] })));
        }
        assert_eq!(
            page_labels(&m, PHYSICS_PAGE),
            ["Gravity", "Game Speed", "Sea Level", "Reset World"]
        );
        assert_eq!(
            page_labels(&m, CLEANUP_PAGE),
            ["Clear Area Radius", "Clear Nearby Area", "Reveal Map (saved in game)"]
        );
        for (p, r, op) in [
            (PHYSICS_PAGE, 2, SeaLevel),
            (PHYSICS_PAGE, 3, Reset),
            (CLEANUP_PAGE, 0, ClearRadius),
            (CLEANUP_PAGE, 1, ClearArea),
        ] {
            let id = BASE + op as usize;
            assert_eq!(TAB.index(&m, p, r), id);
            assert_eq!(TAB.current_row_id(&m, p, r), Some(id));
            assert_eq!(TAB.row_label(id), Some(LABEL[op as usize]));
            assert!(TAB.row_view_by_id(&m, id).is_some());
            assert_eq!(Fav::decode(&TAB.encode_row(id).unwrap()), Some(Fav::Row(id)));
        }
    }
    #[test]
    fn hub_links_open_cleanup_and_physics_and_back_returns_to_the_link() {
        use crate::keys::{BACK, FAV};
        let mut m = Menu::fake();
        m.page = tabs::WORLD_BASE;
        m.tabs.world.ready.fill(true);
        m.row = 6;
        assert_eq!(m.row_view(m.row).label, "Clean Up");
        m.press(ENTER);
        assert_eq!(m.page, tabs::WORLD_BASE + CLEANUP_PAGE);
        assert_eq!(m.page_name(), "Clean Up");
        assert_eq!(m.breadcrumb(), "MODS / WORLD / CLEAN UP");
        assert_eq!(page_labels(&m, CLEANUP_PAGE), ["Clear Area Radius", "Clear Nearby Area", "Reveal Map (saved in game)"]);
        let token = Fav::Page(tabs::WORLD_BASE + CLEANUP_PAGE);
        assert_eq!(token.encode().as_deref(), Some("page:Clean Up"));
        assert_eq!(Fav::decode("page:Clean Up"), Some(token));
        m.press(FAV);
        assert_eq!(m.favorites, vec![Fav::Row(BASE + ClearRadius as usize)]);
        let before = m.tabs.world[ClearRadius];
        m.press(RIGHT);
        assert_eq!(m.tabs.world[ClearRadius], (before + 1) % clear::RADIUS_CHOICES.len());
        assert!(!QUEUE.lock().unwrap().is_empty());
        QUEUE.lock().unwrap().clear();
        m.press(BACK);
        assert_eq!((m.page, m.row), (tabs::WORLD_BASE, 6));
        m.row = 4;
        assert_eq!(m.row_view(m.row).label, "Physics");
        m.press(ENTER);
        assert_eq!(m.page, tabs::WORLD_BASE + PHYSICS_PAGE);
        assert_eq!(
            page_labels(&m, PHYSICS_PAGE),
            ["Gravity", "Game Speed", "Sea Level", "Reset World"]
        );
        m.row = 2;
        let before = m.tabs.world[SeaLevel];
        m.press(RIGHT);
        assert_eq!(m.tabs.world[SeaLevel], (before + 1) % flood::CHOICES.len());
        QUEUE.lock().unwrap().clear();
        m.press(BACK);
        assert_eq!((m.page, m.row), (tabs::WORLD_BASE, 4));
    }
    #[test]
    fn new_world_rows_live_on_fitting_pages_with_stable_tokens() {
        let m = Menu::fake();
        // Weather is a small hub with two links, not a flat control list.
        assert_eq!(TAB.count(&m, WEATHER_PAGE), WEATHER_LINKS.len());
        for r in 0..WEATHER_LINKS.len() {
            let view = TAB.row_view(&m, WEATHER_PAGE, r);
            assert_eq!(view.label, WEATHER_LINKS[r]);
            assert!(matches!(view.widget, Widget::Link), "{}", view.label);
            assert_eq!(TAB.current_row_id(&m, WEATHER_PAGE, r), None);
            assert_eq!(
                TAB.fav_target(&m, WEATHER_PAGE, r),
                Some(Fav::Page(tabs::WORLD_BASE + WEATHER_LINK_PAGES[r]))
            );
        }
        assert_eq!(
            page_labels(&m, SKY_PAGE),
            [
                "Category",
                "Weather Type",
                "Keep Weather",
                "Back to Normal Weather",
            ]
        );
        assert_eq!(
            page_labels(&m, EFFECTS_PAGE),
            ["Rain", "Wind", "Lightning Strike"]
        );
        assert_eq!(
            page_labels(&m, 5),
            ["Traffic", "Population", "Freeze Traffic & Peds", "Riot Mode"]
        );
        assert_eq!(
            page_labels(&m, CLEANUP_PAGE),
            [
                "Clear Area Radius",
                "Clear Nearby Area",
                "Reveal Map (saved in game)",
            ]
        );
        for (p, label) in [
            (SKY_PAGE, WeatherGroup),
            (SKY_PAGE, Sky),
            (SKY_PAGE, Persist),
            (SKY_PAGE, WeatherReset),
            (EFFECTS_PAGE, Rain),
            (EFFECTS_PAGE, Wind),
            (EFFECTS_PAGE, Lightning),
            (5, FreezeTraffic),
            (5, RiotMode),
            (CLEANUP_PAGE, RevealMap),
        ] {
            let id = BASE + label as usize;
            let rows: Vec<usize> = (0..TAB.count(&m, p)).map(|r| TAB.index(&m, p, r)).collect();
            assert!(rows.contains(&id), "{label:?} missing on page {p}");
            assert_eq!(TAB.decode_row("World", &format!("{label:?}")), Some(id));
            assert_eq!(Fav::decode(&TAB.encode_row(id).unwrap()), Some(Fav::Row(id)));
        }
        // Release Weather is folded into the Keep Weather switch: the old
        // row token maps to Persist, and no page exposes a separate Clear row.
        let persist = BASE + Persist as usize;
        assert_eq!(TAB.decode_row("World", "Clear"), Some(persist));
        assert_eq!(Fav::decode("row:World.Clear"), Some(Fav::Row(persist)));
        assert_eq!(Fav::decode("row:World.Persist"), Some(Fav::Row(persist)));
        assert!(!TAB.favorite_row_ids().contains(&(BASE + Clear as usize)));
        // Snow and Snow Day rows are removed honestly (no native snow); their
        // Op ids stay in place but old favorites/keybinds are dropped safely.
        for (label, op) in [("Snow", Snow), ("SnowDay", SnowDay)] {
            let id = BASE + op as usize;
            assert_eq!(TAB.decode_row("World", label), None);
            assert_eq!(Fav::decode(&format!("row:World.{label}")), None);
            assert!(!TAB.favorite_row_ids().contains(&id));
            for p in 0..PAGE_COUNT {
                for r in 0..TAB.count(&m, p) {
                    assert_ne!(TAB.current_row_id(&m, p, r), Some(id));
                }
            }
        }
        for p in 0..PAGE_COUNT {
            for r in 0..TAB.count(&m, p) {
                assert_ne!(TAB.current_row_id(&m, p, r), Some(BASE + Clear as usize));
            }
        }
        for label in page_labels(&m, WEATHER_PAGE)
            .into_iter()
            .chain(page_labels(&m, SKY_PAGE))
            .chain(page_labels(&m, EFFECTS_PAGE))
        {
            assert_ne!(label, "Release Weather");
            assert_ne!(label, "Weather Group");
        }
    }
    #[test]
    fn weather_hub_navigation_parent_and_old_release_hotkey() {
        use crate::core::binds::Input;
        use crate::keys::{BACK, FAV};
        let mut m = Menu::fake();
        crate::tabs::init_menu(&mut m);
        m.page = tabs::WORLD_BASE;
        m.tabs.world.ready.fill(true);
        m.row = 1;
        assert_eq!(m.row_view(m.row).label, "Weather");
        m.press(ENTER);
        assert_eq!(m.page, tabs::WORLD_BASE + WEATHER_PAGE);
        assert_eq!(m.breadcrumb(), "MODS / WORLD / WEATHER");
        assert_eq!(m.parent_of(m.page), (tabs::WORLD_BASE, 1));
        assert_eq!(page_labels(&m, WEATHER_PAGE), ["Sky", "Effects"]);
        // Sky page: back returns to the Weather hub's Sky link row.
        m.press(ENTER);
        assert_eq!(m.page, tabs::WORLD_BASE + SKY_PAGE);
        assert_eq!(m.page_name(), "Sky");
        assert_eq!(m.breadcrumb(), "MODS / WORLD / WEATHER / SKY");
        assert_eq!(m.parent_of(m.page), (tabs::WORLD_BASE + WEATHER_PAGE, 0));
        assert_eq!(
            Fav::Page(tabs::WORLD_BASE + SKY_PAGE).encode().as_deref(),
            Some("page:Sky")
        );
        assert_eq!(
            Fav::decode("page:Sky"),
            Some(Fav::Page(tabs::WORLD_BASE + SKY_PAGE))
        );
        m.press(FAV);
        assert_eq!(m.favorites, vec![Fav::Row(BASE + WeatherGroup as usize)]);
        m.press(BACK);
        assert_eq!((m.page, m.row), (tabs::WORLD_BASE + WEATHER_PAGE, 0));
        // Effects page: back returns to the Weather hub's Effects link row.
        m.row = 1;
        m.press(ENTER);
        assert_eq!(m.page, tabs::WORLD_BASE + EFFECTS_PAGE);
        assert_eq!(m.page_name(), "Effects");
        assert_eq!(m.breadcrumb(), "MODS / WORLD / WEATHER / EFFECTS");
        assert_eq!(m.parent_of(m.page), (tabs::WORLD_BASE + WEATHER_PAGE, 1));
        assert_eq!(
            Fav::Page(tabs::WORLD_BASE + EFFECTS_PAGE).encode().as_deref(),
            Some("page:Effects")
        );
        assert_eq!(
            Fav::decode("page:Effects"),
            Some(Fav::Page(tabs::WORLD_BASE + EFFECTS_PAGE))
        );
        m.press(BACK);
        assert_eq!((m.page, m.row), (tabs::WORLD_BASE + WEATHER_PAGE, 1));
        m.press(BACK);
        assert_eq!((m.page, m.row), (tabs::WORLD_BASE, 1));

        // Old Release Weather keybind maps to the Keep Weather switch.
        let legacy = "row:World.Clear".to_string();
        m.load_binds(vec![(legacy, "key:G".into())]);
        let persist = Fav::Row(BASE + Persist as usize);
        assert_eq!(m.binds.get(persist).unwrap().key, Some(71));
        QUEUE.lock().unwrap().clear();
        assert!(m.fire(Input::Key(71), false));
        assert_eq!(m.tabs.world[Persist], 1);
        assert!(m.fire(Input::Key(71), false));
        assert_eq!(m.tabs.world[Persist], 0);
        QUEUE.lock().unwrap().clear();
    }
    #[test]
    fn weather_group_filters_sky_and_new_choices_cycle() {
        use crate::vehicle_tools::garage::owner::joaat;
        let mut s = available();
        s.ready[Sky as usize] = true;
        s.ready[WeatherGroup as usize] = true;
        s.skies = vec![
            (joaat("AM_Sunny"), "Sunny".into()),
            (joaat("SUNNY"), "Sunny".into()),
            (joaat("AM_Drizzle"), "Drizzle".into()),
            (joaat("AM_Sunny_Su"), "Sunny".into()),
        ];
        s[Sky] = 0;
        assert_eq!(s[WeatherGroup], 0);
        assert!(s.edit(Sky, RIGHT));
        assert_eq!(s[Sky], 2);
        assert!(s.edit(Sky, RIGHT));
        assert_eq!(s[Sky], 0);
        assert!(s.edit(Sky, LEFT));
        assert_eq!(s[Sky], 2);
        assert!(s.edit(WeatherGroup, RIGHT)); // classic
        assert_eq!((s[WeatherGroup], s[Sky]), (1, 1));
        assert!(s.edit(Sky, RIGHT));
        assert_eq!(s[Sky], 1);
        assert!(s.edit(WeatherGroup, RIGHT)); // winter: no entries
        assert_eq!(s[WeatherGroup], 2);
        assert!(!s.edit(Sky, RIGHT));
        assert!(s.edit(WeatherGroup, RIGHT));
        assert!(s.edit(WeatherGroup, RIGHT)); // summer
        assert_eq!((s[WeatherGroup], s[Sky]), (4, 3));
        for (op, n) in [
            (Rain, RAIN_CHOICES.len()),
            (Wind, WIND_CHOICES.len()),
            (Snow, SNOW_CHOICES.len()),
        ] {
            let before = s[op];
            assert!(s.edit(op, RIGHT));
            assert_eq!(s[op], (before + 1) % n);
            assert!(s.edit(op, LEFT));
            assert_eq!(s[op], before);
        }
        for (op, verb) in [
            (SnowDay, "APPLY"),
            (Lightning, "APPLY"),
            (WeatherReset, "APPLY"),
            (RevealMap, "APPLY"),
        ] {
            assert!(matches!(s.view(op).widget, Widget::Action { verb: v } if v == verb));
            assert!(s.edit(op, ENTER));
            assert!(!s.edit(op, RIGHT));
        }
        assert!(matches!(s.view(FreezeTraffic).widget, Widget::Switch { on: false }));
        assert!(matches!(s.view(RiotMode).widget, Widget::Switch { on: false }));
        assert!(s.edit(FreezeTraffic, ENTER));
        assert!(s.edit(RiotMode, ENTER));
        assert!(matches!(s.view(FreezeTraffic).widget, Widget::Switch { on: true }));
        assert!(matches!(s.view(RiotMode).widget, Widget::Switch { on: true }));
        s.reveal_armed = true;
        assert_eq!(s.view(RevealMap).label, "Reveal Map (press again)");
    }
    #[test]
    fn reset_defaults_clears_new_world_controls() {
        let mut s = available();
        s[FreezeTraffic] = 1;
        s[RiotMode] = 1;
        s[WeatherGroup] = 6;
        s[Rain] = 5;
        s[Wind] = 4;
        s[Snow] = 5;
        s[NightVision] = 1;
        s[Blackout] = 1;
        s[ScreenFilter] = 5;
        s.reveal_armed = true;
        s.reset_to_defaults(None, 0);
        for op in [
            FreezeTraffic,
            RiotMode,
            WeatherGroup,
            Rain,
            Wind,
            Snow,
            SnowDay,
            Lightning,
            WeatherReset,
            RevealMap,
            NightVision,
            ThermalVision,
            Blackout,
            ScreenFilter,
        ] {
            assert_eq!(s[op], 0, "{op:?}");
        }
        assert!(!s.reveal_armed);
        assert_eq!(s.view(RevealMap).label, "Reveal Map (saved in game)");
    }
    #[test]
    fn new_world_ui_strings_are_translated_in_all_languages() {
        use crate::i18n::Language;
        let keys = [
            "Freeze Traffic & Peds",
            "Riot Mode",
            "Reveal Map (saved in game)",
            "Reveal Map (press again)",
            "Sky",
            "Effects",
            "Category",
            "Weather Group",
            "Main",
            "Classic",
            "Winter",
            "Spring",
            "Summer",
            "Autumn",
            "Mission",
            "Rain",
            "Weather Decides",
            "None",
            "Drizzle",
            "Light Rain",
            "Heavy Rain",
            "Wind",
            "Calm",
            "Breeze",
            "Windy",
            "Strong",
            "Gale",
            "Snow",
            "Off",
            "Flurries",
            "Light Snow",
            "Medium Snow",
            "Heavy Snow",
            "Blizzard",
            "Snow Day",
            "Lightning Strike",
            "Back to Normal Weather",
            "Filters",
            "Night Vision",
            "Thermal Vision",
            "Blackout",
            "Screen Filter",
            "Black & White",
            "Security Cam",
            "Night Vision Tint",
            "Underwater",
            "Deep Blue",
            "Pink",
            "Yellow",
            "Retro Lines",
            "Crimson",
            "Warm Sun",
            "High Contrast",
        ];
        for lang in Language::ALL.into_iter().filter(|l| *l != Language::En) {
            for key in keys {
                assert!(
                    crate::i18n::path_is_translated(lang, key),
                    "{} misses {key:?}",
                    lang.code()
                );
            }
        }
    }
    #[test]
    fn world_page_order_and_filters_link_navigation() {
        use crate::keys::{BACK, FAV};
        assert_eq!(
            PAGES.iter().map(|p| p.name).collect::<Vec<_>>(),
            [
                "World",
                "Time",
                "Weather",
                "NPCs",
                "Bodyguards",
                "Traffic & Population",
                "Physics",
                "ESP",
                "Clean Up",
                "Sky",
                "Effects",
                "Filters",
                "Missions",
                "Chapter 1",
                "Chapter 2",
                "Chapter 3",
                "Chapter 4",
                "Chapter 5",
                "Other Missions",
                "Mission",
            ]
        );
        assert_eq!(missions::ROOT, PAGES.iter().position(|p| p.name == "Missions").unwrap());
        assert_eq!(missions::PAGE_COUNT, PAGE_COUNT - missions::ROOT);
        assert_eq!(PAGES[FILTERS_PAGE].name, "Filters");
        assert_eq!(PAGES[FILTERS_PAGE].heading, "WORLD / FILTERS");
        assert_eq!(PAGE_COUNT, PAGES.len());
        assert_eq!(TAB.count(&Menu::fake(), FILTERS_PAGE), 4);
        let token = Fav::Page(tabs::WORLD_BASE + FILTERS_PAGE);
        assert_eq!(token.encode().as_deref(), Some("page:Filters"));
        assert_eq!(Fav::decode("page:Filters"), Some(token));
        let mut m = Menu::fake();
        m.page = tabs::WORLD_BASE;
        m.tabs.world.ready.fill(true);
        assert_eq!(TAB.count(&m, 0), LINKS.len());
        m.row = FILTER_LINK_ROW;
        assert_eq!(m.row_view(m.row).label, "Filters");
        assert_eq!(TAB.fav_target(&m, 0, FILTER_LINK_ROW), Some(token));
        m.press(ENTER);
        assert_eq!(m.page, tabs::WORLD_BASE + FILTERS_PAGE);
        assert_eq!(m.page_name(), "Filters");
        assert_eq!(m.breadcrumb(), "MODS / WORLD / FILTERS");
        assert_eq!(m.parent_of(m.page), (tabs::WORLD_BASE, FILTER_LINK_ROW));
        assert_eq!(
            page_labels(&m, FILTERS_PAGE),
            ["Night Vision", "Thermal Vision", "Blackout", "Screen Filter"]
        );
        m.press(FAV);
        assert_eq!(m.favorites, vec![Fav::Row(BASE + NightVision as usize)]);
        m.press(BACK);
        assert_eq!((m.page, m.row), (tabs::WORLD_BASE, FILTER_LINK_ROW));
        // Spawner stays the last hub link after Filters.
        assert_eq!(
            TAB.fav_target(&m, 0, LINKS.len() - 1),
            Some(Fav::Page(tabs::spawner::root()))
        );
    }
    #[test]
    fn filter_rows_choices_mutual_exclusion_and_tokens() {
        let m = Menu::fake();
        assert_eq!(TAB.count(&m, FILTERS_PAGE), FILTER_OPS.len());
        assert_eq!(
            page_labels(&m, FILTERS_PAGE),
            ["Night Vision", "Thermal Vision", "Blackout", "Screen Filter"]
        );
        assert_eq!(TAB.count(&m, ESP_PAGE), ESP_OPS.len());
        // The rows live on their own page and are not section headers.
        let entries = TAB.entries(&m, FILTERS_PAGE);
        assert!(!entries.iter().any(|e| matches!(e, Entry::Header(_))));
        for (row, op) in FILTER_OPS.into_iter().enumerate() {
            assert_eq!(
                TAB.index(&m, FILTERS_PAGE, row),
                BASE + op as usize,
                "{op:?}"
            );
            assert_eq!(
                TAB.current_row_id(&m, FILTERS_PAGE, row),
                Some(BASE + op as usize)
            );
        }
        for (op, key) in [
            (NightVision, "row:World.NightVision"),
            (ThermalVision, "row:World.ThermalVision"),
            (Blackout, "row:World.Blackout"),
            (ScreenFilter, "row:World.ScreenFilter"),
        ] {
            let id = BASE + op as usize;
            assert_eq!(TAB.decode_row("World", &format!("{op:?}")), Some(id));
            assert_eq!(TAB.encode_row(id).as_deref(), Some(&format!("row:World.{op:?}")[..]));
            assert_eq!(Fav::decode(key), Some(Fav::Row(id)));
            assert_eq!(
                Fav::decode(&TAB.encode_row(id).unwrap()),
                Some(Fav::Row(id))
            );
            assert!(TAB.favorite_row_ids().contains(&id));
            assert!(!TAB.is_action(&m, id));
            assert_eq!(TAB.row_view_by_id(&m, id).unwrap().label, LABEL[op as usize]);
        }
        let mut s = available();
        for op in FILTER_OPS {
            assert!(matches!(
                s.view(op).widget,
                Widget::Switch { on: false } | Widget::Choice { .. }
            ));
        }
        // Night and thermal are mutually exclusive switches.
        assert!(s.edit(NightVision, ENTER));
        assert_eq!((s[NightVision], s[ThermalVision]), (1, 0));
        assert!(matches!(s.view(NightVision).widget, Widget::Switch { on: true }));
        assert!(s.edit(ThermalVision, RIGHT));
        assert_eq!((s[NightVision], s[ThermalVision]), (0, 1));
        assert!(matches!(s.view(NightVision).widget, Widget::Switch { on: false }));
        assert!(matches!(s.view(ThermalVision).widget, Widget::Switch { on: true }));
        assert!(s.edit(ThermalVision, ENTER));
        assert_eq!((s[NightVision], s[ThermalVision]), (0, 0));
        assert!(s.edit(NightVision, LEFT));
        assert_eq!((s[NightVision], s[ThermalVision]), (1, 0));
        assert!(s.edit(NightVision, ENTER));
        assert_eq!(s[NightVision], 0);
        assert!(s.edit(Blackout, ENTER));
        assert_eq!(s[Blackout], 1);
        assert!(matches!(s.view(Blackout).widget, Widget::Switch { on: true }));
        // Screen Filter: Off + curated modifiers, LEFT/RIGHT/ENTER cycle.
        assert_eq!(filters::CHOICE_COUNT, 12);
        assert!(matches!(&s.view(ScreenFilter).widget, Widget::Choice { text } if text == "Off"));
        assert!(s.edit(ScreenFilter, RIGHT));
        assert_eq!(s[ScreenFilter], 1);
        assert!(matches!(&s.view(ScreenFilter).widget, Widget::Choice { text } if text == "Black & White"));
        assert!(s.edit(ScreenFilter, LEFT));
        assert_eq!(s[ScreenFilter], 0);
        assert!(s.edit(ScreenFilter, LEFT));
        assert_eq!(s[ScreenFilter], filters::CHOICE_COUNT - 1);
        assert!(matches!(&s.view(ScreenFilter).widget, Widget::Choice { text } if text == "High Contrast"));
        assert!(s.edit(ScreenFilter, RIGHT));
        assert_eq!(s[ScreenFilter], 0);
        s.reset_to_defaults(None, 0);
        assert_eq!(s.filter_values(), [0, 0, 0, 0]);
        // Active filters or their keybinds start the fiber (persisted restore).
        for op in FILTER_OPS {
            let mut m = Menu::fake();
            assert!(!TAB.needs_fiber(&m));
            m.tabs.world[op] = 1;
            assert!(TAB.needs_fiber(&m), "{op:?} active");
            let mut m = Menu::fake();
            let token = Fav::Row(BASE + op as usize).encode().unwrap();
            m.load_binds(vec![(token, "key:G".into())]);
            assert!(TAB.needs_fiber(&m), "{op:?} bound");
        }
    }
    #[test]
    fn filters_ini_round_trip_and_sanitize() {
        let path = std::env::temp_dir().join(format!("world-filters-{}.ini", std::process::id()));
        let mut text = "[World]\nTraffic = 0\nPopulation = 25%\nEspEnabled = 1\nNightVision = 1\nThermalVision = 1\nBlackout = 1\nScreenFilter = 4\nUnknown = 7\n".to_string();
        std::fs::write(&path, &text).unwrap();
        let mut m = Menu::fake();
        TAB.load(&mut m, &path);
        // Both vision modes persisted on: NightVision wins.
        assert_eq!(m.tabs.world.filter_values(), [1, 0, 1, 4]);
        assert_eq!(m.tabs.world.switches(), [0, 1]);
        assert_eq!(m.tabs.world[EspEnabled], 1);
        assert!(!TAB.dirty(&m));
        m.tabs.world.ready.fill(true);
        assert!(m.tabs.world.edit(ScreenFilter, LEFT));
        assert_eq!(m.tabs.world[ScreenFilter], 3);
        assert!(m.tabs.world.edit(ThermalVision, ENTER));
        assert_eq!(m.tabs.world.filter_values(), [0, 1, 1, 3]);
        assert!(TAB.dirty(&m));
        TAB.save(&m, &mut text);
        for want in [
            "NightVision = 0",
            "ThermalVision = 1",
            "Blackout = 1",
            "ScreenFilter = 3",
            "EspEnabled = 1",
            "Unknown = 7",
        ] {
            assert!(text.contains(want), "missing {want:?} in {text}");
        }
        std::fs::write(&path, &text).unwrap();
        let mut reload = Menu::fake();
        TAB.load(&mut reload, &path);
        assert_eq!(reload.tabs.world.filter_values(), [0, 1, 1, 3]);
        assert!(!TAB.dirty(&reload));
        // Corrupt/out-of-range filter values fall back to defaults.
        let bad = "[World]\nNightVision = maybe\nThermalVision = true\nBlackout = on\nScreenFilter = 99\n";
        std::fs::write(&path, bad).unwrap();
        let mut bad_menu = Menu::fake();
        TAB.load(&mut bad_menu, &path);
        assert_eq!(bad_menu.tabs.world.filter_values(), [0, 1, 1, 0]);
        let _ = std::fs::remove_file(path);
    }
    #[test]
    fn controller_dpad_reaches_moved_rows_and_favorites() {
        use crate::input_block::XInputGamepad;
        use crate::pad::{
            BTN_A, BTN_B, BTN_DPAD_DOWN, BTN_DPAD_RIGHT, BTN_Y, PadCombo, PadTracker,
        };
        let mut m = Menu::fake();
        m.page = tabs::WORLD_BASE;
        m.tabs.world.ready.fill(true);
        let mut tracker = PadTracker::default();
        let mut t = 1000u64;
        let mut apply = |tracker: &mut PadTracker, m: &mut Menu, buttons: u16, t: &mut u64| {
            let ev = tracker.update(
                XInputGamepad { buttons, ..Default::default() },
                PadCombo::RbRight,
                *t,
            );
            *t += 100;
            for k in ev.keys {
                m.press(k);
            }
            let ev = tracker.update(XInputGamepad::default(), PadCombo::RbRight, *t);
            *t += 100;
            for k in ev.keys {
                m.press(k);
            }
        };
        for _ in 0..6 {
            apply(&mut tracker, &mut m, BTN_DPAD_DOWN, &mut t);
        }
        assert_eq!((m.row, m.row_view(m.row).label.as_str()), (6, "Clean Up"));
        apply(&mut tracker, &mut m, BTN_A, &mut t);
        assert_eq!(m.page, tabs::WORLD_BASE + CLEANUP_PAGE);
        assert_eq!(m.row, 0);
        let before = m.tabs.world[ClearRadius];
        apply(&mut tracker, &mut m, BTN_DPAD_RIGHT, &mut t);
        assert_eq!(m.tabs.world[ClearRadius], (before + 1) % clear::RADIUS_CHOICES.len());
        QUEUE.lock().unwrap().clear();
        apply(&mut tracker, &mut m, BTN_DPAD_DOWN, &mut t);
        assert_eq!(m.row, 1);
        apply(&mut tracker, &mut m, BTN_Y, &mut t);
        assert_eq!(m.favorites, vec![Fav::Row(BASE + ClearArea as usize)]);
        apply(&mut tracker, &mut m, BTN_B, &mut t);
        assert_eq!((m.page, m.row), (tabs::WORLD_BASE, 6));
        m.row = 4;
        apply(&mut tracker, &mut m, BTN_A, &mut t);
        assert_eq!(m.page, tabs::WORLD_BASE + PHYSICS_PAGE);
        apply(&mut tracker, &mut m, BTN_DPAD_DOWN, &mut t);
        apply(&mut tracker, &mut m, BTN_DPAD_DOWN, &mut t);
        assert_eq!(m.row_view(m.row).label, "Sea Level");
        let before = m.tabs.world[SeaLevel];
        apply(&mut tracker, &mut m, BTN_DPAD_RIGHT, &mut t);
        assert_eq!(m.tabs.world[SeaLevel], (before + 1) % flood::CHOICES.len());
        QUEUE.lock().unwrap().clear();
    }
}

#[test]
fn search_and_favorite_world_controls() {
    use crate::keys::{DOWN, FAV};
    for (query, target) in [
        ("FREEZE TIME", Fav::Row(BASE + Freeze as usize)),
        ("SEA LEVEL", Fav::Row(BASE + SeaLevel as usize)),
        ("CLEAR AREA RADIUS", Fav::Row(BASE + ClearRadius as usize)),
        ("CLEAR NEARBY AREA", Fav::Row(BASE + ClearArea as usize)),
        ("FREEZE TRAFFIC", Fav::Row(BASE + FreezeTraffic as usize)),
        ("RIOT MODE", Fav::Row(BASE + RiotMode as usize)),
        ("REVEAL MAP", Fav::Row(BASE + RevealMap as usize)),
        ("CATEGORY", Fav::Row(BASE + WeatherGroup as usize)),
        ("LIGHTNING STRIKE", Fav::Row(BASE + Lightning as usize)),
        (
            "BACK TO NORMAL WEATHER",
            Fav::Row(BASE + WeatherReset as usize),
        ),
        ("BODYGUARDS", Fav::Page(tabs::WORLD_BASE + 4)),
        ("NIGHT VISION", Fav::Row(BASE + NightVision as usize)),
        ("THERMAL VISION", Fav::Row(BASE + ThermalVision as usize)),
        ("BLACKOUT", Fav::Row(BASE + Blackout as usize)),
        ("SCREEN FILTER", Fav::Row(BASE + ScreenFilter as usize)),
    ] {
        let mut m = Menu::fake();
        m.row = m.home_index("Search");
        m.press(ENTER);
        for c in query.bytes() {
            assert!(m.type_key(c as u32));
        }
        m.press(DOWN);
        let idx = (0..m.count())
            .find(|&r| m.fav_target_at(r) == Some(target))
            .unwrap_or_else(|| panic!("query={query} missing target {target:?}"));
        m.row = idx;
        m.press(FAV);
        assert_eq!(m.favorites, vec![target]);
    }
    // The new Clean Up page is searchable like every other subcategory page.
    let mut m = Menu::fake();
    m.row = m.home_index("Search");
    m.press(ENTER);
    for c in "CLEAN UP".bytes() {
        assert!(m.type_key(c as u32));
    }
    let targets: Vec<Fav> = (0..m.count()).filter_map(|r| m.fav_target_at(r)).collect();
    assert!(
        targets.contains(&Fav::Page(tabs::WORLD_BASE + CLEANUP_PAGE)),
        "{targets:?}"
    );
    for (query, page) in [
        ("SKY", SKY_PAGE),
        ("EFFECTS", EFFECTS_PAGE),
        ("FILTERS", FILTERS_PAGE),
    ] {
        let mut m = Menu::fake();
        m.row = m.home_index("Search");
        m.press(ENTER);
        for c in query.bytes() {
            assert!(m.type_key(c as u32));
        }
        let targets: Vec<Fav> = (0..m.count()).filter_map(|r| m.fav_target_at(r)).collect();
        assert!(
            targets.contains(&Fav::Page(tabs::WORLD_BASE + page)),
            "{query}: {targets:?}"
        );
    }
}
