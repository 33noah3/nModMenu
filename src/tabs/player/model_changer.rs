//! Session-only Ped Model Changer for GTA VI 1.0.2.1.
//!
//! The catalog is generated from game data (see `model_catalog_gen.py` and
//! `research/MODEL_CHANGER.md`): the game store is `metapeds.zmt` plus the
//! non-ambient names in `metaped_fragments.rpf`.  Our menu hierarchy and UI
//! flow are independent of any reference menu.
//!
//! Swap pipeline (script-task native + verified 1.0.2.1 natives):
//!   resolve the calling script program's ped task token (or lend a program
//!   whose type table has it) -> call PED::_CREATE_PED_OUTFIT_VARIANT
//!   (VI_CREATE_PED_ASYNC, 0x84FAC91ED5FE7B56, 14 cells with token), pin the
//!   returned task before returning, poll its status on following fiber ticks
//!   and unpin only at status >= 5 -> validate returned handle/existence/model
//!   -> park the original ped (hidden, non-solid, frozen, invulnerable)
//!   -> PLAYER::_CHANGE_PLAYER_TO_PED(0, ped, fresh=1, p3=0, p4=0)
//!   -> readback PLAYER_PED_ID/GET_ENTITY_MODEL; cleanup previous custom ped.
//!   Restore also runs a next-tick task/vehicle cleanup (clear tasks, leave
//!   vehicle if needed, re-enable player control) so the restored character is
//!   immediately controllable and never walks to a distant vehicle.
//! The earlier direct 13-cell `PED::_CREATE_PED_OUTFIT` path and pool-diff
//! handle lookup were removed; the task start/poll helpers make synchronous
//! native calls and never yield while holding the state lock, and a running
//! task is never unpinned.
//!
//! `PLAYER::SET_PLAYER_MODEL` is dead in this build (write-only queue) and is
//! never called.  Every request is session-only: nothing is persisted in
//! `ModMenu.ini` and nothing is auto-applied on load.  The original
//! protagonist ped is parked at the switch spot and moved back + restored
//! synchronously when the user chooses "Return to My Character".  While a
//! custom model is active, existing protagonist look/outfit/hair hooks are
//! suppressed so they never treat an animal or NPC ped as Jason/Lucia or
//! overwrite saved baselines.

#![allow(dead_code)]

use super::model_catalog::{
    self, CHUNKS, CHUNK_COUNT, GROUP_CHUNKS, GROUP_COUNT, GROUP_COUNTS, GROUP_NAMES,
    HUMAN_GROUP_COUNT, MODELS,
};
use crate::core::tab::{Entry, PageDef, Parent, RowView, Widget};
use crate::keys::ENTER;
use crate::menu::{Fav, Menu};
use crate::player::{call_native, native_exists, native_ready, safe_read};
use crate::core::spawn_task::{self, PendingTask, PollOutcome, StartOutcome};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;
use windows::Win32::Foundation::HMODULE;

// --- Build, RVAs and verified native ids -----------------------------------

const BUILD_1021_IMAGE_SIZE: usize = 0x0B06_D000;
const BUILD_1021_TIMESTAMP: u32 = 0x6AF7_83D4;
const RVA_MISSION_FLAG: usize = 0x09E4_0E38;
const RVA_SWITCH_IN_PROGRESS: usize = 0x0A95_15A0;

const NAT_PLAYER_PED_ID: u64 = 0x6471_F11F_F69D_8A77;
const NAT_GET_PLAYER_CHARACTER_HASH: u64 = 0x6BB6_83FC_651C_CE47;
const NAT_CHANGE_PLAYER_TO_PED: u64 = 0x0AB7_68C9_0340_657C;
const NAT_GET_PLAYER_CHARACTER_SWAP_ACTIVE: u64 = 0xDDDB_538E_4C47_4272;
const NAT_IS_PROTAGONIST_PED_READY_FOR_SWITCH: u64 = 0x317F_C193_43F9_1A7B;
const NAT_QUERY_PERSCHAR_INDEX_FROM_HASH: u64 = 0xCFF4_391A_EED2_20A9;
const NAT_GET_PERSCHAR_PED_INDEX: u64 = 0x9351_E011_CE38_F58E;
const NAT_IS_PERSCHAR_ENTITY_READY: u64 = 0xCD06_4290_5E05_5F22;
const NAT_DOES_ENTITY_EXIST: u64 = 0xD1F0_E988_2BD4_2914;
const NAT_IS_ENTITY_DEAD: u64 = 0x18AF_B445_82A4_E077;
const NAT_GET_ENTITY_COORDS: u64 = 0x6C66_0BB2_5792_A0F9;
const NAT_GET_ENTITY_HEADING: u64 = 0x91D0_AAF8_3DCF_226A;
const NAT_GET_ENTITY_MODEL: u64 = 0x6DEF_2C9A_2589_560C;
const NAT_IS_PED_IN_ANY_VEHICLE: u64 = 0xE2DA_35F4_6685_4298;
const NAT_IS_PLAYER_SWITCH_IN_PROGRESS: u64 = 0xAD68_86E2_12DF_34E0;
const NAT_IS_CUTSCENE_PLAYING: u64 = 0x5729_0336_25ED_A6F2;
const NAT_IS_SCREEN_FADED_OUT: u64 = 0x20D0_07B8_0AB8_D37F;
const NAT_IS_SAVE_IN_PROGRESS: u64 = 0xF5B0_5E48_C919_637E;
const NAT_IS_MODEL_VALID: u64 = 0xF848_F103_C6D3_7271;
const NAT_IS_MODEL_A_PED: u64 = 0x292E_8225_3C0F_6216;
const NAT_SET_ENTITY_VISIBLE: u64 = 0x37B2_7ED0_E86B_4B03;
const NAT_SET_ENTITY_ALPHA: u64 = 0xE261_8458_F208_96D4;
const NAT_SET_ENTITY_INVINCIBLE: u64 = 0x3BD9_0347_5A3C_78C9;
const NAT_SET_ENTITY_COLLISION: u64 = 0xF6BA_C473_0990_7DF6;
const NAT_FREEZE_ENTITY_POSITION: u64 = 0x294E_68AB_8261_0485;
const NAT_SET_ENTITY_COORDS_NO_OFFSET: u64 = 0x53E2_5C7A_DC65_CCAE;
const NAT_SET_ENTITY_HEADING: u64 = 0xBA3B_9AE4_30D4_63F9;
const NAT_CLEAR_PED_TASKS_IMMEDIATELY: u64 = 0x834C_DF67_555C_B075;
const NAT_SET_BLOCKING_OF_NON_TEMPORARY_EVENTS: u64 = 0x9268_240B_6075_56B2;
const NAT_TASK_LEAVE_ANY_VEHICLE: u64 = 0xC090_DDB8_AFB2_AB20;
const NAT_SET_PLAYER_CONTROL: u64 = 0xD9EE_36D7_A7D5_5161;
const NAT_SET_ENTITY_AS_MISSION_ENTITY: u64 = 0xF7D1_A791_23E6_3D77;
const NAT_IS_ENTITY_A_MISSION_ENTITY: u64 = 0xB24B_442E_EC7E_6F09;
const NAT_DELETE_ENTITY: u64 = 0x42E6_5B68_B32C_7387;
const NAT_SET_ENTITY_AS_NO_LONGER_NEEDED: u64 = 0xE9D4_698B_B68E_2D07;
const NAT_IS_PED_A_PLAYER: u64 = 0x7393_4974_EDAC_B3CB;
const NAT_CREATE_PED_OUTFIT_VARIANT: u64 = 0x84FA_C91E_D5FE_7B56;
const NAT_REQUEST_MODEL: u64 = 0x9DB9_03CF_05D7_01C5;
const NAT_HAS_MODEL_LOADED: u64 = 0x622A_2E49_ED7C_4747;
const NAT_SET_MODEL_AS_NO_LONGER_NEEDED: u64 = 0xD742_B065_B526_9106;

const REQUIRED_NATIVES: [(&str, u64); 40] = [
    ("PLAYER_PED_ID", NAT_PLAYER_PED_ID),
    ("GET_PLAYER_CHARACTER_HASH", NAT_GET_PLAYER_CHARACTER_HASH),
    ("_CHANGE_PLAYER_TO_PED", NAT_CHANGE_PLAYER_TO_PED),
    ("_GET_PLAYER_CHARACTER_SWAP_ACTIVE", NAT_GET_PLAYER_CHARACTER_SWAP_ACTIVE),
    ("_IS_PROTAGONIST_PED_READY_FOR_SWITCH", NAT_IS_PROTAGONIST_PED_READY_FOR_SWITCH),
    ("_QUERY_PERSCHAR_INDEX_FROM_HASH", NAT_QUERY_PERSCHAR_INDEX_FROM_HASH),
    ("_GET_PERSCHAR_PED_INDEX", NAT_GET_PERSCHAR_PED_INDEX),
    ("_IS_PERSCHAR_ENTITY_READY", NAT_IS_PERSCHAR_ENTITY_READY),
    ("DOES_ENTITY_EXIST", NAT_DOES_ENTITY_EXIST),
    ("IS_ENTITY_DEAD", NAT_IS_ENTITY_DEAD),
    ("GET_ENTITY_COORDS", NAT_GET_ENTITY_COORDS),
    ("GET_ENTITY_HEADING", NAT_GET_ENTITY_HEADING),
    ("GET_ENTITY_MODEL", NAT_GET_ENTITY_MODEL),
    ("IS_PED_IN_ANY_VEHICLE", NAT_IS_PED_IN_ANY_VEHICLE),
    ("IS_PLAYER_SWITCH_IN_PROGRESS", NAT_IS_PLAYER_SWITCH_IN_PROGRESS),
    ("IS_CUTSCENE_PLAYING", NAT_IS_CUTSCENE_PLAYING),
    ("IS_SCREEN_FADED_OUT", NAT_IS_SCREEN_FADED_OUT),
    ("IS_SAVE_IN_PROGRESS", NAT_IS_SAVE_IN_PROGRESS),
    ("IS_MODEL_VALID", NAT_IS_MODEL_VALID),
    ("IS_MODEL_A_PED", NAT_IS_MODEL_A_PED),
    ("SET_ENTITY_VISIBLE", NAT_SET_ENTITY_VISIBLE),
    ("SET_ENTITY_ALPHA", NAT_SET_ENTITY_ALPHA),
    ("SET_ENTITY_INVINCIBLE", NAT_SET_ENTITY_INVINCIBLE),
    ("SET_ENTITY_COLLISION", NAT_SET_ENTITY_COLLISION),
    ("FREEZE_ENTITY_POSITION", NAT_FREEZE_ENTITY_POSITION),
    ("SET_ENTITY_COORDS_NO_OFFSET", NAT_SET_ENTITY_COORDS_NO_OFFSET),
    ("SET_ENTITY_HEADING", NAT_SET_ENTITY_HEADING),
    ("CLEAR_PED_TASKS_IMMEDIATELY", NAT_CLEAR_PED_TASKS_IMMEDIATELY),
    ("SET_BLOCKING_OF_NON_TEMPORARY_EVENTS", NAT_SET_BLOCKING_OF_NON_TEMPORARY_EVENTS),
    ("TASK_LEAVE_ANY_VEHICLE", NAT_TASK_LEAVE_ANY_VEHICLE),
    ("SET_PLAYER_CONTROL", NAT_SET_PLAYER_CONTROL),
    ("SET_ENTITY_AS_MISSION_ENTITY", NAT_SET_ENTITY_AS_MISSION_ENTITY),
    ("IS_ENTITY_A_MISSION_ENTITY", NAT_IS_ENTITY_A_MISSION_ENTITY),
    ("DELETE_ENTITY", NAT_DELETE_ENTITY),
    ("SET_ENTITY_AS_NO_LONGER_NEEDED", NAT_SET_ENTITY_AS_NO_LONGER_NEEDED),
    ("IS_PED_A_PLAYER", NAT_IS_PED_A_PLAYER),
    ("_CREATE_PED_OUTFIT_VARIANT", NAT_CREATE_PED_OUTFIT_VARIANT),
    ("REQUEST_MODEL", NAT_REQUEST_MODEL),
    ("HAS_MODEL_LOADED", NAT_HAS_MODEL_LOADED),
    ("SET_MODEL_AS_NO_LONGER_NEEDED", NAT_SET_MODEL_AS_NO_LONGER_NEEDED),
];

// --- Pages and catalog navigation ------------------------------------------

const ROOT_LOCAL: usize = 0;
const HUMANS_LOCAL: usize = 1;
const ANIMALS_LOCAL: usize = 2;
const GROUP_BASE_LOCAL: usize = 3;
const CHUNK_BASE_LOCAL: usize = GROUP_BASE_LOCAL + GROUP_COUNT;
pub(crate) const PAGE_COUNT: usize = CHUNK_BASE_LOCAL + CHUNK_COUNT;
pub(crate) const MODEL_ROW_BASE: usize = 10_000_000;

const ROOT_ROW_STATUS: usize = 0;
const ROOT_ROW_RESTORE: usize = 1;
const ROOT_ROW_HUMANS: usize = 2;
const ROOT_ROW_ANIMALS: usize = 3;
const ROOT_ROW_SEARCH: usize = 4;

const GROUP_TOKENS: [&str; GROUP_COUNT] = [
    "ModelChangerHumansMainStory",
    "ModelChangerHumansCityStreet",
    "ModelChangerHumansWorkServices",
    "ModelChangerHumansLawEmergency",
    "ModelChangerHumansMissionsEvents",
    "ModelChangerAnimalsPetsFarm",
    "ModelChangerAnimalsWildlife",
    "ModelChangerAnimalsBirds",
    "ModelChangerAnimalsSea",
    "ModelChangerAnimalsReptiles",
];

const GROUP_HEADINGS: [&str; GROUP_COUNT] = [
    "MODS / PLAYER / LOOK / MODEL CHANGER / HUMANS / MAIN & STORY",
    "MODS / PLAYER / LOOK / MODEL CHANGER / HUMANS / CITY & STREET",
    "MODS / PLAYER / LOOK / MODEL CHANGER / HUMANS / WORK & SERVICES",
    "MODS / PLAYER / LOOK / MODEL CHANGER / HUMANS / LAW & EMERGENCY",
    "MODS / PLAYER / LOOK / MODEL CHANGER / HUMANS / MISSIONS & EVENTS",
    "MODS / PLAYER / LOOK / MODEL CHANGER / ANIMALS / PETS & FARM",
    "MODS / PLAYER / LOOK / MODEL CHANGER / ANIMALS / WILDLIFE",
    "MODS / PLAYER / LOOK / MODEL CHANGER / ANIMALS / BIRDS",
    "MODS / PLAYER / LOOK / MODEL CHANGER / ANIMALS / SEA LIFE",
    "MODS / PLAYER / LOOK / MODEL CHANGER / ANIMALS / TURTLES, CROCS & FROGS",
];

pub(crate) fn page_defs() -> &'static [PageDef] {
    static PAGES: OnceLock<Vec<PageDef>> = OnceLock::new();
    PAGES.get_or_init(|| {
        let mut pages = Vec::with_capacity(PAGE_COUNT);
        pages.push(PageDef::new(
            "Model Changer",
            "MODS / PLAYER / LOOK / MODEL CHANGER",
            false,
        ));
        pages.push(PageDef::new(
            "Humans",
            "MODS / PLAYER / LOOK / MODEL CHANGER / HUMANS",
            false,
        ));
        pages.push(PageDef::new(
            "Animals",
            "MODS / PLAYER / LOOK / MODEL CHANGER / ANIMALS",
            false,
        ));
        for group in 0..GROUP_COUNT {
            pages.push(PageDef::new(
                GROUP_NAMES[group],
                GROUP_HEADINGS[group],
                false,
            ));
        }
        for chunk in &CHUNKS {
            pages.push(PageDef::new(chunk.name, chunk.heading, false));
        }
        debug_assert_eq!(pages.len(), PAGE_COUNT);
        pages
    })
}

pub(crate) fn page_token(local: usize) -> Option<&'static str> {
    match local {
        ROOT_LOCAL => Some("ModelChanger"),
        HUMANS_LOCAL => Some("ModelChangerHumans"),
        ANIMALS_LOCAL => Some("ModelChangerAnimals"),
        p if (GROUP_BASE_LOCAL..GROUP_BASE_LOCAL + GROUP_COUNT).contains(&p) => {
            Some(GROUP_TOKENS[p - GROUP_BASE_LOCAL])
        }
        p if p >= CHUNK_BASE_LOCAL => {
            CHUNKS.get(p - CHUNK_BASE_LOCAL).map(|chunk| chunk.token)
        }
        _ => None,
    }
}

