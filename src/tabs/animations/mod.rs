//! Animations tab: categorized GTA VI animations (`Animations > Category > Subcategory > clips`)
//! with play/stop, Enter-on-playing-clip toggle, auto-stop when moving, loop, and
//! upper-body-only options.

pub mod catalog;
pub mod game;
pub mod scenarios;
#[cfg(test)]
mod tests;

use crate::{
    core::tab::{
        DecodedFav, Entry, HomeEntry, HomeStyle, PageDef, Parent, RowView, Shot, Tab, Widget,
    },
    ini,
    keys::{ENTER, LEFT, RIGHT},
    menu::{Fav, Menu},
    tabs,
};
use catalog::{CATEGORIES, SUBCATEGORIES, SUBCATEGORY_COUNT};
use scenarios::{SCENARIO_GROUP_COUNT, SCENARIO_GROUPS};
use std::path::Path;
use windows::Win32::Foundation::HMODULE;

pub const LOCAL_ROOT: usize = 0;
pub const LOCAL_CAT_BASE: usize = 1;
pub const CATEGORY_COUNT: usize = 8;
pub const LOCAL_SUB_BASE: usize = LOCAL_CAT_BASE + CATEGORY_COUNT;
pub const LOCAL_SCENARIOS_ROOT: usize = LOCAL_SUB_BASE + SUBCATEGORY_COUNT;
pub const LOCAL_SCENARIO_GROUP_BASE: usize = LOCAL_SCENARIOS_ROOT + 1;
pub const PAGE_COUNT: usize = LOCAL_SCENARIO_GROUP_BASE + SCENARIO_GROUP_COUNT;

const PAGES: &[PageDef] = &[
    // Root (0)
    PageDef::new("Animations", "MODS / ANIMATIONS", false),
    // Categories (1..9)
    PageDef::new("Dances", "ANIMATIONS / DANCES", false),
    PageDef::new("Emotes", "ANIMATIONS / EMOTES", false),
    PageDef::new("Gestures", "ANIMATIONS / GESTURES", false),
    PageDef::new("Sit & Lie", "ANIMATIONS / SIT & LIE", false),
    PageDef::new("Fitness", "ANIMATIONS / FITNESS", false),
    PageDef::new("Work", "ANIMATIONS / WORK", false),
    PageDef::new("Sports & Tricks", "ANIMATIONS / SPORTS & TRICKS", false),
    PageDef::new("Misc", "ANIMATIONS / MISC", false),
    // Subcategories (9..42) — order MUST match catalog::SUBCATEGORIES
    PageDef::new("Hip Hop", "ANIMATIONS / DANCES / HIP HOP", false),
    PageDef::new("Latin", "ANIMATIONS / DANCES / LATIN", false),
    PageDef::new("Rock", "ANIMATIONS / DANCES / ROCK", false),
    PageDef::new("Techno & EDM", "ANIMATIONS / DANCES / TECHNO & EDM", false),
    PageDef::new("Club & Groove", "ANIMATIONS / DANCES / CLUB & GROOVE", false),
    PageDef::new("Twerk & Pole", "ANIMATIONS / DANCES / TWERK & POLE", false),
    PageDef::new("Cheers & Social", "ANIMATIONS / EMOTES / CHEERS & SOCIAL", false),
    PageDef::new("Food, Drink & Smoke", "ANIMATIONS / EMOTES / FOOD, DRINK & SMOKE", false),
    PageDef::new("Phone & Camera", "ANIMATIONS / EMOTES / PHONE & CAMERA", false),
    PageDef::new("Moods & Idles", "ANIMATIONS / EMOTES / MOODS & IDLES", false),
    PageDef::new("Insults & Aggro", "ANIMATIONS / GESTURES / INSULTS & AGGRO", false),
    PageDef::new("Nods & Head", "ANIMATIONS / GESTURES / NODS & HEAD", false),
    PageDef::new("Waves & Greetings", "ANIMATIONS / GESTURES / WAVES & GREETINGS", false),
    PageDef::new("Shrugs & Expressive", "ANIMATIONS / GESTURES / SHRUGS & EXPRESSIVE", false),
    PageDef::new("Police", "ANIMATIONS / GESTURES / POLICE", false),
    PageDef::new("Sitting", "ANIMATIONS / SIT & LIE / SITTING", false),
    PageDef::new("Lying & Beach", "ANIMATIONS / SIT & LIE / LYING & BEACH", false),
    PageDef::new("Leaning", "ANIMATIONS / SIT & LIE / LEANING", false),
    PageDef::new("Kneel & Squat", "ANIMATIONS / SIT & LIE / KNEEL & SQUAT", false),
    PageDef::new("Bodyweight & Warmup", "ANIMATIONS / FITNESS / BODYWEIGHT & WARMUP", false),
    PageDef::new("Free Weights", "ANIMATIONS / FITNESS / FREE WEIGHTS", false),
    PageDef::new("Gym Machines & Bars", "ANIMATIONS / FITNESS / GYM MACHINES & BARS", false),
    PageDef::new("Cleaning", "ANIMATIONS / WORK / CLEANING", false),
    PageDef::new("Construction & Repair", "ANIMATIONS / WORK / CONSTRUCTION & REPAIR", false),
    PageDef::new("Lawn & Garden", "ANIMATIONS / WORK / LAWN & GARDEN", false),
    PageDef::new("Food & Retail", "ANIMATIONS / WORK / FOOD & RETAIL", false),
    PageDef::new("Security & Guard", "ANIMATIONS / WORK / SECURITY & GUARD", false),
    PageDef::new("Sports", "ANIMATIONS / SPORTS & TRICKS / SPORTS", false),
    PageDef::new("Flips", "ANIMATIONS / SPORTS & TRICKS / FLIPS", false),
    PageDef::new("Dives", "ANIMATIONS / SPORTS & TRICKS / DIVES", false),
    PageDef::new("Reading & Tech", "ANIMATIONS / MISC / READING & TECH", false),
    PageDef::new("Street & Errands", "ANIMATIONS / MISC / STREET & ERRANDS", false),
    PageDef::new("Water & Wash", "ANIMATIONS / MISC / WATER & WASH", false),
    // Scenarios root (42)
    PageDef::new("Scenarios", "ANIMATIONS / SCENARIOS", false),
    // Scenario groups (43..53) — order MUST match scenarios::SCENARIO_GROUPS
    PageDef::new("Dance & Club", "ANIMATIONS / SCENARIOS / DANCE & CLUB", false),
    PageDef::new("Sitting", "ANIMATIONS / SCENARIOS / SITTING", false),
    PageDef::new("Standing", "ANIMATIONS / SCENARIOS / STANDING", false),
    PageDef::new("Leaning", "ANIMATIONS / SCENARIOS / LEANING", false),
    PageDef::new("Lounging", "ANIMATIONS / SCENARIOS / LOUNGING", false),
    PageDef::new("Carrying", "ANIMATIONS / SCENARIOS / CARRYING", false),
    PageDef::new("World Props", "ANIMATIONS / SCENARIOS / WORLD PROPS", false),
    PageDef::new("Vehicle Actions", "ANIMATIONS / SCENARIOS / VEHICLE ACTIONS", false),
    PageDef::new("Action & Swim", "ANIMATIONS / SCENARIOS / ACTION & SWIM", false),
    PageDef::new("Ambient Variants", "ANIMATIONS / SCENARIOS / AMBIENT VARIANTS", false),
];

