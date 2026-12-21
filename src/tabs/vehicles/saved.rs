//! Vehicles > Saved Vehicles UI: page rows, pickers, inline rename typing,
//! and syncing the cached `vehicles_saved.ini` store into the menu state.
use super::*;
use crate::core::tab::Widget;
use crate::keys::{BACK, BIND, DELETE, DOWN, ENTER, ESC, FAV, LEFT, RIGHT, UP};
use crate::menu::Entry;
use crate::vehicle_saved::{self, MAX_NAME_CHARS, MAX_SLOTS, Store};
use std::cell::Cell;

thread_local! {
    static SAVED_RENAMING: Cell<bool> = const { Cell::new(false) };
}

pub(super) fn renaming_active() -> bool {
    SAVED_RENAMING.with(|c| c.get())
}
fn set_renaming(on: bool) {
    SAVED_RENAMING.with(|c| c.set(on));
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct RenameState {
    pub(super) slot: usize,
    pub(super) text: String,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub(super) struct UiState {
    pub(super) store: Store,
    pub(super) rename: Option<RenameState>,
    pub(super) status: Option<&'static str>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Row {
    SaveCurrent,
    SaveAs,
    Slot(usize),
    Empty,
    Rename,
    Delete,
    AddSlots,
    SlotsUsed,
}

pub(super) fn is_page(page: usize) -> bool {
    (LOCAL_SAVED..=LOCAL_SAVED_DELETE).contains(&page)
}

pub(super) const SAVED_ROW_BASE: usize = 9_000_000;
pub(super) const SAVED_SLOT_BASE: usize = SAVED_ROW_BASE + 1000;
pub(super) const ROW_SAVE_CURRENT: usize = SAVED_ROW_BASE;
pub(super) const ROW_ADD_SLOTS: usize = SAVED_ROW_BASE + 1;

fn action_id_for(row: Row) -> Option<usize> {
    match row {
        Row::SaveCurrent => Some(ROW_SAVE_CURRENT),
        Row::AddSlots => Some(ROW_ADD_SLOTS),
        Row::Slot(n) if (1..=MAX_SLOTS).contains(&n) => Some(SAVED_SLOT_BASE + n - 1),
        _ => None,
    }
}

pub(super) fn row_id_for(m: &Menu, page: usize, row: usize) -> Option<usize> {
    if page != LOCAL_SAVED {
        return None;
    }
    let r = main_rows(m).get(row).copied()?;
    action_id_for(r)
}

pub(super) fn owns_row(id: usize) -> bool {
    id == ROW_SAVE_CURRENT
        || id == ROW_ADD_SLOTS
        || (SAVED_SLOT_BASE..SAVED_SLOT_BASE + MAX_SLOTS).contains(&id)
}

pub(super) fn encode_row(id: usize) -> Option<String> {
    if id == ROW_SAVE_CURRENT {
        Some("row:Vehicles.SavedSaveCurrent".into())
    } else if id == ROW_ADD_SLOTS {
        Some("row:Vehicles.SavedAddSlots".into())
    } else if (SAVED_SLOT_BASE..SAVED_SLOT_BASE + MAX_SLOTS).contains(&id) {
        let n = id - SAVED_SLOT_BASE + 1;
        Some(format!("row:Vehicles.SavedSlot.{n}"))
    } else {
        None
    }
}

pub(super) fn decode_row(owner: &str, key: &str) -> Option<usize> {
    if owner != "Vehicles" {
        return None;
    }
    match key {
        "SavedSaveCurrent" => Some(ROW_SAVE_CURRENT),
        "SavedAddSlots" => Some(ROW_ADD_SLOTS),
        _ => {
            let n = key.strip_prefix("SavedSlot.")?.parse::<usize>().ok()?;
            if (1..=MAX_SLOTS).contains(&n) {
                Some(SAVED_SLOT_BASE + n - 1)
            } else {
                None
            }
        }
    }
}

pub(super) fn row_label(id: usize) -> Option<&'static str> {
    if id == ROW_SAVE_CURRENT {
        Some("Save Current Vehicle")
    } else if id == ROW_ADD_SLOTS {
        Some("Add More Slots")
    } else if (SAVED_SLOT_BASE..SAVED_SLOT_BASE + MAX_SLOTS).contains(&id) {
        Some("Saved Vehicle")
    } else {
        None
    }
}

pub(super) fn row_view_by_id(m: &Menu, id: usize) -> Option<RowView> {
    if id == ROW_SAVE_CURRENT {
        return Some(RowView::new(
            "Save Current Vehicle",
            Widget::Action { verb: "Save" },
            true,
        ));
    }
    if id == ROW_ADD_SLOTS {
        return Some(RowView::new(
            "Add More Slots",
            Widget::Action { verb: "Add 10" },
            m.tabs.vehicles.saved.store.count < MAX_SLOTS,
        ));
    }
    if (SAVED_SLOT_BASE..SAVED_SLOT_BASE + MAX_SLOTS).contains(&id) {
        let n = id - SAVED_SLOT_BASE + 1;
        let store = &m.tabs.vehicles.saved.store;
        let (label, available) = match store.slot(n) {
            Some(v) => (format!("{n}. {}", v.name), true),
            None => (format!("{n}. (empty)"), false),
        };
        return Some(RowView::new(
            label,
            Widget::Action { verb: "Spawn" },
            available,
        ));
    }
    None
}

pub(super) fn is_action(id: usize) -> bool {
    owns_row(id)
}

pub(super) fn favorite_row_ids() -> Vec<usize> {
    let mut out = vec![ROW_SAVE_CURRENT, ROW_ADD_SLOTS];
    out.extend(SAVED_SLOT_BASE..SAVED_SLOT_BASE + MAX_SLOTS);
    out
}

pub(super) fn favoritable(m: &Menu, page: usize, row: usize) -> bool {
    if page == LOCAL_SAVED {
        return main_rows(m)
            .get(row)
            .is_some_and(|r| !matches!(r, Row::Empty | Row::SlotsUsed));
    }
    false
}

fn main_rows(m: &Menu) -> Vec<Row> {
    let store = &m.tabs.vehicles.saved.store;
    let mut rows = vec![Row::SaveCurrent, Row::SaveAs];
    if store.used() == 0 {
        rows.push(Row::Empty);
    } else {
        for &n in store.slots.keys() {
            rows.push(Row::Slot(n));
        }
    }
    rows.push(Row::Rename);
    rows.push(Row::Delete);
    if store.count < MAX_SLOTS {
        rows.push(Row::AddSlots);
    }
    rows.push(Row::SlotsUsed);
    rows
}

fn slot_numbers(m: &Menu) -> Vec<usize> {
    m.tabs.vehicles.saved.store.slots.keys().copied().collect()
}

fn clamp_row(m: &mut Menu, page: usize) {
    if m.page != tabs::VEHICLES_BASE + page {
        return;
    }
    let n = count(m, page);
    if n == 0 {
        m.row = 0;
        m.top = 0;
    } else {
        m.row = m.row.min(n - 1);
        m.top = m.top.min(m.row);
    }
}

pub(super) fn link_row(m: &Menu, page: usize) -> usize {
    let target = match page {
        LOCAL_SAVED_SAVE_AS => Row::SaveAs,
        LOCAL_SAVED_RENAME => Row::Rename,
        LOCAL_SAVED_DELETE => Row::Delete,
        _ => return 0,
    };
    main_rows(m).iter().position(|r| *r == target).unwrap_or(0)
}

pub(super) fn count(m: &Menu, page: usize) -> usize {
    match page {
        LOCAL_SAVED => main_rows(m).len(),
        LOCAL_SAVED_SAVE_AS => m.tabs.vehicles.saved.store.count,
        LOCAL_SAVED_RENAME | LOCAL_SAVED_DELETE => {
            let used = slot_numbers(m).len();
            used.max(1)
        }
        _ => 0,
    }
}

pub(super) fn entries(m: &Menu, page: usize) -> Vec<Entry> {
    match page {
        LOCAL_SAVED => {
            let n = count(m, LOCAL_SAVED);
            let used = m.tabs.vehicles.saved.store.used();
            let mut out = vec![Entry::Header("Save"), Entry::Row(0), Entry::Row(1)];
            out.push(Entry::Header("Saved Vehicles"));
            let mut row = 2;
            if used == 0 {
                out.push(Entry::Row(row));
                row += 1;
            } else {
                for _ in 0..used {
                    out.push(Entry::Row(row));
                    row += 1;
                }
            }
            out.push(Entry::Header("Manage"));
            while row < n {
                out.push(Entry::Row(row));
                row += 1;
            }
            out
        }
        _ => (0..count(m, page)).map(Entry::Row).collect(),
    }
}

pub(super) fn row_view(m: &Menu, page: usize, row: usize) -> RowView {
    match page {
        LOCAL_SAVED => {
            let Some(r) = main_rows(m).get(row).copied() else {
                return RowView::new("", Widget::Plain, true);
            };
            match r {
                Row::SaveCurrent => RowView::new(
                    "Save Current Vehicle",
                    Widget::Action { verb: "Save" },
                    true,
                ),
                Row::SaveAs => RowView::new("Save Current As...", Widget::Link, true),
                Row::Slot(n) => {
                    let store = &m.tabs.vehicles.saved.store;
                    let label = store
                        .slot(n)
                        .map(|v| format!("{n}. {}", v.name))
                        .unwrap_or_else(|| format!("{n}. (empty)"));
                    RowView::new(label, Widget::Action { verb: "Spawn" }, store.slot(n).is_some())
                }
                Row::Empty => RowView::new("No Saved Vehicles", Widget::EmptyHint, true),
                Row::Rename => RowView::new("Rename a Slot...", Widget::Link, true),
                Row::Delete => RowView::new("Delete a Slot...", Widget::Link, true),
                Row::AddSlots => RowView::new(
                    "Add More Slots",
                    Widget::Action { verb: "Add 10" },
                    m.tabs.vehicles.saved.store.count < MAX_SLOTS,
                ),
                Row::SlotsUsed => RowView::new(
                    "Slots Used",
                    Widget::Choice {
                        text: format!(
                            "{} / {}",
                            m.tabs.vehicles.saved.store.used(),
                            m.tabs.vehicles.saved.store.count
                        ),
                    },
                    true,
                )
                .read_only(),
            }
        }
        LOCAL_SAVED_SAVE_AS => {
            let n = row + 1;
            let store = &m.tabs.vehicles.saved.store;
            let label = store
                .slot(n)
                .map(|v| format!("{n}. {}", v.name))
                .unwrap_or_else(|| format!("{n}. (empty)"));
            RowView::new(label, Widget::Action { verb: "Save" }, n <= store.count)
        }
        LOCAL_SAVED_RENAME | LOCAL_SAVED_DELETE => {
            let slots = slot_numbers(m);
            let Some(&n) = slots.get(row) else {
                return RowView::new("No Saved Vehicles", Widget::EmptyHint, true);
            };
            let store = &m.tabs.vehicles.saved.store;
            let Some(saved) = store.slot(n) else {
                return RowView::new("No Saved Vehicles", Widget::EmptyHint, true);
            };
            if page == LOCAL_SAVED_RENAME
                && let Some(r) = &m.tabs.vehicles.saved.rename
                && r.slot == n
            {
                return RowView::new(
                    format!("Rename {}", saved.name),
                    Widget::Setting {
                        text: format!("{}_", r.text),
                        capturing: true,
                    },
                    true,
                );
            }
            let verb = if page == LOCAL_SAVED_RENAME {
                "Rename"
            } else {
                "Delete"
            };
            RowView::new(
                format!("{n}. {}", saved.name),
                Widget::Action { verb },
                true,
            )
        }
        _ => RowView::new("", Widget::Plain, true),
    }
}

pub(super) fn fav_target(m: &Menu, page: usize, row: usize) -> Option<Fav> {
    if page != LOCAL_SAVED {
        return None;
    }
    match main_rows(m).get(row).copied()? {
        Row::SaveAs => Some(Fav::Page(tabs::VEHICLES_BASE + LOCAL_SAVED_SAVE_AS)),
        Row::Rename => Some(Fav::Page(tabs::VEHICLES_BASE + LOCAL_SAVED_RENAME)),
        Row::Delete => Some(Fav::Page(tabs::VEHICLES_BASE + LOCAL_SAVED_DELETE)),
        other => action_id_for(other).map(Fav::Row),
    }
}

pub(super) fn subtitle<'a>(m: &'a Menu, row: usize) -> Option<&'a str> {
    if m.page != tabs::VEHICLES_BASE + LOCAL_SAVED || m.row != row {
        return None;
    }
    if let Some(status) = m.tabs.vehicles.saved.status {
        return Some(status);
    }
    let Some(_) = main_rows(m).get(row) else {
        return None;
    };
    None
}

