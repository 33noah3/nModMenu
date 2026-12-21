//! Look category links and live kit switches. Old row IDs still cycle via favorites.
use super::*;
use clothing_data::{KitItem, PAGES as CATALOG};
use engine::ClothingType as Kind;
#[cfg(test)]
use engine::OutfitSnapshot;
use std::borrow::Cow;

pub(super) const PENDING_TIMEOUT_MS: u64 = 4_000;

pub(super) const BASE_PAGE_COUNT: usize = super::FIRST_MODEL;
pub(super) static PAGES: [PageDef; BASE_PAGE_COUNT] = {
    let mut pages = [BASIC_PAGES[0]; BASE_PAGE_COUNT];
    let mut i = 0;
    while i < BASE_PAGE_COUNT {
        pages[i] = if i < FIRST_CLOTHING { BASIC_PAGES[i] } else { CATALOG[i - FIRST_CLOTHING].3 };
        i += 1;
    }
    pages
};

pub(super) fn look_kind(page: usize, row: usize) -> Option<Kind> {
    if page != LOCAL_OUTFITS { return None; }
    clothing_kind_for_row(*OUTFITS_ROWS.get(row)?).filter(|k| *k != Kind::Outfits)
}

pub(super) fn main_page(kind: Kind) -> usize {
    crate::tabs::PLAYER_BASE + FIRST_CLOTHING +
        CATALOG.iter().position(|p| p.0 == kind.index() && p.1.is_empty()).unwrap()
}

pub(super) fn open(m: &mut Menu, target: usize) {
    m.nav.push((m.page, m.row));
    m.page = target;
    m.row = 0;
    m.top = 0;
}

/// Pure lock-free choice text using the UI-cached outfit state in `player::State`.
pub(super) fn choice_text_cached(st: &State, kind: Kind, idx: usize) -> String {
    let (id, name) = match kind {
        Kind::Outfits => {
            let Some(&id) = st.outfit_ids.get(idx).filter(|&&id| id != 0) else {
                return "--".into();
            };
            (id, format!("Outfit {:02}", idx + 1))
        }
        _ => {
            let Some(item) = engine::clothing_items(st.outfit_char, kind).get(idx) else {
                return "--".into();
            };
            (
                item.id,
                super::clothing_names::name(item.id)
                    .unwrap_or(item.name)
                    .to_string(),
            )
        }
    };
    if st.blocked_kits.contains(&(kind.index() as u8, id)) {
        format!("{name} (Unavailable)")
    } else {
        name
    }
}

/// Clears an optimistic wardrobe toggle once the fiber settles the action,
/// the live readback already matches the target state, the item becomes
/// blocked, the character changes, or the safety timeout expires.
pub(super) fn reconcile_pending(
    pending: &mut Option<WardrobePending>,
    char_hash: u32,
    worn: Option<&[u32]>,
    blocked: &[(u8, u32)],
    action_rev: u64,
    now_ms: u64,
) {
    let Some(p) = pending.as_ref() else { return };
    let settled_by_rev = action_rev != p.action_rev;
    let char_changed = char_hash != p.char_hash;
    let timed_out = now_ms.saturating_sub(p.started_ms) >= PENDING_TIMEOUT_MS;
    let now_blocked = blocked.contains(&(p.kind_idx, p.item_id));
    let readback_matches = worn.is_some_and(|w| {
        let is_on = w.contains(&p.item_id) || w.contains(&p.equip_id);
        is_on == p.target_on
    });
    if settled_by_rev || char_changed || timed_out || now_blocked || readback_matches {
        *pending = None;
    }
}