const CAT_PAGE_TOKENS: [&str; LOCAL_SUB_BASE] = [
    "Animations",
    "AnimationsDances",
    "AnimationsEmotes",
    "AnimationsGestures",
    "AnimationsSitLie",
    "AnimationsFitness",
    "AnimationsWork",
    "AnimationsSportsTricks",
    "AnimationsMisc",
];
const SCENARIOS_ROOT_TOKEN: &str = "AnimationsScenarios";

// --- Owned global row IDs (kept strictly inside 3_000_000..3_999_999) ---
pub const ROW_COUNT: usize = 6;
const ROW_BASE: usize = 3_000_000;
pub const ROW_STOP: usize = ROW_BASE;
pub const ROW_LOOP: usize = ROW_BASE + 1;
pub const ROW_UPPER: usize = ROW_BASE + 2;
pub const ROW_STOP_MOVING: usize = ROW_BASE + 3;
pub const ROW_SCENARIO_STOP: usize = ROW_BASE + 4;
pub const ROW_SCENARIO_LOOP: usize = ROW_BASE + 5;
pub const ROW_CLIP_BASE: usize = ROW_BASE + 100;
pub const ROW_SCENARIO_BASE: usize = ROW_BASE + 10_000;

const ROOT_ROW_SEARCH: usize = 0;
const ROOT_ROW_STOP: usize = 1;
const ROOT_ROW_LOOP: usize = 2;
const ROOT_ROW_UPPER: usize = 3;
const ROOT_ROW_STOP_MOVING: usize = 4;
const ROOT_ROW_CAT_BASE: usize = 5;
pub const ROOT_ROW_SCENARIOS: usize = ROOT_ROW_CAT_BASE + CATEGORY_COUNT;

const SCEN_ROW_SEARCH: usize = 0;
const SCEN_ROW_STOP: usize = 1;
const SCEN_ROW_LOOP: usize = 2;
const SCEN_ROW_GROUP_BASE: usize = 3;

const CHILD_ROW_STOP: usize = 0;
const CHILD_ROW_ITEM_BASE: usize = 1;

const INI_SECTION: &str = "Animations";

#[derive(Clone, PartialEq, Debug)]
pub struct State {
    pub loop_anim: bool,
    pub upper_body: bool,
    pub stop_when_moving: bool,
    pub active: Option<usize>,
    pub scenario_loop: bool,
    pub active_scenario: Option<usize>,
    pub dirty: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            loop_anim: true,
            upper_body: false,
            stop_when_moving: true,
            active: None,
            scenario_loop: true,
            active_scenario: None,
            dirty: false,
        }
    }
}

pub static TAB: AnimationsTab = AnimationsTab;
pub struct AnimationsTab;

fn is_available(m: &Menu) -> bool {
    !m.live || game::available()
}

fn is_scenario_available(m: &Menu) -> bool {
    !m.live || scenarios::available()
}

fn is_scenario_stop_available(m: &Menu) -> bool {
    !m.live || scenarios::stop_available()
}

fn category_for_page(local_page: usize) -> Option<usize> {
    let cat = local_page.checked_sub(LOCAL_CAT_BASE)?;
    (cat < CATEGORY_COUNT).then_some(cat)
}

fn subcategory_for_page(local_page: usize) -> Option<usize> {
    let sub = local_page.checked_sub(LOCAL_SUB_BASE)?;
    (sub < SUBCATEGORY_COUNT).then_some(sub)
}

fn scenario_group_for_page(local_page: usize) -> Option<usize> {
    let grp = local_page.checked_sub(LOCAL_SCENARIO_GROUP_BASE)?;
    (grp < SCENARIO_GROUP_COUNT).then_some(grp)
}

fn sub_index_at(cat_page: usize, row: usize) -> Option<usize> {
    let cat = category_for_page(cat_page)?;
    let slot = row.checked_sub(CHILD_ROW_ITEM_BASE)?;
    catalog::catalog().subcategories_of(cat).get(slot).copied()
}

fn anim_index_at(sub_page: usize, row: usize) -> Option<usize> {
    let sub = subcategory_for_page(sub_page)?;
    let slot = row.checked_sub(CHILD_ROW_ITEM_BASE)?;
    catalog::catalog().entries_in_sub(sub).get(slot).copied()
}

fn scenario_index_at(group_page: usize, row: usize) -> Option<usize> {
    let grp = scenario_group_for_page(group_page)?;
    let slot = row.checked_sub(CHILD_ROW_ITEM_BASE)?;
    scenarios::catalog().entries_in_group(grp).get(slot).copied()
}

fn clip_idx_from_row_id(row_id: usize) -> Option<usize> {
    let idx = row_id.checked_sub(ROW_CLIP_BASE)?;
    (idx < catalog::catalog().entries.len()).then_some(idx)
}