fn open_subpage(m: &mut Menu, tab: usize, local: usize) {
    m.nav.push((m.page, m.row));
    m.page = tabs::global_page(tab, local);
    m.row = 0;
    m.top = 0;
}

fn return_to_saved(m: &mut Menu, tab: usize) {
    if let Some((page, row)) = m.nav.pop() {
        m.page = page;
        m.row = row;
        m.top = 0;
    } else {
        m.page = tabs::global_page(tab, LOCAL_SAVED);
        m.row = 0;
        m.top = 0;
    }
    clamp_row(m, LOCAL_SAVED);
}

pub(super) fn sync_state(m: &mut Menu) {
    if !m.live {
        return;
    }
    let snap = vehicle_saved::snapshot();
    if m.tabs.vehicles.saved.store != snap {
        m.tabs.vehicles.saved.store = snap;
    }
    let status = vehicle_saved::current_status();
    if m.tabs.vehicles.saved.status != status {
        m.tabs.vehicles.saved.status = status;
    }
}

fn sync_store(m: &mut Menu) {
    if !m.live {
        return;
    }
    let snap = vehicle_saved::snapshot();
    if m.tabs.vehicles.saved.store != snap {
        m.tabs.vehicles.saved.store = snap;
    }
}

pub(super) fn cancel_rename(m: &mut Menu) {
    m.tabs.vehicles.saved.rename = None;
    set_renaming(false);
}

