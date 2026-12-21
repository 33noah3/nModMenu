//! Weapon workbench navigation and draft editing. Never touches live memory.
use super::library::{self, Library as Store};
use super::*;
use crate::keys::{BACK, DOWN, ESC, UP};
use crate::weapons::{finish_meta, preview};
use attachments::build::{self, Build, Status};
use std::sync::Arc;

pub const PICK: usize = LOCAL_GORE + 1;
pub const MODELS: usize = PICK + 1;
pub const WORK: usize = PICK + 2;
pub const PARTS: usize = PICK + 3;
pub const SAVED: usize = PICK + 4;
pub const DETAIL: usize = PICK + 5;
pub const DELETE: usize = PICK + 6;
pub const TOKENS: [&str; 7] = [
    "Weapons.Modify",
    "Weapons.Models",
    "Weapons.Workbench",
    "Weapons.Parts",
    "Weapons.Presets",
    "Weapons.Manage",
    "Weapons.Delete",
];
pub const BASE: usize = GORE_BASE + GORE_ROW_COUNT;
// Contextual row IDs never become global shortcuts (editing a different preset
// would silently retarget them). The two stable entry points are page links.
const OFFSETS: [usize; 8] = {
    let sizes = [
        CATEGORIES.len() + 1,
        WEAPONS.len(),
        8,
        64,
        library::CAP,
        5,
        2,
    ];
    let mut offsets = [0; 8];
    let mut i = 0;
    while i < sizes.len() {
        offsets[i + 1] = offsets[i] + sizes[i];
        i += 1;
    }
    offsets
};
pub const ROWS: usize = OFFSETS[TOKENS.len()];
pub fn row_id(page: usize, row: usize) -> usize {
    BASE + OFFSETS[page - PICK] + row
}
pub fn decode(id: usize) -> Option<(usize, usize)> {
    if !(BASE..BASE + ROWS).contains(&id) {
        return None;
    }
    let n = OFFSETS.partition_point(|&offset| offset <= id - BASE) - 1;
    Some((PICK + n, id - BASE - OFFSETS[n]))
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct State {
    library: Arc<Store>,
    read_error: bool,
    pub(crate) category: usize,
    /// Explicit Modify sub-tab selection (false = Components, true = Design).
    pub(crate) design: bool,
    /// Last focused Components row, restored when leaving Design.
    pub(crate) components_row: usize,
    draft: Build,
    editing: Option<u32>,
    selected: Option<u32>,
    pub input: Option<String>,
    message: Option<&'static str>,
    pending: Option<u64>,
}

fn state(m: &Menu) -> &State {
    &m.tabs.weapons.bench
}
fn model(hash: u32) -> Option<usize> {
    WEAPONS.iter().position(|w| w.hash == hash)
}
fn selected(m: &Menu) -> Option<&library::Preset> {
    state(m).library.get(state(m).selected?)
}
fn equipped(m: &Menu) -> Option<Build> {
    let v = held(m);
    model(v.hash)?;
    let raw = Build {
        view: v,
        finish: m.tabs.weapons.finish,
    };
    Some(Build::from_parts(v.hash, &raw.parts(), raw.finish).0)
}

pub fn on_open(m: &mut Menu) {
    let s = &mut m.tabs.weapons.bench;
    s.input = None;
    s.message = None;
    if m.live {
        match Store::load() {
            Ok(l) => {
                s.library = Arc::new(l);
                s.read_error = false;
            }
            Err(e) => {
                crate::log(format!("weapons: action=preset_load error={e}"));
                s.read_error = true;
            }
        }
        if s.editing.is_some_and(|id| s.library.get(id).is_none()) {
            s.editing = None;
        }
    }
    refresh(m);
}

pub fn refresh(m: &mut Menu) {
    let s = &mut m.tabs.weapons.bench;
    if let Some(id) = s.pending {
        match build::status(id) {
            Status::Pending => (),
            outcome => {
                s.pending = None;
                s.message = Some(if outcome == Status::Applied {
                    "Build applied"
                } else {
                    "Build failed — see ModMenu.log"
                });
            }
        }
    }
    if local_of_global(m.page).is_some_and(|p| p >= PICK) {
        m.clamp_cursor();
    }
}

fn save(m: &mut Menu, op: impl FnOnce(&mut Store) -> Option<u32>) -> Option<u32> {
    let s = &mut m.tabs.weapons.bench;
    let mut next = (*s.library).clone();
    s.message = Some("Preset failed — see ModMenu.log");
    if s.read_error {
        return None;
    }
    let Some(id) = op(&mut next) else {
        crate::log("weapons: action=preset_save result=invalid_or_full");
        return None;
    };
    if m.live
        && let Err(e) = next.save()
    {
        crate::log(format!("weapons: action=preset_save error={e}"));
        return None;
    }
    if m.live {
        crate::log(format!(
            "weapons: action=preset_save id={id} count={} result=ok",
            next.0.len()
        ));
    }
    s.library = Arc::new(next);
    s.message = Some("Saved");
    Some(id)
}

fn give(m: &mut Menu, draft: Build) {
    let s = &mut m.tabs.weapons.bench;
    if s.pending.is_some() {
        return;
    }
    if !m.live {
        s.message = Some("Build applied");
        return;
    }
    s.pending = build::request_build(draft);
    s.message = Some(if s.pending.is_some() {
        "Applying build…"
    } else {
        "Build failed — see ModMenu.log"
    });
}

pub(crate) fn bench_tab(page: usize) -> usize {
    match local_of_global(page) {
        Some(PICK | MODELS) => 0,
        Some(WORK | PARTS) => 1,
        _ => 2,
    }
}

/// True when a Modify page (Workbench or Attachments) is showing its Design
/// tab. Design is a real content view (the 8 finish rows), not an overlay.
pub(crate) fn design_mode(m: &Menu) -> bool {
    bench_tab(m.page) == 1 && state(m).design
}

fn design_page(m: &Menu, page: usize) -> bool {
    design_mode(m) && local_of_global(m.page) == Some(page)
}

/// True when the active Design tab has finish metadata for this weapon.
pub(crate) fn design_supported(m: &Menu) -> bool {
    design_mode(m) && finish_meta::supported(state(m).draft.view.hash)
}

/// Focused finish index in Design mode (clamped to the 8 known finish presets).
pub(crate) fn design_selected(m: &Menu) -> Option<usize> {
    design_supported(m).then(|| {
        state(m).draft.finish.unwrap_or(0).min(FINISH_NAMES.len() - 1)
    })
}

fn set_design_finish(m: &mut Menu, finish: usize) {
    let finish = finish.min(FINISH_NAMES.len() - 1);
    m.tabs.weapons.bench.draft.finish = Some(finish);
    m.row = finish;
    m.top = 0;
}

/// Up/Down on the Design tab walks the eight finish presets and updates the
/// draft live so the preview and palette highlight follow immediately.
pub(crate) fn navigate_design(m: &mut Menu, page: usize, key: u32) -> bool {
    if !matches!(key, UP | DOWN) || !design_page(m, page) {
        return false;
    }
    if !finish_meta::supported(state(m).draft.view.hash) {
        m.row = 0;
        m.top = 0;
        return true;
    }
    let n = FINISH_NAMES.len();
    let current = m.row.min(n - 1);
    let next = if key == UP {
        (current + n - 1) % n
    } else {
        (current + 1) % n
    };
    set_design_finish(m, next);
    m.clamp_cursor();
    true
}

// LB/RB (and keyboard F/K on workbench rows) only switch the tabs visibly
// shown on the current page. Armory and Presets have a single visible tab, so
// they stay put; Modify switches Components <-> Design in place.
pub(crate) fn switch_bench_tab(m: &mut Menu, _forward: bool) {
    if bench_tab(m.page) != 1 {
        return;
    }
    if design_mode(m) {
        let components_row = m.tabs.weapons.bench.components_row;
        m.tabs.weapons.bench.design = false;
        m.row = components_row;
    } else {
        m.tabs.weapons.bench.components_row = m.row;
        m.tabs.weapons.bench.design = true;
        let supported = finish_meta::supported(m.tabs.weapons.bench.draft.view.hash);
        m.row = if supported {
            m.tabs.weapons.bench.draft.finish.unwrap_or(0).min(FINISH_NAMES.len() - 1)
        } else {
            0
        };
        m.top = 0;
    }
    m.clamp_cursor();
}

fn open(m: &mut Menu, target: usize) {
    m.tabs.weapons.bench.design = false;
    m.tabs.weapons.bench.components_row = 0;
    m.nav.push((m.page, m.row));
    m.page = global_of_local(target);
    m.row = 0;
    m.top = 0;
}

fn edit(m: &mut Menu, draft: Build, id: Option<u32>) {
    let s = &mut m.tabs.weapons.bench;
    s.editing = id;
    s.message = None;
    s.draft = draft;
    open(m, WORK);
}
pub fn start(m: &mut Menu, index: usize) {
    let hash = WEAPONS[index].hash;
    let draft = equipped(m)
        .filter(|b| b.view.hash == hash)
        .unwrap_or_else(|| Build::stock(hash));
    edit(m, draft, None);
}

#[derive(PartialEq, Clone, Copy)]
enum Item {
    Held,
    Category(usize),
    Model(usize),
    Parts,
    Design(usize),
    Give,
    Save,
    Update,
    Read,
    Reset,
    Library,
    Preset(usize),
    Edit,
    Replace,
    Rename,
    Delete,
    Cancel,
    Confirm,
    Slot(usize),
    Empty(&'static str),
}

use Item::*;
fn items(m: &Menu, page: usize) -> Vec<Item> {
    let s = state(m);
    if design_page(m, page) {
        return if finish_meta::supported(s.draft.view.hash) {
            (0..FINISH_NAMES.len()).map(Design).collect()
        } else {
            vec![Empty("Not Available")]
        };
    }
    match page {
        PICK => std::iter::once(Held)
            .chain(visible_categories(m).into_iter().map(Category))
            .collect(),
        MODELS => category_weapons_live(s.category, m.live)
            .into_iter()
            .map(Model)
            .collect(),
        WORK => {
            if s.draft.view.hash == 0 {
                return vec![Held];
            }
            let mut rows = Vec::new();
            if !editable(s.draft.view.hash).is_empty() {
                rows.push(Parts);
            }
            rows.extend([Give, Save]);
            if s.editing.is_some() {
                rows.push(Update);
            }
            rows.push(Read);
            if rows.contains(&Parts) {
                rows.push(Reset);
            }
            rows.push(Library);
            rows
        }
        PARTS => (0..editable(s.draft.view.hash).len()).map(Slot).collect(),
        SAVED => (0..s.library.0.len()).map(Preset).collect(),
        DETAIL if selected(m).is_some() => vec![Give, Edit, Replace, Rename, Delete],
        DELETE if selected(m).is_some() => vec![Cancel, Confirm],
        _ => vec![],
    }
}
pub fn count(m: &Menu, page: usize) -> usize {
    if page == SAVED {
        state(m).library.0.len().max(1)
    } else {
        items(m, page).len().max(1)
    }
}
fn item(m: &Menu, page: usize, row: usize) -> Item {
    if page == SAVED && row < state(m).library.0.len() {
        return Preset(row);
    }
    items(m, page)
        .get(row)
        .copied()
        .unwrap_or(Empty(if design_page(m, page) {
            "Not Available"
        } else {
            match page {
                PARTS => "No attachments",
                MODELS => "No weapons confirmed",
                _ => "No presets saved yet",
            }
        }))
}
pub fn subtitle(m: &Menu, row: usize) -> Option<&'static str> {
    let page = local_of_global(m.page)?;
    if page < PICK {
        return (is_local_category(page) && row == m.row).then_some("Right to modify");
    }
    let s = state(m);
    match item(m, page, row) {
        Preset(i) => model(s.library.0[i].build.view.hash).map(|w| WEAPONS[w].name),
        Held => equipped(m)
            .and_then(|b| model(b.view.hash))
            .map(|i| WEAPONS[i].name),
        _ => None,
    }
}

fn current(m: &Menu, page: usize) -> Option<Build> {
    match page {
        SAVED => state(m).library.0.get(m.row).map(|p| p.build),
        DETAIL | DELETE => selected(m).map(|p| p.build),
        WORK | PARTS => Some(state(m).draft),
        PICK => match item(m, page, m.row) {
            Held => equipped(m),
            Category(i) => category_weapons_live(i, m.live)
                .first()
                .map(|&j| Build::stock(WEAPONS[j].hash)),
            _ => None,
        },
        MODELS => match item(m, page, m.row) {
            Model(i) => Some(Build::stock(WEAPONS[i].hash)),
            _ => None,
        },
        _ => None,
    }
}

pub(crate) fn current_build(m: &Menu, page: usize) -> Option<Build> {
    current(m, page)
}

/// Weapon indices shown as thumbnail cards on the Armory summary screen.
pub fn summary_weapons(m: &Menu) -> Vec<usize> {
    category_weapons_live(state(m).category, m.live)
}

/// Category index selected for the Armory summary screen.
pub fn summary_category(m: &Menu) -> usize {
    state(m).category
}

/// Category under the cursor on the Armory browse screen (PICK), if any.
pub fn pick_category(m: &Menu) -> Option<usize> {
    match item(m, PICK, m.row) {
        Category(i) => Some(i),
        _ => None,
    }
}

/// Weapon indices for one category (preview/mock availability).
pub fn category_weapons_for(category: usize) -> Vec<usize> {
    category_weapons_live(category, false)
}

pub fn view(m: &Menu, page: usize, row: usize) -> RowView {
    let s = state(m);
    let b = if page == DETAIL {
        selected(m).map(|p| p.build).unwrap_or_default()
    } else {
        s.draft
    };
    let action = |name, verb| RowView::new(name, Widget::Action { verb }, true);
    let link = |name| RowView::new(name, Widget::LinkNoStar, true);
    let what = item(m, page, row);
    if matches!(what, Save | Rename)
        && row == m.row
        && m.page == global_of_local(page)
        && let Some(text) = &s.input
    {
        return RowView::new(format!("{text}▏"), Widget::Action { verb: "Save" }, true);
    }
    match what {
        Held => RowView::new("Weapon in Hand", Widget::LinkNoStar, equipped(m).is_some()),
        Category(i) => link(CATEGORIES[i].name),
        Model(i) => link(WEAPONS[i].name),
        Parts => link("Attachments"),
        Design(i) => RowView::new(
            FINISH_NAMES.get(i).copied().unwrap_or("Standard"),
            Widget::Choice { text: String::new().into() },
            true,
        ),
        Give => RowView::new(
            "Give & Apply",
            Widget::Action { verb: "Equip" },
            s.pending.is_none(),
        ),
        Save => action("Save Preset…", "Save"),
        Update => action("Update Preset", "Overwrite"),
        Read | Replace => RowView::new(
            if what == Read {
                "Read Equipped Weapon"
            } else {
                "Update from Weapon in Hand"
            },
            Widget::Action {
                verb: if what == Read { "Load" } else { "Overwrite" },
            },
            equipped(m).is_some_and(|d| d.view.hash == b.view.hash),
        ),
        Reset => action("Reset Draft", "Reset"),
        Library => link("Weapon Presets"),
        Preset(i) => RowView::new(
            s.library.0[i].name.clone(),
            Widget::Action { verb: "Equip" },
            s.pending.is_none(),
        ),
        Edit => link("Modify & Store"),
        Rename => action("Rename", "Rename"),
        Delete => link("Delete"),
        Cancel => action("Cancel", "BACK"),
        Confirm => action("Delete?", "Confirm"),
        Slot(i) => {
            let slot = editable(b.view.hash)[i].state(b.view, false);
            RowView::new(slot.label, Widget::Choice { text: slot.value }, true)
        }
        Empty(msg) => RowView::new(msg, Widget::EmptyHint, false),
    }
}

pub fn press(m: &mut Menu, page: usize, k: u32) {
    let what = item(m, page, m.row);
    let draft = current(m, page).unwrap_or_default();
    let hash = draft.view.hash;
    let enter = k == ENTER;
    m.tabs.weapons.bench.message = None;
    match what {
        Held if enter => {
            if let Some(b) = equipped(m) {
                edit(m, b, None)
            }
        }
        Category(i) if enter => {
            m.tabs.weapons.bench.category = i;
            open(m, MODELS);
        }
        Model(i) if enter => start(m, i),
        // On the weapon summary screen Left/Right cycles the thumbnail cards so
        // the huge preview and info panel update in place like the store screen.
        Model(_) if k == RIGHT || (k == LEFT && page == MODELS) => {
            let n = items(m, page).len();
            if n > 0 {
                m.row = if k == RIGHT { (m.row + 1) % n } else { (m.row + n - 1) % n };
            }
        }
        Parts if enter => open(m, PARTS),
        Design(i) => match k {
            LEFT => {
                let n = FINISH_NAMES.len();
                set_design_finish(m, (i + n - 1) % n);
            }
            RIGHT => set_design_finish(m, (i + 1) % FINISH_NAMES.len()),
            ENTER => set_design_finish(m, i),
            _ => {}
        },
        Slot(i) => {
            editable(hash)[i].cycle(&mut m.tabs.weapons.bench.draft, k != LEFT);
        }
        Give | Preset(_) if enter => give(m, draft),
        Preset(i) if k == RIGHT => {
            m.tabs.weapons.bench.selected = Some(state(m).library.0[i].id);
            open(m, DETAIL);
        }
        Library if enter => open(m, SAVED),
        Edit if enter => edit(m, draft, state(m).selected),
        Save | Rename if enter => {
            let text = if what == Rename {
                selected(m).map(|p| p.name.clone())
            } else {
                model(hash).map(|i| WEAPONS[i].name.to_owned())
            };
            m.tabs.weapons.bench.input = text.and_then(|t| library::clean(&t));
        }
        Update if enter => {
            if let Some(id) = state(m).editing {
                save(m, |l| l.update(id, draft));
            }
        }
        Read | Replace if enter => {
            if let Some(live) = equipped(m).filter(|b| b.view.hash == hash) {
                if what == Read {
                    m.tabs.weapons.bench.draft = live;
                } else if let Some(id) = state(m).selected {
                    save(m, |l| l.update(id, live));
                }
            } else {
                m.tabs.weapons.bench.message = Some("Hold the weapon");
            }
        }
        Reset if enter => m.tabs.weapons.bench.draft = Build::stock(hash),
        Delete if enter => open(m, DELETE),
        Cancel if enter => {
            m.press(BACK);
        }
        Confirm if enter => {
            if let Some(id) = state(m).selected
                && save(m, |l| l.remove(id)).is_some()
            {
                let s = &mut m.tabs.weapons.bench;
                if s.editing == Some(id) {
                    s.editing = None;
                }
                s.selected = None;
                s.message = None;
                m.press(BACK);
                m.press(BACK);
            }
        }
        _ => (),
    }
    m.clamp_cursor();
}

pub fn type_key(m: &mut Menu, k: u32) -> bool {
    let Some(mut text) = m.tabs.weapons.bench.input.take() else {
        return false;
    };
    match k {
        ESC => return true,
        BACK if text.is_empty() => return true,
        BACK => {
            text.pop();
        }
        ENTER => {
            if m.page == global_of_local(DETAIL) {
                if let Some(id) = state(m).selected {
                    save(m, |l| l.rename(id, &text));
                }
            } else {
                let draft = state(m).draft;
                if let Some(id) = save(m, |l| l.add(&text, draft)) {
                    m.tabs.weapons.bench.editing = Some(id);
                }
            }
            return true;
        }
        32 | 48..=57 | 65..=90 | 96..=105 if text.chars().count() < library::MAX_NAME => {
            let code = if k >= 96 { k - 48 } else { k };
            text.push((code as u8 as char).to_ascii_lowercase());
        }
        _ => (),
    }
    m.tabs.weapons.bench.input = Some(text);
    true
}

pub fn parent(page: usize) -> Parent {
    let (page, row) = match page {
        PICK => (LOCAL_WEAPONS, 0),
        SAVED => (LOCAL_WEAPONS, 2),
        PARTS => (WORK, 0),
        DETAIL => (SAVED, 0),
        DELETE => (DETAIL, 4),
        _ => (PICK, 0),
    };
    Parent::Local { page, row }
}

pub fn shots() -> Vec<Shot> {
    fn sample(hash: u32) -> Build {
        let mut b = Build::stock(hash);
        b.change(Attach::Kit);
        b.finish = Some(3);
        b
    }
    vec![
        Shot {
            name: "workbench-w10",
            setup: |m| {
                let mut b = Build::stock(0x241C85A2);
                b.change(Attach::Ensure(0xB6C0D3D7));
                m.tabs.weapons.bench.draft = b;
                m.page = global_of_local(PARTS);
                m.row = 3;
            },
        },
        Shot {
            name: "workbench-de",
            setup: |m| {
                m.tabs.weapons.bench.draft = sample(0x298d4e30);
                m.language = crate::i18n::Language::De;
                m.page = global_of_local(PARTS);
                m.row = 0;
            },
        },
        Shot {
            name: "workbench-wide",
            setup: |m| {
                m.button_icons = crate::i18n::ButtonIcons::PlayStation;
                m.tabs.weapons.bench.draft = sample(0x298d4e30);
                m.language = crate::i18n::Language::De;
                m.page = global_of_local(PARTS);
                m.row = 4;
            },
        },
        Shot {
            name: "workbench-compact",
            setup: |m| {
                m.tabs.weapons.bench.draft = Build::stock(0x298d4e30);
                m.page = global_of_local(PARTS);
                m.row = 3;
            },
        },
        Shot {
            name: "workbench-picker",
            setup: |m| {
                m.page = global_of_local(PICK);
                m.row = 3;
            },
        },
        Shot {
            name: "workbench-fallback",
            setup: |m| {
                m.tabs.weapons.bench.draft = Build::stock(0x7F0243FE);
                m.page = global_of_local(WORK);
                m.row = 0;
            },
        },
        Shot {
            name: "workbench-rifle",
            setup: |m| {
                m.tabs.weapons.bench.draft = sample(0x298d4e30);
                m.page = global_of_local(PARTS);
                m.row = 2;
            },
        },
        Shot {
            name: "workbench-pistol",
            setup: |m| {
                m.tabs.weapons.bench.draft = sample(0x63701876);
                m.page = global_of_local(PARTS);
                m.row = 0;
            },
        },
        Shot {
            name: "workbench",
            setup: |m| {
                m.tabs.weapons.bench.draft = sample(0x298d4e30);
                m.page = global_of_local(WORK);
                m.row = 0;
            },
        },
        Shot {
            name: "workbench-pd90",
            setup: |m| {
                m.tabs.weapons.bench.draft = sample(0x78F78BAD);
                m.page = global_of_local(PARTS);
                m.row = 5;
            },
        },
        Shot {
            name: "workbench-moreland",
            setup: |m| {
                m.tabs.weapons.bench.draft = Build::stock(0xF238661C);
                m.page = global_of_local(PARTS);
                m.row = 4;
            },
        },
        Shot {
            name: "workbench-melee",
            setup: |m| {
                m.tabs.weapons.bench.draft = Build::stock(0xA856495A);
                m.page = global_of_local(PARTS);
                m.row = 0;
            },
        },
        Shot {
            name: "workbench-glr40",
            setup: |m| {
                m.tabs.weapons.bench.draft = Build::stock(0x7115D13A);
                m.page = global_of_local(PARTS);
                m.row = 0;
            },
        },
        Shot {
            name: "workbench-compact-de",
            setup: |m| {
                m.language = crate::i18n::Language::De;
                m.tabs.weapons.bench.draft = Build::stock(0x298d4e30);
                m.page = global_of_local(PARTS);
                m.row = 3;
            },
        },
        Shot {
            name: "weapon-presets-ps",
            setup: |m| {
                let mut l = Store::default();
                l.add("Night shift", sample(0x298d4e30));
                l.add("Service", sample(0x63701876));
                l.add("Range day", Build::stock(0x5dd5e66d));
                m.tabs.weapons.bench.library = Arc::new(l);
                m.using_pad = true;
                m.button_icons = crate::i18n::ButtonIcons::PlayStation;
                m.page = global_of_local(SAVED);
                m.row = 0;
            },
        },
        Shot {
            name: "workbench-en",
            setup: |m| {
                m.language = crate::i18n::Language::En;
                m.tabs.weapons.bench.draft = sample(0x298d4e30);
                m.page = global_of_local(PARTS);
                m.row = 0;
            },
        },
        Shot {
            name: "workbench-fhd-de",
            setup: |m| {
                m.language = crate::i18n::Language::De;
                m.tabs.weapons.bench.draft = sample(0x298d4e30);
                m.page = global_of_local(PARTS);
                m.row = 0;
            },
        },
        Shot {
            name: "workbench-fhd-en",
            setup: |m| {
                m.language = crate::i18n::Language::En;
                m.tabs.weapons.bench.draft = sample(0x298d4e30);
                m.page = global_of_local(PARTS);
                m.row = 2;
            },
        },
        Shot {
            name: "workbench-uw-de",
            setup: |m| {
                m.language = crate::i18n::Language::De;
                m.tabs.weapons.bench.draft = sample(0x298d4e30);
                m.page = global_of_local(PARTS);
                m.row = 0;
            },
        },
        Shot {
            name: "workbench-uw-en",
            setup: |m| {
                m.language = crate::i18n::Language::En;
                m.tabs.weapons.bench.draft = sample(0x298d4e30);
                m.page = global_of_local(PARTS);
                m.row = 2;
            },
        },
        Shot {
            name: "workbench-ps-de",
            setup: |m| {
                m.language = crate::i18n::Language::De;
                m.button_icons = crate::i18n::ButtonIcons::PlayStation;
                m.tabs.weapons.bench.draft = sample(0x298d4e30);
                m.page = global_of_local(PARTS);
                m.row = 0;
            },
        },
        Shot {
            name: "workbench-armory-de",
            setup: |m| {
                m.language = crate::i18n::Language::De;
                m.page = global_of_local(PICK);
                m.row = 3;
            },
        },
        Shot {
            name: "workbench-models-de",
            setup: |m| {
                m.language = crate::i18n::Language::De;
                let i = CATEGORIES.iter().position(|c| c.name == "Rifles").unwrap_or(0);
                m.tabs.weapons.bench.category = i;
                m.page = global_of_local(MODELS);
                m.row = data::weapons_in(data::Category::Rifles)
                    .iter()
                    .position(|&wi| WEAPONS[wi].hash == 0x298D4E30)
                    .unwrap_or(0);
            },
        },
        Shot {
            name: "workbench-models-en",
            setup: |m| {
                m.language = crate::i18n::Language::En;
                let i = CATEGORIES.iter().position(|c| c.name == "Rifles").unwrap_or(0);
                m.tabs.weapons.bench.category = i;
                m.page = global_of_local(MODELS);
                m.row = data::weapons_in(data::Category::Rifles)
                    .iter()
                    .position(|&wi| WEAPONS[wi].hash == 0x298D4E30)
                    .unwrap_or(0);
            },
        },
        Shot {
            name: "workbench-models-fallback-de",
            setup: |m| {
                m.language = crate::i18n::Language::De;
                let i = CATEGORIES.iter().position(|c| c.name == "Handguns").unwrap_or(0);
                m.tabs.weapons.bench.category = i;
                m.page = global_of_local(MODELS);
                m.row = data::weapons_in(data::Category::Handguns)
                    .iter()
                    .position(|&wi| WEAPONS[wi].hash == 0x7F0243FE)
                    .unwrap_or(0);
            },
        },
        Shot {
            name: "workbench-models-melee-de",
            setup: |m| {
                m.language = crate::i18n::Language::De;
                let i = CATEGORIES.iter().position(|c| c.name == "Melee").unwrap_or(0);
                m.tabs.weapons.bench.category = i;
                m.page = global_of_local(MODELS);
                m.row = data::weapons_in(data::Category::Melee).len() / 2;
            },
        },
        Shot {
            name: "workbench-armory-en",
            setup: |m| {
                m.language = crate::i18n::Language::En;
                m.page = global_of_local(PICK);
                m.row = 3;
            },
        },
        Shot {
            name: "workbench-compact-armory-de",
            setup: |m| {
                m.language = crate::i18n::Language::De;
                m.page = global_of_local(PICK);
                m.row = 3;
            },
        },
        Shot {
            name: "workbench-compact-models-de",
            setup: |m| {
                m.language = crate::i18n::Language::De;
                let i = CATEGORIES.iter().position(|c| c.name == "Rifles").unwrap_or(0);
                m.tabs.weapons.bench.category = i;
                m.page = global_of_local(MODELS);
                m.row = data::weapons_in(data::Category::Rifles)
                    .iter()
                    .position(|&wi| WEAPONS[wi].hash == 0x298D4E30)
                    .unwrap_or(0);
            },
        },
        Shot {
            name: "workbench-fhd-armory-de",
            setup: |m| {
                m.language = crate::i18n::Language::De;
                m.page = global_of_local(PICK);
                m.row = 3;
            },
        },
        Shot {
            name: "workbench-fhd-models-de",
            setup: |m| {
                m.language = crate::i18n::Language::De;
                let i = CATEGORIES.iter().position(|c| c.name == "Rifles").unwrap_or(0);
                m.tabs.weapons.bench.category = i;
                m.page = global_of_local(MODELS);
                m.row = data::weapons_in(data::Category::Rifles)
                    .iter()
                    .position(|&wi| WEAPONS[wi].hash == 0x298D4E30)
                    .unwrap_or(0);
            },
        },
        Shot {
            name: "workbench-uw-armory-de",
            setup: |m| {
                m.language = crate::i18n::Language::De;
                m.page = global_of_local(PICK);
                m.row = 3;
            },
        },
        Shot {
            name: "workbench-uw-models-de",
            setup: |m| {
                m.language = crate::i18n::Language::De;
                let i = CATEGORIES.iter().position(|c| c.name == "Rifles").unwrap_or(0);
                m.tabs.weapons.bench.category = i;
                m.page = global_of_local(MODELS);
                m.row = data::weapons_in(data::Category::Rifles)
                    .iter()
                    .position(|&wi| WEAPONS[wi].hash == 0x298D4E30)
                    .unwrap_or(0);
            },
        },
        Shot {
            name: "workbench-finish-de",
            setup: |m| {
                m.language = crate::i18n::Language::De;
                let b = sample(0x298d4e30);
                m.tabs.weapons.bench.draft = b;
                m.tabs.weapons.bench.design = true;
                m.page = global_of_local(WORK);
                m.row = b.finish.unwrap_or(0);
                m.top = 0;
            },
        },
        Shot {
            name: "workbench-modify-de",
            setup: |m| {
                m.language = crate::i18n::Language::De;
                m.tabs.weapons.bench.draft = sample(0x298d4e30);
                m.page = global_of_local(WORK);
                m.row = 0;
            },
        },
        Shot {
            name: "workbench-paletten-de",
            setup: |m| {
                m.language = crate::i18n::Language::De;
                let b = sample(0x298d4e30);
                m.tabs.weapons.bench.draft = b;
                m.tabs.weapons.bench.design = true;
                m.page = global_of_local(WORK);
                m.row = b.finish.unwrap_or(0);
                m.top = 0;
            },
        },
        Shot {
            name: "workbench-paletten-en",
            setup: |m| {
                m.language = crate::i18n::Language::En;
                let b = sample(0x298d4e30);
                m.tabs.weapons.bench.draft = b;
                m.tabs.weapons.bench.design = true;
                m.page = global_of_local(WORK);
                m.row = b.finish.unwrap_or(0);
                m.top = 0;
            },
        },
        Shot {
            name: "workbench-parts-design-de",
            setup: |m| {
                m.language = crate::i18n::Language::De;
                let b = sample(0x298d4e30);
                m.tabs.weapons.bench.draft = b;
                m.tabs.weapons.bench.design = true;
                m.page = global_of_local(PARTS);
                m.row = b.finish.unwrap_or(0);
                m.top = 0;
            },
        },
        Shot {
            name: "workbench-presets-de",
            setup: |m| {
                m.language = crate::i18n::Language::De;
                let mut l = Store::default();
                l.add("Night shift", sample(0x298d4e30));
                l.add("Service", sample(0x63701876));
                l.add("Range day", Build::stock(0x5dd5e66d));
                m.tabs.weapons.bench.library = Arc::new(l);
                m.page = global_of_local(SAVED);
                m.row = 1;
            },
        },
        Shot {
            name: "weapon-presets",
            setup: |m| {
                let mut l = Store::default();
                l.add("Night shift", sample(0x298d4e30));
                l.add("Service", sample(0x63701876));
                l.add("Range day", Build::stock(0x5dd5e66d));
                m.tabs.weapons.bench.library = Arc::new(l);
                m.page = global_of_local(SAVED);
                m.row = 0;
            },
        },
    ]
}

// Static game facts only. Keep the original View bit positions intact so
// persistence, game readback and the held-weapon pages keep their semantics.
struct EditableSlot {
    row: AttachmentRow,
    options: Vec<u32>,
}

fn editable(hash: u32) -> &'static [EditableSlot] {
    use std::sync::OnceLock;
    static SLOTS: [OnceLock<Vec<EditableSlot>>; WEAPONS.len()] =
        [const { OnceLock::new() }; WEAPONS.len()];
    let Some(index) = model(hash) else { return &[] };
    SLOTS[index].get_or_init(|| {
        let factory = Build::stock(hash);
        let mut slots: Vec<EditableSlot> = Vec::new();
        for part in data::best_attachments(index) {
            let group = data::group_of(part);
            let stock = data::stock_part(hash, part.slot);
            if part.hash == stock {
                continue;
            }
            // A factory component alone is not a choice. Validate each
            // alternative with the same prerequisite planner used on apply.
            let mut probe = factory;
            if !probe.change(Attach::Ensure(part.hash))
                || probe.view.fitted(group, part.slot) != part.hash
            {
                continue;
            }
            let i = slots
                .iter()
                .position(|s| s.row.group == group && s.row.slot == part.slot)
                .unwrap_or_else(|| {
                    slots.push(EditableSlot {
                        row: AttachmentRow {
                            group,
                            slot: part.slot,
                            number: 0,
                        },
                        options: vec![factory.view.fitted(group, part.slot)],
                    });
                    slots.len() - 1
                });
            slots[i].options.push(part.hash);
        }
        slots.sort_by_key(|s| s.row.group);
        for group in slots.chunk_by_mut(|a, b| a.row.group == b.row.group) {
            if group.len() > 1 {
                for (i, s) in group.iter_mut().enumerate() {
                    s.row.number = i + 1;
                }
            }
        }
        slots
    })
}