/// Pure effective worn state for a garment switch, combining the live readback
/// with any in-flight optimistic toggle (including clearing conflicting items
/// in the same body slot when equipping a new garment).
pub(super) fn effective_worn(
    char_hash: u32,
    kind: Kind,
    item_id: u32,
    worn: Option<&[u32]>,
    blocked: &[(u8, u32)],
    pending: Option<&WardrobePending>,
) -> Option<bool> {
    let worn = worn?;
    let equip_id = engine::equipped_id(char_hash, item_id);
    let mut on = worn.contains(&item_id) || worn.contains(&equip_id);
    if let Some(p) = pending.filter(|p| p.char_hash == char_hash) {
        if item_id == p.item_id || equip_id == p.equip_id {
            on = p.target_on;
        } else if p.target_on
            && (engine::kits_conflict(p.equip_id, equip_id)
                || engine::kits_conflict(p.item_id, item_id))
        {
            on = false;
        }
    }
    let is_blocked = blocked.contains(&(kind.index() as u8, item_id));
    (on || (!engine::unsupported_kit(char_hash, item_id) && !is_blocked)).then_some(on)
}

fn preview_worn_id() -> u32 {
    static ID: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *ID.get_or_init(|| {
        clothing_data::LUCIA_TOPS
            .iter()
            .find(|i| i.sub == "T-Shirts")
            .unwrap()
            .id
    })
}

pub(super) struct List<'a> {
    char_hash: u32,
    worn: Option<Cow<'a, [u32]>>,
    blocked: Cow<'a, [(u8, u32)]>,
    pending: Option<&'a WardrobePending>,
    kind: Kind,
    sub: &'static str,
    links: Vec<usize>,
}

impl<'a> List<'a> {
    pub(super) fn new(m: &'a Menu, page: usize) -> Self {
        if !m.live {
            return Self::build(
                engine::CHAR_HASH_LUCIA,
                Some(Cow::Owned(vec![preview_worn_id()])),
                Cow::Borrowed(&[]),
                None,
                page,
            );
        }
        let st = &m.tabs.player;
        if st.outfit_rev != 0 {
            return Self::build(
                st.outfit_char,
                st.worn_kits.as_deref().map(Cow::Borrowed),
                Cow::Borrowed(&st.blocked_kits),
                st.wardrobe_pending.as_ref(),
                page,
            );
        }
        let snap = engine::outfit_snapshot();
        let blocked = engine::outfit_blocked_for(snap.char_hash);
        Self::build(
            snap.char_hash,
            snap.worn
                .map(|ids| Cow::Owned(ids.into_iter().filter(|&id| id != 0).collect())),
            Cow::Owned(blocked),
            st.wardrobe_pending.as_ref(),
            page,
        )
    }

    #[cfg(test)]
    fn from_snapshot(snap: OutfitSnapshot, page: usize) -> Self {
        Self::build(
            snap.char_hash,
            snap.worn
                .map(|ids| Cow::Owned(ids.into_iter().filter(|&id| id != 0).collect())),
            Cow::Owned(engine::outfit_blocked_for(snap.char_hash)),
            None,
            page,
        )
    }

    fn build(
        char_hash: u32,
        worn: Option<Cow<'a, [u32]>>,
        blocked: Cow<'a, [(u8, u32)]>,
        pending: Option<&'a WardrobePending>,
        page: usize,
    ) -> Self {
        let (index, sub, _, _) = CATALOG[page - FIRST_CLOTHING];
        let kind = Kind::ALL[index];
        let mut links = Vec::new();
        if sub.is_empty() {
            let items = engine::clothing_items(char_hash, kind);
            for (i, &(k, group, _, _)) in CATALOG.iter().enumerate() {
                if k == index && !group.is_empty() && items.iter().any(|item| item.sub == group) {
                    links.push(i + FIRST_CLOTHING);
                }
            }
            if links.len() == 1 { links.clear(); }
        }
        Self { char_hash, worn, blocked, pending, kind, sub, links }
    }

    fn items(&self) -> impl Iterator<Item=&'static KitItem> + '_ {
        engine::clothing_items(self.char_hash, self.kind).iter()
            .filter(|item| self.sub.is_empty() || item.sub == self.sub)
    }

    pub(super) fn len(&self) -> usize {
        if self.links.is_empty() { self.items().count().max(1) } else { self.links.len() }
    }

    pub(super) fn link(&self, row: usize) -> Option<usize> {
        self.links.get(row).map(|i| crate::tabs::PLAYER_BASE + i)
    }