pub(crate) fn decode_token(token: &str) -> Option<usize> {
    match token {
        "ModelChanger" => Some(ROOT_LOCAL),
        "ModelChangerHumans" => Some(HUMANS_LOCAL),
        "ModelChangerAnimals" => Some(ANIMALS_LOCAL),
        other => {
            if let Some(index) = GROUP_TOKENS.iter().position(|&t| t == other) {
                return Some(GROUP_BASE_LOCAL + index);
            }
            CHUNKS
                .iter()
                .position(|chunk| chunk.token == other)
                .map(|index| CHUNK_BASE_LOCAL + index)
        }
    }
}

pub(crate) fn page_key(local: usize) -> &'static str {
    page_token(local).unwrap_or("ModelChanger")
}

fn global_page(local: usize) -> usize {
    crate::tabs::PLAYER_BASE + super::FIRST_MODEL + local
}

fn open(m: &mut Menu, local: usize) {
    m.nav.push((m.page, m.row));
    m.page = global_page(local);
    m.row = 0;
    m.top = 0;
}

fn chunk_for(local: usize) -> Option<&'static model_catalog::ChunkSpec> {
    if local < CHUNK_BASE_LOCAL {
        return None;
    }
    CHUNKS.get(local - CHUNK_BASE_LOCAL)
}

fn group_page(group: usize) -> usize {
    GROUP_BASE_LOCAL + group
}

fn group_hub_count(group: usize) -> usize {
    GROUP_CHUNKS.get(group).map_or(0, |&(_, count)| count)
}

pub(crate) fn count(_m: &Menu, local: usize) -> Option<usize> {
    match local {
        ROOT_LOCAL => Some(5),
        HUMANS_LOCAL | ANIMALS_LOCAL => Some(HUMAN_GROUP_COUNT),
        p if (GROUP_BASE_LOCAL..GROUP_BASE_LOCAL + GROUP_COUNT).contains(&p) => {
            Some(group_hub_count(p - GROUP_BASE_LOCAL))
        }
        p if p >= CHUNK_BASE_LOCAL => {
            chunk_for(p).map(|chunk| if chunk.len == 0 { 0 } else { chunk.len })
        }
        _ => None,
    }
}

pub(crate) fn entries(m: &Menu, local: usize) -> Option<Vec<Entry>> {
    if local == ROOT_LOCAL {
        return Some(vec![
            Entry::Header("Current"),
            Entry::Row(ROOT_ROW_STATUS),
            Entry::Row(ROOT_ROW_RESTORE),
            Entry::Header("Models"),
            Entry::Row(ROOT_ROW_HUMANS),
            Entry::Row(ROOT_ROW_ANIMALS),
            Entry::Row(ROOT_ROW_SEARCH),
        ]);
    }
    let n = count(m, local)?;
    Some((0..n).map(Entry::Row).collect())
}

pub(crate) fn model_row_id(index: usize) -> usize {
    MODEL_ROW_BASE + index
}

pub(crate) fn model_index_for_row_id(row_id: usize) -> Option<usize> {
    let index = row_id.checked_sub(MODEL_ROW_BASE)?;
    (index < MODELS.len()).then_some(index)
}

pub(crate) fn model_index_by_id(id: &str) -> Option<usize> {
    MODELS.iter().position(|model| model.id == id)
}

pub(crate) fn model_id(index: usize) -> Option<&'static str> {
    MODELS.get(index).map(|model| model.id)
}

pub(crate) fn model_row_label(index: usize) -> Option<&'static str> {
    MODELS.get(index).map(|model| model.label)
}

pub(crate) fn model_row_view(m: &Menu, index: usize) -> Option<RowView> {
    let model = MODELS.get(index)?;
    let active = ACTIVE_INDEX.load(Ordering::Acquire) == index as i32;
    if active {
        Some(RowView::new(
            format!("{} (active)", model.label),
            Widget::Action { verb: "Active" },
            false,
        ))
    } else {
        Some(RowView::new(
            model.label,
            Widget::Action { verb: "Become" },
            !m.live || (ready() && !is_flow_busy()),
        ))
    }
}

/// Search the full model catalog by identifier and display label
/// (case-insensitive, all whitespace-separated tokens must match either).
pub(crate) fn search(query: &str) -> Vec<usize> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return vec![];
    }
    let tokens: Vec<&str> = q.split_whitespace().collect();
    let mut hits: Vec<(u8, usize)> = Vec::new();
    for (index, model) in MODELS.iter().enumerate() {
        let id = model.id.to_ascii_lowercase();
        let label = model.label.to_ascii_lowercase();
        if !tokens
            .iter()
            .all(|token| id.contains(token) || label.contains(token))
        {
            continue;
        }
        let rank = if label == q || id == q {
            0
        } else if label.starts_with(&q) || id.starts_with(&q) {
            1
        } else if label.split_whitespace().any(|word| word.starts_with(&q))
            || id.split('_').any(|word| word.starts_with(&q))
        {
            2
        } else if label.contains(&q) || id.contains(&q) {
            3
        } else {
            4
        };
        hits.push((rank, index));
    }
    hits.sort_by_key(|&(rank, index)| (rank, MODELS[index].label, MODELS[index].id));
    hits.into_iter().map(|(_, index)| index).collect()
}

pub(crate) fn search_hit(index: usize) -> Option<(&'static str, String)> {
    let model = MODELS.get(index)?;
    let group = model.group as usize;
    let hub = if group < HUMAN_GROUP_COUNT {
        "Humans"
    } else {
        "Animals"
    };
    Some((
        model.label,
        format!("{} / {} / {}", hub, GROUP_NAMES.get(group)?, model.id),
    ))
}

pub(crate) fn current_label() -> &'static str {
    let index = ACTIVE_INDEX.load(Ordering::Acquire);
    if index >= 0
        && let Some(model) = MODELS.get(index as usize)
    {
        return model.label;
    }
    "Original character"
}

fn current_id(st: &Runtime) -> &'static str {
    st.current
        .and_then(|index| MODELS.get(index))
        .map_or("original", |model| model.id)
}

fn is_flow_busy() -> bool {
    FLOW_ACTIVE.load(Ordering::Acquire)
}

fn current_status_text() -> String {
    match UI_STAGE.load(Ordering::Acquire) {
        STAGE_LOADING => {
            let index = UI_STAGE_INDEX.load(Ordering::Acquire);
            let label = MODELS
                .get(index.max(0) as usize)
                .map_or_else(current_label, |model| model.label);
            format!("Current: Loading {label}...")
        }
        STAGE_SWITCHING => {
            let index = UI_STAGE_INDEX.load(Ordering::Acquire);
            let label = MODELS
                .get(index.max(0) as usize)
                .map_or_else(current_label, |model| model.label);
            format!("Current: Switching to {label}...")
        }
        STAGE_RESTORING => "Current: Restoring original...".into(),
        _ => format!("Current: {}", current_label()),
    }
}

pub(crate) fn row_view(m: &Menu, local: usize, row: usize) -> Option<RowView> {
    match local {
        ROOT_LOCAL => match row {
            ROOT_ROW_STATUS => Some(
                RowView::new(
                    current_status_text(),
                    Widget::Plain,
                    true,
                )
                .read_only(),
            ),
            ROOT_ROW_RESTORE => {
                let custom = ACTIVE_INDEX.load(Ordering::Acquire) >= 0;
                let available = !m.live || (custom && !is_flow_busy());
                Some(RowView::new(
                    "Return to My Character",
                    Widget::Action { verb: "Restore" },
                    available,
                ))
            }
            ROOT_ROW_HUMANS => Some(RowView::new(
                format!(
                    "Humans ({})",
                    GROUP_COUNTS[..HUMAN_GROUP_COUNT].iter().sum::<usize>()
                ),
                Widget::Link,
                true,
            )),
            ROOT_ROW_ANIMALS => Some(RowView::new(
                format!(
                    "Animals ({})",
                    GROUP_COUNTS[HUMAN_GROUP_COUNT..].iter().sum::<usize>()
                ),
                Widget::Link,
                true,
            )),
            ROOT_ROW_SEARCH => Some(RowView::new("Search models", Widget::LinkNoStar, true)),
            _ => None,
        },
        HUMANS_LOCAL | ANIMALS_LOCAL => {
            let base = if local == HUMANS_LOCAL {
                0
            } else {
                HUMAN_GROUP_COUNT
            };
            let group = base + row;
            if group >= GROUP_COUNT {
                return None;
            }
            Some(RowView::new(
                format!("{} ({})", GROUP_NAMES[group], GROUP_COUNTS[group]),
                Widget::Link,
                true,
            ))
        }
        p if (GROUP_BASE_LOCAL..GROUP_BASE_LOCAL + GROUP_COUNT).contains(&p) => {
            let group = p - GROUP_BASE_LOCAL;
            let (first, count) = *GROUP_CHUNKS.get(group)?;
            if row >= count {
                return None;
            }
            let chunk = CHUNKS.get(first + row)?;
            let label = format!("{} ({})", chunk.name, chunk.len);
            Some(RowView::new(label, Widget::Link, true))
        }
        p if p >= CHUNK_BASE_LOCAL => {
            let chunk = chunk_for(p)?;
            if row >= chunk.len {
                return None;
            }
            model_row_view(m, chunk.start.checked_add(row)?)
        }
        _ => None,
    }
}

pub(crate) fn press(m: &mut Menu, local: usize, key: u32) {
    if key != ENTER {
        return;
    }
    match local {
        ROOT_LOCAL => match m.row {
            ROOT_ROW_RESTORE => {
                if m.live {
                    let _ = request_restore();
                }
            }
            ROOT_ROW_HUMANS => open(m, HUMANS_LOCAL),
            ROOT_ROW_ANIMALS => open(m, ANIMALS_LOCAL),
            ROOT_ROW_SEARCH => {
                m.nav.push((m.page, m.row));
                m.page = crate::tabs::search::MODEL_CHANGER;
                m.row = 0;
                m.top = 0;
            }
            _ => {}
        },
        HUMANS_LOCAL | ANIMALS_LOCAL => {
            if m.row < HUMAN_GROUP_COUNT {
                let group = if local == HUMANS_LOCAL {
                    m.row
                } else {
                    HUMAN_GROUP_COUNT + m.row
                };
                open(m, group_page(group));
            }
        }
        p if (GROUP_BASE_LOCAL..GROUP_BASE_LOCAL + GROUP_COUNT).contains(&p) => {
            let group = p - GROUP_BASE_LOCAL;
            let (first, count) = GROUP_CHUNKS[group];
            if m.row < count {
                open(m, CHUNK_BASE_LOCAL + first + m.row);
            }
        }
        p if p >= CHUNK_BASE_LOCAL => {
            if let Some(chunk) = chunk_for(p)
                && m.row < chunk.len
                && m.live
            {
                let _ = request_apply(chunk.start + m.row);
            }
        }
        _ => {}
    }
}

pub(crate) fn i18n_static_row(local: usize, row: usize) -> bool {
    local == ROOT_LOCAL && matches!(row, ROOT_ROW_RESTORE | ROOT_ROW_SEARCH)
}

/// Chunk page names are generated data (`<group> <part>/<parts>`), like model
/// labels; their static group names are translated through the hub pages.
pub(crate) fn i18n_generated_page(local: usize) -> bool {
    local >= CHUNK_BASE_LOCAL
}

pub(crate) fn parent(local: usize) -> Option<Parent> {
    let model_local = |page: usize| super::FIRST_MODEL + page;
    match local {
        ROOT_LOCAL => {
            let row = super::LOOK_LINKS
                .iter()
                .position(|&(_, target)| target == super::MODEL_CHANGER_PAGE)
                .unwrap_or(super::LOOK_LINKS.len().saturating_sub(1));
            Some(Parent::Local {
                page: super::LOCAL_LOOK,
                row,
            })
        }
        HUMANS_LOCAL => Some(Parent::Local {
            page: model_local(ROOT_LOCAL),
            row: ROOT_ROW_HUMANS,
        }),
        ANIMALS_LOCAL => Some(Parent::Local {
            page: model_local(ROOT_LOCAL),
            row: ROOT_ROW_ANIMALS,
        }),
        p if (GROUP_BASE_LOCAL..GROUP_BASE_LOCAL + GROUP_COUNT).contains(&p) => {
            let group = p - GROUP_BASE_LOCAL;
            let (page, row) = if group < HUMAN_GROUP_COUNT {
                (HUMANS_LOCAL, group)
            } else {
                (ANIMALS_LOCAL, group - HUMAN_GROUP_COUNT)
            };
            Some(Parent::Local {
                page: model_local(page),
                row,
            })
        }
        p if p >= CHUNK_BASE_LOCAL => {
            let chunk_index = p - CHUNK_BASE_LOCAL;
            let chunk = CHUNKS.get(chunk_index)?;
            let group = chunk.group as usize;
            let first = GROUP_CHUNKS.get(group)?.0;
            Some(Parent::Local {
                page: model_local(group_page(group)),
                row: chunk_index.checked_sub(first)?,
            })
        }
        _ => None,
    }
}

pub(crate) fn fav_target(_m: &Menu, local: usize, row: usize) -> Option<Fav> {
    match local {
        ROOT_LOCAL => match row {
            ROOT_ROW_HUMANS => Some(Fav::Page(global_page(HUMANS_LOCAL))),
            ROOT_ROW_ANIMALS => Some(Fav::Page(global_page(ANIMALS_LOCAL))),
            _ => None,
        },
        HUMANS_LOCAL | ANIMALS_LOCAL => {
            if row >= HUMAN_GROUP_COUNT {
                return None;
            }
            let group = if local == HUMANS_LOCAL {
                row
            } else {
                HUMAN_GROUP_COUNT + row
            };
            Some(Fav::Page(global_page(group_page(group))))
        }
        p if (GROUP_BASE_LOCAL..GROUP_BASE_LOCAL + GROUP_COUNT).contains(&p) => {
            let group = p - GROUP_BASE_LOCAL;
            let (first, count) = *GROUP_CHUNKS.get(group)?;
            if row < count {
                Some(Fav::Page(global_page(CHUNK_BASE_LOCAL + first + row)))
            } else {
                None
            }
        }
        p if p >= CHUNK_BASE_LOCAL => {
            let chunk = chunk_for(p)?;
            if row >= chunk.len {
                return None;
            }
            chunk.start.checked_add(row).map(|index| Fav::Row(model_row_id(index)))
        }
        _ => None,
    }
}

pub(crate) fn favoritable(local: usize, row: usize) -> bool {
    match local {
        ROOT_LOCAL => matches!(row, ROOT_ROW_HUMANS | ROOT_ROW_ANIMALS),
        HUMANS_LOCAL | ANIMALS_LOCAL => row < HUMAN_GROUP_COUNT,
        p if (GROUP_BASE_LOCAL..GROUP_BASE_LOCAL + GROUP_COUNT).contains(&p) => {
            row < group_hub_count(p - GROUP_BASE_LOCAL)
        }
        p if p >= CHUNK_BASE_LOCAL => chunk_for(p).is_some_and(|chunk| row < chunk.len),
        _ => false,
    }
}

pub(crate) fn favorite_row_ids() -> Vec<usize> {
    (0..MODELS.len()).map(model_row_id).collect()
}

pub(crate) fn interact_model_row(m: &mut Menu, index: usize, key: u32) {
    if key == ENTER && m.live && MODELS.get(index).is_some() {
        let _ = request_apply(index);
    }
}

// --- Safety and pure state-machine helpers ---------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) struct Safety {
    pub(crate) save_in_progress: bool,
    pub(crate) switch_in_progress: bool,
    pub(crate) cutscene_active: bool,
    pub(crate) screen_faded_out: bool,
    pub(crate) mission_active: bool,
    pub(crate) in_vehicle: bool,
    pub(crate) player_exists: bool,
    pub(crate) player_dead: bool,
}

pub(crate) fn refusal_reason(s: Safety) -> Option<&'static str> {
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

const VERIFY_TIMEOUT_TICKS: u16 = 30;
const CLEANUP_DELAY_TICKS: u16 = 12;
const CLEANUP_TIMEOUT_TICKS: u16 = 30;
// Six-cell _CHANGE_PLAYER_TO_PED ABI: playerIndex, Ped(2), fresh flag,
// p3, p4. p3 must stay 0: passing it as 1 (the game lead-switch call shape)
// was observed to leave the restored player running to a distant vehicle.
const SWAP_FRESH: u64 = 1;
const SWAP_P3: u64 = 0;
const SWAP_P4: u64 = 0;

