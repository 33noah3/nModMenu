#[path = "../../teleport.rs"]
mod game;
mod extras;
pub(crate) mod locations;
use crate::{
    core::tab::*,
    ini,
    keys::{ENTER, LEFT, RIGHT},
    log,
    menu::{Fav, Menu},
};
use game::{Action, Pos};
use std::path::Path;
use windows::Win32::Foundation::HMODULE;

pub const PAGE_COUNT: usize = locations::TOTAL_PAGES;
pub static TAB: TeleportTab = TeleportTab;
pub struct TeleportTab;
const BASE: usize = 100_000;
const LIMIT: usize = 999_999;
/// Saved-location ids occupy 100_005..=1_100_003; extra action rows live in
/// the next unused range (below the 2_000_000 preset rows).
const EXTRA_BASE: usize = 1_200_000;
const ACTIONS: [(&str, &str, Action); 5] = [
    ("Teleport to Waypoint", "Waypoint", Action::Waypoint),
    ("Teleport to Last Vehicle", "LastVehicle", Action::Last),
    ("Teleport Forward", "Forward", Action::Forward),
    ("Back to Previous Position", "Back", Action::Back),
    ("Save Current Location", "Save", Action::Save),
];
/// Teleport-page actions shown above "Saved Locations" (ACTIONS[4] is Save,
/// which sits on top of the saved list).
const OLD_ACTIONS: usize = 4;
const HISTORY_MAX: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ExtraKind {
    NearestRoad,
    TeleportUp,
}
// Explicit row ids keep old numeric ids stable; EXTRA_BASE was the removed
// Undo Teleport row and is intentionally left unused (its token maps to Back).
const EXTRA_ACTIONS: [(&str, &str, ExtraKind, usize); 2] = [
    ("Nearest Road", "NearestRoad", ExtraKind::NearestRoad, EXTRA_BASE + 1),
    ("Teleport Up", "TeleportUp", ExtraKind::TeleportUp, EXTRA_BASE + 2),
];
const SAVE_ROW: usize = 1 + OLD_ACTIONS + EXTRA_ACTIONS.len();
const FIRST_PLACE_ROW: usize = SAVE_ROW + 1;

impl ExtraKind {
    fn probe(self) -> extras::ExtraAction {
        match self {
            ExtraKind::NearestRoad => extras::ExtraAction::NearestRoad,
            ExtraKind::TeleportUp => extras::ExtraAction::TeleportUp,
        }
    }
}
fn undo_probe() -> extras::ExtraAction {
    extras::ExtraAction::Undo([0.; 3])
}
fn extra_at(id: usize) -> Option<(usize, ExtraKind)> {
    EXTRA_ACTIONS
        .iter()
        .position(|a| a.3 == id)
        .map(|i| (i, EXTRA_ACTIONS[i].2))
}
fn request_undo(m: &mut Menu) {
    let probe = undo_probe();
    if !extras::capable(probe) {
        extras::request(probe); // logs unavailable
        return;
    }
    let Some(target) = m.tabs.teleport.history.last().copied() else {
        log("teleport: undo from=- to=- path=queue result=no_history readback=-");
        return;
    };
    extras::request(extras::ExtraAction::Undo(target));
}
fn request_extra(_m: &mut Menu, kind: ExtraKind) {
    match kind {
        ExtraKind::NearestRoad | ExtraKind::TeleportUp => extras::request(kind.probe()),
    }
}