pub(super) fn on_open(m: &mut Menu) {
    cancel_rename(m);
    m.tabs.vehicles.saved.status = None;
    sync_store(m);
}

pub(super) fn on_reset(m: &mut Menu) {
    m.tabs.vehicles.saved.rename = None;
    m.tabs.vehicles.saved.status = None;
    set_renaming(false);
    sync_store(m);
}

pub(super) fn on_overlay_closed_global() {
    set_renaming(false);
}

fn commit_rename(m: &mut Menu) {
    let Some(r) = m.tabs.vehicles.saved.rename.take() else {
        return;
    };
    set_renaming(false);
    let name = vehicle_saved::sanitize_name(&r.text);
    if name.is_empty() {
        crate::log(format!(
            "Vehicles/Saved rename slot={} result=failed reason=invalid_name",
            r.slot
        ));
        return;
    }
    if m.live {
        match vehicle_saved::rename_slot(r.slot, &name) {
            Ok(_) => sync_store(m),
            Err(_) => m.tabs.vehicles.saved.status = Some("Rename failed: see ModMenu.log"),
        }
    } else {
        match m.tabs.vehicles.saved.store.rename_slot(r.slot, &name) {
            Ok(new_name) => crate::log(format!(
                "Vehicles/Saved rename slot={} name=\"{new_name}\" result=ok (preview)",
                r.slot
            )),
            Err(_) => crate::log(format!(
                "Vehicles/Saved rename slot={} result=failed reason=invalid_name",
                r.slot
            )),
        }
    }
}