fn swap_cells(ped: [u64; 2]) -> [u64; 6] {
    [0, ped[0], ped[1], SWAP_FRESH, SWAP_P3, SWAP_P4]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RestoreCleanupPlan {
    leave_vehicle: bool,
    clear_tasks: bool,
    reapply_unpark: bool,
    enable_control: bool,
}

fn restore_cleanup_plan(in_vehicle: bool) -> RestoreCleanupPlan {
    RestoreCleanupPlan {
        leave_vehicle: in_vehicle,
        clear_tasks: !in_vehicle,
        reapply_unpark: true,
        enable_control: true,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Flow {
    Idle,
    Spawning { index: usize, ticks: u16 },
    Swapping { index: usize, ticks: u16 },
    ConfirmingRestore { ticks: u16 },
}

impl Flow {
    pub(crate) fn is_idle(self) -> bool {
        matches!(self, Self::Idle)
    }

    pub(crate) fn ticks(self) -> u16 {
        match self {
            Self::Idle => 0,
            Self::Spawning { ticks, .. }
            | Self::Swapping { ticks, .. } => ticks,
            Self::ConfirmingRestore { ticks } => ticks,
        }
    }

    pub(crate) fn bump(&mut self) {
        match self {
            Self::Idle => {}
            Self::Spawning { ticks, .. }
            | Self::Swapping { ticks, .. }
            | Self::ConfirmingRestore { ticks } => *ticks = ticks.saturating_add(1),
        }
    }

    pub(crate) fn timeout_reason(self) -> Option<&'static str> {
        match self {
            Self::Swapping { ticks, .. } if ticks >= VERIFY_TIMEOUT_TICKS => {
                Some("verify_timeout")
            }
            Self::ConfirmingRestore { ticks } if ticks >= VERIFY_TIMEOUT_TICKS => {
                Some("verify_timeout")
            }
            _ => None,
        }
    }
}

pub(crate) fn apply_readback_matches(
    expected_ped: [u64; 2],
    current_ped: Option<[u64; 2]>,
    expected_hash: u64,
    current_hash: Option<u64>,
) -> bool {
    current_ped == Some(expected_ped)
        && current_hash.is_none_or(|hash| hash == expected_hash)
}

pub(crate) fn restore_readback_matches(
    original_ped: [u64; 2],
    _original_hash: u64,
    current_ped: Option<[u64; 2]>,
    _current_model: Option<u64>,
) -> bool {
    current_ped == Some(original_ped)
}

/// Pure validation of an async ped-create task result before any player state is touched.
pub(crate) fn validate_spawn_result(
    ok: bool,
    handle: [u64; 2],
    exists: bool,
    observed_model: Option<u64>,
    expected_model: u64,
    is_original_or_player: bool,
) -> Result<(), &'static str> {
    if !ok {
        return Err("spawn_failed");
    }
    if !handle_valid(handle) {
        return Err("spawn_invalid_handle");
    }
    if is_original_or_player {
        return Err("spawn_returned_player");
    }
    if !exists {
        return Err("spawn_missing");
    }
    if observed_model != Some(expected_model) {
        return Err("spawn_model_mismatch");
    }
    Ok(())
}

pub(crate) fn format_apply_log(
    id: &str,
    hash: u64,
    before: &str,
    result: &str,
    reason: Option<&str>,
    ped_match: Option<bool>,
    ticks: Option<u16>,
) -> String {
    format_apply_log_with(id, hash, before, result, reason, ped_match, ticks, None)
}

pub(crate) fn format_apply_log_with(
    id: &str,
    hash: u64,
    before: &str,
    result: &str,
    reason: Option<&str>,
    ped_match: Option<bool>,
    ticks: Option<u16>,
    extra: Option<&str>,
) -> String {
    let mut s = format!(
        "player: model_changer action=apply session_only=true via=script_task id={id} hash=0x{hash:016X} before={before}"
    );
    if let Some(extra) = extra.filter(|x| !x.is_empty()) {
        s.push(' ');
        s.push_str(extra);
    }
    s.push_str(&format!(" result={result}"));
    if let Some(pm) = ped_match {
        s.push_str(&format!(" ped_match={pm}"));
    }
    if let Some(t) = ticks {
        s.push_str(&format!(" ticks={t}"));
    }
    if let Some(r) = reason {
        s.push_str(&format!(" reason={r}"));
    }
    s
}

pub(crate) fn format_restore_log(
    target_hash: u32,
    target_name: &str,
    before: &str,
    result: &str,
    reason: Option<&str>,
    ped_match: Option<bool>,
    ticks: Option<u16>,
) -> String {
    let mut s = format!(
        "player: model_changer action=restore session_only=true via=change_player_to_ped target={target_name}(0x{target_hash:08X}) before={before} result={result}"
    );
    if let Some(pm) = ped_match {
        s.push_str(&format!(" ped_match={pm}"));
    }
    if let Some(t) = ticks {
        s.push_str(&format!(" ticks={t}"));
    }
    if let Some(r) = reason {
        s.push_str(&format!(" reason={r}"));
    }
    s
}

pub(crate) fn format_restore_cleanup_log(
    target_hash: u32,
    target_name: &str,
    before: &str,
    in_vehicle: bool,
    leave_requested: bool,
    tasks_cleared: bool,
    control_enabled: bool,
    ticks: u16,
) -> String {
    let ok = control_enabled && if in_vehicle { leave_requested } else { tasks_cleared };
    format!(
        "player: model_changer action=restore_cleanup target={target_name}(0x{target_hash:08X}) before={before} restore_cleanup={} in_vehicle={in_vehicle} leave_requested={leave_requested} tasks_cleared={tasks_cleared} control_enabled={control_enabled} ticks={ticks}",
        if ok { "ok" } else { "failed" }
    )
}

fn unpack_f32(word: u64, hi: bool) -> f32 {
    f32::from_bits(if hi {
        (word >> 32) as u32
    } else {
        word as u32
    })
}

fn pack_f32(a: f32, b: f32) -> u64 {
    (a.to_bits() as u64) | ((b.to_bits() as u64) << 32)
}

// --- Runtime UI requests / status ------------------------------------------

static CAPS: AtomicU8 = AtomicU8::new(0);
static ACTIVE_INDEX: AtomicI32 = AtomicI32::new(-1);
static REQ_ACTION: AtomicU8 = AtomicU8::new(0);
static REQ_INDEX: AtomicU32 = AtomicU32::new(0);
static BUSY: AtomicBool = AtomicBool::new(false);
static FLOW_ACTIVE: AtomicBool = AtomicBool::new(false);
static RETIRED_ACTIVE: AtomicBool = AtomicBool::new(false);
static UI_STAGE: AtomicU8 = AtomicU8::new(0);
static UI_STAGE_INDEX: AtomicI32 = AtomicI32::new(-1);
const STAGE_IDLE: u8 = 0;
const STAGE_LOADING: u8 = 1;
const STAGE_SWITCHING: u8 = 2;
const STAGE_RESTORING: u8 = 3;
const CAP_READY: u8 = 1;

const REQ_NONE: u8 = 0;
const REQ_APPLY: u8 = 1;
const REQ_RESTORE: u8 = 2;

pub(crate) fn ready() -> bool {
    CAPS.load(Ordering::Acquire) & CAP_READY != 0
}

pub(crate) fn suppress_protagonist_hooks() -> bool {
    ACTIVE_INDEX.load(Ordering::Acquire) >= 0
}

pub(crate) unsafe fn active_model_id(me: [u64; 2]) -> Option<&'static str> {
    let model = MODELS.get(ACTIVE_INDEX.load(Ordering::Acquire) as usize)?;
    (entity_model(me)? == model.hash).then_some(model.id)
}

pub(crate) fn changing_model() -> bool {
    FLOW_ACTIVE.load(Ordering::Acquire)
}

pub(crate) fn needs_fiber() -> bool {
    REQ_ACTION.load(Ordering::Acquire) != REQ_NONE
        || BUSY.load(Ordering::Acquire)
        || RETIRED_ACTIVE.load(Ordering::Acquire)
}

pub(crate) fn request_apply(index: usize) -> bool {
    let Some(model) = MODELS.get(index) else {
        crate::log(format!(
            "player: model_changer action=apply session_only=true index={index} result=refused reason=unknown_model"
        ));
        return false;
    };
    if is_flow_busy() {
        return false;
    }
    if !ready() {
        crate::log(format_apply_log(
            model.id,
            model.hash,
            current_id_for_ui(),
            "refused",
            Some("native_unavailable"),
            None,
            None,
        ));
        return false;
    }
    REQ_INDEX.store(index as u32, Ordering::Release);
    REQ_ACTION.store(REQ_APPLY, Ordering::Release);
    true
}

pub(crate) fn request_restore() -> bool {
    if is_flow_busy() {
        return false;
    }
    if !ready() {
        crate::log(format_restore_log(
            0,
            "Original",
            current_id_for_ui(),
            "refused",
            Some("native_unavailable"),
            None,
            None,
        ));
        return false;
    }
    REQ_ACTION.store(REQ_RESTORE, Ordering::Release);
    true
}

fn current_id_for_ui() -> &'static str {
    let index = ACTIVE_INDEX.load(Ordering::Acquire);
    if index >= 0
        && let Some(model) = MODELS.get(index as usize)
    {
        return model.id;
    }
    "original"
}

// --- Native helpers ---------------------------------------------------------

#[inline]
fn handle_valid(h: [u64; 2]) -> bool {
    h[0] != 0 || h[1] != 0
}

unsafe fn call_bool(hash: u64, args: &[u64]) -> bool {
    call_native(hash, args).is_some_and(|v| v[0] & 0xFF != 0)
}

unsafe fn player_ped_once() -> Option<[u64; 2]> {
    call_native(NAT_PLAYER_PED_ID, &[]).filter(|h| handle_valid(*h))
}

unsafe fn entity_model(handle: [u64; 2]) -> Option<u64> {
    call_native(NAT_GET_ENTITY_MODEL, &[handle[0], handle[1]]).map(|v| v[0])
}

unsafe fn entity_coords(handle: [u64; 2]) -> Option<[f32; 3]> {
    let v = call_native(NAT_GET_ENTITY_COORDS, &[handle[0], handle[1], 1])?;
    let pos = [
        unpack_f32(v[0], false),
        unpack_f32(v[0], true),
        unpack_f32(v[1], false),
    ];
    pos.iter().all(|n| n.is_finite()).then_some(pos)
}

unsafe fn entity_heading_rad(handle: [u64; 2]) -> f32 {
    call_native(NAT_GET_ENTITY_HEADING, &[handle[0], handle[1]])
        .map(|v| f32::from_bits(v[0] as u32))
        .filter(|h| h.is_finite())
        .unwrap_or(0.0)
}

unsafe fn entity_exists(handle: [u64; 2]) -> bool {
    call_bool(NAT_DOES_ENTITY_EXIST, &[handle[0], handle[1]])
}

unsafe fn entity_dead(handle: [u64; 2]) -> bool {
    call_bool(NAT_IS_ENTITY_DEAD, &[handle[0], handle[1]])
}

unsafe fn lookup_perschar_ped(hash: u32) -> Option<[u64; 2]> {
    if hash == 0 || hash == u32::MAX {
        return None;
    }
    if !call_bool(NAT_IS_PERSCHAR_ENTITY_READY, &[u64::from(hash)]) {
        return None;
    }
    let pc = call_native(NAT_QUERY_PERSCHAR_INDEX_FROM_HASH, &[u64::from(hash)])?;
    if !handle_valid(pc) {
        return None;
    }
    call_native(NAT_GET_PERSCHAR_PED_INDEX, &[pc[0], pc[1]]).filter(|h| handle_valid(*h))
}

