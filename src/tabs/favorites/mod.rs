use crate::core::tab::{Entry, HomeEntry, HomeStyle, PageDef, Parent, RowView, Tab, Widget};
use crate::menu::{Fav, Menu, decode_favorites, encode_favorites};
use std::path::Path;

pub const PAGE_COUNT: usize = 1;
pub const LOCAL_PAGE: usize = 0;
pub const FAV_PAGE: usize = crate::tabs::FAVORITES_BASE;

const PAGES: &[PageDef] = &[PageDef::new("Favorites", "MODS / FAVORITES", false)];

#[derive(Clone, PartialEq, Default, Debug)]
pub struct State {}

pub static TAB: FavoritesTab = FavoritesTab;

pub struct FavoritesTab;
impl Tab for FavoritesTab {
    fn id(&self) -> &'static str {
        "favorites"
    }
    fn pages(&self) -> &'static [PageDef] {
        PAGES
    }
    fn home(&self) -> Option<HomeEntry> {
        Some(HomeEntry {
            label: "Favorites",
            target_page: LOCAL_PAGE,
            style: HomeStyle::FavoritesStar,
            favoritable: false,
        })
    }
    fn projection(&self) -> bool {
        true
    }
    fn count(&self, m: &Menu, _page: usize) -> usize {
        m.favorites.len().max(1)
    }
    fn entries(&self, m: &Menu, page: usize) -> Vec<Entry> {
        (0..self.count(m, page)).map(Entry::Row).collect()
    }
    fn row_view(&self, m: &Menu, _page: usize, row: usize) -> RowView {
        let Some(fav) = m.favorites.get(row).copied() else {
            return RowView::new(
                if m.using_pad {
                    "Press Y on any item to pin it"
                } else {
                    "Press F on any item to pin it"
                },
                Widget::EmptyHint,
                true,
            );
        };
        fav.view(m)
    }
    fn index(&self, m: &Menu, _page: usize, row: usize) -> usize {
        match m.favorites.get(row) {
            Some(Fav::Row(i)) => *i,
            _ => row,
        }
    }
    fn current_row_id(&self, m: &Menu, _page: usize, row: usize) -> Option<usize> {
        match m.favorites.get(row) {
            Some(Fav::Row(i)) => Some(*i),
            _ => None,
        }
    }
    fn fav_target(&self, m: &Menu, _page: usize, row: usize) -> Option<Fav> {
        m.favorites.get(row).copied()
    }
    fn press(&self, m: &mut Menu, _tab: usize, _page: usize, k: u32) {
        if let Some(&target) = m.favorites.get(m.row) {
            target.activate(m, k);
        }
    }
    fn parent(&self, _m: &Menu, _page: usize) -> Parent {
        Parent::Home
    }
    fn load_priority(&self) -> u8 {
        1
    }
    fn always_load(&self) -> bool {
        true
    }
    fn save_priority(&self) -> u8 {
        1
    }
    fn load(&self, m: &mut Menu, path: &Path) {
        match crate::ini::read_key(path, "ModMenu", "Favorites") {
            Ok(Some(v)) => m.favorites = decode_favorites(&v),
            Ok(None) => {}
            Err(e) => crate::log(format!("ModMenu.ini: {e}")),
        }
    }
    fn save(&self, m: &Menu, s: &mut String) {
        if m.fav_dirty {
            let encoded = encode_favorites(&m.favorites);
            crate::ini::patch(s, "ModMenu", "Favorites", &encoded);
        }
    }
    fn dirty(&self, m: &Menu) -> bool {
        m.fav_dirty
    }
    fn clear_dirty(&self, m: &mut Menu) {
        m.fav_dirty = false;
    }
    fn reset_defaults(&self, m: &mut Menu) {
        let cleared = m.favorites.len();
        m.favorites.clear();
        m.fav_dirty = false;
        crate::log(format!(
            "ui: reset tab=favorites keys=Favorites cleared={cleared} not_ready=none result=ok"
        ));
    }
}