fn scenario_idx_from_row_id(row_id: usize) -> Option<usize> {
    let idx = row_id.checked_sub(ROW_SCENARIO_BASE)?;
    (idx < scenarios::catalog().entries.len()).then_some(idx)
}

pub(crate) fn is_scenario_row(row_id: usize) -> bool {
    scenario_idx_from_row_id(row_id).is_some()
}

fn stop_view(m: &Menu) -> RowView {
    let verb = if m.tabs.animations.active.is_some() {
        "Stop"
    } else {
        "Clear"
    };
    RowView::new("Stop Animation", Widget::Action { verb }, is_available(m))
}

fn scenario_stop_view(m: &Menu) -> RowView {
    let verb = if m.tabs.animations.active_scenario.is_some() {
        "Stop"
    } else {
        "Clear"
    };
    RowView::new(
        "Stop Scenario",
        Widget::Action { verb },
        is_scenario_stop_available(m),
    )
}

fn clip_view(m: &Menu, idx: usize) -> Option<RowView> {
    let entry = catalog::catalog().get(idx)?;
    let verb = if m.tabs.animations.active == Some(idx) {
        "Playing"
    } else {
        "Play"
    };
    Some(RowView::new(
        entry.label.as_str(),
        Widget::Action { verb },
        is_available(m),
    ))
}

fn scenario_view(m: &Menu, idx: usize) -> Option<RowView> {
    let entry = scenarios::catalog().get(idx)?;
    let verb = if m.tabs.animations.active_scenario == Some(idx) {
        "Playing"
    } else {
        "Play"
    };
    Some(RowView::new(
        entry.label.as_str(),
        Widget::Action { verb },
        is_scenario_available(m),
    ))
}

fn play_anim(m: &mut Menu, idx: usize) {
    let s = &mut m.tabs.animations;
    s.active = Some(idx);
    s.active_scenario = None;
    if m.live {
        game::set_stop_when_moving(s.stop_when_moving);
        game::request_play(idx, s.loop_anim, s.upper_body);
    }
}

fn stop_anim(m: &mut Menu, reason: &'static str) {
    m.tabs.animations.active = None;
    if m.live {
        game::request_stop_with_reason(reason);
    }
}

fn play_scenario(m: &mut Menu, idx: usize) {
    let s = &mut m.tabs.animations;
    s.active = None;
    s.active_scenario = Some(idx);
    if m.live {
        game::set_stop_when_moving(s.stop_when_moving);
        scenarios::request_play(idx, s.scenario_loop);
    }
}

fn stop_scenario(m: &mut Menu, reason: &'static str) {
    m.tabs.animations.active = None;
    m.tabs.animations.active_scenario = None;
    if m.live {
        scenarios::request_stop_with_reason(reason);
    }
}

/// Pressing Enter on the currently playing clip stops it (`reason=toggle`);
/// pressing Enter on any other clip switches playback to that clip.
fn toggle_or_play_anim(m: &mut Menu, idx: usize) {
    if m.tabs.animations.active == Some(idx) {
        stop_anim(m, "toggle");
    } else {
        play_anim(m, idx);
    }
}

/// Pressing Enter on the currently playing scenario stops it (`reason=toggle`);
/// pressing Enter on any other scenario clears the old one and starts the new one.
fn toggle_or_play_scenario(m: &mut Menu, idx: usize) {
    if m.tabs.animations.active_scenario == Some(idx) {
        stop_scenario(m, "toggle");
    } else {
        play_scenario(m, idx);
    }
}

fn toggle_loop(m: &mut Menu) {
    m.tabs.animations.loop_anim = !m.tabs.animations.loop_anim;
    m.tabs.animations.dirty = true;
}

fn toggle_scenario_loop(m: &mut Menu) {
    m.tabs.animations.scenario_loop = !m.tabs.animations.scenario_loop;
    m.tabs.animations.dirty = true;
}

// Upper Body Only and Stop When Moving contradict each other: turning one on turns the other off.
fn toggle_upper(m: &mut Menu) {
    let on = !m.tabs.animations.upper_body;
    m.tabs.animations.upper_body = on;
    if on && m.tabs.animations.stop_when_moving {
        m.tabs.animations.stop_when_moving = false;
        game::set_stop_when_moving(false);
    }
    m.tabs.animations.dirty = true;
}

fn toggle_stop_when_moving(m: &mut Menu) {
    let on = !m.tabs.animations.stop_when_moving;
    m.tabs.animations.stop_when_moving = on;
    if on {
        m.tabs.animations.upper_body = false;
    }
    m.tabs.animations.dirty = true;
    game::set_stop_when_moving(on);
}