    fn worn(&self, item: &KitItem) -> Option<bool> {
        effective_worn(
            self.char_hash,
            self.kind,
            item.id,
            self.worn.as_deref(),
            &self.blocked,
            self.pending,
        )
    }

    pub(super) fn view(&self, row: usize) -> RowView {
        if let Some(&page) = self.links.get(row) {
            return RowView::new(PAGES[page].name, Widget::Link, true);
        }
        let Some(item) = self.items().nth(row) else {
            return RowView::new("No items for this character", Widget::EmptyHint, false);
        };
        let on = self.worn(item);
        RowView::new(
            super::clothing_names::name(item.id).unwrap_or(item.name),
            Widget::Switch { on: on.unwrap_or(false) },
            on.is_some(),
        )
    }

    pub(super) fn parent(&self, m: &'a Menu, page: usize) -> Parent {
        if !self.sub.is_empty() {
            let main = main_page(self.kind) - crate::tabs::PLAYER_BASE;
            let row = List::new(m, main).links.iter().position(|&i| i == page).unwrap_or(0);
            return Parent::Local {page: main, row};
        }
        let id = clothing_row(self.kind);
        let row = OUTFITS_ROWS.iter().position(|&i| i == id).unwrap();
        Parent::Local { page: LOCAL_OUTFITS, row }
    }
}

