//! The ONE tab registry. Adding a Home tab = a new folder under `src/tabs/`
//! plus one line in the `registry!` list below; nothing in `src/core/` changes.
#![allow(dead_code)]

macro_rules! registry {
    ($( $(#[$meta:meta])* $name:ident ),* $(,)?) => {
        $( $(#[$meta])* pub mod $name; )*
        pub static TABS: &[&dyn crate::core::tab::Tab] = &[
            $( $(#[$meta])* &$name::TAB, )*
        ];
        #[derive(Clone, PartialEq)]
        pub struct States {
            $( $(#[$meta])* pub $name: $name::State, )*
        }
        impl Default for States {
            fn default() -> Self {
                Self {
                    $( $(#[$meta])* $name: $name::State::default(), )*
                }
            }
        }
    };
}

registry! {
    search,
    favorites,
    player,
    weapons,
    vehicles,
    teleport,
    world,
    sandbox,
    animations,
    hud,
    settings,
    #[cfg(feature = "soundtest")]
    soundtest,
    #[cfg(feature = "vehpreview")]
    vehicle_preview,
    spawner,
}

// --- Registry-assigned page namespace ---
// Home is page 0; tab pages are allocated sequentially in registry order.
pub const SEARCH_BASE: usize = 1;
pub const FAVORITES_BASE: usize = SEARCH_BASE + search::PAGE_COUNT;
pub const PLAYER_BASE: usize = FAVORITES_BASE + favorites::PAGE_COUNT;
pub const WEAPONS_BASE: usize = PLAYER_BASE + player::PAGE_COUNT;
pub const VEHICLES_BASE: usize = WEAPONS_BASE + weapons::PAGE_COUNT;
pub const TELEPORT_BASE: usize = VEHICLES_BASE + vehicles::PAGE_COUNT;
pub const WORLD_BASE: usize = TELEPORT_BASE + teleport::PAGE_COUNT;
pub const ANIMATIONS_BASE: usize = WORLD_BASE + world::PAGE_COUNT + sandbox::PAGE_COUNT;
pub const HUD_BASE: usize = ANIMATIONS_BASE + animations::PAGE_COUNT;
pub const SETTINGS_BASE: usize = HUD_BASE + hud::PAGE_COUNT;
#[cfg(feature = "soundtest")]
pub const SOUNDTEST_PAGE_COUNT: usize = soundtest::PAGE_COUNT;
#[cfg(not(feature = "soundtest"))]
pub const SOUNDTEST_PAGE_COUNT: usize = 0;
pub const SOUNDTEST_BASE: usize = SETTINGS_BASE + settings::PAGE_COUNT;
pub const VEHICLE_PREVIEW_BASE: usize = SOUNDTEST_BASE + SOUNDTEST_PAGE_COUNT;
pub const FAV_PAGE: usize = FAVORITES_BASE + favorites::LOCAL_PAGE;

// --- Registry-assigned row namespace ---
pub const ROW_BASE_PLAYER: usize = 0;
pub const ROW_BASE_WEAPONS: usize = player::ROW_COUNT;
pub const ROW_BASE_VEHICLES: usize = ROW_BASE_WEAPONS + weapons::ROW_COUNT;
pub const ROW_BASE_WORLD: usize = ROW_BASE_VEHICLES + vehicles::ROW_COUNT;
pub const ROW_BASE_SETTINGS: usize = ROW_BASE_WORLD + world::ROW_COUNT;
pub const ROW_BASE_SANDBOX: usize = ROW_BASE_SETTINGS + settings::ROW_COUNT;
pub const ROW_BASE_HUD: usize = ROW_BASE_SANDBOX + sandbox::ROW_COUNT;

pub fn resolve_page(global: usize) -> Option<(usize, usize)> {
    if global == crate::menu::HOME_PAGE {
        return None;
    }
    let mut base = 1usize;
    for (i, tab) in TABS.iter().enumerate() {
        let n = tab.pages().len();
        if global >= base && global < base + n {
            return Some((i, global - base));
        }
        base += n;
    }
    None
}

pub fn global_page(tab: usize, local: usize) -> usize {
    let mut base = 1usize;
    for t in TABS.iter().take(tab) {
        base += t.pages().len();
    }
    base + local
}

/// Resolve an old `section:<tab>.<hash>` page key through the owning tab's rename table.
pub fn decode_section_alias(key: &str) -> Option<usize> {
    for (i, tab) in TABS.iter().enumerate() {
        if let Some(local) = tab.decode_section_key(key) {
            return Some(global_page(i, local));
        }
    }
    None
}

pub fn encode_page_token(global: usize) -> Option<&'static str> {
    let (tab, local) = resolve_page(global)?;
    TABS[tab].encode_page(local)
}

pub fn decode_page_token(token: &str) -> Option<crate::menu::Fav> {
    use crate::core::tab::DecodedFav;
    for (i, tab) in TABS.iter().enumerate() {
        if let Some(decoded) = tab.decode_page(token) {
            return Some(match decoded {
                DecodedFav::Page(local) => {
                    crate::menu::Fav::Page(global_page(i, local))
                }
                DecodedFav::Row(row) => crate::menu::Fav::Row(row),
            });
        }
    }
    None
}

pub fn encode_row_token(row_id: usize) -> Option<String> {
    for tab in TABS {
        if tab.owns_row(row_id) {
            return tab.encode_row(row_id);
        }
    }
    None
}

pub fn decode_row_token(owner: &str, key: &str) -> Option<usize> {
    for tab in TABS {
        if let Some(row) = tab.decode_row(owner, key) {
            return Some(row);
        }
    }
    None
}

pub fn any_dirty(m: &crate::menu::Menu) -> bool {
    TABS.iter().any(|tab| tab.dirty(m))
}
pub fn clear_all_dirty(m: &mut crate::menu::Menu) {
    for tab in TABS {
        tab.clear_dirty(m);
    }
}
pub fn init_menu(m: &mut crate::menu::Menu) {
    for tab in TABS {
        tab.init_menu(m);
    }
}
pub fn changed(before: &crate::menu::Menu, after: &crate::menu::Menu) -> bool {
    before.tabs != after.tabs || TABS.iter().any(|tab| tab.changed(before, after))
}
pub fn poll_session(m: &mut crate::menu::Menu) {
    for tab in TABS {
        tab.poll_session(m);
    }
}
pub fn poll_idle() {
    for tab in TABS {
        tab.poll_idle();
    }
}
pub fn on_open(m: &mut crate::menu::Menu) {
    for tab in TABS {
        tab.on_open(m);
    }
}
pub fn after_key(m: &crate::menu::Menu, key: u32, closed: bool) {
    for tab in TABS {
        tab.after_key(m, key, closed);
    }
}
pub fn on_overlay_closed() {
    for tab in TABS {
        tab.on_overlay_closed();
    }
}
pub fn on_session_end() {
    for tab in TABS {
        tab.on_session_end();
    }
}
pub fn capture_key(m: &mut crate::menu::Menu, vk: u32) -> bool {
    for tab in TABS {
        if let Some(result) = tab.capture_key(m, vk) {
            return result;
        }
    }
    false
}
pub fn init_fiber(
    vh: windows::Win32::Foundation::HMODULE,
    base: usize,
    image_size: usize,
) {
    for tab in TABS {
        tab.init_fiber(vh, base, image_size);
    }
}
pub fn tick(base: usize) {
    for tab in TABS {
        tab.tick(base);
    }
}
pub fn overlay_active(m: &crate::menu::Menu) -> bool {
    TABS.iter().any(|tab| tab.overlay_active(m))
}
pub fn needs_fiber(m: &crate::menu::Menu) -> bool {
    TABS.iter().any(|tab| tab.needs_fiber(m))
}
pub fn overlay_layers(m: &crate::menu::Menu, w: f32, h: f32) -> Vec<crate::core::ui::Layer> {
    // The speedometer dial is not here: it has its own blur window (core::window::speedo_step).
    TABS.iter().filter_map(|tab| tab.overlay_layer(m, w, h)).collect()
}
pub fn sound_played(
    meta: u32,
    sound: u32,
    set: u32,
    flag: u32,
    q_before: u32,
    q_after: u32,
) {
    for tab in TABS {
        tab.sound_played(meta, sound, set, flag, q_before, q_after);
    }
}
pub fn shots() -> Vec<crate::core::tab::Shot> {
    TABS.iter().flat_map(|tab| tab.shots()).collect()
}
pub fn frame_shots() -> Vec<crate::core::tab::FrameShot> {
    TABS.iter().flat_map(|tab| tab.frame_shots()).collect()
}
pub fn preview_card(m: &crate::menu::Menu) -> Option<crate::core::tab::PreviewCard> {
    TABS.iter().find_map(|tab| tab.preview_card(m))
}
pub fn build_preview(m: &crate::menu::Menu) -> Option<crate::core::tab::BuildPreview> {
    TABS.iter().find_map(|tab| tab.build_preview(m))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::menu::{encode_favorites, Fav, Menu};
    use std::collections::HashSet;

    #[test]
    fn registry_has_no_page_id_collisions() {
        let mut seen = HashSet::new();
        let mut total = 0usize;
        for (ti, tab) in TABS.iter().enumerate() {
            assert!(!tab.pages().is_empty(), "{} has no pages", tab.id());
            for local in 0..tab.pages().len() {
                let global = global_page(ti, local);
                assert!(seen.insert(global), "duplicate page id {global} in {}", tab.id());
                assert_eq!(resolve_page(global), Some((ti, local)));
                if !tab.hidden_page(local) {
                    assert!(!tab.pages()[local].name.is_empty());
                } else {
                    assert!(tab.count(&Menu::fake(), local) == 0 || tab.pages()[local].name.is_empty());
                }
                total += 1;
            }
        }
        assert_eq!(total, seen.len());
        // Every global id from 1..=total resolves exactly once.
        for id in 1..=total {
            assert!(resolve_page(id).is_some(), "page id {id} unresolved");
        }
        assert!(resolve_page(0).is_none());
        assert!(resolve_page(total + 1).is_none());
    }

    #[test]
    fn registry_has_no_row_id_collisions() {
        let mut seen = HashSet::new();
        for tab in TABS {
            for id in tab.favorite_row_ids() {
                assert!(tab.owns_row(id), "{} claims row {id} without owning it", tab.id());
                assert!(seen.insert(id), "duplicate row id {id} in {}", tab.id());
            }
        }
    }

    #[test]
    fn home_is_built_from_the_registry() {
        let mut m = Menu::fake();
        let mut expected: Vec<(usize, crate::core::tab::HomeEntry)> = Vec::new();
        for (i, tab) in TABS.iter().enumerate() {
            if tab.home_active(&m) {
                expected.extend([tab.home(), tab.home_extra()].into_iter().flatten().map(|h| (i, h)));
            }
        }
        assert_eq!(m.home_count(), expected.len());
        assert_eq!(m.count(), expected.len());
        for (row, (tab_idx, home)) in expected.iter().enumerate() {
            assert_eq!(m.home_name(row), home.label);
            assert_eq!(
                m.fav_target_at(row),
                home.favoritable.then(|| {
                    Fav::Page(global_page(*tab_idx, home.target_page))
                })
            );
        }
        // Home = Search, Favorites, then BROWSE tabs, then the MENU area with Settings only.
        let labels: Vec<&str> = (0..m.home_count()).map(|r| m.home_name(r)).collect();
        assert_eq!(&labels[..2], ["Search", "Favorites"]);
        assert_eq!(labels.last().copied(), Some("Settings"));
        assert_eq!(m.home_menu_start(), labels.len() - 1);
        assert_eq!(labels.iter().filter(|l| l.contains("Settings")).count(), 1);
        assert_eq!(labels.iter().filter(|l| l.contains("Keybind")).count(), 0);
        assert!(!labels.contains(&"Keyboard Shortcuts"));
        let headers: Vec<_> = m
            .entries()
            .into_iter()
            .filter_map(|e| match e {
                crate::menu::Entry::Header(h) => Some(h),
                _ => None,
            })
            .collect();
        assert_eq!(headers, ["Browse", "Menu"]);
        // Every expected Home row enters the page its tab declared.
        for (row, (tab_idx, home)) in expected.iter().enumerate() {
            let mut m = Menu::fake();
            m.row = row;
            assert!(!m.press(crate::keys::ENTER));
            assert_eq!(m.page, global_page(*tab_idx, home.target_page));
        }
    }

    #[test]
    fn every_favorite_token_of_every_tab_roundtrips() {
        let mut tokens = HashSet::new();
        for (ti, tab) in TABS.iter().enumerate() {
            for local in 0..tab.pages().len() {
                let fav = Fav::Page(global_page(ti, local));
                let Some(token) = tab.encode_page(local) else {
                    if tab.projection() {
                        assert_eq!(fav.encode(), None);
                    } else {
                        assert_eq!(Fav::decode(&fav.encode().unwrap()), Some(fav));
                    }
                    continue;
                };
                assert_eq!(fav.encode().as_deref(), Some(format!("page:{token}").as_str()));
                assert!(tokens.insert(format!("page:{token}")));
                assert_eq!(Fav::decode(&format!("page:{token}")), Some(fav));
            }
            for row in tab.favorite_row_ids() {
                let fav = Fav::Row(row);
                let token = fav
                    .encode()
                    .unwrap_or_else(|| panic!("{} row {row} has no token", tab.id()));
                assert!(tokens.insert(token.clone()), "duplicate token {token}");
                assert_eq!(Fav::decode(&token), Some(fav));
                // Full list encode/decode round-trips too.
                let encoded = encode_favorites(&[fav]);
                assert_eq!(crate::menu::decode_favorites(&encoded), vec![fav]);
            }
        }
        assert!(!tokens.is_empty());
    }
}