impl EditableSlot {
    fn cycle(&self, draft: &mut Build, right: bool) {
        let AttachmentRow { group, slot, .. } = self.row;
        let from = draft.view.fitted(group, slot);
        let n = self.options.len();
        let pos = self.options.iter().position(|&h| h == from).unwrap_or(0);
        // Re-evaluate the selected part against the current draft. Dependencies
        // can differ from the stock baseline used to build the catalog.
        for offset in 1..=n {
            let to = self.options[(pos + if right { offset } else { n - offset }) % n];
            if from == to {
                continue;
            }
            let mut next = *draft;
            if next.change(Attach::Cycle {
                group,
                slot,
                from,
                to,
                right,
            }) && next.view.fitted(group, slot) == to
            {
                *draft = next;
                break;
            }
        }
    }

    fn state(&self, view: View, focused: bool) -> preview::SlotState {
        let AttachmentRow { group, slot, .. } = self.row;
        let part_hash = view.fitted(group, slot);
        let stock = data::stock_part(view.hash, slot);
        let value = if part_hash != 0 {
            attachments::part_name(part_hash)
        } else if stock != 0 && group != 0 && !(group == 1 && view.fitted(0, slot) != 0) {
            "Stock"
        } else {
            "None"
        };
        preview::SlotState {
            group,
            slot,
            part_hash,
            focused,
            value: value.into(),
            label: if group == 7 {
                "Buttstock".into()
            } else {
                self.row.label()
            },
            is_custom: part_hash != 0 && part_hash != stock,
        }
    }
}