unsafe fn read_safety(base: usize) -> Safety {
    let me = player_ped_once();
    let mission_active = if base != 0 {
        safe_read::<u8>(base.wrapping_add(RVA_MISSION_FLAG)).unwrap_or(0) != 0
    } else {
        false
    };
    let mem_switch = if base != 0 {
        safe_read::<u8>(base.wrapping_add(RVA_SWITCH_IN_PROGRESS)).unwrap_or(0) != 0
    } else {
        false
    };
    let swap_active = call_bool(NAT_GET_PLAYER_CHARACTER_SWAP_ACTIVE, &[]);
    let streaming_switch = call_bool(NAT_IS_PLAYER_SWITCH_IN_PROGRESS, &[]);
    let cutscene_active = call_bool(NAT_IS_CUTSCENE_PLAYING, &[]);
    let screen_faded_out = call_bool(NAT_IS_SCREEN_FADED_OUT, &[]);
    let save_in_progress = call_bool(NAT_IS_SAVE_IN_PROGRESS, &[]);
    let player_exists = me.is_some_and(|p| call_bool(NAT_DOES_ENTITY_EXIST, &[p[0], p[1]]));
    let player_dead = player_exists && me.is_some_and(|p| call_bool(NAT_IS_ENTITY_DEAD, &[p[0], p[1]]));
    let in_vehicle = player_exists
        && me.is_some_and(|p| call_bool(NAT_IS_PED_IN_ANY_VEHICLE, &[p[0], p[1], 0, 0, 0]));
    Safety {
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

unsafe fn model_is_ped(hash: u64) -> Result<(), &'static str> {
    if !call_bool(NAT_IS_MODEL_VALID, &[hash]) {
        return Err("model_invalid");
    }
    if !call_bool(NAT_IS_MODEL_A_PED, &[hash]) {
        return Err("not_a_ped_model");
    }
    Ok(())
}

/// Park the original protagonist at the switch spot: hidden, non-solid,
/// frozen, invulnerable and blocked from non-temporary AI events. Never kills
/// or moves it away from the spot.
unsafe fn park_ped(ped: [u64; 2]) {
    let _ = call_native(NAT_CLEAR_PED_TASKS_IMMEDIATELY, &[ped[0], ped[1], 1, 0]);
    let _ = call_native(NAT_SET_BLOCKING_OF_NON_TEMPORARY_EVENTS, &[ped[0], ped[1], 1]);
    let _ = call_native(NAT_SET_ENTITY_COLLISION, &[ped[0], ped[1], 0, 0, 1]);
    let _ = call_native(NAT_FREEZE_ENTITY_POSITION, &[ped[0], ped[1], 1]);
    let _ = call_native(NAT_SET_ENTITY_INVINCIBLE, &[ped[0], ped[1], 1]);
    let _ = call_native(NAT_SET_ENTITY_VISIBLE, &[ped[0], ped[1], 0]);
}

/// Undo `park_ped` before the original ped becomes the player again.
unsafe fn unpark_ped(ped: [u64; 2]) {
    let _ = call_native(NAT_SET_BLOCKING_OF_NON_TEMPORARY_EVENTS, &[ped[0], ped[1], 0]);
    let _ = call_native(NAT_FREEZE_ENTITY_POSITION, &[ped[0], ped[1], 0]);
    let _ = call_native(NAT_SET_ENTITY_COLLISION, &[ped[0], ped[1], 1, 1, 0]);
    let _ = call_native(NAT_SET_ENTITY_INVINCIBLE, &[ped[0], ped[1], 0]);
    let _ = call_native(NAT_SET_ENTITY_VISIBLE, &[ped[0], ped[1], 1]);
    let _ = call_native(NAT_SET_ENTITY_ALPHA, &[ped[0], ped[1], 255, 0]);
}

// Model bounds approximate standing feet. Only accept a probe within 8 cm
// of that estimate, so another deck or the seabed cannot pull us away.
fn swap_position(
    mut old: [f32; 3],
    from: Option<f32>,
    to: Option<f32>,
    ground: Option<f32>,
) -> [f32; 3] {
    if let (Some(a), Some(b)) = (from, to) {
        let feet = old[2] - a;
        let surface = ground.filter(|g| (g - feet).abs() <= 0.08).unwrap_or(feet);
        old[2] = surface + b;
    }
    old
}

unsafe fn relocate_ped(ped: [u64; 2], pos: [f32; 3], heading: f32) {
    let _ = call_native(NAT_CLEAR_PED_TASKS_IMMEDIATELY, &[ped[0], ped[1], 1, 0]);
    let _ = call_native(
        NAT_SET_ENTITY_COORDS_NO_OFFSET,
        &[
            ped[0],
            ped[1],
            pack_f32(pos[0], pos[1]),
            u64::from(pos[2].to_bits()),
            0,
            0,
            0,
            0,
        ],
    );
    let _ = call_native(
        NAT_SET_ENTITY_HEADING,
        &[ped[0], ped[1], u64::from(heading.to_bits())],
    );
}

unsafe fn place_and_swap(
    me: [u64; 2],
    target: [u64; 2],
    old: [f32; 3],
    request: Option<[f32; 3]>,
) -> bool {
    use crate::spawn_placement::{ped_bottom, probe};
    let native = |hash, args: &[u64]| {
        native_exists(hash).then(|| call_native(hash, args)).flatten()
    };
    let extent = |ped| ped_bottom(entity_model(ped)?, native);
    let from = extent(me);
    let to = extent(target);
    let heading = entity_heading_rad(me);
    let created = entity_coords(target);
    let ground = from.and_then(|h| probe([old[0], old[1], old[2] - h], &native));
    let pos = swap_position(old, from, to, ground);

    // Keep both bodies non-solid during relocation, including custom-to-custom.
    park_ped(me);
    // A replacement protagonist found by lookup might not have been parked.
    let _ = call_native(NAT_SET_ENTITY_COLLISION, &[target[0], target[1], 0, 0, 1]);
    relocate_ped(target, pos, heading);
    if request.is_some() {
        let _ = call_native(NAT_SET_ENTITY_COLLISION, &[target[0], target[1], 1, 1, 0]);
        let _ = call_native(NAT_SET_ENTITY_VISIBLE, &[target[0], target[1], 1]);
        let _ = call_native(NAT_SET_ENTITY_ALPHA, &[target[0], target[1], 255, 0]);
    } else {
        unpark_ped(target);
    }
    let placed = entity_coords(target);
    let swapped = call_native(NAT_CHANGE_PLAYER_TO_PED, &swap_cells(target))
        .is_some_and(|v| v[0] & 0xFF != 0);
    let action = if request.is_some() { "apply" } else { "restore" };
    let requested = request.unwrap_or(old);
    let final_pos = entity_coords(target);
    crate::log(format!(
        "player: model_changer placement={action} old={old:.3?} requested={requested:.3?} created={created:.3?} ground_z={ground:.3?} extents={from:.3?}/{to:.3?} target={pos:.3?} placed={placed:.3?} final={final_pos:.3?} heading_rad={heading:.3} swapped={swapped}"
    ));
    if !swapped {
        park_ped(target);
        unpark_ped(me);
    }
    swapped
}

/// Runs on the first readback tick after the restore switch (not on the
/// switch tick). Re-asserts the unparked state, cancels any inherited task
/// that would walk the player into a vehicle, or requests leave if the game
/// already placed them in one, then re-enables player control.
unsafe fn restore_player_cleanup(original: Original, before: &'static str, ticks: u16) {
    let ped = original.ped;
    let in_vehicle = call_bool(
        NAT_IS_PED_IN_ANY_VEHICLE,
        &[ped[0], ped[1], 0, 0, 0],
    );
    let plan = restore_cleanup_plan(in_vehicle);
    if plan.reapply_unpark {
        let _ = call_native(
            NAT_SET_BLOCKING_OF_NON_TEMPORARY_EVENTS,
            &[ped[0], ped[1], 0],
        );
        let _ = call_native(NAT_FREEZE_ENTITY_POSITION, &[ped[0], ped[1], 0]);
        let _ = call_native(NAT_SET_ENTITY_COLLISION, &[ped[0], ped[1], 1, 1, 0]);
        let _ = call_native(NAT_SET_ENTITY_INVINCIBLE, &[ped[0], ped[1], 0]);
        let _ = call_native(NAT_SET_ENTITY_VISIBLE, &[ped[0], ped[1], 1]);
        let _ = call_native(NAT_SET_ENTITY_ALPHA, &[ped[0], ped[1], 255, 0]);
    }
    let tasks_cleared = plan.clear_tasks
        && call_native(NAT_CLEAR_PED_TASKS_IMMEDIATELY, &[ped[0], ped[1], 1, 0]).is_some();
    let leave_requested = plan.leave_vehicle
        && call_native(NAT_TASK_LEAVE_ANY_VEHICLE, &[ped[0], ped[1], 0, 0]).is_some();
    let control_enabled = plan.enable_control
        && call_native(NAT_SET_PLAYER_CONTROL, &[0, 1, 0]).is_some();
    let name = super::protagonist::protagonist_name(original.char_hash);
    crate::log(format_restore_cleanup_log(
        original.char_hash,
        name,
        before,
        in_vehicle,
        leave_requested,
        tasks_cleared,
        control_enabled,
        ticks,
    ));
}

// --- Runtime state ----------------------------------------------------------

const SPAWN_TASK_TIMEOUT_TICKS: u16 = 600;
const MODEL_STREAM_TIMEOUT_TICKS: u16 = 720;
const SPAWN_START_TIMEOUT_TICKS: u16 = 600;
const START_WAIT_LOG_INTERVAL: u16 = 120;
const RETIRED_TASK_LIMIT: usize = 4;
const RETIRED_TASK_TIMEOUT_TICKS: u16 = 1200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StartRetryAction {
    Wait { retries: u16, log: bool },
    Timeout { retries: u16 },
}

/// Record a transient `StartOutcome::Retry` attempt. The request stays in
/// `Flow::Spawning` and retries on following fiber ticks until this bound.
fn record_start_retry(
    retries: &mut u16,
    wait_reason: &mut Option<&'static str>,
    reason: &'static str,
) -> StartRetryAction {
    *retries = retries.saturating_add(1);
    if *retries >= SPAWN_START_TIMEOUT_TICKS {
        return StartRetryAction::Timeout { retries: *retries };
    }
    let changed = *wait_reason != Some(reason);
    *wait_reason = Some(reason);
    let log =
        changed || *retries == 1 || *retries % START_WAIT_LOG_INTERVAL == 0;
    StartRetryAction::Wait {
        retries: *retries,
        log,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Original {
    ped: [u64; 2],
    char_hash: u32,
    model_hash: u64,
    parked: bool,
}

#[derive(Clone, Copy, Debug)]
struct Cleanup {
    handle: [u64; 2],
    phase: u8,
    ticks: u16,
    delay: u16,
}

#[derive(Clone, Copy, Debug)]
struct SpawnJob {
    index: usize,
    model_hash: u64,
    pos: [f32; 3],
    heading_rad: f32,
    before_id: &'static str,
}

struct RetiredTask {
    task: PendingTask,
    model_hash: u64,
    ticks: u16,
}

// UI publishes only an index. All streaming work stays on the native fiber.
static FOCUS: AtomicI32 = AtomicI32::new(-1);

fn focused_index(m: &Menu) -> Option<usize> {
    if !m.live {
        return None;
    }
    if let Some(local) = m.page.checked_sub(global_page(0)) {
        if let Some(chunk) = chunk_for(local) {
            return (m.row < chunk.len).then_some(chunk.start + m.row);
        }
    }
    if m.page == crate::tabs::FAV_PAGE
        || (crate::tabs::SEARCH_BASE..crate::tabs::FAVORITES_BASE).contains(&m.page)
    {
        if let Some(Fav::Row(id)) = m.focused_fav_target() {
            return model_index_for_row_id(id);
        }
    }
    None
}

pub(super) fn focus(menu: Option<&Menu>) {
    FOCUS.store(menu.and_then(focused_index).map_or(-1, |i| i as i32), Ordering::Release);
}

#[derive(Default)]
struct Prefetch {
    candidate: Option<usize>,
    ticks: u16,
    held: Option<(usize, Instant)>,
}

impl Prefetch {
    // Debounce scrolling. Request once per focus, even if streaming fails.
    fn update(&mut self, next: Option<usize>) -> (Option<usize>, Option<usize>) {
        if self.candidate != next {
            self.candidate = next;
            self.ticks = 0;
            return (self.held.take().map(|h| h.0), None);
        }
        self.ticks = self.ticks.saturating_add(1);
        if self.ticks == 1 {
            return (None, next);
        }
        if self.ticks >= 120 {
            return (self.held.take().map(|h| h.0), None);
        }
        (None, None)
    }

    fn take_for_apply(&mut self, index: usize) -> bool {
        if self.held.is_some_and(|h| h.0 == index) {
            self.held = None;
            return true;
        }
        false
    }
}

unsafe fn prefetch(st: &mut Runtime, base: usize, browsing: bool) {
    let next = usize::try_from(FOCUS.load(Ordering::Acquire)).ok()
        .filter(|&i| browsing && i < MODELS.len() && Some(i) != st.current
            && st.retired_tasks.is_empty());
    let cache = &mut st.prefetch;
    let (release, request) = cache.update(next);
    if let Some(index) = release {
        release_spawn_model(MODELS[index].hash);
    }
    if let Some(index) = request {
        let model = MODELS[index];
        if refusal_reason(read_safety(base)).is_none()
            && model_is_ped(model.hash).is_ok()
            && call_native(NAT_REQUEST_MODEL, &[model.hash, 0]).is_some()
        {
            cache.held = Some((index, Instant::now()));
            crate::log(format!("player: model_changer action=prefetch stage=model_request id={} ticks=0 ms=0", model.id));
        }
    }
    if let Some((index, start)) = cache.held {
        let model = MODELS[index];
        if call_bool(NAT_HAS_MODEL_LOADED, &[model.hash]) {
            // Leave a warm, evictable model. Apply reasserts ownership and
            // checks residency again. Never pin a model for an idle menu.
            release_spawn_model(model.hash);
            cache.held = None;
            crate::log(format!("player: model_changer action=prefetch stage=model_ready id={} ticks={} ms={}", model.id, cache.ticks - 1, start.elapsed().as_millis()));
        }
    }
}

struct Runtime {
    prefetch: Prefetch,
    flow: Flow,
    original: Option<Original>,
    current: Option<usize>,
    custom_ped: Option<[u64; 2]>,
    verify_target: Option<[u64; 2]>,
    verify_note: Option<String>,
    before_id: &'static str,
    cleanup: Vec<Cleanup>,
    spawn_job: Option<SpawnJob>,
    spawn_task: Option<PendingTask>,
    spawn_retries: u16,
    spawn_wait_reason: Option<&'static str>,
    spawn_note: Option<String>,
    spawn_started_at: Option<Instant>,
    ready_ms: u64,
    task_ms: u64,
    spawn_model_ready: bool,
    retired_tasks: Vec<RetiredTask>,
}

impl Runtime {
    const fn new() -> Self {
        Self {
            prefetch: Prefetch { candidate: None, ticks: 0, held: None },
            flow: Flow::Idle,
            original: None,
            current: None,
            custom_ped: None,
            verify_target: None,
            verify_note: None,
            before_id: "original",
            cleanup: Vec::new(),
            spawn_job: None,
            spawn_task: None,
            spawn_retries: 0,
            spawn_wait_reason: None,
            spawn_note: None,
            spawn_started_at: None,
            ready_ms: 0,
            task_ms: 0,
            spawn_model_ready: false,
            retired_tasks: Vec::new(),
        }
    }
}

static STATE: Mutex<Runtime> = Mutex::new(Runtime::new());

fn sync_status(st: &Runtime) {
    ACTIVE_INDEX.store(
        st.current.map_or(-1, |index| index as i32),
        Ordering::Release,
    );
    BUSY.store(!st.flow.is_idle() || !st.cleanup.is_empty(), Ordering::Release);
    FLOW_ACTIVE.store(!st.flow.is_idle(), Ordering::Release);
    RETIRED_ACTIVE.store(!st.retired_tasks.is_empty(), Ordering::Release);
    let (stage, index) = match st.flow {
        Flow::Idle => (STAGE_IDLE, -1),
        Flow::Spawning { index, .. } => (STAGE_LOADING, index as i32),
        Flow::Swapping { index, .. } => (STAGE_SWITCHING, index as i32),
        Flow::ConfirmingRestore { .. } => (STAGE_RESTORING, -1),
    };
    UI_STAGE.store(stage, Ordering::Release);
    UI_STAGE_INDEX.store(index, Ordering::Release);
}

unsafe fn queue_cleanup(st: &mut Runtime, handle: [u64; 2], delay: u16) {
    if !handle_valid(handle) || st.cleanup.iter().any(|c| c.handle == handle) {
        return;
    }
    if st.cleanup.len() >= 16 {
        crate::log(format!(
            "player: model_changer action=cleanup handle=0x{:016X}:{:016X} result=skipped reason=queue_full",
            handle[0], handle[1]
        ));
        return;
    }
    st.cleanup.push(Cleanup {
        handle,
        phase: 0,
        ticks: 0,
        delay,
    });
}

unsafe fn release_entity(handle: [u64; 2]) {
    let mut local = handle;
    let _ = call_native(
        NAT_SET_ENTITY_AS_NO_LONGER_NEEDED,
        &[std::ptr::addr_of_mut!(local) as u64],
    );
}

unsafe fn advance_cleanup(st: &mut Runtime, base: usize) {
    let _ = base;
    let mut acted = 0usize;
    let mut index = 0usize;
    while index < st.cleanup.len() && acted < 2 {
        if st.cleanup[index].ticks < st.cleanup[index].delay {
            st.cleanup[index].ticks = st.cleanup[index].ticks.saturating_add(1);
            index += 1;
            continue;
        }
        let entry = st.cleanup[index];
        let handle = entry.handle;
        if !entity_exists(handle) {
            crate::log(format!(
                "player: model_changer action=cleanup handle=0x{:016X}:{:016X} result=ok reason=already_gone",
                handle[0], handle[1]
            ));
            st.cleanup.remove(index);
            continue;
        }
        match entry.phase {
            0 => {
                let player = player_ped_once();
                if player == Some(handle) || call_bool(NAT_IS_PED_A_PLAYER, &[handle[0], handle[1]]) {
                    crate::log(format!(
                        "player: model_changer action=cleanup handle=0x{:016X}:{:016X} result=skipped reason=active_player",
                        handle[0], handle[1]
                    ));
                    st.cleanup.remove(index);
                } else {
                    let _ = call_native(
                        NAT_SET_ENTITY_AS_MISSION_ENTITY,
                        &[handle[0], handle[1], 1, 1],
                    );
                    st.cleanup[index].phase = 1;
                    st.cleanup[index].ticks = 0;
                    acted += 1;
                    index += 1;
                }
            }
            1 => {
                if call_bool(NAT_IS_ENTITY_A_MISSION_ENTITY, &[handle[0], handle[1]]) {
                    let mut local = handle;
                    let _ = call_native(
                        NAT_DELETE_ENTITY,
                        &[std::ptr::addr_of_mut!(local) as u64],
                    );
                    st.cleanup[index].phase = 2;
                    st.cleanup[index].ticks = 0;
                    acted += 1;
                    index += 1;
                } else {
                    release_entity(handle);
                    crate::log(format!(
                        "player: model_changer action=cleanup handle=0x{:016X}:{:016X} result=failed reason=claim_unconfirmed",
                        handle[0], handle[1]
                    ));
                    st.cleanup.remove(index);
                }
            }
            _ => {
                if !entity_exists(handle) {
                    crate::log(format!(
                        "player: model_changer action=cleanup handle=0x{:016X}:{:016X} result=ok",
                        handle[0], handle[1]
                    ));
                    st.cleanup.remove(index);
                } else if entry.ticks >= CLEANUP_TIMEOUT_TICKS {
                    release_entity(handle);
                    crate::log(format!(
                        "player: model_changer action=cleanup handle=0x{:016X}:{:016X} result=failed reason=still_exists",
                        handle[0], handle[1]
                    ));
                    st.cleanup.remove(index);
                } else {
                    st.cleanup[index].ticks = st.cleanup[index].ticks.saturating_add(1);
                    acted += 1;
                    index += 1;
                }
            }
        }
    }
}

fn log_unavailable_request(action: u8, index: usize) {
    if action == REQ_APPLY {
        if let Some(model) = MODELS.get(index) {
            crate::log(format_apply_log(
                model.id,
                model.hash,
                current_id_for_ui(),
                "refused",
                Some("native_unavailable"),
                None,
                None,
            ));
        }
    } else if action == REQ_RESTORE {
        crate::log(format_restore_log(
            0,
            "Original",
            current_id_for_ui(),
            "refused",
            Some("native_unavailable"),
            None,
            None,
        ));
    }
}

fn log_busy_request(action: u8, index: usize) {
    if action == REQ_APPLY {
        if let Some(model) = MODELS.get(index) {
            crate::log(format_apply_log(
                model.id,
                model.hash,
                current_id_for_ui(),
                "refused",
                Some("busy"),
                None,
                None,
            ));
        }
    } else if action == REQ_RESTORE {
        crate::log(format_restore_log(
            0,
            "Original",
            current_id_for_ui(),
            "refused",
            Some("busy"),
            None,
            None,
        ));
    }
}

/// Validate the request and prepare a script-task spawn job. No yield happens.
unsafe fn prepare_apply(st: &mut Runtime, base: usize, index: usize) -> bool {
    let Some(model) = MODELS.get(index) else {
        return false;
    };
    if st.current == Some(index) {
        crate::log(format_apply_log(
            model.id,
            model.hash,
            current_id(st),
            "noop",
            Some("already_active"),
            None,
            None,
        ));
        return false;
    }
    let before = current_id(st);
    if let Some(reason) = refusal_reason(read_safety(base)) {
        crate::log(format_apply_log(
            model.id,
            model.hash,
            before,
            "refused",
            Some(reason),
            None,
            None,
        ));
        return false;
    }
    if let Err(reason) = model_is_ped(model.hash) {
        crate::log(format_apply_log(
            model.id,
            model.hash,
            before,
            "failed",
            Some(reason),
            None,
            None,
        ));
        return false;
    }
    let Some(me) = player_ped_once() else {
        crate::log(format_apply_log(
            model.id,
            model.hash,
            before,
            "failed",
            Some("no_player_ped"),
            None,
            None,
        ));
        return false;
    };
    let Some(current_model) = entity_model(me) else {
        crate::log(format_apply_log(
            model.id,
            model.hash,
            before,
            "failed",
            Some("no_player_model"),
            None,
            None,
        ));
        return false;
    };
    if current_model == model.hash {
        crate::log(format_apply_log(
            model.id,
            model.hash,
            before,
            "noop",
            Some("already_active"),
            None,
            None,
        ));
        return false;
    }
    if st.original.is_none() {
        let char_hash = call_native(NAT_GET_PLAYER_CHARACTER_HASH, &[0])
            .map(|v| v[0] as u32)
            .unwrap_or(0);
        st.original = Some(Original {
            ped: me,
            char_hash,
            model_hash: current_model,
            parked: false,
        });
    }
    let Some(pos) = entity_coords(me) else {
        crate::log(format_apply_log(
            model.id,
            model.hash,
            before,
            "failed",
            Some("no_player_coords"),
            None,
            None,
        ));
        if st.current.is_none() && st.original.is_some_and(|o| !o.parked) {
            st.original = None;
        }
        return false;
    };
    let heading_rad = entity_heading_rad(me);
    clear_spawn_meta(st);
    st.before_id = before;
    st.verify_target = None;
    st.verify_note = None;
    st.spawn_job = Some(SpawnJob {
        index,
        model_hash: model.hash,
        pos,
        heading_rad,
        before_id: before,
    });
    st.spawn_started_at = Some(Instant::now());
    st.flow = Flow::Spawning { index, ticks: 0 };
    let reused = st.prefetch.take_for_apply(index);
    if !reused && call_native(NAT_REQUEST_MODEL, &[model.hash, 0]).is_none() {
        crate::log(format!(
            "player: model_changer action=spawn stage=model_request id={} hash=0x{:016X} result=failed spawn_err=request_model_failed",
            model.id, model.hash
        ));
        fail_spawn_before_start(
            st,
            base,
            st.spawn_job.unwrap(),
            "request_model_failed",
            None,
        );
        return false;
    }
    crate::log(format!(
        "player: model_changer action=spawn stage=model_request id={} hash=0x{:016X} result=ok reused_request={reused} ticks=0 ms=0",
        model.id, model.hash
    ));
    true
}

fn spawn_elapsed_ms(st: &Runtime) -> u64 {
    st.spawn_started_at
        .map_or(0, |start| start.elapsed().as_millis().min(u64::MAX as u128) as u64)
}

unsafe fn release_spawn_model(model_hash: u64) {
    let _ = call_native(NAT_SET_MODEL_AS_NO_LONGER_NEEDED, &[model_hash]);
}

fn clear_spawn_meta(st: &mut Runtime) {
    st.spawn_job = None;
    st.spawn_task = None;
    st.spawn_retries = 0;
    st.spawn_wait_reason = None;
    st.spawn_note = None;
    st.spawn_started_at = None;
    st.spawn_model_ready = false;
}

fn retire_task(st: &mut Runtime, task: PendingTask, model_hash: u64) -> bool {
    if st.retired_tasks.len() >= RETIRED_TASK_LIMIT {
        crate::log(format!(
            "player: model_changer action=cleanup_task note={} result=skipped reason=queue_full pinned=true",
            task.summary()
        ));
        return false;
    }
    st.retired_tasks.push(RetiredTask {
        task,
        model_hash,
        ticks: 0,
    });
    true
}

unsafe fn advance_retired(st: &mut Runtime, base: usize) {
    let mut i = 0usize;
    while i < st.retired_tasks.len() {
        st.retired_tasks[i].ticks = st.retired_tasks[i].ticks.saturating_add(1);
        let outcome = {
            let RetiredTask { task, .. } = &mut st.retired_tasks[i];
            spawn_task::poll_task(task, base)
        };
        match outcome {
            PollOutcome::Running => {
                if st.retired_tasks[i].ticks >= RETIRED_TASK_TIMEOUT_TICKS {
                    let RetiredTask {
                        task, model_hash, ..
                    } = st.retired_tasks.remove(i);
                    release_spawn_model(model_hash);
                    crate::log(format!(
                        "player: model_changer action=cleanup_task note={} result=skipped reason=retired_timeout pinned=true",
                        task.summary()
                    ));
                } else {
                    i += 1;
                }
            }
            PollOutcome::Done(entity) => {
                let RetiredTask { model_hash, .. } = st.retired_tasks.remove(i);
                release_spawn_model(model_hash);
                if entity_exists(entity) {
                    queue_cleanup(st, entity, 0);
                    crate::log(format!(
                        "player: model_changer action=spawn_task handle=0x{:016X}:{:016X} result=retired_cleanup",
                        entity[0], entity[1]
                    ));
                }
            }
            PollOutcome::Failed(reason) => {
                let RetiredTask { model_hash, .. } = st.retired_tasks.remove(i);
                release_spawn_model(model_hash);
                crate::log(format!(
                    "player: model_changer action=spawn_task result=discarded reason={reason}"
                ));
            }
        }
    }
}

unsafe fn fail_spawn_before_start(
    st: &mut Runtime,
    base: usize,
    job: SpawnJob,
    spawn_err: &str,
    note: Option<&str>,
) {
    let _ = base;
    let model = MODELS[job.index];
    let ticks = st.flow.ticks();
    let extra = match note {
        Some(note) if !note.is_empty() => format!("{note} spawn_err={spawn_err}"),
        _ => format!("spawn_err={spawn_err}"),
    };
    crate::log(format_apply_log_with(
        model.id,
        model.hash,
        job.before_id,
        "failed",
        Some("spawn_failed"),
        None,
        Some(ticks),
        Some(&extra),
    ));
    if st.current.is_none() && st.original.is_some_and(|o| !o.parked) {
        st.original = None;
    }
    st.verify_target = None;
    clear_spawn_meta(st);
    st.flow = Flow::Idle;
}

unsafe fn abort_spawn_waiting(
    st: &mut Runtime,
    base: usize,
    job: SpawnJob,
    reason: &'static str,
    note: Option<String>,
) {
    let _ = base;
    let model = MODELS[job.index];
    let ticks = st.flow.ticks();
    let extra = note.as_deref().filter(|s| !s.is_empty());
    crate::log(format_apply_log_with(
        model.id,
        model.hash,
        job.before_id,
        "aborted",
        Some(reason),
        None,
        Some(ticks),
        extra,
    ));
    if st.current.is_none() && st.original.is_some_and(|o| !o.parked) {
        st.original = None;
    }
    st.verify_target = None;
    clear_spawn_meta(st);
    st.flow = Flow::Idle;
}

/// Apply the result of the ped create task once it is done. No locks are held
/// by the caller while any task is polled; this runs on the script fiber.
unsafe fn finish_spawn(
    st: &mut Runtime,
    base: usize,
    job: SpawnJob,
    ok: bool,
    out: [u64; 2],
    note: Option<&str>,
) {
    let model = MODELS[job.index];
    release_spawn_model(job.model_hash);
    if !matches!(st.flow, Flow::Spawning { index, .. } if index == job.index) {
        if ok && handle_valid(out) && entity_exists(out) {
            queue_cleanup(st, out, 0);
        }
        crate::log(format_apply_log_with(
            model.id,
            model.hash,
            job.before_id,
            "aborted",
            Some("state_reset_during_spawn"),
            None,
            None,
            note,
        ));
        return;
    }
    let player_now = player_ped_once();
    let original_same = st.original.is_some_and(|o| o.ped == out);
    let returned_player = player_now == Some(out) || original_same;
    let exists = ok && handle_valid(out) && entity_exists(out);
    let observed = if exists { entity_model(out) } else { None };
    if let Err(reason) = validate_spawn_result(
        ok,
        out,
        exists,
        observed,
        model.hash,
        returned_player,
    ) {
        if ok && handle_valid(out) && !returned_player && exists {
            queue_cleanup(st, out, 0);
        }
        crate::log(format_apply_log_with(
            model.id,
            model.hash,
            job.before_id,
            "failed",
            Some(reason),
            None,
            None,
            note,
        ));
        if st.current.is_none() && st.original.is_some_and(|o| !o.parked) {
            st.original = None;
        }
        st.verify_target = None;
        clear_spawn_meta(st);
        st.flow = Flow::Idle;
        return;
    }
    let expected = st.custom_ped.or_else(|| st.original.map(|o| o.ped));
    let live = player_now.filter(|&ped| Some(ped) == expected)
        .and_then(|ped| entity_coords(ped).map(|pos| (ped, pos)));
    let (me, old) = match (refusal_reason(read_safety(base)), live) {
        (None, Some(snapshot)) => snapshot,
        (reason, _) => {
            let reason = reason.unwrap_or("player_changed_or_missing_coords");
            queue_cleanup(st, out, 0);
            crate::log(format_apply_log_with(
                model.id,
                model.hash,
                job.before_id,
                "aborted",
                Some(reason),
                None,
                None,
                note,
            ));
            if st.current.is_none() && st.original.is_some_and(|o| !o.parked) {
                st.original = None;
            }
            st.verify_target = None;
            clear_spawn_meta(st);
            st.flow = Flow::Idle;
            return;
        }
    };
    let first_change = st.current.is_none();
    if first_change {
        let Some(original) = st.original else {
            queue_cleanup(st, out, 0);
            crate::log(format_apply_log_with(
                model.id,
                model.hash,
                job.before_id,
                "failed",
                Some("original_missing"),
                None,
                None,
                note,
            ));
            st.verify_target = None;
            clear_spawn_meta(st);
            st.flow = Flow::Idle;
            return;
        };
        if !entity_exists(original.ped) || entity_dead(original.ped) {
            queue_cleanup(st, out, 0);
            crate::log(format_apply_log_with(
                model.id,
                model.hash,
                job.before_id,
                "failed",
                Some("original_unavailable"),
                None,
                None,
                note,
            ));
            st.original = None;
            st.verify_target = None;
            clear_spawn_meta(st);
            st.flow = Flow::Idle;
            return;
        }
        if let Some(o) = st.original.as_mut() {
            o.parked = true;
        }
    }
    if !place_and_swap(me, out, old, Some(job.pos)) {
        if first_change {
            st.original = None;
        }
        queue_cleanup(st, out, 0);
        crate::log(format_apply_log_with(
            model.id,
            model.hash,
            job.before_id,
            "failed",
            Some("swap_declined"),
            None,
            None,
            note,
        ));
        st.verify_target = None;
        clear_spawn_meta(st);
        st.flow = Flow::Idle;
        return;
    }
    let previous = st.custom_ped;
    st.custom_ped = Some(out);
    st.current = Some(job.index);
    st.verify_target = Some(out);
    if let Some(previous) = previous
        && previous != out
    {
        queue_cleanup(st, previous, CLEANUP_DELAY_TICKS);
    }
    ACTIVE_INDEX.store(job.index as i32, Ordering::Release);
    st.verify_note = note.map(str::to_string);
    clear_spawn_meta(st);
    st.flow = Flow::Swapping {
        index: job.index,
        ticks: 0,
    };
}

fn reset_restore_state(st: &mut Runtime) -> Option<[u64; 2]> {
    let custom = st.custom_ped.take();
    st.current = None;
    st.original = None;
    st.verify_target = None;
    st.verify_note = None;
    st.before_id = "original";
    clear_spawn_meta(st);
    st.flow = Flow::Idle;
    custom
}

unsafe fn complete_restore(st: &mut Runtime, original: Original, ticks: u16) {
    crate::log(format_restore_log(
        original.char_hash,
        super::protagonist::protagonist_name(original.char_hash),
        st.before_id,
        "ok",
        None,
        Some(true),
        Some(ticks),
    ));
    if let Some(custom) = reset_restore_state(st) {
        queue_cleanup(st, custom, 0);
    }
    ACTIVE_INDEX.store(-1, Ordering::Release);
}

unsafe fn begin_restore(st: &mut Runtime, base: usize) {
    let before = current_id(st);
    let Some(_current_index) = st.current else {
        crate::log(format_restore_log(
            st.original.map_or(0, |o| o.char_hash),
            st.original
                .map_or("Original", |o| super::protagonist::protagonist_name(o.char_hash)),
            before,
            "noop",
            Some("original_active"),
            None,
            None,
        ));
        return;
    };
    let Some(mut original) = st.original else {
        crate::log(format_restore_log(
            0,
            "Original",
            before,
            "failed",
            Some("original_missing"),
            None,
            None,
        ));
        return;
    };
    if let Some(reason) = refusal_reason(read_safety(base)) {
        crate::log(format_restore_log(
            original.char_hash,
            super::protagonist::protagonist_name(original.char_hash),
            before,
            "refused",
            Some(reason),
            None,
            None,
        ));
        return;
    }
    let mut target = original.ped;
    let mut usable = entity_exists(target) && !entity_dead(target);
    if !usable
        && let Some(found) = lookup_perschar_ped(original.char_hash)
    {
        target = found;
        usable = entity_exists(target) && !entity_dead(target);
    }
    if !usable {
        crate::log(format_restore_log(
            original.char_hash,
            super::protagonist::protagonist_name(original.char_hash),
            before,
            "failed",
            Some("original_unavailable"),
            None,
            None,
        ));
        return;
    }
    original.ped = target;
    if !call_bool(NAT_IS_PROTAGONIST_PED_READY_FOR_SWITCH, &[target[0], target[1]]) {
        crate::log(format_restore_log(
            original.char_hash,
            super::protagonist::protagonist_name(original.char_hash),
            before,
            "failed",
            Some("original_not_ready"),
            None,
            None,
        ));
        return;
    }
    let Some(me) = player_ped_once() else {
        crate::log(format_restore_log(
            original.char_hash,
            super::protagonist::protagonist_name(original.char_hash),
            before,
            "failed",
            Some("no_player_ped"),
            None,
            None,
        ));
        return;
    };
    if me == target {
        unpark_ped(target);
        original.parked = false;
        st.original = Some(original);
        complete_restore(st, original, 0);
        return;
    }
    let Some(pos) = entity_coords(me) else {
        crate::log(format_restore_log(
            original.char_hash,
            super::protagonist::protagonist_name(original.char_hash),
            before,
            "failed",
            Some("no_player_coords"),
            None,
            None,
        ));
        return;
    };
    st.before_id = before;
    if !place_and_swap(me, target, pos, None) {
        if let Some(o) = st.original.as_mut() {
            o.parked = true;
        }
        crate::log(format_restore_log(
            original.char_hash,
            super::protagonist::protagonist_name(original.char_hash),
            before,
            "failed",
            Some("swap_declined"),
            None,
            None,
        ));
        return;
    }
    original.parked = false;
    st.original = Some(original);
    st.flow = Flow::ConfirmingRestore { ticks: 0 };
}

unsafe fn advance_flow(st: &mut Runtime, base: usize) {
    let _ = base;
    match st.flow {
        Flow::Idle => {}
        Flow::Spawning { index, ticks } => {
            let ticks_now = ticks.saturating_add(1);
            let Some(job) = st.spawn_job else {
                let model = MODELS[index];
                crate::log(format_apply_log_with(
                    model.id,
                    model.hash,
                    st.before_id,
                    "failed",
                    Some("spawn_interrupted"),
                    None,
                    Some(ticks_now),
                    None,
                ));
                if st.current.is_none() && st.original.is_some_and(|o| !o.parked) {
                    st.original = None;
                }
                st.verify_target = None;
                clear_spawn_meta(st);
                st.flow = Flow::Idle;
                return;
            };
            if job.index != index {
                release_spawn_model(job.model_hash);
                fail_spawn_before_start(st, base, job, "spawn_interrupted", None);
                return;
            }
            let model = MODELS[job.index];
            let elapsed = spawn_elapsed_ms(st);
            if st.spawn_task.is_some() {
                if let Some(reason) = refusal_reason(read_safety(base)) {
                    let task = st.spawn_task.take().unwrap();
                    let mut note = st.spawn_note.take().unwrap_or_else(|| task.summary());
                    if !note.is_empty() {
                        note.push(' ');
                    }
                    note.push_str("spawn_err=task_retired");
                    if !retire_task(st, task, job.model_hash) {
                        release_spawn_model(job.model_hash);
                    }
                    abort_spawn_waiting(st, base, job, reason, Some(note));
                    return;
                }
                let outcome = {
                    let task = st.spawn_task.as_mut().unwrap();
                    spawn_task::poll_task(task, base)
                };
                match outcome {
                    PollOutcome::Running => {
                        if ticks_now >= SPAWN_TASK_TIMEOUT_TICKS {
                            let task = st.spawn_task.take().unwrap();
                            let note = st
                                .spawn_note
                                .take()
                                .unwrap_or_else(|| task.summary());
                            if !retire_task(st, task, job.model_hash) {
                                release_spawn_model(job.model_hash);
                            }
                            fail_spawn_before_start(
                                st,
                                base,
                                job,
                                "task_timeout",
                                (!note.is_empty()).then_some(note.as_str()),
                            );
                        } else {
                            st.flow = Flow::Spawning {
                                index,
                                ticks: ticks_now,
                            };
                        }
                    }
                    PollOutcome::Done(entity) => {
                        let note = st.spawn_note.take();
                        let creation_ms = elapsed.saturating_sub(st.task_ms);
                        st.spawn_task = None;
                        crate::log(format!(
                            "player: model_changer action=spawn stage=task_done id={} hash=0x{:016X} entity=0x{:016X}:{:016X} ticks={} ms={elapsed} result=ok creation_ms={creation_ms}",
                            model.id, model.hash, entity[0], entity[1], ticks_now
                        ));
                        finish_spawn(st, base, job, true, entity, note.as_deref());
                    }
                    PollOutcome::Failed(reason) => {
                        let note = st.spawn_note.take().unwrap_or_default();
                        st.spawn_task = None;
                        release_spawn_model(job.model_hash);
                        fail_spawn_before_start(
                            st,
                            base,
                            job,
                            reason,
                            (!note.is_empty()).then_some(note.as_str()),
                        );
                    }
                }
                return;
            }
            if let Some(reason) = refusal_reason(read_safety(base)) {
                crate::log(format!(
                    "player: model_changer action=spawn stage=model_cancel id={} hash=0x{:016X} reason={} ticks={} ms={elapsed}",
                    model.id, model.hash, reason, ticks_now
                ));
                release_spawn_model(job.model_hash);
                let note = st.spawn_note.clone();
                abort_spawn_waiting(st, base, job, reason, note);
                return;
            }
            if !call_bool(NAT_HAS_MODEL_LOADED, &[job.model_hash]) {
                if ticks_now >= MODEL_STREAM_TIMEOUT_TICKS {
                    crate::log(format!(
                        "player: model_changer action=spawn stage=model_timeout id={} hash=0x{:016X} ticks={} ms={elapsed} spawn_err=model_timeout",
                        model.id, model.hash, ticks_now
                    ));
                    release_spawn_model(job.model_hash);
                    fail_spawn_before_start(st, base, job, "model_timeout", None);
                } else {
                    st.flow = Flow::Spawning {
                        index,
                        ticks: ticks_now,
                    };
                }
                return;
            }
            if !st.spawn_model_ready {
                st.spawn_model_ready = true;
                st.ready_ms = elapsed;
                crate::log(format!(
                    "player: model_changer action=spawn stage=model_ready id={} hash=0x{:016X} ticks={} ms={elapsed}",
                    model.id, model.hash, ticks_now
                ));
            }
            match spawn_task::start_ped(
                job.model_hash,
                job.pos,
                job.heading_rad,
                base,
                BUILD_1021_IMAGE_SIZE,
            ) {
                StartOutcome::Started(task) => {
                    let note = task.summary();
                    let elapsed = spawn_elapsed_ms(st);
                    st.task_ms = elapsed;
                    let start_wait_program_ms = elapsed.saturating_sub(st.ready_ms);
                    crate::log(format!(
                        "player: model_changer action=spawn stage=task_started id={} hash=0x{:016X} {note} ticks={} ms={elapsed} retries={} start_wait_program_ms={start_wait_program_ms}",
                        model.id, model.hash, ticks_now, st.spawn_retries
                    ));
                    st.spawn_note = Some(note);
                    st.spawn_task = Some(task);
                    st.spawn_retries = 0;
                    st.spawn_wait_reason = None;
                    st.flow = Flow::Spawning {
                        index,
                        ticks: ticks_now,
                    };
                }
                StartOutcome::Retry(reason) => {
                    match record_start_retry(
                        &mut st.spawn_retries,
                        &mut st.spawn_wait_reason,
                        reason,
                    ) {
                        StartRetryAction::Wait { retries, log } => {
                            if log {
                                crate::log(format!(
                                    "player: model_changer action=spawn stage=waiting_program id={} hash=0x{:016X} reason={} retry={retries} ticks={ticks_now} ms={elapsed}",
                                    model.id, model.hash, reason
                                ));
                            }
                            st.flow = Flow::Spawning {
                                index,
                                ticks: ticks_now,
                            };
                        }
                        StartRetryAction::Timeout { retries } => {
                            crate::log(format!(
                                "player: model_changer action=spawn stage=start_timeout id={} hash=0x{:016X} reason={} retries={retries} ticks={ticks_now} ms={elapsed} spawn_err={reason}",
                                model.id, model.hash, reason
                            ));
                            release_spawn_model(job.model_hash);
                            let note = format!("start_retries={retries}");
                            fail_spawn_before_start(
                                st,
                                base,
                                job,
                                reason,
                                Some(note.as_str()),
                            );
                        }
                    }
                }
                StartOutcome::Failed(reason) => {
                    release_spawn_model(job.model_hash);
                    let note = st.spawn_note.clone();
                    fail_spawn_before_start(st, base, job, reason, note.as_deref());
                }
            }
        }
        Flow::Swapping { index, ticks } => {
            let model = MODELS[index];
            let ticks_now = ticks.saturating_add(1);
            let me = player_ped_once();
            let current_hash = me.and_then(|ped| entity_model(ped));
            let ok = apply_readback_matches(
                st.verify_target.unwrap_or([0, 0]),
                me,
                model.hash,
                current_hash,
            );
            if ok || ticks_now >= VERIFY_TIMEOUT_TICKS {
                st.verify_target = None;
                st.flow = Flow::Idle;
                let note = st.verify_note.take();
                if ok {
                    crate::log(format_apply_log_with(
                        model.id,
                        model.hash,
                        st.before_id,
                        "ok",
                        None,
                        Some(true),
                        Some(ticks_now),
                        note.as_deref(),
                    ));
                } else {
                    crate::log(format_apply_log_with(
                        model.id,
                        model.hash,
                        st.before_id,
                        "failed",
                        Some("readback_mismatch"),
                        Some(false),
                        Some(ticks_now),
                        note.as_deref(),
                    ));
                }
            } else {
                st.flow = Flow::Swapping {
                    index,
                    ticks: ticks_now,
                };
            }
        }
        Flow::ConfirmingRestore { ticks } => {
            let ticks_now = ticks.saturating_add(1);
            let Some(original) = st.original else {
                crate::log(format_restore_log(
                    0,
                    "Original",
                    st.before_id,
                    "failed",
                    Some("original_missing"),
                    Some(false),
                    Some(ticks_now),
                ));
                st.flow = Flow::Idle;
                return;
            };
            let me = player_ped_once();
            let current_model = me.and_then(|ped| entity_model(ped));
            let ok = restore_readback_matches(
                original.ped,
                original.model_hash,
                me,
                current_model,
            );
            if ok || ticks_now >= VERIFY_TIMEOUT_TICKS {
                if ok {
                    restore_player_cleanup(original, st.before_id, ticks_now);
                    complete_restore(st, original, ticks_now);
                } else {
                    crate::log(format_restore_log(
                        original.char_hash,
                        super::protagonist::protagonist_name(original.char_hash),
                        st.before_id,
                        "failed",
                        Some("readback_mismatch"),
                        Some(false),
                        Some(ticks_now),
                    ));
                    // Keep the custom model active but recover a consistent
                    // parked-original state if the switch did not happen.
                    if let Some(me) = me {
                        if me != original.ped {
                            unpark_ped(me);
                        }
                    }
                    if entity_exists(original.ped) {
                        park_ped(original.ped);
                        if let Some(o) = st.original.as_mut() {
                            o.parked = true;
                        }
                    }
                    st.flow = Flow::Idle;
                }
            } else {
                st.flow = Flow::ConfirmingRestore { ticks: ticks_now };
            }
        }
    }
}

/// Called once per ViceHook script fiber tick (game script thread).
pub(crate) fn tick(base: usize) {
    let requested = REQ_ACTION.swap(REQ_NONE, Ordering::AcqRel);
    let requested_index = REQ_INDEX.load(Ordering::Acquire) as usize;
    if !ready() {
        if requested != REQ_NONE {
            log_unavailable_request(requested, requested_index);
        }
        return;
    }
    let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if !st.flow.is_idle() {
        if requested != REQ_NONE {
            log_busy_request(requested, requested_index);
        }
        unsafe {
            advance_retired(&mut st, base);
            advance_flow(&mut st, base);
            advance_cleanup(&mut st, base);
        }
        sync_status(&st);
        return;
    }
    match requested {
        REQ_APPLY => unsafe {
            if prepare_apply(&mut st, base, requested_index) {
                // Use this tick's script context if the model is already resident.
                advance_flow(&mut st, base);
            }
        },
        REQ_RESTORE => unsafe {
            begin_restore(&mut st, base);
        },
        _ => {}
    }
    unsafe {
        prefetch(&mut st, base, requested == REQ_NONE);
        advance_retired(&mut st, base);
        advance_cleanup(&mut st, base);
    }
    sync_status(&st);
}

pub(crate) fn init(_vh: HMODULE, base: usize, image_size: usize) {
    let native_ok = native_ready();
    let mut missing: Vec<&'static str> = Vec::new();
    if !native_ok {
        missing.push("native_api");
    } else {
        for (name, hash) in REQUIRED_NATIVES {
            if unsafe { !native_exists(hash) } {
                missing.push(name);
            }
        }
    }
    let helper_ok = spawn_task::helpers_ready(base);
    if !helper_ok {
        missing.push("spawn_task_helpers");
    }
    let build_ok = is_build_1021(base, image_size);
    let ok = native_ok && build_ok && helper_ok && missing.is_empty();
    CAPS.store(if ok { CAP_READY } else { 0 }, Ordering::Release);
    {
        let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
        *st = Runtime::new();
    }
    ACTIVE_INDEX.store(-1, Ordering::Release);
    REQ_ACTION.store(REQ_NONE, Ordering::Release);
    REQ_INDEX.store(0, Ordering::Release);
    BUSY.store(false, Ordering::Release);
    FLOW_ACTIVE.store(false, Ordering::Release);
    RETIRED_ACTIVE.store(false, Ordering::Release);
    UI_STAGE.store(STAGE_IDLE, Ordering::Release);
    UI_STAGE_INDEX.store(-1, Ordering::Release);
    crate::log(format!(
        "player: model_changer init catalog={} pages={} build_1021={} via=script_task helpers={} natives={} missing=[{}] result={}",
        MODELS.len(),
        PAGE_COUNT,
        build_ok,
        if helper_ok { "ok" } else { "missing" },
        native_ok,
        missing.join(","),
        if ok { "ok" } else { "unavailable" },
    ));
}

/// DLL unload: clear our session state only. Never calls game natives from the
/// loader lock; an active custom model is restored explicitly from the menu.
pub(crate) fn shutdown() {
    focus(None);
    REQ_ACTION.store(REQ_NONE, Ordering::Release);
    REQ_INDEX.store(0, Ordering::Release);
    let pending = {
        let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
        let pending = st.prefetch.held.is_some()
            || !matches!(st.flow, Flow::Idle)
            || !st.cleanup.is_empty()
            || st.spawn_task.is_some()
            || !st.retired_tasks.is_empty();
        *st = Runtime::new();
        pending
    };
    ACTIVE_INDEX.store(-1, Ordering::Release);
    BUSY.store(false, Ordering::Release);
    FLOW_ACTIVE.store(false, Ordering::Release);
    RETIRED_ACTIVE.store(false, Ordering::Release);
    UI_STAGE.store(STAGE_IDLE, Ordering::Release);
    UI_STAGE_INDEX.store(-1, Ordering::Release);
    CAPS.store(0, Ordering::Release);
    crate::log(format!(
        "player: model_changer shutdown pending_cleared={pending} native_calls=0 original_restored=false"
    ));
}

fn is_build_1021(base: usize, image_size: usize) -> bool {
    if base == 0 || image_size != BUILD_1021_IMAGE_SIZE {
        return false;
    }
    unsafe {
        let Some(mz) = safe_read::<u16>(base) else {
            return false;
        };
        if mz != 0x5A4D {
            return false;
        }
        let Some(pe_off) = safe_read::<u32>(base.wrapping_add(0x3C)) else {
            return false;
        };
        let pe = pe_off as usize;
        if pe > 0x1000 || pe + 12 > image_size {
            return false;
        }
        let Some(sig) = safe_read::<u32>(base.wrapping_add(pe)) else {
            return false;
        };
        let Some(stamp) = safe_read::<u32>(base.wrapping_add(pe + 8)) else {
            return false;
        };
        sig == 0x0000_4550 && stamp == BUILD_1021_TIMESTAMP
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::tab::Tab;
    use crate::keys::BACK;
    use crate::tabs::player::model_catalog::ModelDef;

    static TEST_STATE_LOCK: Mutex<()> = Mutex::new(());

    fn mm3_64(data: &[u8]) -> u64 {
        const C1: u64 = 0x87C3_7B91_1142_53D5;
        const C2: u64 = 0x4CF5_AD43_2745_937F;
        fn rotl(x: u64, r: u32) -> u64 {
            (x << r) | (x >> (64 - r))
        }
        fn fmix(mut k: u64) -> u64 {
            k ^= k >> 33;
            k = k.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
            k ^= k >> 33;
            k = k.wrapping_mul(0xC4CE_B9FE_1A85_EC53);
            k ^= k >> 33;
            k
        }
        let mut h1 = 0u64;
        let mut h2 = 0u64;
        let blocks = data.len() / 16;
        for i in 0..blocks {
            let mut k1 = u64::from_le_bytes(data[i * 16..i * 16 + 8].try_into().unwrap());
            let mut k2 = u64::from_le_bytes(data[i * 16 + 8..i * 16 + 16].try_into().unwrap());
            k1 = k1.wrapping_mul(C1);
            k1 = rotl(k1, 31);
            k1 = k1.wrapping_mul(C2);
            h1 ^= k1;
            h1 = rotl(h1, 27);
            h1 = h1.wrapping_add(h2);
            h1 = h1.wrapping_mul(5).wrapping_add(0x52DC_E729);
            k2 = k2.wrapping_mul(C2);
            k2 = rotl(k2, 33);
            k2 = k2.wrapping_mul(C1);
            h2 ^= k2;
            h2 = rotl(h2, 31);
            h2 = h2.wrapping_add(h1);
            h2 = h2.wrapping_mul(5).wrapping_add(0x3849_5AB5);
        }
        let tail = &data[blocks * 16..];
        let mut k1 = 0u64;
        let mut k2 = 0u64;
        for i in (0..tail.len()).rev() {
            if i >= 8 {
                k2 = (k2 << 8) | u64::from(tail[i]);
            } else {
                k1 = (k1 << 8) | u64::from(tail[i]);
            }
        }
        if tail.len() > 8 {
            k2 = k2.wrapping_mul(C2);
            k2 = rotl(k2, 33);
            k2 = k2.wrapping_mul(C1);
            h2 ^= k2;
        }
        if !tail.is_empty() {
            k1 = k1.wrapping_mul(C1);
            k1 = rotl(k1, 31);
            k1 = k1.wrapping_mul(C2);
            h1 ^= k1;
        }
        let len = data.len() as u64;
        h1 ^= len;
        h2 ^= len;
        h1 = h1.wrapping_add(h2);
        h2 = h2.wrapping_add(h1);
        h1 = fmix(h1);
        h2 = fmix(h2);
        h1 = h1.wrapping_add(h2);
        h1
    }

    #[test]
    fn native_ids_match_verified_1021_table() {
        assert_eq!(NAT_CHANGE_PLAYER_TO_PED, 0x0AB7_68C9_0340_657C);
        assert_eq!(SWAP_FRESH, 1);
        assert_eq!(SWAP_P3, 0);
        assert_eq!(SWAP_P4, 0);
        assert_eq!(swap_cells([0xAA, 0xBB]), [0, 0xAA, 0xBB, 1, 0, 0]);
        assert_eq!(NAT_CLEAR_PED_TASKS_IMMEDIATELY, 0x834C_DF67_555C_B075);
        assert_eq!(NAT_SET_BLOCKING_OF_NON_TEMPORARY_EVENTS, 0x9268_240B_6075_56B2);
        assert_eq!(NAT_TASK_LEAVE_ANY_VEHICLE, 0xC090_DDB8_AFB2_AB20);
        assert_eq!(NAT_SET_PLAYER_CONTROL, 0xD9EE_36D7_A7D5_5161);
        assert_eq!(NAT_IS_MODEL_VALID, 0xF848_F103_C6D3_7271);
        assert_eq!(NAT_IS_MODEL_A_PED, 0x292E_8225_3C0F_6216);
        assert_eq!(NAT_GET_ENTITY_MODEL, 0x6DEF_2C9A_2589_560C);
        assert_eq!(NAT_SET_ENTITY_VISIBLE, 0x37B2_7ED0_E86B_4B03);
        assert_eq!(NAT_SET_ENTITY_ALPHA, 0xE261_8458_F208_96D4);
        assert_eq!(NAT_SET_ENTITY_INVINCIBLE, 0x3BD9_0347_5A3C_78C9);
        assert_eq!(NAT_SET_ENTITY_COLLISION, 0xF6BA_C473_0990_7DF6);
        assert_eq!(NAT_FREEZE_ENTITY_POSITION, 0x294E_68AB_8261_0485);
        assert_eq!(NAT_SET_ENTITY_COORDS_NO_OFFSET, 0x53E2_5C7A_DC65_CCAE);
        assert_eq!(NAT_SET_ENTITY_HEADING, 0xBA3B_9AE4_30D4_63F9);
        assert_eq!(NAT_CLEAR_PED_TASKS_IMMEDIATELY, 0x834C_DF67_555C_B075);
        assert_eq!(NAT_SET_ENTITY_AS_MISSION_ENTITY, 0xF7D1_A791_23E6_3D77);
        assert_eq!(NAT_DELETE_ENTITY, 0x42E6_5B68_B32C_7387);
        assert_eq!(RVA_MISSION_FLAG, 0x09E4_0E38);
    }

    #[test]
    fn catalog_hashes_are_derived_from_game_identifiers_and_cover_all_groups() {
        assert_eq!(MODELS.len(), 2542);
        let mut labels = std::collections::HashSet::new();
        let mut ids = std::collections::HashSet::new();
        let mut group_seen = [0usize; GROUP_COUNT];
        for model in MODELS.iter() {
            assert!(!model.id.is_empty());
            assert!(!model.label.is_empty());
            assert_ne!(model.hash, 0);
            assert_eq!(
                model.hash,
                mm3_64(model.id.as_bytes()),
                "hash mismatch for {}",
                model.id
            );
            assert!(labels.insert(model.label), "duplicate label {}", model.label);
            assert!(ids.insert(model.id), "duplicate id {}", model.id);
            assert!((model.group as usize) < GROUP_COUNT);
            group_seen[model.group as usize] += 1;
        }
        assert_eq!(group_seen, GROUP_COUNTS);
        assert_eq!(GROUP_COUNTS.iter().sum::<usize>(), MODELS.len());
        for (group, &count) in GROUP_COUNTS.iter().enumerate() {
            assert!(count > 0, "empty group {group}");
        }
        // Entries verified in the local game binary / VISE MIT notes.
        let alligator = MODELS
            .iter()
            .find(|m| m.id == "a_c_alligator_01")
            .expect("alligator model");
        assert_eq!(alligator.hash, 0xE164_99EB_1B7A_6734);
        assert_eq!(alligator.group as usize, 9);
        let player = MODELS
            .iter()
            .find(|m| m.id == "player_story000_00")
            .expect("player model");
        assert_eq!(player.hash, 0x6B13_B6B4_3F95_9856);
        assert_eq!(player.group as usize, 0);
    }

    #[test]
    fn chunks_partition_the_catalog_in_ascending_order_with_at_most_64_rows() {
        let mut covered = 0usize;
        for group in 0..GROUP_COUNT {
            let (first, count) = GROUP_CHUNKS[group];
            assert!(count > 0);
            let mut expected_group_start = MODELS
                .iter()
                .position(|m| m.group as usize == group)
                .unwrap();
            let mut seen = 0usize;
            for offset in 0..count {
                let chunk = &CHUNKS[first + offset];
                assert_eq!(chunk.group as usize, group);
                assert_eq!(chunk.part as usize, offset + 1);
                assert_eq!(chunk.parts as usize, count);
                assert!(chunk.len > 0 && chunk.len <= 64);
                assert_eq!(chunk.start, expected_group_start + seen);
                for model in &MODELS[chunk.start..chunk.start + chunk.len] {
                    assert_eq!(model.group as usize, group);
                }
                seen += chunk.len;
                covered += chunk.len;
            }
            assert_eq!(seen, GROUP_COUNTS[group]);
            // Within a group the chunks are contiguous in the global catalog.
            let _ = &mut expected_group_start;
        }
        assert_eq!(covered, MODELS.len());
        assert_eq!(CHUNKS.len(), CHUNK_COUNT);
        // Page tokens are unique and round-trip through the public decoder.
        let mut tokens = std::collections::HashSet::new();
        for local in 0..PAGE_COUNT {
            let token = page_token(local).unwrap();
            assert!(tokens.insert(token), "duplicate token {token}");
            assert_eq!(decode_token(token), Some(local));
            assert!(parent(local).is_some());
        }
    }

    #[test]
    fn menu_hierarchy_is_our_own_and_back_returns_to_the_parent_rows() {
        let mut m = Menu::fake();
        let root = global_page(ROOT_LOCAL);
        m.page = root;
        assert_eq!(
            m.entries()
                .into_iter()
                .filter_map(|e| match e {
                    Entry::Header(h) => Some(h),
                    Entry::Row(_) => None,
                })
                .collect::<Vec<_>>(),
            vec!["Current", "Models"]
        );
        m.row = 0;
        assert!(m.row_view(0).read_only);
        assert!(m.row_view(1).label.contains("Return to My Character"));
        assert!(m.row_view(2).label.starts_with("Humans ("));
        assert!(m.row_view(3).label.starts_with("Animals ("));
        assert_eq!(m.row_view(4).label, "Search models");
        assert_eq!(m.row_view(4).widget, Widget::LinkNoStar);
        assert_eq!(m.count(), 5);
        // Search row opens the existing search projection and Back returns here.
        m.row = 4;
        m.press(ENTER);
        assert_eq!(m.page, crate::tabs::search::MODEL_CHANGER);
        assert_eq!(m.row_view(0).label, "Type to search");
        m.press(BACK);
        assert_eq!((m.page, m.row), (root, 4));

        m.row = 2;
        m.press(ENTER);
        assert_eq!(m.page, global_page(HUMANS_LOCAL));
        assert_eq!(m.row_view(0).label, "Main & Story (396)");
        assert_eq!(m.row_view(4).label, "Missions & Events (623)");
        m.row = 1;
        m.press(ENTER);
        assert_eq!(m.page, global_page(group_page(1)));
        let hub_count = m.count();
        assert!(hub_count > 1);
        m.row = 0;
        m.press(ENTER);
        assert_eq!(m.page, global_page(CHUNK_BASE_LOCAL + GROUP_CHUNKS[1].0));
        let leaf_count = m.count();
        assert!(leaf_count > 0 && leaf_count <= 64);
        assert_eq!(m.row_view(0).widget, Widget::Action { verb: "Become" });
        let first_model = MODELS[CHUNKS[GROUP_CHUNKS[1].0].start].label;
        assert_eq!(m.row_view(0).label, first_model);
        // BACK walks chunk -> group hub -> humans -> root -> Player.
        m.press(BACK);
        assert_eq!(m.page, global_page(group_page(1)));
        assert_eq!(m.row, 0);
        m.press(BACK);
        assert_eq!(m.page, global_page(HUMANS_LOCAL));
        assert_eq!(m.row, 1);
        assert_eq!(m.row_view(1).label, "City & Street (921)");
        m.press(BACK);
        assert_eq!(m.page, root);
        assert_eq!(m.row, 2);
        m.press(BACK);
        let look_row = super::super::LOOK_LINKS
            .iter()
            .position(|&(_, target)| target == super::super::MODEL_CHANGER_PAGE)
            .expect("Model Changer link under Look");
        assert_eq!(look_row, 3);
        assert_eq!(m.page, super::super::LOOK_PAGE);
        assert_eq!(m.row, look_row);
        // Animals hub mirrors the hierarchy with our animal groups.
        m.page = global_page(ANIMALS_LOCAL);
        m.row = 0;
        assert_eq!(m.row_view(0).label, "Pets & Farm (66)");
        m.row = 3;
        assert_eq!(m.row_view(3).label, "Sea Life (73)");
        m.press(ENTER);
        assert_eq!(m.page, global_page(group_page(8)));
        // Every catalog model is reachable from a leaf chunk page.
        let mut reached = 0usize;
        for local in CHUNK_BASE_LOCAL..PAGE_COUNT {
            let chunk = chunk_for(local).unwrap();
            m.page = global_page(local);
            for row in 0..chunk.len {
                let view = m.row_view(row);
                assert_eq!(view.widget, Widget::Action { verb: "Become" });
                assert!(view.available);
                reached += 1;
            }
        }
        assert_eq!(reached, MODELS.len());
        // Actions do not fire in static preview mode.
        let _guard = TEST_STATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(REQ_ACTION.load(Ordering::Acquire), REQ_NONE);
    }

    #[test]
    fn safety_refusals_are_ordered_and_cover_every_guard() {
        let clean = Safety {
            player_exists: true,
            ..Default::default()
        };
        assert_eq!(refusal_reason(clean), None);
        let cases = [
            (Safety { save_in_progress: true, ..clean }, "save_in_progress"),
            (Safety { switch_in_progress: true, ..clean }, "switch_in_progress"),
            (Safety { cutscene_active: true, ..clean }, "cutscene_active"),
            (Safety { screen_faded_out: true, ..clean }, "screen_faded_out"),
            (Safety { mission_active: true, ..clean }, "mission_active"),
            (Safety { player_exists: false, ..clean }, "no_player_ped"),
            (Safety { player_dead: true, ..clean }, "player_dead"),
            (Safety { in_vehicle: true, ..clean }, "in_vehicle"),
        ];
        for (snapshot, expected) in cases {
            assert_eq!(refusal_reason(snapshot), Some(expected));
        }
        assert_eq!(
            refusal_reason(Safety {
                save_in_progress: true,
                in_vehicle: true,
                ..clean
            }),
            Some("save_in_progress")
        );
    }

    #[test]
    fn flow_timeouts_are_bounded_and_phase_specific() {
        // Spawning is asynchronous across fiber ticks; its timeout is applied
        // by advance_flow using SPAWN_TASK_TIMEOUT_TICKS, not by Flow itself.
        let mut spawning = Flow::Spawning { index: 3, ticks: 0 };
        spawning.bump();
        assert_eq!(spawning.ticks(), 1);
        assert_eq!(spawning.timeout_reason(), None);
        assert!(!spawning.is_idle());

        let mut swapping = Flow::Swapping { index: 7, ticks: 0 };
        for _ in 0..VERIFY_TIMEOUT_TICKS - 1 {
            swapping.bump();
            assert_eq!(swapping.timeout_reason(), None);
        }
        swapping.bump();
        assert_eq!(swapping.timeout_reason(), Some("verify_timeout"));

        let mut restore = Flow::ConfirmingRestore { ticks: 0 };
        restore.bump();
        assert_eq!(restore.ticks(), 1);
        assert_eq!(restore.timeout_reason(), None);
        let mut restore_timeout = Flow::ConfirmingRestore {
            ticks: VERIFY_TIMEOUT_TICKS - 1,
        };
        restore_timeout.bump();
        assert_eq!(restore_timeout.timeout_reason(), Some("verify_timeout"));
        assert!(!restore.is_idle());
        assert!(Flow::Idle.is_idle());
        assert_eq!(Flow::Idle.timeout_reason(), None);
    }

    #[test]
    fn spawn_result_validation_refuses_failed_invalid_player_and_mismatched_peds() {
        let handle = [0xAAu64, 0xBB];
        let hash = 0x1122_3344_5566_7788u64;
        assert_eq!(validate_spawn_result(true, handle, true, Some(hash), hash, false), Ok(()));
        assert_eq!(
            validate_spawn_result(false, [0, 0], false, None, hash, false),
            Err("spawn_failed")
        );
        assert_eq!(
            validate_spawn_result(true, [0, 0], false, None, hash, false),
            Err("spawn_invalid_handle")
        );
        assert_eq!(
            validate_spawn_result(true, handle, true, Some(hash), hash, true),
            Err("spawn_returned_player")
        );
        assert_eq!(
            validate_spawn_result(true, handle, false, None, hash, false),
            Err("spawn_missing")
        );
        assert_eq!(
            validate_spawn_result(true, handle, true, Some(hash ^ 1), hash, false),
            Err("spawn_model_mismatch")
        );
        assert_eq!(
            validate_spawn_result(true, handle, true, None, hash, false),
            Err("spawn_model_mismatch")
        );
    }

    #[test]
    fn readback_predicates_require_ped_and_model_match() {
        let ped = [11u64, 22];
        let other = [33u64, 44];
        let hash = 0x1122_3344_5566_7788u64;
        assert!(apply_readback_matches(ped, Some(ped), hash, Some(hash)));
        assert!(apply_readback_matches(ped, Some(ped), hash, None));
        assert!(!apply_readback_matches(ped, None, hash, Some(hash)));
        assert!(!apply_readback_matches(ped, Some(other), hash, Some(hash)));
        assert!(!apply_readback_matches(ped, Some(ped), hash, Some(hash ^ 1)));
        // Restore confirms by the original ped reference, like ViceMenu's
        // switchTo readback; the captured hash only documents the model.
        assert!(restore_readback_matches(ped, 0, Some(ped), Some(0x99)));
        assert!(restore_readback_matches(ped, hash, Some(ped), Some(hash)));
        assert!(restore_readback_matches(ped, hash, Some(ped), None));
        assert!(!restore_readback_matches(ped, hash, Some(other), Some(hash)));
        assert!(!restore_readback_matches(ped, hash, None, Some(hash)));
    }

    #[test]
    fn logs_are_single_line_and_carry_action_result_and_reason() {
        let ok = format_apply_log(
            "crm_dog_boxer_f_00",
            0x1234_5678_9ABC_DEF0,
            "original",
            "ok",
            None,
            Some(true),
            Some(4),
        );
        assert_eq!(ok.lines().count(), 1);
        assert!(ok.starts_with("player: model_changer action=apply session_only=true "));
        assert!(ok.contains("via=script_task"));
        assert!(ok.contains("id=crm_dog_boxer_f_00"));
        assert!(ok.contains("hash=0x123456789ABCDEF0"));
        assert!(ok.contains("before=original"));
        assert!(ok.contains("result=ok"));
        assert!(ok.contains("ped_match=true"));
        assert!(ok.contains("ticks=4"));
        assert!(!ok.contains("reason="));

        let with_task = format_apply_log_with(
            "crm_dog_boxer_f_00",
            0x1234_5678_9ABC_DEF0,
            "original",
            "failed",
            Some("spawn_failed"),
            None,
            None,
            Some("spawn_via=script_task_lend borrowed=true token=7 program=0x1234 spawn_err=task_refused"),
        );
        assert_eq!(with_task.lines().count(), 1);
        assert!(with_task.contains("via=script_task"));
        assert!(with_task.contains(
            "spawn_via=script_task_lend borrowed=true token=7 program=0x1234 spawn_err=task_refused"
        ));
        assert!(with_task.contains("result=failed"));
        assert!(with_task.ends_with("reason=spawn_failed"));

        let refused = format_apply_log(
            "crm_dog_boxer_f_00",
            0x1234_5678_9ABC_DEF0,
            "cs_abel",
            "refused",
            Some("in_vehicle"),
            None,
            None,
        );
        assert_eq!(refused.lines().count(), 1);
        assert!(refused.contains("before=cs_abel"));
        assert!(refused.contains("result=refused"));
        assert!(refused.ends_with("reason=in_vehicle"));

        let failed = format_apply_log_with(
            "crm_dog_boxer_f_00",
            0x1234_5678_9ABC_DEF0,
            "original",
            "failed",
            Some("spawn_failed"),
            None,
            Some(2),
            Some("spawn_via=script_task_lend borrowed=true token=7 program=0x1234 spawn_err=task_refused"),
        );
        assert!(failed.contains("via=script_task"));
        assert!(failed.contains("spawn_err=task_refused"));
        assert!(failed.ends_with("reason=spawn_failed"));

        let restore = format_restore_log(
            super::super::protagonist::PERSCHAR_JASON,
            "Jason",
            "crm_dog_boxer_f_00",
            "ok",
            None,
            Some(true),
            Some(2),
        );
        assert_eq!(restore.lines().count(), 1);
        assert!(restore.contains(
            "action=restore session_only=true via=change_player_to_ped target=Jason(0x072B3FF4)"
        ));
        assert!(restore.contains("before=crm_dog_boxer_f_00"));
        assert!(restore.contains("result=ok ped_match=true ticks=2"));
    }

    #[test]
    fn restore_reset_clears_apply_state_and_releases_custom_ped_for_cleanup() {
        let mut st = Runtime::new();
        st.original = Some(Original {
            ped: [1, 2],
            char_hash: 0x072B3FF4,
            model_hash: 0xAA,
            parked: false,
        });
        st.current = Some(3);
        st.custom_ped = Some([0x11, 0x22]);
        st.verify_target = Some([0x11, 0x22]);
        st.verify_note = Some("spawn_via=script_task".into());
        st.before_id = "cs_test_model";
        st.flow = Flow::Swapping { index: 3, ticks: 2 };
        st.spawn_job = Some(SpawnJob {
            index: 3,
            model_hash: 0xAA,
            pos: [1., 2., 3.],
            heading_rad: 0.5,
            before_id: "original",
        });
        st.spawn_retries = 2;
        st.spawn_wait_reason = Some("no_script_program");
        st.spawn_note = Some("spawn_via=script_task".into());
        st.spawn_started_at = Some(Instant::now());
        st.spawn_model_ready = true;

        let custom = reset_restore_state(&mut st);
        assert_eq!(custom, Some([0x11, 0x22]));
        if let Some(custom) = custom {
            unsafe { queue_cleanup(&mut st, custom, 0) };
        }
        assert!(st.original.is_none());
        assert!(st.current.is_none());
        assert!(st.custom_ped.is_none());
        assert!(st.verify_target.is_none());
        assert!(st.verify_note.is_none());
        assert_eq!(st.before_id, "original");
        assert!(st.flow.is_idle());
        assert!(st.spawn_job.is_none());
        assert!(st.spawn_task.is_none());
        assert_eq!(st.spawn_retries, 0);
        assert!(st.spawn_wait_reason.is_none());
        assert!(st.spawn_note.is_none());
        assert!(st.spawn_started_at.is_none());
        assert!(!st.spawn_model_ready);
        assert_eq!(st.cleanup.len(), 1);
        assert_eq!(st.cleanup[0].handle, [0x11, 0x22]);
        // A fresh apply after restore starts from a clean original state.
        st.original = Some(Original {
            ped: [9, 9],
            char_hash: 0x072B3FF4,
            model_hash: 0xAA,
            parked: false,
        });
        assert!(st.current.is_none() && st.original.is_some());
    }

    #[test]
    fn transient_start_failure_waits_and_times_out_cleanly() {
        let mut retries = 0u16;
        let mut wait = None;
        assert_eq!(
            record_start_retry(&mut retries, &mut wait, "no_script_program"),
            StartRetryAction::Wait { retries: 1, log: true }
        );
        assert_eq!(
            record_start_retry(&mut retries, &mut wait, "no_script_program"),
            StartRetryAction::Wait { retries: 2, log: false }
        );
        assert_eq!(
            record_start_retry(&mut retries, &mut wait, "no_task_token_or_lender"),
            StartRetryAction::Wait { retries: 3, log: true }
        );
        assert_eq!(wait, Some("no_task_token_or_lender"));
        while retries < START_WAIT_LOG_INTERVAL - 1 {
            let action = record_start_retry(&mut retries, &mut wait, "no_task_token_or_lender");
            assert!(matches!(action, StartRetryAction::Wait { log: false, .. }));
        }
        assert_eq!(
            record_start_retry(&mut retries, &mut wait, "no_task_token_or_lender"),
            StartRetryAction::Wait {
                retries: START_WAIT_LOG_INTERVAL,
                log: true
            }
        );
        while retries < SPAWN_START_TIMEOUT_TICKS - 1 {
            let action = record_start_retry(&mut retries, &mut wait, "no_script_program");
            assert!(matches!(action, StartRetryAction::Wait { .. }));
        }
        assert_eq!(
            record_start_retry(&mut retries, &mut wait, "no_script_program"),
            StartRetryAction::Timeout {
                retries: SPAWN_START_TIMEOUT_TICKS
            }
        );
    }

    #[test]
    fn restore_cleanup_cancels_entry_or_leaves_vehicle_and_logs_result() {
        let on_foot = restore_cleanup_plan(false);
        assert!(on_foot.clear_tasks);
        assert!(!on_foot.leave_vehicle);
        assert!(on_foot.reapply_unpark);
        assert!(on_foot.enable_control);
        let in_vehicle = restore_cleanup_plan(true);
        assert!(!in_vehicle.clear_tasks);
        assert!(in_vehicle.leave_vehicle);
        assert!(in_vehicle.enable_control);
        let log = format_restore_cleanup_log(
            0xD058_819F,
            "Lucia",
            "sws_tecbro_m_00",
            false,
            false,
            true,
            true,
            1,
        );
        assert_eq!(log.lines().count(), 1);
        assert!(log.contains("action=restore_cleanup target=Lucia(0xD058819F)"));
        assert!(log.contains("before=sws_tecbro_m_00"));
        assert!(log.contains("restore_cleanup=ok"));
        assert!(log.contains("in_vehicle=false"));
        assert!(log.contains("leave_requested=false"));
        assert!(log.contains("tasks_cleared=true"));
        assert!(log.contains("control_enabled=true"));
        let leave = format_restore_cleanup_log(
            0x072B_3FF4,
            "Jason",
            "cs_test",
            true,
            true,
            false,
            true,
            2,
        );
        assert!(leave.contains("restore_cleanup=ok"));
        assert!(leave.contains("leave_requested=true"));
    }

    #[test]
    fn swap_preserves_live_xy_and_feet_in_both_directions() {
        let old = [7., -4., 11.];
        let small = swap_position(old, Some(1.), Some(0.75), Some(10.));
        assert_eq!(small, [7., -4., 10.75]);
        assert_eq!(swap_position(small, Some(0.75), Some(1.), None), old);
    }

    #[test]
    fn swap_ignores_other_floors_steps_and_missing_ground() {
        for z in [None, Some(-30.), Some(10.16), Some(9.84), Some(f32::NAN)] {
            assert_eq!(swap_position([0., 0., 11.], Some(1.), Some(1.25), z)[2], 11.25);
        }
    }

    #[test]
    fn swap_uses_nearby_surface_only_with_known_extents() {
        let old = [1., 2., 11.04];
        assert_eq!(swap_position(old, Some(1.), Some(1.25), Some(10.))[2], 11.25);
        assert_eq!(swap_position(old, None, Some(1.), Some(10.)), old);
        assert_eq!(swap_position(old, Some(1.), None, Some(10.)), old);
    }

    #[test]
    fn every_page_is_named_and_encoded_in_the_player_tab() {
        let tab = &crate::tabs::player::TAB;
        let pages = tab.pages();
        assert_eq!(pages.len(), crate::tabs::player::PAGE_COUNT);
        for local in super::super::FIRST_MODEL..crate::tabs::player::PAGE_COUNT {
            let name = pages[local].name;
            assert!(!name.is_empty(), "empty page name at {local}");
            assert!(!pages[local].heading.is_empty());
            let token = tab.encode_page(local).expect("model page token");
            assert_eq!(
                tab.decode_page(token),
                Some(crate::core::tab::DecodedFav::Page(local))
            );
            assert!(tab.count(&Menu::fake(), local) > 0, "empty page {local}");
        }
        // The root link exists on the Look page as a link to the model root.
        let global_root = global_page(ROOT_LOCAL);
        assert_eq!(super::super::LOOK_LINKS[3].0, "Model Changer");
        assert_eq!(super::super::LOOK_LINKS[3].1, global_root);
        assert!(!super::super::SUBPAGES.iter().any(|&(_, target)| target == global_root));
        assert!(super::super::LOOK_LINKS.iter().any(|&(name, target)| {
            name == "Model Changer" && target == global_root
        }));
    }

    #[test]
    fn page_links_and_model_rows_are_favoritable() {
        assert!(favoritable(ROOT_LOCAL, 2));
        assert!(favoritable(ROOT_LOCAL, 3));
        assert!(!favoritable(ROOT_LOCAL, 0));
        assert!(!favoritable(ROOT_LOCAL, 1));
        assert!(!favoritable(ROOT_LOCAL, 4));
        assert!(favoritable(HUMANS_LOCAL, 0));
        assert!(favoritable(group_page(0), 0));
        assert!(favoritable(CHUNK_BASE_LOCAL, 0));
        let m = Menu::fake();
        assert_eq!(
            fav_target(&m, ROOT_LOCAL, 2),
            Some(Fav::Page(global_page(HUMANS_LOCAL)))
        );
        assert_eq!(
            fav_target(&m, ROOT_LOCAL, 3),
            Some(Fav::Page(global_page(ANIMALS_LOCAL)))
        );
        let index = CHUNKS[GROUP_CHUNKS[0].0].start;
        assert_eq!(
            fav_target(&m, CHUNK_BASE_LOCAL + GROUP_CHUNKS[0].0, 0),
            Some(Fav::Row(model_row_id(index)))
        );
    }

    #[test]
    fn catalog_display_names_keep_raw_id_and_word_search() {
        for (id, label) in [
            ("player_story000_00", "Lucia"),
            ("player_story000_01", "Jason"),
            ("cs_abe_gonzales", "Abe Gonzales"),
            ("sws_tecbro_m_00", "Tech Bro (Male)"),
            ("crm_dog_boxer_f_00", "Dog - Boxer (Female)"),
            ("a_c_alligator_01", "Alligator"),
        ] {
            let index = model_index_by_id(id).unwrap();
            assert_eq!(model_row_label(index), Some(label));
            assert!(search(id).contains(&index));
            assert!(search(label).contains(&index));
        }
        let shepherd = model_index_by_id("crm_dog_shepherdgerman_m_00").unwrap();
        assert!(search("german shepherd").contains(&shepherd));
    }

    #[test]
    fn model_search_matches_identifier_and_label_case_insensitively() {
        assert!(search("").is_empty());
        assert!(search("   ").is_empty());
        assert!(search("zzzz-no-such-model").is_empty());
        let alligator = model_index_by_id("a_c_alligator_01").unwrap();
        assert_eq!(search("A_C_ALLIGATOR_01"), vec![alligator]);
        assert!(search("ALLIGATOR").contains(&alligator));
        assert!(search("alligator").contains(&alligator));
        assert_eq!(search("DOG BOXER"), search("dog boxer"));
        let dog = model_index_by_id("crm_dog_boxer_f_00").unwrap();
        assert!(search("DOG BOXER").contains(&dog));
        assert!(search("CRM_DOG_BOXER_F_00").contains(&dog));
        let (label, parent) = search_hit(dog).unwrap();
        assert_eq!(label, MODELS[dog].label);
        assert!(parent.starts_with("Animals / "));
        assert!(parent.ends_with("/ crm_dog_boxer_f_00"));
        let player = model_index_by_id("player_story000_00").unwrap();
        let (_, player_parent) = search_hit(player).unwrap();
        assert!(player_parent.starts_with("Humans / "));
        assert!(player_parent.ends_with("/ player_story000_00"));
    }

    #[test]
    fn search_results_use_owned_model_rows_and_apply_through_request_path() {
        let _guard = TEST_STATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let saved_caps = CAPS.swap(CAP_READY, Ordering::AcqRel);
        REQ_ACTION.store(REQ_NONE, Ordering::Release);
        REQ_INDEX.store(0, Ordering::Release);
        let mut m = Menu::fake();
        m.live = true;
        m.page = crate::tabs::search::MODEL_CHANGER;
        m.row = 0;
        for c in b"ALLIGATOR" {
            assert!(m.type_key(*c as u32));
        }
        assert!(m.count() > 1);
        assert_eq!(m.row_view(1).widget, Widget::Action { verb: "Become" });
        let hit = m.fav_target_at(1).unwrap();
        let Fav::Row(row_id) = hit else {
            panic!("model search hit must be an owned row");
        };
        let index = model_index_for_row_id(row_id).unwrap();
        assert_eq!(row_id, model_row_id(index));
        assert!(matches!(hit.view(&m).widget, Widget::Action { verb: "Become" }));
        assert_eq!(hit.encode().unwrap(), format!("row:ModelChanger.{}", MODELS[index].id));
        assert_eq!(Fav::decode(&hit.encode().unwrap()), Some(hit));
        m.row = 1;
        assert_eq!(focused_index(&m), Some(index));
        m.press(ENTER);
        assert_eq!(REQ_ACTION.load(Ordering::Acquire), REQ_APPLY);
        assert_eq!(REQ_INDEX.load(Ordering::Acquire), index as u32);
        // Static/non-live rows never queue work.
        REQ_ACTION.store(REQ_NONE, Ordering::Release);
        m.live = false;
        m.press(ENTER);
        assert_eq!(REQ_ACTION.load(Ordering::Acquire), REQ_NONE);
        REQ_ACTION.store(REQ_NONE, Ordering::Release);
        REQ_INDEX.store(0, Ordering::Release);
        CAPS.store(saved_caps, Ordering::Release);
    }

    #[test]
    fn prefetch_debounces_releases_and_transfers_once() {
        let mut c = Prefetch::default();
        assert_eq!(c.update(Some(1)), (None, None));
        assert_eq!(c.update(Some(2)), (None, None));
        assert_eq!(c.update(Some(2)), (None, Some(2)));
        c.held = Some((2, Instant::now()));
        assert!(!c.take_for_apply(1));
        assert_eq!(c.update(Some(3)), (Some(2), None));
        assert_eq!(c.update(Some(3)), (None, Some(3)));
        c.held = Some((3, Instant::now()));
        assert!(c.take_for_apply(3));
        assert!(!c.take_for_apply(3));
        assert_eq!(c.update(None), (None, None));
    }

    #[test]
    fn prefetch_expires_or_closes_without_reissuing() {
        for close in [true, false] {
            let mut c = Prefetch::default();
            c.update(Some(0));
            c.update(Some(0));
            c.held = Some((0, Instant::now()));
            let next = if close { None } else { Some(0) };
            if !close {
                for _ in 2..120 {
                    assert_eq!(c.update(next), (None, None));
                }
            }
            assert_eq!(c.update(next), (Some(0), None));
            assert_eq!(c.update(next), (None, None));
        }
    }

    #[test]
    fn model_definition_is_copy_and_group_lookup_stable() {
        let m: ModelDef = MODELS[0];
        assert!(m.label.len() > 0);
        assert_eq!(GROUP_NAMES.len(), 10);
        assert_eq!(model_catalog::HUMAN_GROUP_COUNT, 5);
    }
}