pub(super) fn type_key(m: &mut Menu, k: u32) -> bool {
    if m.page != tabs::VEHICLES_BASE + LOCAL_SAVED_RENAME {
        return false;
    }
    let Some(mut r) = m.tabs.vehicles.saved.rename.take() else {
        return false;
    };
    if k == ESC {
        cancel_rename(m);
        return true;
    }
    if k == BACK {
        if r.text.is_empty() {
            cancel_rename(m);
        } else {
            r.text.pop();
            m.tabs.vehicles.saved.rename = Some(r);
        }
        return true;
    }
    if k == ENTER {
        m.tabs.vehicles.saved.rename = Some(r);
        commit_rename(m);
        return true;
    }
    let ch = match k {
        32 => Some(' '),
        48..=57 => Some(k as u8 as char),
        65..=90 => Some((k as u8 + 32) as char),
        96..=105 => Some((b'0' + (k - 96) as u8) as char),
        _ => None,
    };
    if let Some(c) = ch {
        if r.text.chars().count() < MAX_NAME_CHARS {
            r.text.push(c);
        }
        m.tabs.vehicles.saved.rename = Some(r);
        return true;
    }
    if matches!(k, UP | DOWN | LEFT | RIGHT | FAV | BIND | DELETE) {
        m.tabs.vehicles.saved.rename = Some(r);
        return true;
    }
    m.tabs.vehicles.saved.rename = Some(r);
    false
}

fn save_current_action(m: &mut Menu) {
    if m.live {
        vehicle_saved::request_save(None);
    } else {
        crate::log("Vehicles/Saved save slot=0 result=skipped reason=not_live");
    }
}

fn spawn_slot_action(m: &mut Menu, n: usize) {
    if m.live {
        let inside = m.tabs.vehicles.inside;
        vehicle_saved::spawn_slot(n, inside);
    } else {
        crate::log(format!(
            "Vehicles/Saved spawn slot={n} result=skipped reason=not_live"
        ));
    }
}

fn put_on_action(m: &mut Menu, n: usize) {
    if m.live {
        vehicle_saved::request_put_on(n);
    } else {
        crate::log(format!(
            "Vehicles/Saved put_on slot={n} result=skipped reason=not_live"
        ));
    }
}

fn add_slots_action(m: &mut Menu) {
    if m.tabs.vehicles.saved.store.count >= MAX_SLOTS {
        crate::log("Vehicles/Saved add_slots result=failed reason=max_slots");
        return;
    }
    if m.live {
        let _ = vehicle_saved::add_slots();
        sync_store(m);
    } else {
        let count = m.tabs.vehicles.saved.store.add_slots();
        crate::log(format!(
            "Vehicles/Saved add_slots count={count} result=ok (preview)"
        ));
    }
    clamp_row(m, LOCAL_SAVED);
}