fn dealer_stat_base(hash: u32, category: data::Category) -> [f32; 4] {
    // Display values for the four dealer stat bars (Damage, Accuracy, Handling,
    // Range) on the 0-10 scale. Duke 556 matches the supplied reference screen;
    // other weapons start from their real category profile plus a stable hash
    // jitter. These are presentation estimates, not game-balance outputs.
    if hash == 0x298D4E30 {
        return [5.0, 6.7, 5.2, 6.1];
    }
    let base = match category {
        data::Category::Handguns => [4.2, 5.8, 6.6, 3.7],
        data::Category::Smgs => [4.4, 5.4, 6.1, 4.0],
        data::Category::Rifles => [4.8, 6.5, 5.0, 5.9],
        data::Category::Shotguns => [6.9, 4.6, 4.4, 3.4],
        data::Category::Marksman => [6.2, 7.2, 4.3, 6.7],
        data::Category::Heavy => [7.3, 4.4, 3.7, 5.4],
        data::Category::Throwables => [6.5, 4.0, 5.5, 2.8],
        data::Category::Melee => [3.2, 4.8, 6.8, 1.5],
    };
    let b = hash.to_le_bytes();
    let mut out = [0f32; 4];
    for i in 0..4 {
        let j = ((b[i] as i32).rem_euclid(7) - 3) as f32 * 0.08;
        out[i] = (base[i] + j).clamp(0.5, 9.9);
    }
    out
}