impl Tab for AnimationsTab {
    fn id(&self) -> &'static str {
        "animations"
    }

    fn pages(&self) -> &'static [PageDef] {
        PAGES
    }

    fn page_key_name(&self, local: usize) -> &'static str {
        if let Some(sub) = subcategory_for_page(local) {
            SUBCATEGORIES[sub].key_name
        } else if let Some(grp) = scenario_group_for_page(local) {
            SCENARIO_GROUPS[grp].key_name
        } else {
            PAGES[local].name
        }
    }

    fn home(&self) -> Option<HomeEntry> {
        Some(HomeEntry {
            label: "Animations",
            target_page: LOCAL_ROOT,
            style: HomeStyle::Normal,
            favoritable: true,
        })
    }

    fn home_status(&self, m: &Menu) -> Option<bool> {
        (m.tabs.animations.active.is_some() || m.tabs.animations.active_scenario.is_some())
            .then_some(true)
    }

    fn count(&self, _m: &Menu, page: usize) -> usize {
        if page == LOCAL_ROOT {
            ROOT_ROW_SCENARIOS + 1
        } else if let Some(cat) = category_for_page(page) {
            CHILD_ROW_ITEM_BASE + catalog::catalog().subcategories_of(cat).len()
        } else if let Some(sub) = subcategory_for_page(page) {
            CHILD_ROW_ITEM_BASE + catalog::catalog().subcategory_count(sub)
        } else if page == LOCAL_SCENARIOS_ROOT {
            SCEN_ROW_GROUP_BASE + SCENARIO_GROUP_COUNT
        } else if let Some(grp) = scenario_group_for_page(page) {
            CHILD_ROW_ITEM_BASE + scenarios::catalog().group_count(grp)
        } else {
            0
        }
    }

    fn entries(&self, _m: &Menu, page: usize) -> Vec<Entry> {
        if page == LOCAL_ROOT {
            let mut out = Vec::with_capacity(4 + ROOT_ROW_SCENARIOS + 1);
            out.push(Entry::Header("Search"));
            out.push(Entry::Row(ROOT_ROW_SEARCH));
            out.push(Entry::Header("Playback"));
            out.push(Entry::Row(ROOT_ROW_STOP));
            out.push(Entry::Row(ROOT_ROW_LOOP));
            out.push(Entry::Row(ROOT_ROW_UPPER));
            out.push(Entry::Row(ROOT_ROW_STOP_MOVING));
            out.push(Entry::Header("Categories"));
            for i in 0..CATEGORY_COUNT {
                out.push(Entry::Row(ROOT_ROW_CAT_BASE + i));
            }
            out.push(Entry::Header("Scenarios"));
            out.push(Entry::Row(ROOT_ROW_SCENARIOS));
            out
        } else if let Some(cat) = category_for_page(page) {
            let n = catalog::catalog().subcategories_of(cat).len();
            let mut out = Vec::with_capacity(2 + CHILD_ROW_ITEM_BASE + n);
            out.push(Entry::Header("Controls"));
            out.push(Entry::Row(CHILD_ROW_STOP));
            out.push(Entry::Header(CATEGORIES[cat]));
            for i in 0..n {
                out.push(Entry::Row(CHILD_ROW_ITEM_BASE + i));
            }
            out
        } else if let Some(sub) = subcategory_for_page(page) {
            let n = catalog::catalog().subcategory_count(sub);
            let mut out = Vec::with_capacity(2 + CHILD_ROW_ITEM_BASE + n);
            out.push(Entry::Header("Controls"));
            out.push(Entry::Row(CHILD_ROW_STOP));
            out.push(Entry::Header(SUBCATEGORIES[sub].name));
            for i in 0..n {
                out.push(Entry::Row(CHILD_ROW_ITEM_BASE + i));
            }
            out
        } else if page == LOCAL_SCENARIOS_ROOT {
            let mut out = Vec::with_capacity(3 + SCEN_ROW_GROUP_BASE + SCENARIO_GROUP_COUNT);
            out.push(Entry::Header("Search"));
            out.push(Entry::Row(SCEN_ROW_SEARCH));
            out.push(Entry::Header("Playback"));
            out.push(Entry::Row(SCEN_ROW_STOP));
            out.push(Entry::Row(SCEN_ROW_LOOP));
            out.push(Entry::Header("Categories"));
            for i in 0..SCENARIO_GROUP_COUNT {
                out.push(Entry::Row(SCEN_ROW_GROUP_BASE + i));
            }
            out
        } else if let Some(grp) = scenario_group_for_page(page) {
            let n = scenarios::catalog().group_count(grp);
            let mut out = Vec::with_capacity(2 + CHILD_ROW_ITEM_BASE + n);
            out.push(Entry::Header("Controls"));
            out.push(Entry::Row(CHILD_ROW_STOP));
            out.push(Entry::Header(SCENARIO_GROUPS[grp].name));
            for i in 0..n {
                out.push(Entry::Row(CHILD_ROW_ITEM_BASE + i));
            }
            out
        } else {
            Vec::new()
        }
    }

    fn row_view(&self, m: &Menu, page: usize, row: usize) -> RowView {
        if page == LOCAL_ROOT {
            match row {
                ROOT_ROW_SEARCH => RowView::new("Search", Widget::LinkNoStar, true),
                ROOT_ROW_STOP => stop_view(m),
                ROOT_ROW_LOOP => RowView::new(
                    "Loop",
                    Widget::Switch {
                        on: m.tabs.animations.loop_anim,
                    },
                    true,
                ),
                ROOT_ROW_UPPER => RowView::new(
                    "Upper Body Only",
                    Widget::Switch {
                        on: m.tabs.animations.upper_body,
                    },
                    true,
                ),
                ROOT_ROW_STOP_MOVING => RowView::new(
                    "Stop When Moving",
                    Widget::Switch {
                        on: m.tabs.animations.stop_when_moving,
                    },
                    true,
                ),
                r if r >= ROOT_ROW_CAT_BASE && r < ROOT_ROW_CAT_BASE + CATEGORY_COUNT => {
                    let cat = r - ROOT_ROW_CAT_BASE;
                    RowView::new(CATEGORIES[cat], Widget::Link, true)
                }
                ROOT_ROW_SCENARIOS => RowView::new("Scenarios", Widget::Link, true),
                _ => RowView::new("", Widget::Plain, false),
            }
        } else if category_for_page(page).is_some() {
            if row == CHILD_ROW_STOP {
                return stop_view(m);
            }
            if let Some(sub) = sub_index_at(page, row) {
                return RowView::new(SUBCATEGORIES[sub].name, Widget::Link, true);
            }
            RowView::new("", Widget::Plain, false)
        } else if subcategory_for_page(page).is_some() {
            if row == CHILD_ROW_STOP {
                return stop_view(m);
            }
            if let Some(idx) = anim_index_at(page, row)
                && let Some(view) = clip_view(m, idx)
            {
                return view;
            }
            RowView::new("", Widget::Plain, false)
        } else if page == LOCAL_SCENARIOS_ROOT {
            match row {
                SCEN_ROW_SEARCH => RowView::new("Search Scenarios", Widget::LinkNoStar, true),
                SCEN_ROW_STOP => scenario_stop_view(m),
                SCEN_ROW_LOOP => RowView::new(
                    "Loop Scenario",
                    Widget::Switch {
                        on: m.tabs.animations.scenario_loop,
                    },
                    true,
                ),
                r if r >= SCEN_ROW_GROUP_BASE && r < SCEN_ROW_GROUP_BASE + SCENARIO_GROUP_COUNT => {
                    let grp = r - SCEN_ROW_GROUP_BASE;
                    RowView::new(SCENARIO_GROUPS[grp].name, Widget::Link, true)
                }
                _ => RowView::new("", Widget::Plain, false),
            }
        } else if scenario_group_for_page(page).is_some() {
            if row == CHILD_ROW_STOP {
                return scenario_stop_view(m);
            }
            if let Some(idx) = scenario_index_at(page, row)
                && let Some(view) = scenario_view(m, idx)
            {
                return view;
            }
            RowView::new("", Widget::Plain, false)
        } else {
            RowView::new("", Widget::Plain, false)
        }
    }

    fn subtitle<'a>(&self, m: &'a Menu, row: usize) -> Option<&'a str> {
        let (_, local) = tabs::resolve_page(m.page)?;
        // Only status, no descriptions: the Stop row names the clip or scenario that is playing.
        let anim_stop_row = (local == LOCAL_ROOT && row == ROOT_ROW_STOP)
            || ((category_for_page(local).is_some() || subcategory_for_page(local).is_some())
                && row == CHILD_ROW_STOP);
        if anim_stop_row {
            return m
                .tabs
                .animations
                .active
                .and_then(|idx| catalog::catalog().get(idx))
                .map(|e| e.label.as_str());
        }
        let scen_stop_row = (local == LOCAL_SCENARIOS_ROOT && row == SCEN_ROW_STOP)
            || (scenario_group_for_page(local).is_some() && row == CHILD_ROW_STOP);
        if scen_stop_row {
            return m
                .tabs
                .animations
                .active_scenario
                .and_then(|idx| scenarios::catalog().get(idx))
                .map(|e| e.label.as_str());
        }
        None
    }

    fn index(&self, _m: &Menu, page: usize, row: usize) -> usize {
        if page == LOCAL_ROOT {
            match row {
                ROOT_ROW_SEARCH => usize::MAX,
                ROOT_ROW_STOP => ROW_STOP,
                ROOT_ROW_LOOP => ROW_LOOP,
                ROOT_ROW_UPPER => ROW_UPPER,
                ROOT_ROW_STOP_MOVING => ROW_STOP_MOVING,
                _ => usize::MAX,
            }
        } else if category_for_page(page).is_some() && row == CHILD_ROW_STOP {
            ROW_STOP
        } else if subcategory_for_page(page).is_some() {
            if row == CHILD_ROW_STOP {
                ROW_STOP
            } else if let Some(idx) = anim_index_at(page, row) {
                ROW_CLIP_BASE + idx
            } else {
                usize::MAX
            }
        } else if page == LOCAL_SCENARIOS_ROOT {
            match row {
                SCEN_ROW_STOP => ROW_SCENARIO_STOP,
                SCEN_ROW_LOOP => ROW_SCENARIO_LOOP,
                _ => usize::MAX,
            }
        } else if scenario_group_for_page(page).is_some() {
            if row == CHILD_ROW_STOP {
                ROW_SCENARIO_STOP
            } else if let Some(idx) = scenario_index_at(page, row) {
                ROW_SCENARIO_BASE + idx
            } else {
                usize::MAX
            }
        } else {
            usize::MAX
        }
    }

    fn owns_row(&self, row_id: usize) -> bool {
        (ROW_STOP..ROW_STOP + ROW_COUNT).contains(&row_id)
            || clip_idx_from_row_id(row_id).is_some()
            || scenario_idx_from_row_id(row_id).is_some()
    }

    fn row_label(&self, row_id: usize) -> Option<&'static str> {
        match row_id {
            ROW_STOP => Some("Stop Animation"),
            ROW_LOOP => Some("Loop"),
            ROW_UPPER => Some("Upper Body Only"),
            ROW_STOP_MOVING => Some("Stop When Moving"),
            ROW_SCENARIO_STOP => Some("Stop Scenario"),
            ROW_SCENARIO_LOOP => Some("Loop Scenario"),
            _ => clip_idx_from_row_id(row_id)
                .and_then(|idx| catalog::catalog().get(idx))
                .map(|e| e.label.as_str())
                .or_else(|| {
                    scenario_idx_from_row_id(row_id)
                        .and_then(|idx| scenarios::catalog().get(idx))
                        .map(|e| e.label.as_str())
                }),
        }
    }

    fn row_view_by_id(&self, m: &Menu, row_id: usize) -> Option<RowView> {
        match row_id {
            ROW_STOP => Some(stop_view(m)),
            ROW_LOOP => Some(RowView::new(
                "Loop",
                Widget::Switch {
                    on: m.tabs.animations.loop_anim,
                },
                true,
            )),
            ROW_UPPER => Some(RowView::new(
                "Upper Body Only",
                Widget::Switch {
                    on: m.tabs.animations.upper_body,
                },
                true,
            )),
            ROW_STOP_MOVING => Some(RowView::new(
                "Stop When Moving",
                Widget::Switch {
                    on: m.tabs.animations.stop_when_moving,
                },
                true,
            )),
            ROW_SCENARIO_STOP => Some(scenario_stop_view(m)),
            ROW_SCENARIO_LOOP => Some(RowView::new(
                "Loop Scenario",
                Widget::Switch {
                    on: m.tabs.animations.scenario_loop,
                },
                true,
            )),
            _ => clip_idx_from_row_id(row_id)
                .and_then(|idx| clip_view(m, idx))
                .or_else(|| {
                    scenario_idx_from_row_id(row_id).and_then(|idx| scenario_view(m, idx))
                }),
        }
    }

    fn is_action(&self, _m: &Menu, row_id: usize) -> bool {
        row_id == ROW_STOP
            || row_id == ROW_SCENARIO_STOP
            || clip_idx_from_row_id(row_id).is_some()
            || scenario_idx_from_row_id(row_id).is_some()
    }

    fn interact_row(&self, m: &mut Menu, row_id: usize, key: u32) {
        match row_id {
            ROW_STOP if key == ENTER => stop_anim(m, "user"),
            ROW_LOOP if matches!(key, ENTER | LEFT | RIGHT) => toggle_loop(m),
            ROW_UPPER if matches!(key, ENTER | LEFT | RIGHT) => toggle_upper(m),
            ROW_STOP_MOVING if matches!(key, ENTER | LEFT | RIGHT) => toggle_stop_when_moving(m),
            ROW_SCENARIO_STOP if key == ENTER => stop_scenario(m, "user"),
            ROW_SCENARIO_LOOP if matches!(key, ENTER | LEFT | RIGHT) => toggle_scenario_loop(m),
            _ if key == ENTER => {
                if let Some(idx) = clip_idx_from_row_id(row_id) {
                    toggle_or_play_anim(m, idx);
                } else if let Some(idx) = scenario_idx_from_row_id(row_id) {
                    toggle_or_play_scenario(m, idx);
                }
            }
            _ => {}
        }
    }

    fn fav_target(&self, _m: &Menu, page: usize, row: usize) -> Option<Fav> {
        if page == LOCAL_ROOT {
            match row {
                ROOT_ROW_STOP => Some(Fav::Row(ROW_STOP)),
                ROOT_ROW_LOOP => Some(Fav::Row(ROW_LOOP)),
                ROOT_ROW_UPPER => Some(Fav::Row(ROW_UPPER)),
                ROOT_ROW_STOP_MOVING => Some(Fav::Row(ROW_STOP_MOVING)),
                r if r >= ROOT_ROW_CAT_BASE && r < ROOT_ROW_CAT_BASE + CATEGORY_COUNT => {
                    let cat = r - ROOT_ROW_CAT_BASE;
                    Some(Fav::Page(tabs::ANIMATIONS_BASE + LOCAL_CAT_BASE + cat))
                }
                ROOT_ROW_SCENARIOS => Some(Fav::Page(tabs::ANIMATIONS_BASE + LOCAL_SCENARIOS_ROOT)),
                _ => None,
            }
        } else if let Some(sub) = sub_index_at(page, row) {
            Some(Fav::Page(tabs::ANIMATIONS_BASE + LOCAL_SUB_BASE + sub))
        } else if let Some(idx) = anim_index_at(page, row) {
            Some(Fav::Row(ROW_CLIP_BASE + idx))
        } else if page == LOCAL_SCENARIOS_ROOT {
            match row {
                SCEN_ROW_STOP => Some(Fav::Row(ROW_SCENARIO_STOP)),
                SCEN_ROW_LOOP => Some(Fav::Row(ROW_SCENARIO_LOOP)),
                r if r >= SCEN_ROW_GROUP_BASE && r < SCEN_ROW_GROUP_BASE + SCENARIO_GROUP_COUNT => {
                    let grp = r - SCEN_ROW_GROUP_BASE;
                    Some(Fav::Page(
                        tabs::ANIMATIONS_BASE + LOCAL_SCENARIO_GROUP_BASE + grp,
                    ))
                }
                _ => None,
            }
        } else if let Some(idx) = scenario_index_at(page, row) {
            Some(Fav::Row(ROW_SCENARIO_BASE + idx))
        } else {
            None
        }
    }

    fn favoritable(&self, _m: &Menu, page: usize, row: usize) -> bool {
        // Search links are utility pages, not favorite targets.
        if (page == LOCAL_ROOT && row == ROOT_ROW_SEARCH)
            || (page == LOCAL_SCENARIOS_ROOT && row == SCEN_ROW_SEARCH)
        {
            return false;
        }
        // Keep Stop rows pinned/indexed once from their root page rather than
        // repeating identical Stop rows on every category/subcategory/group page.
        !((category_for_page(page).is_some()
            || subcategory_for_page(page).is_some()
            || scenario_group_for_page(page).is_some())
            && row == CHILD_ROW_STOP)
    }

    fn press(&self, m: &mut Menu, tab: usize, page: usize, key: u32) {
        if page == LOCAL_ROOT {
            match m.row {
                ROOT_ROW_SEARCH if key == ENTER => {
                    m.nav.push((m.page, m.row));
                    m.page = tabs::search::ANIMATIONS;
                    m.row = 0;
                    m.top = 0;
                }
                ROOT_ROW_STOP if key == ENTER => stop_anim(m, "user"),
                ROOT_ROW_LOOP if matches!(key, ENTER | LEFT | RIGHT) => toggle_loop(m),
                ROOT_ROW_UPPER if matches!(key, ENTER | LEFT | RIGHT) => toggle_upper(m),
                ROOT_ROW_STOP_MOVING if matches!(key, ENTER | LEFT | RIGHT) => {
                    toggle_stop_when_moving(m)
                }
                r if key == ENTER
                    && r >= ROOT_ROW_CAT_BASE
                    && r < ROOT_ROW_CAT_BASE + CATEGORY_COUNT =>
                {
                    let cat = r - ROOT_ROW_CAT_BASE;
                    m.page = tabs::global_page(tab, LOCAL_CAT_BASE + cat);
                    m.row = 0;
                    m.top = 0;
                }
                ROOT_ROW_SCENARIOS if key == ENTER => {
                    m.page = tabs::global_page(tab, LOCAL_SCENARIOS_ROOT);
                    m.row = 0;
                    m.top = 0;
                }
                _ => {}
            }
            return;
        }
        if category_for_page(page).is_some() && key == ENTER {
            if m.row == CHILD_ROW_STOP {
                stop_anim(m, "user");
            } else if let Some(sub) = sub_index_at(page, m.row) {
                m.page = tabs::global_page(tab, LOCAL_SUB_BASE + sub);
                m.row = 0;
                m.top = 0;
            }
            return;
        }
        if subcategory_for_page(page).is_some() && key == ENTER {
            if m.row == CHILD_ROW_STOP {
                stop_anim(m, "user");
            } else if let Some(idx) = anim_index_at(page, m.row) {
                toggle_or_play_anim(m, idx);
            }
            return;
        }
        if page == LOCAL_SCENARIOS_ROOT {
            match m.row {
                SCEN_ROW_SEARCH if key == ENTER => {
                    m.nav.push((m.page, m.row));
                    m.page = tabs::search::SCENARIOS;
                    m.row = 0;
                    m.top = 0;
                }
                SCEN_ROW_STOP if key == ENTER => stop_scenario(m, "user"),
                SCEN_ROW_LOOP if matches!(key, ENTER | LEFT | RIGHT) => toggle_scenario_loop(m),
                r if key == ENTER
                    && r >= SCEN_ROW_GROUP_BASE
                    && r < SCEN_ROW_GROUP_BASE + SCENARIO_GROUP_COUNT =>
                {
                    let grp = r - SCEN_ROW_GROUP_BASE;
                    m.page = tabs::global_page(tab, LOCAL_SCENARIO_GROUP_BASE + grp);
                    m.row = 0;
                    m.top = 0;
                }
                _ => {}
            }
            return;
        }
        if scenario_group_for_page(page).is_some() && key == ENTER {
            if m.row == CHILD_ROW_STOP {
                stop_scenario(m, "user");
            } else if let Some(idx) = scenario_index_at(page, m.row) {
                toggle_or_play_scenario(m, idx);
            }
        }
    }

    fn parent(&self, _m: &Menu, page: usize) -> Parent {
        if let Some(sub) = subcategory_for_page(page) {
            let cat = SUBCATEGORIES[sub].category;
            let pos = catalog::catalog()
                .subcategories_of(cat)
                .iter()
                .position(|&s| s == sub)
                .unwrap_or(0);
            Parent::Local {
                page: LOCAL_CAT_BASE + cat,
                row: CHILD_ROW_ITEM_BASE + pos,
            }
        } else if let Some(cat) = category_for_page(page) {
            Parent::Local {
                page: LOCAL_ROOT,
                row: ROOT_ROW_CAT_BASE + cat,
            }
        } else if page == LOCAL_SCENARIOS_ROOT {
            Parent::Local {
                page: LOCAL_ROOT,
                row: ROOT_ROW_SCENARIOS,
            }
        } else if let Some(grp) = scenario_group_for_page(page) {
            Parent::Local {
                page: LOCAL_SCENARIOS_ROOT,
                row: SCEN_ROW_GROUP_BASE + grp,
            }
        } else {
            Parent::Home
        }
    }

    fn encode_page(&self, local: usize) -> Option<&'static str> {
        if let Some(&tok) = CAT_PAGE_TOKENS.get(local) {
            return Some(tok);
        }
        if let Some(sub) = subcategory_for_page(local) {
            return Some(SUBCATEGORIES[sub].token);
        }
        if local == LOCAL_SCENARIOS_ROOT {
            return Some(SCENARIOS_ROOT_TOKEN);
        }
        scenario_group_for_page(local).map(|g| SCENARIO_GROUPS[g].token)
    }

    fn decode_page(&self, token: &str) -> Option<DecodedFav> {
        if let Some(pos) = CAT_PAGE_TOKENS.iter().position(|&t| t == token) {
            return Some(DecodedFav::Page(pos));
        }
        if let Some(sub) = SUBCATEGORIES.iter().position(|s| s.token == token) {
            return Some(DecodedFav::Page(LOCAL_SUB_BASE + sub));
        }
        if token == SCENARIOS_ROOT_TOKEN {
            return Some(DecodedFav::Page(LOCAL_SCENARIOS_ROOT));
        }
        SCENARIO_GROUPS
            .iter()
            .position(|g| g.token == token)
            .map(|grp| DecodedFav::Page(LOCAL_SCENARIO_GROUP_BASE + grp))
    }

    fn encode_row(&self, row_id: usize) -> Option<String> {
        match row_id {
            ROW_STOP => Some("row:Animations.Stop".into()),
            ROW_LOOP => Some("row:Animations.Loop".into()),
            ROW_UPPER => Some("row:Animations.UpperBody".into()),
            ROW_STOP_MOVING => Some("row:Animations.StopWhenMoving".into()),
            ROW_SCENARIO_STOP => Some("row:Animations.ScenarioStop".into()),
            ROW_SCENARIO_LOOP => Some("row:Animations.ScenarioLoop".into()),
            _ => clip_idx_from_row_id(row_id)
                .and_then(|idx| catalog::catalog().get(idx))
                .map(|e| format!("row:Animations.clip_{:08x}_{:08x}", e.dict_hash, e.clip_hash))
                .or_else(|| {
                    scenario_idx_from_row_id(row_id)
                        .and_then(|idx| scenarios::catalog().get(idx))
                        .map(|e| format!("row:Animations.scen_{:08x}", e.hash))
                }),
        }
    }

    fn decode_row(&self, owner: &str, key: &str) -> Option<usize> {
        if owner != "Animations" {
            return None;
        }
        match key {
            "Stop" => Some(ROW_STOP),
            "Loop" => Some(ROW_LOOP),
            "UpperBody" => Some(ROW_UPPER),
            "StopWhenMoving" => Some(ROW_STOP_MOVING),
            "ScenarioStop" => Some(ROW_SCENARIO_STOP),
            "ScenarioLoop" => Some(ROW_SCENARIO_LOOP),
            _ => {
                if let Some(rest) = key.strip_prefix("clip_") {
                    let (dh_s, ch_s) = rest.split_once('_')?;
                    let dh = u32::from_str_radix(dh_s, 16).ok()?;
                    let ch = u32::from_str_radix(ch_s, 16).ok()?;
                    return catalog::catalog()
                        .find_by_hashes(dh, ch)
                        .map(|idx| ROW_CLIP_BASE + idx);
                }
                if let Some(hash_s) = key.strip_prefix("scen_") {
                    let h = u32::from_str_radix(hash_s, 16).ok()?;
                    return scenarios::catalog()
                        .find_by_hash(h)
                        .map(|idx| ROW_SCENARIO_BASE + idx);
                }
                None
            }
        }
    }

    fn favorite_row_ids(&self) -> Vec<usize> {
        let mut ids = Vec::with_capacity(
            ROW_COUNT + catalog::catalog().entries.len() + scenarios::catalog().entries.len(),
        );
        ids.extend([
            ROW_STOP,
            ROW_LOOP,
            ROW_UPPER,
            ROW_STOP_MOVING,
            ROW_SCENARIO_STOP,
            ROW_SCENARIO_LOOP,
        ]);
        for idx in 0..catalog::catalog().entries.len() {
            ids.push(ROW_CLIP_BASE + idx);
        }
        for idx in 0..scenarios::catalog().entries.len() {
            ids.push(ROW_SCENARIO_BASE + idx);
        }
        ids
    }

    fn refresh(&self, m: &mut Menu) {
        if m.live {
            m.tabs.animations.active = game::active_index();
            m.tabs.animations.active_scenario = scenarios::active_index();
        }
    }

    fn reset_defaults(&self, m: &mut Menu) {
        let was_active =
            m.tabs.animations.active.is_some() || m.tabs.animations.active_scenario.is_some();
        m.tabs.animations.loop_anim = true;
        m.tabs.animations.upper_body = false;
        m.tabs.animations.stop_when_moving = true;
        m.tabs.animations.active = None;
        m.tabs.animations.scenario_loop = true;
        m.tabs.animations.active_scenario = None;
        m.tabs.animations.dirty = true;
        game::set_stop_when_moving(true);
        if m.live {
            game::request_stop_with_reason("reset");
            scenarios::request_stop_with_reason("reset");
        }
        crate::log(format!(
            "ui: reset tab=animations keys=Loop,UpperBody,StopWhenMoving,ScenarioLoop values=default loop=on upper=off stop_when_moving=on scenario_loop=on active=cleared was_active={was_active} live={} not_ready=none result=ok",
            if m.live { "stop_requested" } else { "static" }
        ));
    }

    fn changed(&self, before: &Menu, after: &Menu) -> bool {
        before.tabs.animations != after.tabs.animations
    }

    fn load(&self, m: &mut Menu, path: &Path) {
        if let Ok(Some(v)) = ini::read_key(path, INI_SECTION, "Loop") {
            m.tabs.animations.loop_anim = v != "0" && !v.eq_ignore_ascii_case("false");
        }
        if let Ok(Some(v)) = ini::read_key(path, INI_SECTION, "UpperBody") {
            m.tabs.animations.upper_body = v == "1" || v.eq_ignore_ascii_case("true");
        }
        if let Ok(Some(v)) = ini::read_key(path, INI_SECTION, "StopWhenMoving") {
            m.tabs.animations.stop_when_moving = v != "0" && !v.eq_ignore_ascii_case("false");
        }
        if let Ok(Some(v)) = ini::read_key(path, INI_SECTION, "ScenarioLoop") {
            m.tabs.animations.scenario_loop = v != "0" && !v.eq_ignore_ascii_case("false");
        }
        if m.tabs.animations.upper_body {
            m.tabs.animations.stop_when_moving = false;
        }
        game::set_stop_when_moving(m.tabs.animations.stop_when_moving);
    }

    fn save(&self, m: &Menu, s: &mut String) {
        if m.tabs.animations.dirty {
            ini::patch(
                s,
                INI_SECTION,
                "Loop",
                if m.tabs.animations.loop_anim { "1" } else { "0" },
            );
            ini::patch(
                s,
                INI_SECTION,
                "UpperBody",
                if m.tabs.animations.upper_body { "1" } else { "0" },
            );
            ini::patch(
                s,
                INI_SECTION,
                "StopWhenMoving",
                if m.tabs.animations.stop_when_moving {
                    "1"
                } else {
                    "0"
                },
            );
            ini::patch(
                s,
                INI_SECTION,
                "ScenarioLoop",
                if m.tabs.animations.scenario_loop {
                    "1"
                } else {
                    "0"
                },
            );
        }
    }

    fn dirty(&self, m: &Menu) -> bool {
        m.tabs.animations.dirty
    }

    fn clear_dirty(&self, m: &mut Menu) {
        m.tabs.animations.dirty = false;
    }

    fn init_fiber(&self, vh: HMODULE, _base: usize, _image_size: usize) {
        game::init(vh);
        scenarios::init(vh);
    }

    fn tick(&self, _base: usize) {
        game::tick();
        scenarios::tick();
    }

    fn shots(&self) -> Vec<Shot> {
        vec![
            Shot {
                name: "animations",
                setup: |m| {
                    m.page = tabs::ANIMATIONS_BASE + LOCAL_ROOT;
                    m.row = ROOT_ROW_CAT_BASE;
                },
            },
            Shot {
                name: "animations-dances",
                setup: |m| {
                    m.page = tabs::ANIMATIONS_BASE + LOCAL_CAT_BASE;
                    m.row = CHILD_ROW_ITEM_BASE;
                },
            },
            Shot {
                name: "animations-dances-hiphop",
                setup: |m| {
                    m.page = tabs::ANIMATIONS_BASE + LOCAL_SUB_BASE;
                    m.tabs.animations.active =
                        catalog::catalog().entries_in_sub(0).first().copied();
                    m.row = CHILD_ROW_ITEM_BASE;
                },
            },
            Shot {
                name: "animations-dances-hiphop-de",
                setup: |m| {
                    m.page = tabs::ANIMATIONS_BASE + LOCAL_SUB_BASE;
                    m.language = crate::i18n::Language::De;
                    m.tabs.animations.active =
                        catalog::catalog().entries_in_sub(0).first().copied();
                    m.row = CHILD_ROW_ITEM_BASE;
                },
            },
            Shot {
                name: "animations-gestures-insults",
                setup: |m| {
                    m.page = tabs::ANIMATIONS_BASE + LOCAL_SUB_BASE + 10;
                    m.tabs.animations.upper_body = true;
                    m.row = CHILD_ROW_ITEM_BASE;
                },
            },
            Shot {
                name: "animations-scenarios",
                setup: |m| {
                    m.page = tabs::ANIMATIONS_BASE + LOCAL_SCENARIOS_ROOT;
                    m.row = SCEN_ROW_GROUP_BASE;
                },
            },
        ]
    }
}