#[derive(Default, Clone, PartialEq, Debug)]
pub struct State {
    last: usize,
    places: Vec<(usize, Pos)>,
    history: Vec<Pos>,
    delete: std::cell::Cell<Option<usize>>,
}
impl State {
    fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split('|');
        let last = parts.next()?.parse::<usize>().ok()?;
        if last > LIMIT {
            return None;
        }
        let mut places = Vec::new();
        let mut prev = 0;
        for place in parts {
            let mut fields = place.split(',');
            let n = fields.next()?.parse().ok()?;
            let mut p = [0.; 3];
            for v in &mut p {
                *v = fields.next()?.parse().ok()?;
            }
            if fields.next().is_some() || n <= prev || n > last || !game::valid(p) {
                return None;
            }
            places.push((n, p));
            prev = n;
        }
        Some(Self {
            last,
            places,
            history: Vec::new(),
            delete: Default::default(),
        })
    }
    fn encode(&self) -> String {
        use std::fmt::Write;
        let mut out = self.last.to_string();
        for (id, [x, y, z]) in &self.places {
            write!(out, "|{id},{x},{y},{z}").unwrap();
        }
        out
    }
    fn parse_history(text: &str) -> Option<Vec<Pos>> {
        let text = text.trim();
        if text.is_empty() {
            return Some(Vec::new());
        }
        let mut out = Vec::new();
        for item in text.split('|') {
            let mut fields = item.split(',');
            let mut p = [0.; 3];
            for v in &mut p {
                *v = fields.next()?.parse().ok()?;
            }
            if fields.next().is_some() || !game::valid(p) {
                return None;
            }
            out.push(p);
        }
        if out.len() > HISTORY_MAX {
            out.drain(..out.len() - HISTORY_MAX);
        }
        Some(out)
    }
    fn encode_history(history: &[Pos]) -> String {
        use std::fmt::Write;
        let mut out = String::new();
        for (i, [x, y, z]) in history.iter().enumerate() {
            if i > 0 {
                out.push('|');
            }
            write!(out, "{x},{y},{z}").unwrap();
        }
        out
    }
    fn read(path: &Path) -> Option<Self> {
        let mut state = match ini::read_key(path, "Teleport", "Locations") {
            Ok(Some(text)) => Self::parse(&text)?,
            Ok(None) => Self::default(),
            Err(_) => return None,
        };
        state.history = match ini::read_key(path, "Teleport", "History") {
            Ok(Some(text)) => Self::parse_history(&text)?,
            Ok(None) => Vec::new(),
            Err(_) => return None,
        };
        Some(state)
    }
    fn store(&self, path: &Path) -> bool {
        let text = self.encode();
        let history = Self::encode_history(&self.history);
        ini::update(path, |s| {
            ini::patch(s, "Teleport", "Locations", &text);
            ini::patch(s, "Teleport", "History", &history);
        })
        .is_ok()
            && ini::read_key(path, "Teleport", "Locations").ok().flatten() == Some(text.clone())
            && ini::read_key(path, "Teleport", "History").ok().flatten() == Some(history)
    }
    fn pos(&self, id: usize) -> Option<Pos> {
        self.places
            .iter()
            .find(|(n, _)| BASE + 4 + n == id)
            .map(|p| p.1)
    }
    fn push_history(&mut self, p: Pos) {
        if !game::valid(p) || self.history.last() == Some(&p) {
            return;
        }
        if self.history.len() >= HISTORY_MAX {
            self.history.remove(0);
        }
        self.history.push(p);
    }
    fn pop_history(&mut self, target: Pos) -> bool {
        if let Some(i) = self.history.iter().rposition(|&p| p == target) {
            self.history.remove(i);
            true
        } else {
            false
        }
    }
    fn apply_history_event(&mut self, event: extras::HistoryEvent) {
        match event {
            extras::HistoryEvent::Push(p) => self.push_history(p),
            extras::HistoryEvent::Pop(p) => {
                self.pop_history(p);
            }
        }
    }
}
fn file() -> Option<std::path::PathBuf> {
    crate::core::log::DIR.get().map(|d| d.join("ModMenu.ini"))
}
// Drain on the UI thread, including when the overlay closes before the next tick.
fn flush() -> bool {
    let Some(p) = game::take_capture() else {
        return false;
    };
    let saved = file().and_then(|path| {
        let mut state = State::read(&path)?;
        if state.last >= LIMIT {
            return None;
        }
        state.last += 1;
        state.places.push((state.last, p));
        state.store(&path).then_some(state.last)
    });
    log(format!(
        "teleport action=save from={p:?} to={p:?} path=ModMenu.ini result={} readback={saved:?}",
        if saved.is_some() { "ok" } else { "failed" }
    ));
    saved.is_some()
}
fn reload(m: &mut Menu) {
    if let Some(state) = file().and_then(|p| State::read(&p)) {
        m.tabs.teleport = state;
    }
}
// Apply fiber-recorded Undo history events to ModMenu.ini. Runs on the UI
// thread (session while open, idle timer after the overlay closes).
fn drain_history() -> bool {
    let events = extras::take_history_events();
    if events.is_empty() {
        return false;
    }
    let Some(path) = file() else {
        return false;
    };
    let Some(mut state) = State::read(&path) else {
        return false;
    };
    for event in events {
        state.apply_history_event(event);
    }
    state.store(&path)
}
impl Tab for TeleportTab {
    fn id(&self) -> &'static str {
        "teleport"
    }
    fn pages(&self) -> &'static [PageDef] {
        locations::pages()
    }
    fn home(&self) -> Option<HomeEntry> {
        Some(HomeEntry {
            label: "Teleport",
            target_page: 0,
            style: HomeStyle::Normal,
            favoritable: true,
        })
    }
    fn count(&self, m: &Menu, page: usize) -> usize {
        if page == locations::TELEPORT_PAGE {
            1 + ACTIONS.len() + EXTRA_ACTIONS.len() + m.tabs.teleport.places.len()
        } else if page == locations::LOCATIONS_PAGE {
            1 + locations::regions().len()
        } else if (locations::REGION_BASE..locations::CATEGORY_BASE).contains(&page) {
            locations::regions()
                .get(page - locations::REGION_BASE)
                .map_or(0, |r| r.categories.len())
        } else if let Some((ri, ci)) = locations::category_page_info(page) {
            locations::regions()
                .get(ri)
                .and_then(|r| r.categories.get(ci))
                .map_or(0, |c| c.places.len())
        } else {
            0
        }
    }
    fn entries(&self, m: &Menu, page: usize) -> Vec<Entry> {
        if page == locations::TELEPORT_PAGE {
            let mut rows = vec![Entry::Header("Locations"), Entry::Row(0), Entry::Header("Actions")];
            rows.extend((0..OLD_ACTIONS).map(|i| Entry::Row(1 + i)));
            rows.extend((0..EXTRA_ACTIONS.len()).map(|i| Entry::Row(1 + OLD_ACTIONS + i)));
            // Save sits on top of its own list.
            rows.extend([Entry::Header("Saved Locations"), Entry::Row(SAVE_ROW)]);
            rows.extend((0..m.tabs.teleport.places.len()).map(|i| Entry::Row(FIRST_PLACE_ROW + i)));
            return rows;
        }
        if page == locations::LOCATIONS_PAGE {
            let mut rows = vec![Entry::Header("Search"), Entry::Row(0), Entry::Header("Regions")];
            rows.extend((0..locations::regions().len()).map(|i| Entry::Row(1 + i)));
            return rows;
        }
        if (locations::REGION_BASE..locations::CATEGORY_BASE).contains(&page) {
            let mut rows = vec![Entry::Header("Categories")];
            rows.extend((0..self.count(m, page)).map(Entry::Row));
            return rows;
        }
        (0..self.count(m, page)).map(Entry::Row).collect()
    }
    fn index(&self, m: &Menu, page: usize, row: usize) -> usize {
        if page == locations::TELEPORT_PAGE {
            if row == 0 {
                usize::MAX
            } else if row <= OLD_ACTIONS {
                BASE + row - 1
            } else if row < SAVE_ROW {
                EXTRA_ACTIONS
                    .get(row - 1 - OLD_ACTIONS)
                    .map_or(0, |a| a.3)
            } else if row == SAVE_ROW {
                BASE + 4
            } else {
                m.tabs
                    .teleport
                    .places
                    .get(row - FIRST_PLACE_ROW)
                    .map_or(0, |(n, _)| BASE + 4 + n)
            }
        } else if page < locations::CATEGORY_BASE {
            usize::MAX
        } else {
            locations::row_id_at(page, row).unwrap_or(0)
        }
    }
    fn row_view(&self, m: &Menu, page: usize, row: usize) -> RowView {
        if page == locations::TELEPORT_PAGE && row == 0 {
            return RowView::new("Locations", Widget::Link, true);
        }
        if page == locations::LOCATIONS_PAGE {
            if row == 0 {
                return RowView::new("Search Locations", Widget::LinkNoStar, true);
            }
            if let Some(region) = locations::regions().get(row - 1) {
                return RowView::new(region.name, Widget::Link, true);
            }
        }
        if (locations::REGION_BASE..locations::CATEGORY_BASE).contains(&page) {
            if let Some(category) = locations::regions()
                .get(page - locations::REGION_BASE)
                .and_then(|r| r.categories.get(row))
            {
                return RowView::new(category.name, Widget::Link, true);
            }
        }
        self.row_view_by_id(m, self.index(m, page, row))
            .unwrap_or_else(|| RowView::new("Location unavailable", Widget::Plain, false))
    }
    fn row_view_by_id(&self, m: &Menu, id: usize) -> Option<RowView> {
        if let Some(place) = locations::place_by_row(id) {
            return Some(RowView::new(place.name, Widget::Action { verb: "GO" }, true));
        }
        if let Some((i, kind)) = extra_at(id) {
            let (name, _, _, _) = EXTRA_ACTIONS[i];
            return Some(RowView::new(
                name,
                Widget::Action { verb: "GO" },
                extras::capable(kind.probe()),
            ));
        }
        let i = id.checked_sub(BASE)?;
        if let Some((name, _, action)) = ACTIONS.get(i) {
            let available = if matches!(action, Action::Back) {
                extras::capable(undo_probe())
            } else {
                true
            };
            return Some(RowView::new(
                *name,
                Widget::Action {
                    verb: if i == 4 { "SAVE" } else { "GO" },
                },
                available,
            ));
        }
        let state = &m.tabs.teleport;
        Some(RowView::new(
            format!("Location {}", i - 4),
            Widget::Choice {
                text: if state.delete.get() == Some(id) {
                    "Delete?"
                } else {
                    "Go"
                }
                .into(),
            },
            state.pos(id).is_some(),
        ))
    }
    fn owns_row(&self, id: usize) -> bool {
        (BASE..=BASE + 4 + LIMIT).contains(&id)
            || extra_at(id).is_some()
            || locations::place_by_row(id).is_some()
    }
    fn is_action(&self, _: &Menu, id: usize) -> bool {
        self.owns_row(id)
    }
    // A value makes ENTER play the action sound; 1 marks an armed "Delete?".
    fn value_at(&self, m: &Menu, id: usize) -> Option<f64> {
        if (BASE..BASE + ACTIONS.len()).contains(&id)
            || extra_at(id).is_some()
            || locations::place_by_row(id).is_some()
        {
            return Some(0.);
        }
        let t = &m.tabs.teleport;
        t.pos(id).map(|_| (t.delete.get() == Some(id)) as u8 as f64)
    }
    fn changed(&self, before: &Menu, after: &Menu) -> bool {
        before.tabs.teleport.delete.get() != after.tabs.teleport.delete.get()
    }
    fn fav_target(&self, m: &Menu, page: usize, row: usize) -> Option<Fav> {
        let teleport_base = crate::tabs::TELEPORT_BASE;
        if page == locations::TELEPORT_PAGE {
            if row == 0 {
                return Some(Fav::Page(teleport_base + locations::LOCATIONS_PAGE));
            }
            return Some(Fav::Row(self.index(m, page, row)));
        }
        if page == locations::LOCATIONS_PAGE {
            if row == 0 {
                return None;
            }
            return locations::region_page(row - 1).map(|p| Fav::Page(teleport_base + p));
        }
        if (locations::REGION_BASE..locations::CATEGORY_BASE).contains(&page) {
            return locations::category_page(page - locations::REGION_BASE, row)
                .map(|p| Fav::Page(teleport_base + p));
        }
        locations::row_id_at(page, row).map(Fav::Row)
    }
    fn favoritable(&self, _m: &Menu, page: usize, row: usize) -> bool {
        !(page == locations::LOCATIONS_PAGE && row == 0)
    }
    fn subtitle<'a>(&self, m: &'a Menu, row: usize) -> Option<&'a str> {
        let base = crate::tabs::TELEPORT_BASE;
        if m.page < base || m.page >= base + PAGE_COUNT {
            return None;
        }
        let local = m.page - base;
        if local >= locations::CATEGORY_BASE {
            return locations::place_for_row(local, row).map(|p| p.detail.as_str());
        }
        None
    }
    fn press(&self, m: &mut Menu, _: usize, page: usize, k: u32) {
        let base = crate::tabs::TELEPORT_BASE;
        if page == locations::TELEPORT_PAGE {
            if m.row == 0 {
                if k == ENTER {
                    m.page = base + locations::LOCATIONS_PAGE;
                    m.row = 0;
                    m.top = 0;
                }
                return;
            }
            self.interact_row(m, self.index(m, page, m.row), k);
            return;
        }
        if page == locations::LOCATIONS_PAGE {
            if m.row == 0 {
                if k == ENTER {
                    m.nav.push((m.page, m.row));
                    m.page = crate::tabs::search::LOCATIONS;
                    m.row = 0;
                    m.top = 0;
                }
                return;
            }
            if k == ENTER
                && let Some(next) = locations::region_page(m.row - 1)
            {
                m.page = base + next;
                m.row = 0;
                m.top = 0;
            }
            return;
        }
        if (locations::REGION_BASE..locations::CATEGORY_BASE).contains(&page) {
            if k == ENTER
                && let Some(next) = locations::category_page(page - locations::REGION_BASE, m.row)
            {
                m.page = base + next;
                m.row = 0;
                m.top = 0;
            }
            return;
        }
        self.interact_row(m, self.index(m, page, m.row), k);
    }
    fn interact_row(&self, m: &mut Menu, id: usize, k: u32) {
        if let Some(place) = locations::place_by_row(id) {
            if k == ENTER {
                extras::arm_capture();
                game::request(Action::Preset(place));
            }
            return;
        }
        if let Some((_, kind)) = extra_at(id) {
            if k == ENTER {
                request_extra(m, kind);
            }
            return;
        }
        if let Some((_, _, action)) = id.checked_sub(BASE).and_then(|i| ACTIONS.get(i)) {
            if k == ENTER {
                match *action {
                    // History-backed step back (8 entries); supersedes the old
                    // one-slot Back job and the former separate Undo row.
                    Action::Back => request_undo(m),
                    Action::Save => game::request(*action),
                    _ => {
                        extras::arm_capture();
                        game::request(*action);
                    }
                }
            }
            return;
        }
        let Some(p) = m.tabs.teleport.pos(id) else {
            return;
        };
        if matches!(k, LEFT | RIGHT) {
            m.tabs
                .teleport
                .delete
                .set((m.tabs.teleport.delete.get() != Some(id)).then_some(id));
        } else if k == ENTER {
            if m.tabs.teleport.delete.take() != Some(id) {
                extras::arm_capture();
                game::request(Action::Saved(p));
                return;
            }
            let saved = file().is_some_and(|path| {
                let Some(mut state) = State::read(&path) else {
                    return false;
                };
                if state.pos(id) != Some(p) {
                    return false;
                }
                state.places.retain(|(n, _)| BASE + 4 + n != id);
                if !state.store(&path) {
                    return false;
                }
                m.tabs.teleport = state;
                true
            });
            if saved {
                if let Some(i) = m.favorites.iter().position(|f| *f == Fav::Row(id)) {
                    m.favorites.remove(i);
                    m.fav_dirty = true;
                }
                m.row = m.row.min(m.count().saturating_sub(1));
                m.top = m.top.min(m.row);
            }
            log(format!(
                "teleport action=delete from={p:?} to=- path=ModMenu.ini result={saved} readback=removed:{saved}"
            ));
        }
    }
    fn after_key(&self, m: &Menu, k: u32, _: bool) {
        if !matches!(k, LEFT | RIGHT) {
            m.tabs.teleport.delete.set(None);
        }
    }
    fn encode_page(&self, p: usize) -> Option<&'static str> {
        locations::page_key(p)
    }
    fn decode_page(&self, t: &str) -> Option<DecodedFav> {
        locations::find_page_key(t).map(DecodedFav::Page)
    }
    fn page_key_name(&self, local: usize) -> &'static str {
        locations::page_key(local).unwrap_or("Teleport")
    }
    fn parent(&self, _m: &Menu, page: usize) -> Parent {
        if page == locations::TELEPORT_PAGE {
            Parent::Home
        } else if page == locations::LOCATIONS_PAGE {
            Parent::Local { page: locations::TELEPORT_PAGE, row: 0 }
        } else if (locations::REGION_BASE..locations::CATEGORY_BASE).contains(&page) {
            Parent::Local {
                page: locations::LOCATIONS_PAGE,
                row: 1 + (page - locations::REGION_BASE),
            }
        } else if let Some((ri, ci)) = locations::category_page_info(page) {
            Parent::Local {
                page: locations::REGION_BASE + ri,
                row: ci,
            }
        } else {
            Parent::Local { page: locations::TELEPORT_PAGE, row: 0 }
        }
    }
    fn encode_row(&self, id: usize) -> Option<String> {
        if !self.owns_row(id) {
            return None;
        }
        if let Some(place) = locations::place_by_row(id) {
            return Some(format!("row:Teleport.Place.{}", place.id));
        }
        if let Some((i, _)) = extra_at(id) {
            return Some(format!("row:Teleport.{}", EXTRA_ACTIONS[i].1));
        }
        let key = ACTIONS
            .get(id - BASE)
            .map(|a| a.1.to_string())
            .unwrap_or_else(|| format!("Location{}", id - BASE - 4));
        Some(format!("row:Teleport.{key}"))
    }
    fn decode_row(&self, owner: &str, key: &str) -> Option<usize> {
        if owner != "Teleport" {
            return None;
        }
        if let Some(place_id) = key.strip_prefix("Place.") {
            return locations::row_id_by_id(place_id);
        }
        // Removed separate "Undo Teleport" row: old favourites/keybinds map to
        // the merged "Back to Previous Position" row.
        if key == "Undo" {
            return Some(BASE + 3);
        }
        if let Some(a) = EXTRA_ACTIONS.iter().find(|a| a.1 == key) {
            return Some(a.3);
        }
        if let Some(i) = ACTIONS.iter().position(|a| a.1 == key) {
            return Some(BASE + i);
        }
        let n = key.strip_prefix("Location")?.parse::<usize>().ok()?;
        (1..=LIMIT).contains(&n).then(|| BASE + 4 + n)
    }
    fn favorite_row_ids(&self) -> Vec<usize> {
        let mut ids: Vec<usize> = (BASE..BASE + 5).collect();
        ids.extend(EXTRA_ACTIONS.iter().map(|a| a.3));
        ids.extend((0..locations::catalog().places.len()).map(locations::row_id));
        ids
    }
    fn always_load(&self) -> bool {
        true
    }
    fn load(&self, m: &mut Menu, path: &Path) {
        m.tabs.teleport = State::read(path).unwrap_or_default()
    }
    fn reset_defaults(&self, m: &mut Menu) {
        let cleared = m.tabs.teleport.places.len();
        let history_cleared = m.tabs.teleport.history.len();
        extras::clear_pending_history();
        m.tabs.teleport = State::default();
        crate::log(format!(
            "ui: reset tab=teleport keys=Locations,History saved_locations_cleared={cleared} history_cleared={history_cleared} live=none not_ready=none result=ok"
        ));
    }
    fn poll_session(&self, m: &mut Menu) {
        let saved = flush();
        let history = drain_history();
        if saved || history {
            reload(m)
        }
    }
    fn poll_idle(&self) {
        flush();
        drain_history();
    }
    fn on_open(&self, m: &mut Menu) {
        reload(m)
    }
    fn init_fiber(&self, vh: HMODULE, _: usize, _: usize) {
        unsafe {
            game::init(vh);
            extras::init(vh);
        }
    }
    fn tick(&self, _: usize) {
        unsafe {
            extras::pre_tick();
            game::tick();
            extras::tick();
        }
    }
    fn shots(&self) -> Vec<Shot> {
        fn demo(m: &mut Menu) {
            m.page = crate::tabs::TELEPORT_BASE;
            m.row = 0;
            m.top = 0;
            m.tabs.teleport = State::parse("3|1,1,2,3|2,2,3,4|3,3,4,5").unwrap();
        }
        vec![
            Shot {
                name: "teleport",
                setup: demo,
            },
            Shot {
                name: "teleport_saved",
                setup: |m| {
                    demo(m);
                    m.row = FIRST_PLACE_ROW;
                    m.tabs.teleport.delete.set(Some(BASE + 5))
                },
            },
            Shot {
                name: "teleport_locations",
                setup: |m| {
                    demo(m);
                    m.page = crate::tabs::TELEPORT_BASE + locations::LOCATIONS_PAGE;
                    m.row = 1;
                },
            },
            Shot {
                name: "teleport_locations_region",
                setup: |m| {
                    demo(m);
                    m.page = crate::tabs::TELEPORT_BASE + locations::REGION_BASE;
                    m.row = 0;
                },
            },
            Shot {
                name: "teleport_locations_places",
                setup: |m| {
                    demo(m);
                    let page = locations::category_page(4, 3).unwrap_or(locations::CATEGORY_BASE);
                    m.page = crate::tabs::TELEPORT_BASE + page;
                    m.row = (0..locations::page_len(page))
                        .find(|&row| {
                            locations::place_for_row(page, row)
                                .is_some_and(|p| !p.flags.is_empty())
                        })
                        .unwrap_or(0);
                    m.top = m.row.saturating_sub(2);
                },
            },
        ]
    }
}
#[cfg(test)]
mod tests;