pub fn preview(m: &Menu, page: usize) -> Option<BuildPreview> {
    use crate::core::tab::{BuildStage, Mount, StageMeter, StageStat};
    use crate::weapons::thumbs;
    let b = current(m, page)?;
    let design = design_mode(m);
    let w = &WEAPONS[model(b.view.hash)?];
    let art = thumbs::prepare_art(w.hash);
    let category = CATEGORIES.iter().find(|c| c.id == w.category)?.name;
    let finish_supported = finish_meta::supported(w.hash);
    let selected_finish = b.finish.unwrap_or(0).min(FINISH_NAMES.len() - 1);
    let slots: Vec<_> = editable(w.hash)
        .iter()
        .enumerate()
        .map(|(i, slot)| slot.state(b.view, !design && page == PARTS && i == m.row))
        .collect();
    let count = slots.iter().filter(|s| s.is_custom).count();
    let (caption, value) = if design {
        (
            "Finish".into(),
            if finish_supported {
                FINISH_NAMES[selected_finish].into()
            } else {
                "Not Available".into()
            },
        )
    } else if let Some(s) = slots.iter().find(|s| s.focused) {
        (s.label.clone(), s.value.clone())
    } else if page == SAVED {
        (w.name.into(), state(m).library.0.get(m.row)?.name.clone())
    } else if matches!(page, DETAIL | DELETE) {
        (
            selected(m)?.name.clone(),
            if page == DELETE { "Delete?" } else { "Manage" }.into(),
        )
    } else if page == WORK {
        (w.name.into(), view(m, page, m.row).label)
    } else if page == PARTS && slots.is_empty() {
        ("Attachments".into(), "No attachments".into())
    } else if let Some(i) = b.finish {
        ("Finish".into(), FINISH_NAMES[i].into())
    } else {
        (
            category.into(),
            if slots.is_empty() {
                "No attachments"
            } else {
                "Current"
            }
            .into(),
        )
    };
    let mut mounts: Vec<_> = slots
        .iter()
        .enumerate()
        .filter_map(|(row, s)| {
            let key = mounts::key(s.group, s.slot);
            let &(_, x, y) = mounts::points(w.hash).iter().find(|&&(k, _, _)| k == key)?;
            Some(Mount {
                row,
                x,
                y,
                top: mounts::upper(key),
                icon: thumbs::prepare_attach_icon(s.part_hash, preview::icon_fallback_key(s.group)),
                label: s.label.clone(),
                active: s.is_custom,
                focus: s.focused,
            })
        })
        .collect();
    mounts.sort_by_key(|s| s.x);
    let mut stats = Vec::new();
    let info = crate::weapons::stats::info(w.hash);
    stats.push(StageStat {
        label: "Type".into(), value: category.into(), meter: None,
    });
    if let Some(brand) = info.map(|i| i.brand).filter(|s| !s.is_empty()) {
        stats.push(StageStat {
            label: "Brand".into(), value: brand.into(), meter: None,
        });
    }
    if finish_supported {
        stats.push(StageStat {
            label: "Finish".into(),
            value: if design {
                FINISH_NAMES[selected_finish].into()
            } else {
                b.finish.map_or("Current", |i| FINISH_NAMES[i]).into()
            },
            meter: None,
        });
    }
    // Use real build values. The tick on the capacity scale marks factory size.
    if let Some(cap) = crate::weapons::stats::magazine_size(w.hash, b.view) {
        let stock = info.and_then(|i| i.base_magazine);
        let maximum = editable(w.hash).iter().flat_map(|slot| slot.options.iter())
            .filter_map(|&part| crate::weapons::stats::component_magazine(part))
            .chain(stock).fold(cap.max(1), u16::max);
        stats.push(StageStat {
            label: "Magazine Size".into(),
            value: cap.to_string(),
            meter: Some(StageMeter {
                current: cap as usize, maximum: maximum as usize, stock: stock.map(usize::from),
            }),
        });
    }
    if !slots.is_empty() {
        stats.push(StageStat {
            label: "Mods".into(),
            value: format!("{} / {}", count, slots.len()),
            meter: Some(StageMeter { current: count, maximum: slots.len(), stock: None }),
        });
    }
    let base_stats = dealer_stat_base(w.hash, w.category);
    for (label, v) in ["Damage", "Accuracy", "Handling", "Range"].into_iter().zip(base_stats) {
        let rounded = (v * 10.).round() / 10.;
        stats.push(StageStat {
            label: label.into(),
            value: format!("{rounded:.1}"),
            meter: Some(StageMeter {
                current: (rounded * 100.).round().max(0.) as usize,
                maximum: 1000,
                stock: None,
            }),
        });
    }
    let mut mods: Vec<_> = mounts
        .iter()
        .map(|m| crate::core::tab::StageMod {
            icon: m.icon,
            label: m.label.clone(),
            active: m.active,
        })
        .collect();
    mods.sort_by_key(|m| !m.active);
    mods.truncate(8);
    // Design mode is the finish picker: keep attachment mods in the info panel,
    // but never expose attachment mount markers/callouts on the Design stage/list.
    if design {
        mounts.clear();
    }
    Some(BuildPreview {
        image_key: art.map(|a| a.0),
        model_name: w.key,
        title: w.name,
        subtitle: category.into(),
        stage: Some(BuildStage {
            editing_parts: page == PARTS && !design,
            custom_finish: b.finish.is_some_and(|index| index != 0),
            square: art.map_or(w.category == data::Category::Handguns, |a| a.1),
            mounts,
            count,
            caption,
            value,
            stats,
            mods,
        }),
        badges: vec![],
        slots: vec![],
        overflow: None,
    })
}