/// Stable row-id activation (favorites/search/keybinds).
pub(super) fn interact_row(m: &mut Menu, id: usize, key: u32) {
    if id == ROW_SAVE_CURRENT {
        if key == ENTER {
            save_current_action(m);
        }
    } else if id == ROW_ADD_SLOTS {
        if key == ENTER {
            add_slots_action(m);
        }
    } else if (SAVED_SLOT_BASE..SAVED_SLOT_BASE + MAX_SLOTS).contains(&id) {
        let n = id - SAVED_SLOT_BASE + 1;
        if key == ENTER {
            spawn_slot_action(m, n);
        } else if key == RIGHT {
            put_on_action(m, n);
        }
    }
}

pub(super) fn press(m: &mut Menu, tab: usize, page: usize, key: u32) {
    match page {
        LOCAL_SAVED => {
            let Some(r) = main_rows(m).get(m.row).copied() else {
                return;
            };
            match r {
                Row::SaveCurrent if key == ENTER => save_current_action(m),
                Row::SaveAs if key == ENTER => open_subpage(m, tab, LOCAL_SAVED_SAVE_AS),
                Row::Slot(n) if key == ENTER => spawn_slot_action(m, n),
                Row::Slot(n) if key == RIGHT => put_on_action(m, n),
                Row::Rename if key == ENTER => open_subpage(m, tab, LOCAL_SAVED_RENAME),
                Row::Delete if key == ENTER => open_subpage(m, tab, LOCAL_SAVED_DELETE),
                Row::AddSlots if key == ENTER => add_slots_action(m),
                _ => {}
            }
        }
        LOCAL_SAVED_SAVE_AS => {
            if key != ENTER {
                return;
            }
            let n = m.row + 1;
            if m.tabs.vehicles.saved.store.count == 0 || n > m.tabs.vehicles.saved.store.count {
                return;
            }
            if m.live {
                vehicle_saved::request_save(Some(n));
            } else {
                crate::log(format!(
                    "Vehicles/Saved save slot={n} result=skipped reason=not_live"
                ));
            }
            return_to_saved(m, tab);
        }
        LOCAL_SAVED_RENAME => {
            if m.tabs.vehicles.saved.rename.is_some() {
                match key {
                    ENTER => commit_rename(m),
                    ESC => cancel_rename(m),
                    _ => {}
                }
                return;
            }
            if key != ENTER {
                return;
            }
            let slots = slot_numbers(m);
            let Some(&n) = slots.get(m.row) else {
                return;
            };
            let old = m
                .tabs
                .vehicles
                .saved
                .store
                .slot(n)
                .map(|v| v.name.clone())
                .unwrap_or_default();
            m.tabs.vehicles.saved.rename = Some(RenameState {
                slot: n,
                text: old,
            });
            set_renaming(true);
        }
        LOCAL_SAVED_DELETE => {
            if key != ENTER {
                return;
            }
            let slots = slot_numbers(m);
            let Some(&n) = slots.get(m.row) else {
                return;
            };
            if m.live {
                let _ = vehicle_saved::delete_slot(n);
                sync_store(m);
            } else {
                let _ = m.tabs.vehicles.saved.store.remove_slot(n);
                crate::log(format!(
                    "Vehicles/Saved delete slot={n} result=ok (preview)"
                ));
            }
            clamp_row(m, LOCAL_SAVED_DELETE);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::tab::Tab;
    use crate::keys::ENTER;
    use crate::vehicle_saved::{SavedVehicle, Store, START_SLOTS};

    fn vehicle(name: &str, key: u64) -> SavedVehicle {
        SavedVehicle {
            name: name.into(),
            model: "banshee".into(),
            key,
            kit: 0x0303_3181,
            preset: 0xBDDD_879C,
            dirt: 0.25,
            slots: vec![(0x1324_C9DA, 0x1D07_C02C), (0x8CB8_1681, 0)],
            parts: vec![0x1D07_C02C],
            extras: None,
            kit_presets: Vec::new(),
        }
    }

    fn open_saved() -> Menu {
        let mut m = Menu::fake();
        m.page = tabs::VEHICLES_BASE;
        m.row = 5;
        m.press(ENTER);
        assert_eq!(m.page, tabs::VEHICLES_BASE + LOCAL_SAVED);
        m
    }

    fn seeded() -> Menu {
        let mut m = Menu::fake();
        let mut store = Store::default();
        assert!(store.set_slot(1, vehicle("Banshee", 101)));
        assert!(store.set_slot(3, vehicle("Comet", 303)));
        m.tabs.vehicles.saved.store = store;
        m.page = tabs::VEHICLES_BASE;
        m.row = 5;
        m.press(ENTER);
        assert_eq!(m.page, tabs::VEHICLES_BASE + LOCAL_SAVED);
        m
    }

    fn row_of(m: &Menu, label: &str) -> usize {
        (0..m.count())
            .find(|&r| m.row_view(r).label == label)
            .unwrap_or_else(|| panic!("row {label:?} not found in {:?}", (0..m.count()).map(|r| m.row_view(r).label).collect::<Vec<_>>()))
    }

    #[test]
    fn saved_page_empty_rows_tokens_and_subpage_navigation() {
        let mut m = open_saved();
        assert_eq!(m.count(), 7);
        let labels: Vec<String> = (0..m.count()).map(|r| m.row_view(r).label).collect();
        assert_eq!(
            labels,
            [
                "Save Current Vehicle",
                "Save Current As...",
                "No Saved Vehicles",
                "Rename a Slot...",
                "Delete a Slot...",
                "Add More Slots",
                "Slots Used"
            ]
        );
        assert!(matches!(m.row_view(0).widget, Widget::Action { verb: "Save" }));
        assert!(matches!(m.row_view(1).widget, Widget::Link));
        assert!(matches!(m.row_view(2).widget, Widget::EmptyHint));
        assert!(matches!(m.row_view(5).widget, Widget::Action { verb: "Add 10" }));
        assert!(matches!(
            &m.row_view(6).widget,
            Widget::Choice { text } if text == "0 / 10"
        ));
        assert!(m.row_view(6).read_only);
        let headers: Vec<&str> = m
            .entries()
            .into_iter()
            .filter_map(|e| match e {
                Entry::Header(h) => Some(h),
                _ => None,
            })
            .collect();
        assert_eq!(headers, ["Save", "Saved Vehicles", "Manage"]);
        // Page links and local action tokens round-trip.
        for (row, local) in [
            (1, LOCAL_SAVED_SAVE_AS),
            (3, LOCAL_SAVED_RENAME),
            (4, LOCAL_SAVED_DELETE),
        ] {
            let target = m.fav_target_at(row).unwrap();
            assert_eq!(target, Fav::Page(tabs::VEHICLES_BASE + local));
            assert_eq!(Fav::decode(&target.encode().unwrap()), Some(target));
        }
        for (row, id, token) in [
            (0, ROW_SAVE_CURRENT, "row:Vehicles.SavedSaveCurrent"),
            (5, ROW_ADD_SLOTS, "row:Vehicles.SavedAddSlots"),
        ] {
            let target = m.fav_target_at(row).unwrap();
            assert_eq!(target, Fav::Row(id));
            assert_eq!(target.encode().as_deref(), Some(token));
            assert_eq!(Fav::decode(token), Some(target));
        }
        assert_eq!(m.fav_target_at(6), None, "Slots Used is read-only");
        assert_eq!(
            Fav::decode("row:Vehicles.SavedSlot.1"),
            Some(Fav::Row(SAVED_SLOT_BASE))
        );
        assert_eq!(
            Fav::decode("row:Vehicles.SavedSlot.200"),
            Some(Fav::Row(SAVED_SLOT_BASE + MAX_SLOTS - 1))
        );
        for bad in [
            "row:Vehicles.SavedSlot.0",
            "row:Vehicles.SavedSlot.201",
            "row:Vehicles.SavedSlot.x",
            "row:Vehicles.SavedSlot.",
        ] {
            assert_eq!(Fav::decode(bad), None, "{bad}");
        }
        assert_eq!(
            Fav::Row(SAVED_SLOT_BASE + 6).encode().as_deref(),
            Some("row:Vehicles.SavedSlot.7")
        );
        assert_eq!(TAB.row_label(SAVED_SLOT_BASE + 6), Some("Saved Vehicle"));
        // Picker pages, empty hint and Back to the parent link row.
        m.row = 1;
        m.press(ENTER);
        assert_eq!(m.page, tabs::VEHICLES_BASE + LOCAL_SAVED_SAVE_AS);
        assert_eq!(m.count(), START_SLOTS);
        assert_eq!(m.row_view(0).label, "1. (empty)");
        assert!(matches!(m.row_view(0).widget, Widget::Action { verb: "Save" }));
        m.press(crate::keys::BACK);
        assert_eq!((m.page, m.row), (tabs::VEHICLES_BASE + LOCAL_SAVED, 1));
        m.row = 3;
        m.press(ENTER);
        assert_eq!(m.page, tabs::VEHICLES_BASE + LOCAL_SAVED_RENAME);
        assert_eq!(m.count(), 1);
        assert_eq!(m.row_view(0).label, "No Saved Vehicles");
        assert!(matches!(m.row_view(0).widget, Widget::EmptyHint));
        m.press(crate::keys::BACK);
        assert_eq!((m.page, m.row), (tabs::VEHICLES_BASE + LOCAL_SAVED, 3));
        m.row = 4;
        m.press(ENTER);
        assert_eq!(m.page, tabs::VEHICLES_BASE + LOCAL_SAVED_DELETE);
        assert_eq!(m.row_view(0).label, "No Saved Vehicles");
        m.press(crate::keys::BACK);
        assert_eq!((m.page, m.row), (tabs::VEHICLES_BASE + LOCAL_SAVED, 4));
        m.press(crate::keys::BACK);
        assert_eq!((m.page, m.row), (tabs::VEHICLES_BASE, 5));
        // Breadcrumb parents point back to the right saved page link rows.
        assert_eq!(
            TAB.parent(&m, LOCAL_SAVED),
            Parent::Local { page: LOCAL_VEHICLES, row: 5 }
        );
        assert_eq!(
            TAB.parent(&m, LOCAL_SAVED_SAVE_AS),
            Parent::Local { page: LOCAL_SAVED, row: 1 }
        );
        assert_eq!(
            TAB.parent(&m, LOCAL_SAVED_RENAME),
            Parent::Local { page: LOCAL_SAVED, row: 3 }
        );
        assert_eq!(
            TAB.parent(&m, LOCAL_SAVED_DELETE),
            Parent::Local { page: LOCAL_SAVED, row: 4 }
        );
    }

    #[test]
    fn saved_slots_list_add_slots_and_right_put_on_noop_offline() {
        let mut m = seeded();
        assert_eq!(m.count(), 8);
        assert_eq!(m.row_view(2).label, "1. Banshee");
        assert_eq!(m.row_view(3).label, "3. Comet");
        assert_eq!(m.fav_target_at(2), Some(Fav::Row(SAVED_SLOT_BASE)));
        assert_eq!(
            m.fav_target_at(3),
            Some(Fav::Row(SAVED_SLOT_BASE + 2))
        );
        assert_eq!(
            Fav::Row(SAVED_SLOT_BASE).view(&m).label,
            "1. Banshee"
        );
        assert!(matches!(m.row_view(2).widget, Widget::Action { verb: "Spawn" }));
        assert!(matches!(
            &m.row_view(7).widget,
            Widget::Choice { text } if text == "2 / 10"
        ));
        m.row = 2;
        assert_eq!(subtitle(&m, 2), None);
        assert_eq!(subtitle(&m, 3), None);
        m.tabs.vehicles.saved.status = Some("Slot is empty");
        assert_eq!(subtitle(&m, 2), Some("Slot is empty"));
        m.tabs.vehicles.saved.status = None;
        // Preview mode: Enter/Right do not modify the slot list or file.
        let before = m.tabs.vehicles.saved.store.clone();
        m.press(RIGHT);
        m.press(ENTER);
        assert_eq!(m.tabs.vehicles.saved.store, before);
        // Add More Slots reaches 200 and then the row disappears.
        for _ in 0..19 {
            assert_eq!(m.row_view(6).label, "Add More Slots");
            m.row = 6;
            m.press(ENTER);
        }
        assert_eq!(m.tabs.vehicles.saved.store.count, MAX_SLOTS);
        assert_eq!(m.count(), 7);
        assert_eq!(m.row_view(6).label, "Slots Used");
        assert!(matches!(
            &m.row_view(6).widget,
            Widget::Choice { text } if text == "2 / 200"
        ));
        assert!(
            (0..m.count())
                .all(|r| m.row_view(r).label != "Add More Slots")
        );
        // Save Current As picker lists every slot and overwrite returns to saved page.
        m.row = 1;
        m.press(ENTER);
        assert_eq!(m.page, tabs::VEHICLES_BASE + LOCAL_SAVED_SAVE_AS);
        assert_eq!(m.count(), MAX_SLOTS);
        assert_eq!(m.row_view(0).label, "1. Banshee");
        assert_eq!(m.row_view(2).label, "3. Comet");
        assert_eq!(m.row_view(1).label, "2. (empty)");
        m.row = 4;
        m.press(ENTER);
        assert_eq!(m.page, tabs::VEHICLES_BASE + LOCAL_SAVED);
        assert_eq!(m.row, 1);
        // Cursor navigation still wraps through the dynamic slots.
        m.row = 0;
        m.press(crate::keys::UP);
        assert_eq!(m.row, m.count() - 1);
        m.press(crate::keys::DOWN);
        assert_eq!(m.row, 0);
    }

    #[test]
    fn rename_typing_commit_cancel_and_delete_slots() {
        let mut m = seeded();
        let rename_row = row_of(&m, "Rename a Slot...");
        m.row = rename_row;
        m.press(ENTER);
        assert_eq!(m.page, tabs::VEHICLES_BASE + LOCAL_SAVED_RENAME);
        assert_eq!(m.count(), 2);
        assert_eq!(m.row_view(0).label, "1. Banshee");
        assert!(matches!(m.row_view(0).widget, Widget::Action { verb: "Rename" }));
        m.row = 0;
        m.using_pad = true;
        m.press(ENTER);
        assert_eq!(
            m.tabs.vehicles.saved.rename,
            Some(RenameState { slot: 1, text: "Banshee".into() })
        );
        assert!(m.typing());
        // The rename field opens even when started from the controller; name
        // typing then works as soon as keyboard input is used.
        m.using_pad = false;
        let view = m.row_view(0);
        assert_eq!(view.label, "Rename Banshee");
        assert!(matches!(&view.widget, Widget::Setting { text, capturing: true } if text == "Banshee_"));
        // Backspace clears the prefilled name, typing appends, Enter commits.
        for _ in 0.."Banshee".len() {
            assert!(m.type_key(BACK));
        }
        assert_eq!(
            m.tabs.vehicles.saved.rename,
            Some(RenameState { slot: 1, text: String::new() })
        );
        for ch in b"NEW CAR" {
            assert!(m.type_key(*ch as u32));
        }
        assert_eq!(
            m.tabs.vehicles.saved.rename,
            Some(RenameState { slot: 1, text: "new car".into() })
        );
        use crate::sound::{Cue, decide_cue};
        let before = m.clone();
        assert!(!m.type_key(b'!' as u32));
        assert!(m.type_key(ENTER));
        assert!(!m.typing());
        assert_eq!(decide_cue(ENTER, 113, &before, &m, false), Some(Cue::Confirm));
        assert_eq!(m.tabs.vehicles.saved.rename, None);
        assert_eq!(m.tabs.vehicles.saved.store.slot(1).unwrap().name, "new car");
        assert_eq!(m.row_view(0).label, "1. new car");
        // Stable row token keeps the slot identity and follows the new name.
        assert_eq!(
            Fav::decode("row:Vehicles.SavedSlot.1"),
            Some(Fav::Row(SAVED_SLOT_BASE))
        );
        assert_eq!(
            Fav::Row(SAVED_SLOT_BASE).view(&m).label,
            "1. new car"
        );
        // Esc cancels an edit without changing the name.
        m.press(ENTER);
        assert!(m.typing());
        let before = m.clone();
        assert!(m.type_key(ESC));
        assert!(!m.typing());
        assert_eq!(decide_cue(ESC, 113, &before, &m, false), Some(Cue::Back));
        assert_eq!(m.tabs.vehicles.saved.store.slot(1).unwrap().name, "new car");
        // Deleting removes slots; the list clamps to its empty hint.
        m.press(crate::keys::BACK);
        assert_eq!(m.page, tabs::VEHICLES_BASE + LOCAL_SAVED);
        let delete_row = row_of(&m, "Delete a Slot...");
        m.row = delete_row;
        m.press(ENTER);
        assert_eq!(m.page, tabs::VEHICLES_BASE + LOCAL_SAVED_DELETE);
        assert_eq!(m.count(), 2);
        assert_eq!(m.row_view(0).label, "1. new car");
        assert!(matches!(m.row_view(0).widget, Widget::Action { verb: "Delete" }));
        m.row = 0;
        m.press(ENTER);
        assert_eq!(m.tabs.vehicles.saved.store.used(), 1);
        assert_eq!(m.count(), 1);
        assert_eq!(m.row_view(0).label, "3. Comet");
        m.press(ENTER);
        assert_eq!(m.tabs.vehicles.saved.store.used(), 0);
        assert_eq!(m.count(), 1);
        assert_eq!(m.row_view(0).label, "No Saved Vehicles");
        assert!(matches!(m.row_view(0).widget, Widget::EmptyHint));
        // A favorite/keybind token for a deleted slot stays harmless.
        let deleted = Fav::Row(SAVED_SLOT_BASE);
        assert_eq!(deleted.encode().as_deref(), Some("row:Vehicles.SavedSlot.1"));
        assert!(!deleted.view(&m).available);
        assert_eq!(deleted.view(&m).label, "1. (empty)");
        // Rename page with no slots shows only the empty hint.
        m.press(crate::keys::BACK);
        let rename_row = row_of(&m, "Rename a Slot...");
        m.row = rename_row;
        m.press(ENTER);
        assert_eq!(m.page, tabs::VEHICLES_BASE + LOCAL_SAVED_RENAME);
        assert_eq!(m.count(), 1);
        assert_eq!(m.row_view(0).label, "No Saved Vehicles");
    }
}