pub(super) fn press_page(m: &mut Menu, page: usize, key: u32) {
    let action = {
        let list = List::new(m, page);
        if !list.links.is_empty() {
            if key == ENTER
                && let Some(target) = list.link(m.row)
            {
                Some(Ok(target))
            } else {
                None
            }
        } else if let Some(item) = list.items().nth(m.row)
            && let Some(on) = list.worn(item)
        {
            Some(Err((list.char_hash, list.kind, item.id, on)))
        } else {
            None
        }
    };
    match action {
        Some(Ok(target)) => open(m, target),
        Some(Err((char_hash, kind, item_id, on))) => {
            if m.live && engine::request_clothing_change(char_hash, kind, item_id, on) {
                m.tabs.player.wardrobe_pending = Some(WardrobePending {
                    char_hash,
                    kind_idx: kind.index() as u8,
                    item_id,
                    equip_id: engine::equipped_id(char_hash, item_id),
                    target_on: !on,
                    action_rev: engine::outfit_action_rev(),
                    started_ms: crate::core::perf::now_ms(),
                });
            }
        }
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn both_catalogs_partition_into_sourced_groups() {
        for char_hash in [engine::CHAR_HASH_LUCIA, engine::CHAR_HASH_JASON] {
            let snap = OutfitSnapshot { char_hash, worn: Some([0; 255]), ..Default::default() };
            for kind in Kind::ALL.into_iter().skip(1).filter(|k| *k != Kind::Hair) {
                let items = engine::clothing_items(char_hash, kind);
                if items.is_empty() {
                    assert!(kind == Kind::Swimsuits && char_hash == engine::CHAR_HASH_JASON);
                    continue;
                }
                let groups: BTreeSet<_> = items.iter().map(|i| i.sub).collect();
                let main = main_page(kind) - crate::tabs::PLAYER_BASE;
                let list = List::from_snapshot(snap, main);
                let pages = if groups.len() == 1 {
                    assert!(list.links.is_empty());
                    vec![main]
                } else {
                    assert_eq!(list.links.len(), groups.len());
                    list.links
                };
                let mut seen = BTreeSet::new();
                for page in pages {
                    let sub = List::from_snapshot(snap, page);
                    let label = if page == main { items[0].sub } else { PAGES[page].name };
                    assert_eq!(sub.len(), items.iter().filter(|i| i.sub == label).count());
                    for (row, item) in sub.items().enumerate() {
                        assert!(seen.insert(item.id));
                        assert_eq!(item.sub, label);
                        assert_eq!(sub.view(row).label, super::clothing_names::name(item.id).unwrap_or(item.name));
                        if item.source.is_empty() {
                            assert_eq!(item.sub, format!("Other {}", kind.label()));
                            let generic = match kind {
                                Kind::Tops => "Top", Kind::Hats => "Hat", Kind::Masks => "Mask",
                                Kind::Dresses => "Dress", Kind::Coveralls => "Coveralls",
                                Kind::Swimsuits => "Swimsuit", Kind::Vests => "Vests & Gilets",
                                Kind::BodyArmor => "Body Armor", Kind::Headphones => "Headphones",
                                _ => kind.label(),
                            };
                            assert_eq!(item.name.rsplit_once(' ').unwrap().0, generic);
                        } else {
                            assert!(item.source == "shop" || item.source == "catalog"
                                || item.source.starts_with("slot:")
                                || item.source.starts_with("family:"));
                        }
                    }
                }
                assert_eq!(seen.len(), items.len());
            }
        }
    }

    #[test]
    fn switches_follow_replacement_and_removal_readback() {
        let page = FIRST_CLOTHING + CATALOG.iter().position(|p| p.2 == "LookTopsTShirts").unwrap();
        for char_hash in [engine::CHAR_HASH_LUCIA, engine::CHAR_HASH_JASON] {
            let mut snap = OutfitSnapshot { char_hash, ..Default::default() };
            let list = List::from_snapshot(snap, page);
            assert!(!list.view(0).available);
            let first = list.items().next().unwrap();
            let (row, second) = list.items().enumerate().skip(1)
                .find(|(_, i)| i.category == first.category).unwrap();
            for id in [first.id, second.id, 0] {
                let mut ids = [0; 255];
                ids[0] = id;
                snap.worn = Some(ids);
                let list = List::from_snapshot(snap, page);
                for (idx, expected) in [(0, first.id), (row, second.id)] {
                    let view = list.view(idx);
                    assert!(view.available);
                    assert!(matches!(view.widget, Widget::Switch { on } if on == (id == expected)));
                }
            }
        }
    }

    #[test]
    fn optimistic_toggle_updates_immediately_and_rolls_back_on_failure() {
        let ch = engine::CHAR_HASH_LUCIA;
        let first = clothing_data::LUCIA_TOPS.iter().find(|i| i.sub == "Bras").unwrap();
        let second = clothing_data::LUCIA_TOPS.iter().find(|i| i.sub == "Bras" && i.id != first.id).unwrap();
        let shoes = clothing_data::LUCIA_SHOES[0];
        let worn = vec![first.id, shoes.id];

        // Switching to second bra flips second ON, clears conflicting first bra, keeps shoes ON.
        let mut pending = Some(WardrobePending {
            char_hash: ch,
            kind_idx: Kind::Tops.index() as u8,
            item_id: second.id,
            equip_id: engine::equipped_id(ch, second.id),
            target_on: true,
            action_rev: 10,
            started_ms: 1_000,
        });
        assert_eq!(effective_worn(ch, Kind::Tops, second.id, Some(&worn), &[], pending.as_ref()), Some(true));
        assert_eq!(effective_worn(ch, Kind::Tops, first.id, Some(&worn), &[], pending.as_ref()), Some(false));
        assert_eq!(effective_worn(ch, Kind::Shoes, shoes.id, Some(&worn), &[], pending.as_ref()), Some(true));

        // While action_rev is unchanged and readback hasn't changed yet, pending stays active.
        reconcile_pending(&mut pending, ch, Some(&worn), &[], 10, 2_000);
        assert!(pending.is_some());

        // Failure/rejection bumps action_rev without adding second to worn -> clears pending and rolls back!
        let blocked = vec![(Kind::Tops.index() as u8, second.id)];
        reconcile_pending(&mut pending, ch, Some(&worn), &blocked, 11, 2_100);
        assert!(pending.is_none());
        assert_eq!(effective_worn(ch, Kind::Tops, second.id, Some(&worn), &blocked, None), None);
        assert_eq!(effective_worn(ch, Kind::Tops, first.id, Some(&worn), &blocked, None), Some(true));

        // Readback matching target_on settles pending even before action_rev advances.
        let mut pending_rm = Some(WardrobePending {
            char_hash: ch,
            kind_idx: Kind::Tops.index() as u8,
            item_id: first.id,
            equip_id: engine::equipped_id(ch, first.id),
            target_on: false,
            action_rev: 11,
            started_ms: 3_000,
        });
        assert_eq!(effective_worn(ch, Kind::Tops, first.id, Some(&worn), &[], pending_rm.as_ref()), Some(false));
        reconcile_pending(&mut pending_rm, ch, Some(&[shoes.id]), &[], 11, 3_100);
        assert!(pending_rm.is_none());

        // Safety timeout clears stuck pending state.
        let mut pending_timeout = Some(WardrobePending {
            char_hash: ch,
            kind_idx: Kind::Tops.index() as u8,
            item_id: second.id,
            equip_id: engine::equipped_id(ch, second.id),
            target_on: true,
            action_rev: 11,
            started_ms: 5_000,
        });
        reconcile_pending(&mut pending_timeout, ch, Some(&worn), &[], 11, 5_000 + PENDING_TIMEOUT_MS);
        assert!(pending_timeout.is_none());
    }

    #[test]
    fn look_navigation_and_legacy_favourites() {
        let mut m = Menu::fake();
        m.page = OUTFITS_PAGE;
        for kind in Kind::ALL.into_iter().skip(1) {
            let id = clothing_row(kind);
            let row = OUTFITS_ROWS.iter().position(|&i| i == id).unwrap();
            assert_eq!(m.parent_of(main_page(kind)), (OUTFITS_PAGE, row));
            m.row = row;
            assert_eq!(m.focused_fav_target(), Some(Fav::Page(main_page(kind))));
            m.press(ENTER);
            assert_eq!(m.page, main_page(kind));
            m.press(crate::keys::BACK);
            assert_eq!((m.page, m.row), (OUTFITS_PAGE, row));
            assert_eq!(Fav::decode(&format!("row:Player.{}", ROWS[id].0)), Some(Fav::Row(id)));
        }
        m.row = OUTFITS_ROWS.iter().position(|&i| i == OUTFIT_LUCIA).unwrap();
        m.press(ENTER);
        assert_eq!(m.page, main_page(Kind::Tops));
        m.row = (0..m.count()).find(|&r| m.row_view(r).label == "T-Shirts").unwrap();
        assert_eq!(m.focused_fav_target(), Fav::decode("page:LookTopsTShirts"));
        m.press(ENTER);
        assert!(matches!(m.row_view(0).widget, Widget::Switch { .. }));
        m.press(crate::keys::BACK);
        m.press(crate::keys::BACK);
        assert_eq!(m.page, OUTFITS_PAGE);
        m.row = OUTFITS_ROWS.iter().position(|&i| i == GLOVES_ROW).unwrap();
        m.press(ENTER);
        if matches!(m.row_view(0).widget, Widget::Link) {
            m.press(ENTER);
        }
        assert!(matches!(m.row_view(0).widget, Widget::Switch { .. }));
    }

    #[test]
    fn catalog_toggle_keeps_switch_available_and_reflects_readback() {
        let ch = engine::CHAR_HASH_LUCIA;
        let target = clothing_data::LUCIA_TOPS.iter().find(|i| i.id == 0x01338471).unwrap();
        assert!(!engine::unsupported_kit(ch, target.id));
        assert_eq!(engine::equipped_id(ch, target.id), target.id);
        let page = FIRST_CLOTHING
            + CATALOG.iter().position(|p| p.2 == "LookTopsBrasBikiniTops").unwrap();

        let snap = OutfitSnapshot { char_hash: ch, worn: Some([0; 255]), ..Default::default() };
        let list = List::from_snapshot(snap, page);
        let row = list.items().enumerate().position(|(_, item)| item.id == target.id).unwrap();
        let view = list.view(row);
        assert!(view.available, "catalog row must be available before toggling");
        assert_eq!(view.label, "Cross Strap Bikini Top");
        assert!(matches!(view.widget, Widget::Switch { on: false }));

        // Optimistic toggle ON keeps the row available (no "Not Available").
        let pending = WardrobePending {
            char_hash: ch,
            kind_idx: Kind::Tops.index() as u8,
            item_id: target.id,
            equip_id: engine::equipped_id(ch, target.id),
            target_on: true,
            action_rev: 1,
            started_ms: 100,
        };
        let list = List::build(
            ch,
            Some(Cow::Owned(vec![])),
            Cow::Borrowed(&[]),
            Some(&pending),
            page,
        );
        let view = list.view(row);
        assert!(view.available);
        assert!(matches!(view.widget, Widget::Switch { on: true }));

        // Applied readback settles ON and keeps the switch available.
        let list = List::build(
            ch,
            Some(Cow::Owned(vec![target.id])),
            Cow::Borrowed(&[]),
            None,
            page,
        );
        let view = list.view(row);
        assert!(view.available && matches!(view.widget, Widget::Switch { on: true }));
        assert_eq!(view.label, "Cross Strap Bikini Top");

        // Optimistic toggle OFF, then removed readback, never shows unavailable.
        let pending_off = WardrobePending {
            target_on: false,
            action_rev: 2,
            started_ms: 200,
            ..pending
        };
        let list = List::build(
            ch,
            Some(Cow::Owned(vec![target.id])),
            Cow::Borrowed(&[]),
            Some(&pending_off),
            page,
        );
        let view = list.view(row);
        assert!(view.available && matches!(view.widget, Widget::Switch { on: false }));
        let list = List::build(
            ch,
            Some(Cow::Owned(vec![])),
            Cow::Borrowed(&[]),
            None,
            page,
        );
        let view = list.view(row);
        assert!(view.available && matches!(view.widget, Widget::Switch { on: false }));
        assert_eq!(view.label, "Cross Strap Bikini Top");
    }

    #[test]
    fn cached_outfit_state_changes_menu_equality_for_immediate_repaint() {
        let mut m = Menu::fake();
        m.live = true;
        let ch = engine::CHAR_HASH_LUCIA;
        let page = FIRST_CLOTHING + CATALOG.iter().position(|p| p.2 == "LookTopsBras").unwrap();
        m.page = crate::tabs::PLAYER_BASE + page;
        let bra = clothing_data::LUCIA_TOPS.iter().find(|i| i.sub == "Bras").unwrap();
        m.tabs.player.outfit_char = ch;
        m.tabs.player.outfit_rev = 1;
        m.tabs.player.worn_kits = Some(vec![]);
        let before = m.clone();

        // Optimistic pending toggle mutates Menu (forcing window.rs repaint on next frame).
        m.tabs.player.wardrobe_pending = Some(WardrobePending {
            char_hash: ch,
            kind_idx: Kind::Tops.index() as u8,
            item_id: bra.id,
            equip_id: engine::equipped_id(ch, bra.id),
            target_on: true,
            action_rev: 0,
            started_ms: 100,
        });
        assert!(before != m);
        assert!(matches!(m.row_view(0).widget, Widget::Switch { on: true }));

        // Readback update also mutates Menu even when no optimistic toggle was set.
        let before_readback = m.clone();
        m.tabs.player.outfit_rev = 2;
        m.tabs.player.worn_kits = Some(vec![bra.id]);
        m.tabs.player.wardrobe_pending = None;
        assert!(before_readback != m);
        assert!(matches!(m.row_view(0).widget, Widget::Switch { on: true }));

        // Cached choice text matches blocked/available names without locking OUTFIT_SNAP.
        m.tabs.player.outfit_ids = vec![0x1111_2222, 0x3333_4444];
        assert_eq!(choice_text_cached(&m.tabs.player, Kind::Outfits, 0), "Outfit 01");
        assert_eq!(choice_text_cached(&m.tabs.player, Kind::Outfits, 2), "--");
        m.tabs.player.blocked_kits = vec![(Kind::Outfits.index() as u8, 0x1111_2222)];
        assert_eq!(choice_text_cached(&m.tabs.player, Kind::Outfits, 0), "Outfit 01 (Unavailable)");
    }
}