pub fn message(m: &Menu) -> Option<&'static str> {
    let s = state(m);
    if s.read_error {
        Some("Preset failed — see ModMenu.log")
    } else if s.pending.is_some() {
        Some("Applying build…")
    } else {
        s.message
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Language;

    fn select(m: &mut Menu, label: &str) {
        m.row = (0..m.count())
            .find(|&r| m.row_view(r).label == label)
            .unwrap_or_else(|| panic!("missing {label} on {}", m.page_name()));
        m.clamp_cursor();
        m.press(ENTER);
    }

    #[test]
    fn picker_cycle_save_manage_update_confirm_delete() {
        let mut m = Menu::fake();
        m.page = WEAPONS_PAGE;
        assert_eq!(m.fav_target_at(0), Some(Fav::Page(global_of_local(PICK))));
        assert_eq!(m.fav_target_at(1), Some(Fav::Page(LOADOUT_PAGE)));
        assert_eq!(m.fav_target_at(2), Some(Fav::Page(global_of_local(SAVED))));
        assert_eq!(m.fav_target_at(3), Some(Fav::Page(ARMORY_PAGE)));
        select(&mut m, "Modify & Store");
        select(&mut m, "Rifles");
        select(&mut m, "Duke 556");
        let before = state(&m).draft;
        select(&mut m, "Attachments");
        m.press(RIGHT);
        let modified = state(&m).draft;
        assert_ne!(modified, before);
        assert!(!modified.parts().is_empty());
        assert!(
            editable(modified.view.hash)
                .iter()
                .any(|s| s.row.group == 1 && s.state(modified.view, false).value == "None")
        );
        let stage = preview(&m, PARTS).unwrap().stage.unwrap();
        assert_eq!(stage.mounts.len(), m.count());
        assert_eq!(stage.mounts.iter().filter(|s| s.focus).count(), 1);
        assert!(stage.mounts.iter().any(|s| s.active && s.focus));
        m.press(LEFT);
        assert_eq!(state(&m).draft, before);
        m.press(ENTER);
        m.press(BACK);
        // Design is a real finish-picker tab; it no longer lives as a Components row.
        assert!((0..m.count()).all(|r| m.row_view(r).label != "Finish"));
        m.press(crate::keys::BIND);
        assert!(design_mode(&m));
        assert_eq!(m.count(), FINISH_NAMES.len());
        let finish_row = state(&m).draft.finish.unwrap_or(0);
        m.row = finish_row;
        m.press(RIGHT);
        let draft = state(&m).draft;
        assert_eq!(draft.finish, Some((finish_row + 1) % FINISH_NAMES.len()));
        assert_eq!(draft.parts(), modified.parts());
        m.press(crate::keys::FAV);
        assert!(!design_mode(&m));
        m.using_pad = true;
        select(&mut m, "Save Preset…");
        assert!(m.typing());
        use crate::sound::{Cue, decide_cue};
        let cue_before = m.clone();
        assert!(m.type_key(ESC));
        assert!(!m.typing());
        assert_eq!(decide_cue(ESC, 113, &cue_before, &m, false), Some(Cue::Back));
        assert!(state(&m).library.0.is_empty());
        select(&mut m, "Save Preset…");
        let cue_before = m.clone();
        assert!(m.type_key(ENTER));
        assert_eq!(decide_cue(ENTER, 113, &cue_before, &m, false), Some(Cue::Confirm));
        assert_eq!(state(&m).library.0[0].build, draft);
        select(&mut m, "Reset Draft");
        assert_eq!(state(&m).draft, before);
        select(&mut m, "Weapon Presets");
        assert_eq!(m.count(), 1);
        m.press(ENTER);
        assert_eq!(message(&m), Some("Build applied"));
        m.press(RIGHT);
        select(&mut m, "Rename");
        while !state(&m).input.as_ref().unwrap().is_empty() {
            m.type_key(BACK);
        }
        for c in b"MK 2" {
            assert!(m.type_key(*c as u32));
        }
        m.type_key(ENTER);
        assert_eq!(selected(&m).unwrap().name, "mk 2");
        select(&mut m, "Modify & Store");
        assert_eq!(state(&m).draft, draft);
        select(&mut m, "Reset Draft");
        select(&mut m, "Update Preset");
        assert_eq!(selected(&m).unwrap().build, before);
        m.press(BACK);
        select(&mut m, "Delete");
        select(&mut m, "Cancel");
        assert!(selected(&m).is_some());
        select(&mut m, "Delete");
        select(&mut m, "Delete?");
        assert_eq!(m.page, global_of_local(SAVED));
        assert!(matches!(m.row_view(0).widget, Widget::EmptyHint));
    }

    #[test]
    fn every_page_token_and_row_is_bounded() {
        let mut m = Menu::fake();
        for local in PICK..=DELETE {
            m.page = global_of_local(local);
            let token = page_token(m.page).unwrap();
            assert!(token.starts_with("Weapons."));
            assert_eq!(decode_page_token(token), Some(m.page));
            assert_eq!(TAB.encode_page(local), Some(token));
            assert_eq!(m.entries().len(), m.count());
            for row in 0..m.count() {
                let id = m.index(row);
                assert!(TAB.owns_row(id));
                assert_eq!(decode(id), Some((local, row)));
                assert!(m.fav_target_at(row).is_none());
            }
        }
    }
    #[test]
    fn held_readback_and_no_parts_fallback() {
        let mut m = Menu::fake();
        m.page = WEAPONS_PAGE;
        select(&mut m, "Modify & Store");
        select(&mut m, "Weapon in Hand");
        let held_build = state(&m).draft;
        m.tabs.weapons.finish = Some(3);
        select(&mut m, "Read Equipped Weapon");
        assert_eq!(state(&m).draft.view, held_build.view);
        assert_eq!(state(&m).draft.finish, Some(3));
        for hash in [0xA856495A, 0xC24E18BF, 0x7F0243FE] {
            start(&mut m, model(hash).unwrap());
            assert!(state(&m).draft.parts().is_empty());
            if hash == 0x7F0243FE {
                assert!(preview(&m, WORK).unwrap().image_key.is_none());
            }
            select(&mut m, "Save Preset…");
            m.type_key(ENTER);
            assert_eq!(state(&m).library.0.last().unwrap().build.view.hash, hash);
            select(&mut m, "Give & Apply");
            assert_eq!(message(&m), Some("Build applied"));
        }
    }

    #[test]
    fn switching_tabs_keeps_draft_and_returns_to_original_entry() {
        let mut m = Menu::fake();
        m.page = WEAPONS_PAGE;
        start(&mut m, model(0x298d4e30).unwrap());
        select(&mut m, "Attachments");
        m.press(RIGHT);
        let draft = state(&m).draft;
        let page = m.page;
        assert_eq!(page, global_of_local(PARTS));
        // K/F and LB/RB toggle Components <-> Design without leaving Modify.
        m.press(crate::keys::BIND);
        assert_eq!(m.page, page);
        assert!(design_mode(&m));
        assert_eq!(m.count(), FINISH_NAMES.len());
        assert_eq!(state(&m).draft, draft);
        m.press(crate::keys::FAV);
        assert_eq!(m.page, page);
        assert!(!design_mode(&m));
        assert_eq!(state(&m).draft, draft);
        assert_eq!(m.count(), editable(draft.view.hash).len().max(1));
        // Back still walks the preserved stack out of the workbench.
        m.press(BACK);
        assert_eq!(m.page, global_of_local(WORK));
        m.press(BACK);
        assert_eq!(m.page, WEAPONS_PAGE);
    }

    #[test]
    fn design_tab_is_a_real_finish_picker_on_work_and_parts() {
        use crate::keys::{BIND, DOWN, FAV, LEFT, RIGHT, TAB_NEXT, TAB_PREV, UP};
        // Both Modify pages share the real Design content view.
        for (local, memo_row) in [(WORK, 2usize), (PARTS, 2usize)] {
            let mut m = Menu::fake();
            m.page = WEAPONS_PAGE;
            start(&mut m, model(0x298D4E30).unwrap());
            if local == PARTS {
                select(&mut m, "Attachments");
            }
            assert_eq!(m.page, global_of_local(local));
            m.tabs.weapons.bench.draft.finish = Some(3); // Gold
            m.row = memo_row.min(m.count() - 1);
            m.top = 0;
            let components_row = m.row;
            let components_labels: Vec<String> = (0..m.count())
                .map(|r| m.row_view(r).label.clone())
                .collect();
            assert_eq!(design_mode(&m), false);
            assert!(components_labels.iter().all(|l| l != "Finish"));
            if local == WORK {
                assert!(components_labels.iter().any(|l| l == "Attachments"));
                assert!(components_labels.iter().any(|l| l == "Give & Apply"));
                assert!(components_labels.iter().any(|l| l == "Save Preset…"));
                assert!(components_labels.iter().any(|l| l == "Weapon Presets"));
            }
            let parts_before = state(&m).draft.parts().to_vec();

            // LB/RB or F/K enter Design in place and focus the selected finish.
            for key in [TAB_NEXT, BIND] {
                m.tabs.weapons.bench.draft.finish = Some(3);
                m.row = components_row;
                m.press(key);
                assert_eq!(m.page, global_of_local(local));
                assert!(design_mode(&m));
                assert_eq!(m.count(), FINISH_NAMES.len());
                assert_eq!(m.entries().len(), FINISH_NAMES.len());
                assert_eq!(m.row, 3);
                assert_eq!(m.row_view(m.row).label, "Gold");
                assert!(matches!(m.row_view(m.row).widget, Widget::Choice { .. }));
                let labels: Vec<String> = (0..m.count())
                    .map(|r| m.row_view(r).label.clone())
                    .collect();
                let expected: Vec<String> =
                    FINISH_NAMES.iter().map(|name| name.to_string()).collect();
                assert_eq!(labels, expected);
                for r in 0..m.count() {
                    assert!(!labels[r].contains("Attachments"));
                    assert!(!labels[r].contains("Suppressor"));
                }
                // Attachment interaction is unreachable: Right cycles finishes, not slots.
                m.press(RIGHT);
                assert_eq!(state(&m).draft.finish, Some(4));
                assert_eq!(m.row, 4);
                assert_eq!(m.row_view(m.row).label, "Bronze");
                assert_eq!(state(&m).draft.parts(), parts_before);
                m.press(LEFT);
                assert_eq!(state(&m).draft.finish, Some(3));
                assert_eq!(m.row, 3);
                assert_eq!(state(&m).draft.parts(), parts_before);

                // Up/Down walk all 8 finishes live with safe wrap.
                m.press(UP);
                assert_eq!((m.row, state(&m).draft.finish), (2, Some(2)));
                m.press(DOWN);
                assert_eq!((m.row, state(&m).draft.finish), (3, Some(3)));
                m.row = 0;
                m.press(UP);
                assert_eq!((m.row, state(&m).draft.finish), (7, Some(7)));
                m.press(DOWN);
                assert_eq!((m.row, state(&m).draft.finish), (0, Some(0)));
                m.press(ENTER);
                assert_eq!(state(&m).draft.finish, Some(0));
                assert_eq!(state(&m).draft.parts(), parts_before);

                // Leaving Design restores the remembered Components row in place.
                m.press(if key == TAB_NEXT { TAB_PREV } else { FAV });
                assert_eq!(m.page, global_of_local(local));
                assert!(!design_mode(&m));
                assert_eq!(m.row, components_row);
                assert_eq!(m.row_view(m.row).label, components_labels[components_row]);
                let restored: Vec<String> = (0..m.count())
                    .map(|r| m.row_view(r).label.clone())
                    .collect();
                assert_eq!(restored, components_labels);
                assert_eq!(state(&m).draft.parts(), parts_before);
            }

            // Design rows are not reachable from Components, and Components rows are not
            // reachable from Design.
            let components_has_finish = (0..m.count())
                .any(|r| FINISH_NAMES.contains(&m.row_view(r).label.as_str()));
            assert!(!components_has_finish, "Components leaked finish rows on {local}");
            m.press(TAB_NEXT);
            let design_has_slot = (0..m.count()).any(|r| {
                let label = m.row_view(r).label;
                label == "Attachments" || label == "Suppressor" || label == "Muzzle" || label == "Optic"
            });
            assert!(!design_has_slot, "Design leaked Components rows on {local}");
        }
    }

    #[test]
    fn design_tab_is_safe_for_weapons_without_finishes() {
        use crate::keys::{DOWN, LEFT, RIGHT, TAB_NEXT, TAB_PREV, UP};
        let unsupported = WEAPONS
            .iter()
            .find(|w| !finish_meta::supported(w.hash) && !editable(w.hash).is_empty())
            .or_else(|| WEAPONS.iter().find(|w| !finish_meta::supported(w.hash)))
            .expect("unsupported finish weapon");
        let mut m = Menu::fake();
        m.page = WEAPONS_PAGE;
        let index = model(unsupported.hash).unwrap();
        start(&mut m, index);
        let draft_before = state(&m).draft;
        let components_count = m.count();
        let components_row = m.row;
        m.press(TAB_NEXT);
        assert!(design_mode(&m));
        assert_eq!(m.page, global_of_local(WORK));
        assert_eq!(m.count(), 1);
        let view = m.row_view(0);
        assert!(matches!(view.widget, Widget::EmptyHint));
        assert!(!view.available);
        assert_ne!(view.label, "No attachments");
        assert_ne!(view.label, "Attachments");
        for key in [UP, DOWN, LEFT, RIGHT, ENTER] {
            m.press(key);
            assert_eq!(m.count(), 1);
            assert_eq!(state(&m).draft, draft_before);
            assert!(matches!(m.row_view(0).widget, Widget::EmptyHint));
        }
        m.press(TAB_PREV);
        assert!(!design_mode(&m));
        assert_eq!(m.count(), components_count);
        assert_eq!(m.row, components_row.min(components_count.saturating_sub(1)));
    }

    #[test]
    fn full_client_stage_keeps_controls_clear() {
        use crate::core::ui::workbench;
        let mut m = Menu::fake();
        start(&mut m, model(0x298d4e30).unwrap());
        select(&mut m, "Attachments");
        for (w, h) in [
            (1280., 720.),
            (1280., 960.),
            (1920., 1080.),
            (3440., 1440.),
            (3840., 2160.),
        ] {
            let s = workbench::scale(w, h);
            let layers = workbench::scene(&m, "F2", w / s, h / s);
            for layer in &layers {
                assert!(
                    layer.x >= 0.
                        && layer.y >= 0.
                        && layer.x + layer.w <= w / s + 0.1
                        && layer.y + layer.h <= h / s + 0.1
                );
            }
            assert!(layers[3].x + layers[3].w < layers[2].x);
            assert!(layers[2].w > layers[3].w * 1.6);
        }
    }

    #[test]
    fn weapon_stats_use_real_metadata_values() {
        let duke = 0x298D_4E30u32;
        let info = crate::weapons::stats::info(duke).expect("Duke 556 metadata");
        assert_eq!(info.brand, "Duke");
        assert_eq!(info.base_magazine, Some(30));
        let stock = Build::stock(duke);
        assert_eq!(crate::weapons::stats::magazine_size(duke, stock.view), Some(30));
        let mut extended = stock;
        assert!(extended.change(Attach::Ensure(0xE353_389D)));
        assert_eq!(crate::weapons::stats::magazine_size(duke, extended.view), Some(40));
        // The right panel rows are generated from real metadata, not placeholders.
        let panel = preview(&{
            let mut m = Menu::fake();
            m.tabs.weapons.bench.draft = extended;
            m.page = global_of_local(PARTS);
            m
        }, PARTS)
        .unwrap();
        let stage = panel.stage.unwrap();
        assert!(stage.stats.iter().any(|r| r.label == "Brand" && r.value == "Duke"));
        assert!(stage.stats.iter().any(|r| r.label == "Magazine Size" && r.value == "40"));
        let meter = stage.stats.iter().find(|r| r.label == "Magazine Size").unwrap()
            .meter.as_ref().unwrap();
        assert_eq!((meter.current, meter.stock), (40, Some(30)));
        assert!(meter.maximum >= meter.current);
        assert!(stage.mods.iter().any(|m| m.active));
    }

    #[test]
    fn localized_dynamic_actions_and_results() {
        for lang in Language::ALL.into_iter().filter(|&l| l != Language::En) {
            for s in [
                "Modify & Store",
                "Weapon Presets",
                "Workbench",
                "Give & Apply",
                "Save Preset…",
                "Update Preset",
                "Read Equipped Weapon",
                "Update from Weapon in Hand",
                "Reset Draft",
                "Right to modify",
                "Right to manage",
                "Build applied",
                "Applying build…",
                "Build failed — see ModMenu.log",
                "Preset failed — see ModMenu.log",
                "Saved",
                "Cancel",
                "Foregrip",
                "Pistol Grip",
                "Buttstock",
                "No weapons confirmed",
                "Rotate",
                "Pan",
                "Zoom",
                "Reset",
                "Type",
                "Brand",
                "Magazine Size",
                "Mods",
            ] {
                assert!(crate::i18n::path_is_translated(lang, s), "{lang:?} {s}");
            }
        }
    }

    fn pad_step(
        tracker: &mut crate::pad::PadTracker,
        m: &mut Menu,
        buttons: u16,
        combo: crate::pad::PadCombo,
        now: u64,
    ) -> crate::pad::PadEvents {
        let ev = tracker.update(
            crate::input_block::XInputGamepad {
                buttons,
                ..Default::default()
            },
            combo,
            now,
        );
        for &k in &ev.keys {
            m.press(k);
        }
        ev
    }

    #[test]
    fn workbench_slots_follow_generated_compatibility_and_cycle_every_choice() {
        use std::collections::HashSet;
        for (index, weapon) in WEAPONS.iter().enumerate() {
            let slots = editable(weapon.hash);
            let compatible: std::collections::HashMap<u32, &data::Component> =
                data::best_attachments(index)
                    .into_iter()
                    .map(|c| (c.hash, c))
                    .collect();
            let expected_non_stock: HashSet<u32> = compatible
                .values()
                .filter(|c| data::stock_part(weapon.hash, c.slot) != c.hash)
                .map(|c| c.hash)
                .collect();
            let mut seen_slots = HashSet::new();
            let mut exposed_non_stock = HashSet::new();
            let factory = Build::stock(weapon.hash);
            for slot in slots {
                let (group, part_slot) = (slot.row.group, slot.row.slot);
                assert!(
                    seen_slots.insert((group, part_slot)),
                    "{} duplicate slot",
                    weapon.name
                );
                assert!(
                    slot.options.len() >= 2,
                    "{} {} has no alternative",
                    weapon.name,
                    slot.row.label()
                );
                assert_eq!(
                    slot.options[0],
                    factory.view.fitted(group, part_slot),
                    "{} {} must start at the factory part",
                    weapon.name,
                    slot.row.label()
                );
                let mut opts = HashSet::new();
                for &hash in &slot.options {
                    assert!(
                        opts.insert(hash),
                        "{} {} duplicate option 0x{hash:08X}",
                        weapon.name,
                        slot.row.label()
                    );
                    if hash == 0 {
                        continue;
                    }
                    let c = compatible.get(&hash).unwrap_or_else(|| {
                        panic!(
                            "{} {} exposes incompatible 0x{hash:08X}",
                            weapon.name,
                            slot.row.label()
                        )
                    });
                    assert_eq!(data::group_of(c), group, "{} {}", weapon.name, c.name);
                    assert_eq!(c.slot, part_slot, "{} {}", weapon.name, c.name);
                    if hash != data::stock_part(weapon.hash, c.slot) {
                        exposed_non_stock.insert(hash);
                    }
                }
                // Every listed option must be reachable by cycling from the
                // factory build through the real planner.
                let mut draft = factory;
                let mut visited = HashSet::new();
                visited.insert(draft.view.fitted(group, part_slot));
                for _ in 0..slot.options.len().saturating_mul(4) {
                    slot.cycle(&mut draft, true);
                    visited.insert(draft.view.fitted(group, part_slot));
                }
                let expected: HashSet<u32> = slot.options.iter().copied().collect();
                assert_eq!(
                    visited,
                    expected,
                    "{} {} did not visit every option",
                    weapon.name,
                    slot.row.label()
                );
            }
            assert_eq!(
                exposed_non_stock, expected_non_stock,
                "{} must expose exactly its non-stock compatible components",
                weapon.name
            );
            if matches!(
                weapon.category,
                data::Category::Handguns | data::Category::Melee | data::Category::Throwables
            ) {
                assert!(
                    !slots.iter().any(|s| s.row.slot == data::FOREGRIP),
                    "{} must not expose a foregrip",
                    weapon.name
                );
            }
        }
    }

    #[test]
    fn wortham_w10_lists_only_its_compatible_slots() {
        let hash = 0x241C85A2;
        let slots = editable(hash);
        let labels: Vec<_> = slots
            .iter()
            .map(|s| s.state(Build::stock(hash).view, false).label)
            .collect();
        assert_eq!(
            labels,
            [
                "Suppressor",
                "Optic",
                "Magazine",
                "Pistol Grip",
                "Light",
                "Barrel",
                "Buttstock"
            ]
        );
        assert!(!slots.iter().any(|s| s.row.slot == data::FOREGRIP));
        assert!(!slots.iter().any(|s| matches!(s.row.group, 9 | 10 | 11 | 12)));
        let mut m = Menu::fake();
        m.tabs.weapons.bench.draft = Build::stock(hash);
        m.page = global_of_local(PARTS);
        m.row = 3;
        let stage = preview(&m, PARTS).unwrap().stage.unwrap();
        assert_eq!(stage.mounts.len(), 7);
        assert_eq!(stage.count, 0);
        assert!(!stage.custom_finish);
        assert_eq!(stage.mounts.iter().filter(|s| s.focus).count(), 1);
        let focus = stage.mounts.iter().find(|s| s.focus).unwrap();
        assert_eq!(focus.label, "Pistol Grip");
        assert_eq!(stage.caption, "Pistol Grip");
        assert_eq!(stage.value, "Polymer Grip");
        assert!(stage.mounts.iter().all(|s| s.top
            == mounts::upper(mounts::key(
                slots[s.row].row.group,
                slots[s.row].row.slot
            ))));
    }

    #[test]
    fn melee_throwables_and_fallback_show_no_fake_attachment_rows() {
        let mut m = Menu::fake();
        for (hash, has_art) in [
            (0x82ACE2D4u32, true),  // Flash Grenade
            (0xC24E18BF, true),     // Frag Grenade
            (0x517AB3F0, true),     // Molotov
            (0x25EAE03C, true),     // Sticky Bomb
            (0xA856495A, true),     // Aluminum Bat
            (0x4969611C, true),     // Combat Knife
            (0x9C7767FE, true),     // Arras Bullhead (no editable slots)
            (0x7F0243FE, false),    // Standard Pistol fallback
            (0xA13BCF8E, false),    // Service Assault Rifle fallback
            (0xE33BF980, false),    // Field Shotgun fallback
            (0x5DDF8E20, false),    // Hauners H-AT II fallback
            (0x3BB4EDF6, false),    // Claw Hammer I fallback
        ] {
            assert!(editable(hash).is_empty(), "0x{hash:08X}");
            m.tabs.weapons.bench.draft = Build::stock(hash);
            m.page = global_of_local(PARTS);
            m.row = 0;
            let p = preview(&m, PARTS).unwrap();
            assert_eq!(p.image_key.is_some(), has_art, "0x{hash:08X}");
            let stage = p.stage.unwrap();
            assert!(stage.mounts.is_empty(), "0x{hash:08X}");
            assert_eq!(stage.count, 0, "0x{hash:08X}");
            assert_eq!(stage.value, "No attachments", "0x{hash:08X}");
            assert_eq!(m.count(), 1);
            assert!(matches!(m.row_view(0).widget, Widget::EmptyHint));
        }
    }

    #[test]
    fn workbench_mounts_cover_all_compatible_slots_and_land_on_art() {
        use crate::thumbs::{pak::PakIndex, wic};
        use std::collections::HashSet;
        let pak = PakIndex::open(
            &std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/weapon_art.pak"),
        )
        .unwrap();
        let mut checked = 0;
        for (index, weapon) in WEAPONS.iter().enumerate() {
            let slots = editable(weapon.hash);
            let points = mounts::points(weapon.hash);
            let slot_keys: HashSet<u32> = slots
                .iter()
                .map(|s| mounts::key(s.row.group, s.row.slot))
                .collect();
            let point_keys: HashSet<u32> = points.iter().map(|&(k, _, _)| k).collect();
            assert_eq!(point_keys.len(), points.len(), "{} duplicate anchor", weapon.name);
            assert_eq!(
                slot_keys, point_keys,
                "{} anchors must match its compatible editable slots",
                weapon.name
            );
            if slots.is_empty() {
                continue;
            }
            let blob = pak
                .read_blob(weapon.hash as u64)
                .unwrap()
                .unwrap_or_else(|| panic!("{} missing art", weapon.name));
            let img = wic::decode_pbgra(&blob).unwrap();
            assert!(
                matches!((img.width, img.height), (256, 256) | (512, 256)),
                "{} has unexpected art size {}x{}",
                weapon.name,
                img.width,
                img.height
            );
            for &(key, x, y) in points {
                assert!(
                    (x as u32) < img.width && (y as u32) < img.height,
                    "{} anchor 0x{key:08X} at ({x},{y}) outside {}x{}",
                    weapon.name,
                    img.width,
                    img.height
                );
                let alpha = img.pixels[((y as u32 * img.width + x as u32) * 4 + 3) as usize];
                assert!(
                    alpha >= 64,
                    "{} anchor 0x{key:08X} at ({x},{y}) is transparent (alpha={alpha})",
                    weapon.name
                );
            }
            let factory = Build::stock(weapon.hash);
            let mut m = Menu::fake();
            m.tabs.weapons.bench.draft = factory;
            m.page = global_of_local(PARTS);
            m.row = index % slots.len();
            let p = preview(&m, PARTS).unwrap();
            let stage = p.stage.unwrap();
            assert_eq!(stage.mounts.len(), slots.len(), "{}", weapon.name);
            assert_eq!(stage.mounts.len(), m.count(), "{}", weapon.name);
            assert_eq!(stage.mounts.iter().filter(|s| s.focus).count(), 1, "{}", weapon.name);
            for mount in &stage.mounts {
                let slot = &slots[mount.row];
                let key = mounts::key(slot.row.group, slot.row.slot);
                let &(_, x, y) = points.iter().find(|&&(k, _, _)| k == key).unwrap();
                assert_eq!((mount.x, mount.y), (x, y));
                assert_eq!(mount.top, mounts::upper(key));
                assert_eq!(mount.label, slot.state(factory.view, false).label);
                assert_eq!(mount.focus, mount.row == m.row);
            }
            checked += 1;
        }
        assert!(checked >= 50, "expected all art weapons with slots to be checked");
    }

    #[test]
    fn lb_rb_and_fk_switch_modify_design_tabs_only() {
        use crate::input_block::XInputGamepad;
        use crate::keys::{BIND, FAV, TAB_NEXT, TAB_PREV};
        use crate::pad::{BTN_B, BTN_DPAD_LEFT, BTN_LB, BTN_RB, BTN_X, BTN_Y, PadCombo, PadTracker};
        let mut m = Menu::fake();
        m.page = WEAPONS_PAGE;
        start(&mut m, model(0x298D4E30).unwrap());
        let draft = state(&m).draft;
        let work = global_of_local(WORK);
        assert_eq!(m.page, work);
        assert_eq!(bench_tab(m.page), 1);
        assert!(!design_mode(&m));
        let mut tracker = PadTracker::default();
        let combo = PadCombo::RbLeft;
        m.using_pad = true;
        // LB / RB switch Components <-> Design on the same Modify page.
        m.row = 2; // remembered Components row
        let remembered = m.row_view(m.row).label.clone();
        let ev = pad_step(&mut tracker, &mut m, BTN_LB, combo, 100);
        assert_eq!(ev.keys, vec![TAB_PREV]);
        assert_eq!(m.page, work);
        assert_eq!(bench_tab(m.page), 1);
        assert!(design_mode(&m));
        assert_eq!(m.count(), FINISH_NAMES.len());
        assert_eq!(m.row_view(m.row).label, "Standard");
        assert_eq!(state(&m).draft, draft);
        pad_step(&mut tracker, &mut m, 0, combo, 200);
        let ev = pad_step(&mut tracker, &mut m, BTN_RB, combo, 300);
        assert_eq!(ev.keys, vec![TAB_NEXT]);
        assert_eq!(m.page, work);
        assert!(!design_mode(&m));
        assert_eq!(m.row, 2);
        assert_eq!(m.row_view(m.row).label, remembered);
        assert_eq!(state(&m).draft, draft);
        pad_step(&mut tracker, &mut m, 0, combo, 400);
        // RB also enters Design from Components; LB returns to Components.
        pad_step(&mut tracker, &mut m, BTN_RB, combo, 500);
        assert_eq!(m.page, work);
        assert!(design_mode(&m));
        pad_step(&mut tracker, &mut m, 0, combo, 600);
        pad_step(&mut tracker, &mut m, BTN_LB, combo, 700);
        assert_eq!(m.page, work);
        assert!(!design_mode(&m));
        assert_eq!(m.row, 2);
        pad_step(&mut tracker, &mut m, 0, combo, 800);
        // Holding a bumper does not repeat the sub-tab switch.
        pad_step(&mut tracker, &mut m, BTN_RB, combo, 900);
        assert!(design_mode(&m));
        pad_step(&mut tracker, &mut m, BTN_RB, combo, 1000);
        assert!(design_mode(&m));
        pad_step(&mut tracker, &mut m, 0, combo, 1100);
        // Pad Y/X keep their normal roles and never switch workbench tabs.
        m.tabs.weapons.bench.design = false;
        m.row = 0;
        let ev = pad_step(&mut tracker, &mut m, BTN_Y, combo, 1200);
        assert_eq!(ev.keys, vec![FAV]);
        assert_eq!(m.page, work);
        assert!(!design_mode(&m));
        pad_step(&mut tracker, &mut m, 0, combo, 1300);
        let ev = pad_step(&mut tracker, &mut m, BTN_X, combo, 1400);
        assert_eq!(ev.keys, vec![BIND]);
        assert_eq!(m.page, work);
        assert!(!design_mode(&m));
        pad_step(&mut tracker, &mut m, 0, combo, 1500);
        // Keyboard K/F match the pad LB/RB behavior while staying on Modify.
        m.using_pad = false;
        m.press(BIND);
        assert_eq!(m.page, work);
        assert!(design_mode(&m));
        m.press(FAV);
        assert_eq!(m.page, work);
        assert!(!design_mode(&m));
        // The close chord RB+D-pad Left still toggles cleanly with no tab key.
        let mut fresh = PadTracker::default();
        let ev = fresh.update(
            XInputGamepad {
                buttons: BTN_RB | BTN_DPAD_LEFT,
                ..Default::default()
            },
            combo,
            100,
        );
        assert!(ev.toggle);
        assert!(ev.keys.is_empty());
        // Back/B still emits BACK.
        let mut fresh = PadTracker::default();
        let ev = fresh.update(
            XInputGamepad {
                buttons: BTN_B,
                ..Default::default()
            },
            PadCombo::Off,
            100,
        );
        assert_eq!(ev.keys, vec![crate::keys::BACK]);
    }

    #[test]
    fn single_tab_armory_and_presets_ignore_lb_rb_and_fk() {
        use crate::keys::{BIND, FAV, TAB_NEXT, TAB_PREV};
        for (page, row) in [
            (global_of_local(PICK), 2),
            (global_of_local(MODELS), 1),
            (global_of_local(SAVED), 1),
        ] {
            for pad in [false, true] {
                let mut m = Menu::fake();
                m.page = page;
                m.row = row;
                m.top = 0;
                m.using_pad = pad;
                let before = m.clone();
                for key in [TAB_NEXT, TAB_PREV, BIND, FAV] {
                    assert!(!m.press(key), "page {page} key {key} pad {pad}");
                    assert_eq!(m.page, before.page, "page changed on {page} key {key}");
                    assert_eq!(m.row, before.row, "row changed on {page} key {key}");
                    assert_eq!(m.top, before.top, "scroll changed on {page} key {key}");
                    assert_eq!(bench_tab(m.page), bench_tab(before.page));
                }
                assert!(m.favorites.is_empty(), "key leaked into favorites");
            }
        }
    }

    #[test]
    fn pad_dpad_cycles_summary_cards_with_one_change_cue() {
        use crate::input_block::XInputGamepad;
        use crate::keys::{LEFT, RIGHT};
        use crate::pad::{BTN_DPAD_LEFT, BTN_DPAD_RIGHT, PadCombo, PadTracker};
        use crate::sound::{Cue, decide_cue};
        let mut m = Menu::fake();
        let rifles = CATEGORIES.iter().position(|c| c.name == "Rifles").unwrap();
        m.tabs.weapons.bench.category = rifles;
        m.page = global_of_local(MODELS);
        m.row = 0;
        m.top = 0;
        m.using_pad = true;
        assert!(items(&m, MODELS).len() >= 3);
        let combo = PadCombo::RbLeft;
        let mut tracker = PadTracker::default();
        let poll = |tracker: &mut PadTracker, buttons: u16, now: u64| {
            tracker.update(
                XInputGamepad { buttons, ..Default::default() },
                combo,
                now,
            )
        };
        // D-pad right selects the next weapon card and cues exactly once.
        let ev = poll(&mut tracker, BTN_DPAD_RIGHT, 100);
        assert_eq!(ev.keys, vec![RIGHT]);
        let before = m.clone();
        for &k in &ev.keys {
            assert!(!m.press(k));
        }
        assert_eq!(m.row, 1);
        assert_eq!(decide_cue(RIGHT, 113, &before, &m, false), Some(Cue::Change));
        // D-pad left returns to the first card with exactly one cue.
        assert!(poll(&mut tracker, 0, 200).keys.is_empty());
        let ev = poll(&mut tracker, BTN_DPAD_LEFT, 300);
        assert_eq!(ev.keys, vec![LEFT]);
        let before = m.clone();
        for &k in &ev.keys {
            assert!(!m.press(k));
        }
        assert_eq!(m.row, 0);
        assert_eq!(decide_cue(LEFT, 113, &before, &m, false), Some(Cue::Change));
        // Holding the D-pad produces no extra key edges or cues.
        let ev = poll(&mut tracker, BTN_DPAD_LEFT, 400);
        assert!(ev.keys.is_empty());
        assert_eq!(m.row, 0);
        assert_eq!(decide_cue(LEFT, 113, &m, &m, false), None);
    }

    #[test]
    fn workbench_tab_bar_shows_lb_rb_for_both_pad_styles() {
        use crate::core::ui::{workbench, Shape};
        use crate::i18n::{ButtonIcons, PadStyle};
        let mut m = Menu::fake();
        m.page = WEAPONS_PAGE;
        start(&mut m, model(0x298D4E30).unwrap());
        let tab_bar = |m: &Menu| -> Vec<String> {
            let layers = workbench::scene(m, "F2", 1600., 900.);
            let chrome = layers.iter().find(|l| l.id == 20).unwrap();
            chrome
                .shapes
                .iter()
                .filter_map(|s| match s {
                    Shape::Centered(t, _, y, ..) if (*y - workbench::TAB_Y).abs() < 2. => Some(t.clone()),
                    Shape::Text(t, _, _, y, ..) if (*y - workbench::TAB_Y).abs() < 2. => Some(t.clone()),
                    _ => None,
                })
                .collect()
        };
        m.using_pad = false;
        let keys = tab_bar(&m);
        assert!(keys.iter().any(|s| s == "F"));
        assert!(keys.iter().any(|s| s == "K"));
        assert!(!keys.iter().any(|s| matches!(s.as_str(), "LB" | "RB" | "L1" | "R1" | "X" | "Y")));

        m.using_pad = true;
        m.button_icons = ButtonIcons::Xbox;
        assert_eq!(m.pad_style(), PadStyle::Xbox);
        let xbox = tab_bar(&m);
        assert!(xbox.iter().any(|s| s == "LB"), "{xbox:?}");
        assert!(xbox.iter().any(|s| s == "RB"), "{xbox:?}");
        assert!(!xbox.iter().any(|s| matches!(s.as_str(), "X" | "Y" | "F" | "K")));

        m.button_icons = ButtonIcons::PlayStation;
        assert_eq!(m.pad_style(), PadStyle::PlayStation);
        let ps = tab_bar(&m);
        assert!(ps.iter().any(|s| s == "L1"), "{ps:?}");
        assert!(ps.iter().any(|s| s == "R1"), "{ps:?}");
        assert!(!ps.iter().any(|s| matches!(s.as_str(), "X" | "Y" | "F" | "K" | "LB" | "RB")));
    }

}
