//! Search is a projection of registered pages. Labels, identities and paths are
//! cached per edit. Values, availability and actions come from the source tab.
use crate::{
    core::tab::{Entry, HomeEntry, HomeStyle, PageDef, Parent, RowView, Shot, Tab, Widget},
    keys::*,
    menu::{Fav, Menu},
    tabs,
};
use std::sync::Arc;

pub const PAGE_COUNT: usize = 6;
pub(crate) const LOCATIONS: usize = tabs::SEARCH_BASE + 1;
pub(crate) const ANIMATIONS: usize = tabs::SEARCH_BASE + 2;
pub(crate) const MODELS: usize = tabs::SEARCH_BASE + 3;
pub(crate) const SCENARIOS: usize = tabs::SEARCH_BASE + 4;
pub(crate) const MODEL_CHANGER: usize = tabs::SEARCH_BASE + 5;
pub static TAB: Search = Search;
pub struct Search;
const PICKER: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789 <";
#[derive(Clone, PartialEq, Default)]
pub struct State {
    global: Input,
    locations: Input,
    animations: Input,
    models: Input,
    scenarios: Input,
    model_changer: Input,
}
#[derive(Clone, PartialEq, Default)]
struct Input {
    query: String,
    picker: usize,
    hits: Arc<Vec<Hit>>,
}
#[derive(Clone, PartialEq, Debug)]
struct Hit {
    parent: String,
    label: String,
    target: Fav,
}

fn visit(tab: &dyn Tab, base: usize, m: &Menu, mut add: impl FnMut(Hit)) {
    if tab.projection() || !tab.home_active(m) {
        return;
    }
    for (local, page) in tab.pages().iter().enumerate() {
        // Hidden pages (no rows, e.g. World > NPCs) are not search results.
        if local != 0 && tab.count(m, local) == 0 {
            continue;
        }
        let mut path = Vec::new();
        let mut p = local;
        while let Parent::Local { page, .. } = tab.parent(m, p) {
            if path.len() >= tab.pages().len() {
                break;
            }
            path.push(tab.pages()[page].name);
            p = page;
        }
        path.reverse();
        add(Hit {
            parent: path.join(" / "),
            label: page.name.into(),
            target: Fav::Page(base + local),
        });
        path.push(page.name);
        let mut parent = path.join(" / ");
        for entry in tab.entries(m, local) {
            match entry {
                Entry::Header(section) => parent = format!("{} / {section}", path.join(" / ")),
                Entry::Row(r) => {
                    let view = tab.row_view(m, local, r);
                    if let Some(target) = Fav::for_row(tab, m, base + local, local, r, &view) {
                        if let Fav::Page(p) = target {
                            let name = crate::menu::page_name(p);
                            if view.label == name
                                || view
                                    .label
                                    .strip_prefix(name)
                                    .is_some_and(|rest| {
                                        rest.starts_with(" (")
                                            && rest.ends_with(')')
                                            && rest[2..rest.len() - 1]
                                                .bytes()
                                                .all(|b| b.is_ascii_digit())
                                    })
                            {
                                continue;
                            }
                        }
                        // Preset locations and ped scenarios have their own dedicated search pages.
                        if let Fav::Row(id) = target
                            && (tabs::teleport::locations::place_by_row(id).is_some()
                                || tabs::animations::is_scenario_row(id))
                        {
                            continue;
                        }
                        add(Hit {
                            parent: parent.clone(),
                            label: view.label,
                            target,
                        });
                    }
                }
            }
        }
    }
}

fn results(m: &Menu, query: &str) -> Vec<Hit> {
    let query = query.trim().to_ascii_lowercase();
    if query.is_empty() {
        return vec![];
    }
    let mut ranked = Vec::new();
    for (i, &tab) in tabs::TABS.iter().enumerate() {
        visit(tab, tabs::global_page(i, 0), m, |hit| {
            let label = hit.label.to_ascii_lowercase();
            let rank = if label.starts_with(&query) {
                0
            } else if label.split_whitespace().any(|w| w.starts_with(&query)) {
                1
            } else if label.contains(&query) {
                2
            } else if hit.target == Fav::Row(tabs::vehicles::CLEAN_STOLEN_ROW)
                && ["clear stolen flag", "remove tracker", "gps tracker", "clear wanted level",
                    crate::i18n::tr(m.language, "Clean Stolen Vehicle")]
                    .iter().any(|alias| alias.to_lowercase().contains(&query))
            {
                2
            } else if hit.parent.to_ascii_lowercase().contains(&query) {
                3
            } else {
                return;
            };
            ranked.push((rank, hit));
        });
    }
    // The Spawner is a projection, so visit() skips its generated pages.
    for (id, label, parent) in tabs::spawner::search(&query) {
        let rank = if label.to_ascii_lowercase().starts_with(&query) { 0 } else { 2 };
        ranked.push((rank, Hit { target: Fav::Row(id), label, parent }));
    }
    ranked.sort_by_key(|x| x.0);
    ranked.into_iter().map(|(_, h)| h).collect()
}
fn input(m: &Menu) -> &Input {
    if m.page == MODELS {
        &m.tabs.search.models
    } else if m.page == MODEL_CHANGER {
        &m.tabs.search.model_changer
    } else if m.page == LOCATIONS {
        &m.tabs.search.locations
    } else if m.page == ANIMATIONS {
        &m.tabs.search.animations
    } else if m.page == SCENARIOS {
        &m.tabs.search.scenarios
    } else {
        &m.tabs.search.global
    }
}
fn input_mut(m: &mut Menu) -> &mut Input {
    if m.page == MODELS {
        &mut m.tabs.search.models
    } else if m.page == MODEL_CHANGER {
        &mut m.tabs.search.model_changer
    } else if m.page == LOCATIONS {
        &mut m.tabs.search.locations
    } else if m.page == ANIMATIONS {
        &mut m.tabs.search.animations
    } else if m.page == SCENARIOS {
        &mut m.tabs.search.scenarios
    } else {
        &mut m.tabs.search.global
    }
}
fn update(m: &mut Menu, query: String) {
    let hits = if m.page == MODELS {
        tabs::spawner::search(&query).into_iter()
            .map(|(i, label, parent)| Hit { target: Fav::Row(i), label, parent })
            .collect()
    } else if m.page == MODEL_CHANGER {
        tabs::player::model_changer::search(&query)
            .into_iter()
            .filter_map(|index| {
                let (label, parent) = tabs::player::model_changer::search_hit(index)?;
                Some(Hit {
                    target: Fav::Row(tabs::player::model_changer::model_row_id(index)),
                    label: label.to_string(),
                    parent,
                })
            })
            .collect()
    } else if m.page == LOCATIONS {
        let locations = &tabs::teleport::locations::catalog().places;
        tabs::teleport::locations::search(&query)
            .into_iter()
            .map(|i| Hit {
                target: Fav::Row(tabs::teleport::locations::row_id(i)),
                label: locations[i].name.into(),
                parent: locations[i].detail.clone(),
            })
            .collect()
    } else if m.page == ANIMATIONS {
        let catalog = tabs::animations::catalog::catalog();
        tabs::animations::catalog::search(&query)
            .into_iter()
            .map(|idx| {
                let entry = &catalog.entries[idx];
                Hit {
                    target: Fav::Row(tabs::animations::ROW_CLIP_BASE + idx),
                    label: entry.label.clone(),
                    parent: format!(
                        "{} / {}",
                        tabs::animations::catalog::CATEGORIES[entry.category],
                        tabs::animations::catalog::SUBCATEGORIES[entry.subcategory].name
                    ),
                }
            })
            .collect()
    } else if m.page == SCENARIOS {
        let catalog = tabs::animations::scenarios::catalog();
        tabs::animations::scenarios::search(&query)
            .into_iter()
            .map(|idx| {
                let entry = &catalog.entries[idx];
                Hit {
                    target: Fav::Row(tabs::animations::ROW_SCENARIO_BASE + idx),
                    label: entry.label.clone(),
                    parent: format!(
                        "Scenarios / {}",
                        tabs::animations::scenarios::SCENARIO_GROUPS[entry.group].name
                    ),
                }
            })
            .collect()
    } else {
        results(m, &query)
    };
    let s = input_mut(m);
    s.hits = Arc::new(hits);
    s.query = query;
    m.row = 0;
    m.top = 0;
}
fn edit(m: &mut Menu, c: u8) {
    let mut q = input(m).query.clone();
    if c == b'<' {
        q.pop();
    } else if q.len() < 48 || (matches!(m.page, MODELS | tabs::SEARCH_BASE) && q.len() < 64) {
        q.push(c.to_ascii_lowercase() as char);
    }
    update(m, q);
}
fn hit(m: &Menu, row: usize) -> Option<&Hit> {
    input(m).hits.get(row.checked_sub(1)?)
}
impl Tab for Search {
    fn id(&self) -> &'static str {
        "search"
    }
    fn pages(&self) -> &'static [PageDef] {
        const P: &[PageDef] = &[PageDef::new("Search", "MODS / SEARCH", false),
            PageDef::new("Search Locations", "LOCATIONS / SEARCH", false),
            PageDef::new("Search", "ANIMATIONS / SEARCH", false),
            PageDef::new("Search models", "SPAWNER / SEARCH", false),
            PageDef::new("Search Scenarios", "SCENARIOS / SEARCH", false),
            PageDef::new("Search models", "MODEL CHANGER / SEARCH", false),
        ];
        P
    }
    fn home(&self) -> Option<HomeEntry> {
        Some(HomeEntry {
            label: "Search",
            target_page: 0,
            style: HomeStyle::Search,
            favoritable: false,
        })
    }
    fn projection(&self) -> bool {
        true
    }
    fn text_input(&self) -> bool {
        true
    }
    fn type_key(&self, m: &mut Menu, k: u32) -> bool {
        match k {
            ESC => {
                m.press(BACK);
            }
            // Backspace edits a non-empty query; otherwise it navigates back like everywhere else.
            BACK if m.row == 0 && !input(m).query.is_empty() => edit(m, b'<'),
            // F is text in the editor and the favorite shortcut on a selected hit.
            FAV | BIND if m.row != 0 => return false,
            // Model IDs use underscores. Accept the OEM minus key on both search pages.
            0xbd if m.page == MODELS || m.page == tabs::SEARCH_BASE => edit(m, b'_'),
            32 | 48..=57 | 65..=90 => edit(m, k as u8),
            96..=105 => edit(m, (k - 96) as u8 + b'0'),
            _ => return false,
        }
        true
    }
    fn count(&self, m: &Menu, _: usize) -> usize {
        1 + input(m).hits.len()
    }
    fn row_view(&self, m: &Menu, _: usize, row: usize) -> RowView {
        if let Some(h) = hit(m, row) {
            return h.target.view(m);
        }
        let s = input(m);
        let label = if s.query.is_empty() {
            if m.using_pad {
                "Choose a letter".into()
            } else {
                "Type to search".into()
            }
        } else {
            format!("{}_", &s.query[s.query.len().saturating_sub(26)..])
        };
        let widget = if m.using_pad {
            let text = match PICKER[s.picker] {
                b' ' => "Space".into(),
                b'<' => "Delete".into(),
                c => (c as char).to_ascii_uppercase().to_string(),
            };
            Widget::Choice { text }
        } else {
            Widget::Plain
        };
        RowView::new(label, widget, true)
    }
    fn subtitle<'a>(&self, m: &'a Menu, row: usize) -> Option<&'a str> {
        if let Some(h) = hit(m, row) {
            return Some(if h.parent.is_empty() {
                "Mods"
            } else {
                &h.parent
            });
        }
        Some(
            if !input(m).query.trim().is_empty() && input(m).hits.is_empty() {
                "No matches"
            } else if m.using_pad {
                "Left / Right to choose    A to add    Down for results"
            } else if m.page == MODELS || m.page == MODEL_CHANGER {
                "Search models"
            } else if m.page == ANIMATIONS || m.page == SCENARIOS {
                "Type to search"
            } else if m.page == LOCATIONS {
                "Search by name or district"
            } else {
                "Search pages, settings, vehicles and weapons"
            },
        )
    }
    fn fav_target(&self, m: &Menu, _: usize, r: usize) -> Option<Fav> {
        Some(hit(m, r)?.target)
    }
    fn current_row_id(&self, m: &Menu, _: usize, r: usize) -> Option<usize> {
        if let Fav::Row(i) = hit(m, r)?.target {
            Some(i)
        } else {
            None
        }
    }
    fn index(&self, m: &Menu, p: usize, r: usize) -> usize {
        self.current_row_id(m, p, r).unwrap_or(r)
    }
    fn press(&self, m: &mut Menu, _: usize, _: usize, k: u32) {
        if let Some(h) = hit(m, m.row) {
            let target = h.target;
            target.activate(m, k);
            return;
        }
        if !m.using_pad {
            if k == ENTER && !input(m).hits.is_empty() {
                m.row = 1
            }
            return;
        }
        let i = input(m).picker;
        let n = PICKER.len();
        match k {
            LEFT => input_mut(m).picker = (i + n - 1) % n,
            RIGHT => input_mut(m).picker = (i + 1) % n,
            ENTER => edit(m, PICKER[i]),
            _ => {}
        }
    }
    fn reset_defaults(&self, m: &mut Menu) {
        let active_queries =
            usize::from(!m.tabs.search.global.query.is_empty())
                + usize::from(!m.tabs.search.locations.query.is_empty())
                + usize::from(!m.tabs.search.animations.query.is_empty())
                + usize::from(!m.tabs.search.models.query.is_empty())
                + usize::from(!m.tabs.search.scenarios.query.is_empty())
                + usize::from(!m.tabs.search.model_changer.query.is_empty());
        m.tabs.search = State::default();
        crate::log(format!(
            "ui: reset tab=search keys=none session=cleared queries_cleared={active_queries} hits_cleared=ok not_ready=none result=ok"
        ));
    }
    fn init_fiber(&self, vh: windows::Win32::Foundation::HMODULE, _: usize, _: usize) {
        use windows::{Win32::System::LibraryLoader::GetProcAddress, core::s};
        // Build 1794606036 has no keyboard signatures in the native metadata.
        // shortcut: probe legacy DISPLAY / UPDATE / GET_RESULT IDs for diagnostics.
        // Enable native input only once this build provides verified signatures.
        let probes = unsafe {
            GetProcAddress(vh, s!("nativeExists")).map(|f| {
                let exists: unsafe extern "C-unwind" fn(u64) -> u8 = std::mem::transmute(f);
                [0x00DC833F2568DBF6, 0x0CF2B696BBF945AE, 0x8362B09B91893647]
                    .map(|id| exists(id) != 0)
            })
        };
        crate::log(format!(
            "Search controller input=in-menu letter picker, keyboard probes={probes:?}, no verified keyboard ABI"
        ));
    }
    fn shots(&self) -> Vec<Shot> {
        vec![
            Shot {
                name: "home-search",
                setup: |m| {
                    m.page = crate::menu::HOME_PAGE;
                    m.row = 0;
                },
            },
            Shot {
                name: "home-favorites",
                setup: |m| {
                    m.favorites = results(m, "rep").into_iter().take(5).map(|h| h.target).collect();
                    m.page = crate::menu::HOME_PAGE;
                    m.row = 1;
                },
            },
            Shot {
                name: "home-tab",
                setup: |m| {
                    m.page = crate::menu::HOME_PAGE;
                    m.row = 4;
                },
            },
            Shot {
                name: "home-update",
                setup: |m| {
                    m.page = crate::menu::HOME_PAGE;
                    m.set_update_notice(Some("v1.0.1".into()));
                    m.row = 0;
                },
            },
            Shot {
                name: "home-update-de",
                setup: |m| {
                    m.language = crate::i18n::Language::De;
                    m.page = crate::menu::HOME_PAGE;
                    m.row = 0;
                    m.set_update_notice(Some("v1.0.1".into()));
                },
            },
            Shot {
                name: "search",
                setup: |m| m.page = tabs::SEARCH_BASE,
            },
            Shot {
                name: "search-rep",
                setup: |m| {
                    m.page = tabs::SEARCH_BASE;
                    update(m, "rep".into());
                    m.row = 1;
                },
            },
            Shot {
                name: "search-locations",
                setup: |m| {
                    m.page = LOCATIONS;
                    update(m, "pizza".into());
                    m.row = 1;
                },
            },
            Shot {
                name: "favorites",
                setup: |m| {
                    m.favorites = results(m, "rep")
                        .into_iter()
                        .take(4)
                        .map(|h| h.target)
                        .collect();
                    m.page = tabs::FAV_PAGE;
                },
            },
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn global_spawner_search() {
        let m = Menu::fake();
        for q in ["RULES BEACH SIGN", "PROP_AM_SIGN_BEACH_RULES_02A"] {
            assert!(results(&m, q).iter().any(|h| h.label == "Beach Rules Sign"
                && h.target.encode().as_deref() == Some("row:Spawner.prop_am_sign_beach_rules_02a")));
        }
    }

    #[test]
    fn stolen_vehicle_search_keeps_the_existing_action_identity() {
        let m = Menu::fake();
        for query in ["clean stolen vehicle", "clear stolen flag", "tracker", "gps tracker"] {
            let hits = results(&m, query);
            let mut rows = hits.iter().filter(|h| h.target == Fav::Row(tabs::vehicles::CLEAN_STOLEN_ROW));
            assert_eq!(rows.next().unwrap().label, "Clean Stolen Vehicle");
            assert!(rows.next().is_none());
        }
    }

    #[test]
    fn missions_are_found_under_their_own_path() {
        tabs::world::missions::preview_finished();
        let m = Menu::fake();
        let root = tabs::WORLD_BASE + tabs::world::missions::ROOT;
        let hits = results(&m, "missions");
        let top = hits.iter().find(|h| h.target == Fav::Page(root)).unwrap();
        assert_eq!((top.label.as_str(), top.parent.as_str()), ("Missions", ""));
        let chapter = results(&m, "chapter 1");
        assert!(chapter.iter().any(|h| h.label == "Chapter 1" && h.parent == "Missions"));
        let mission = results(&m, "gone fishing");
        assert!(mission.iter().any(|h| h.label == "Gone Fishing" && h.parent == "Missions / Chapter 1"));
        for h in hits.iter().chain(&chapter).chain(&mission) {
            assert!(!h.parent.starts_with("World / Missions"), "{h:?}");
        }
    }

    #[test]
    fn index_covers_feature_tabs_and_lists() {
        let m = Menu::fake();
        for (query, parent) in [
            ("invincible", "Player"),
            ("body muscle", "Player / Look / Body Shape"),
            ("run speed", "Player / Movement / On Foot"),
            ("aluminum bat", "Weapons"),
            ("furia", "Vehicles"),
            ("menu scale", "Settings"),
            ("ground slam", "Extras / On Foot"),
            ("telekinesis", "Extras / On Foot"),
            ("vehicle launcher", "Extras / Special Weapons"),
            ("low-gravity cars", "Extras / Driving"),
            ("earthquake", "Extras / World Events"),
            ("car rain", "Extras / Mayhem"),
            ("chain explosions", "Extras / Mayhem"),
            ("stop all toys", "Extras / Reset"),
        ] {
            let found = results(&m, query);
            assert!(
                found
                    .iter()
                    .any(|h| h.parent.starts_with(parent) && h.label.to_ascii_lowercase() == query),
                "{query} {found:?}"
            );
        }
        let hits = results(&m, "ReP");
        assert_eq!(hits[0].parent, "Vehicles / Current Vehicle");
        assert_eq!(hits[0].label, "Repair");
        assert!(hits.iter().any(|h| h.label == "Auto Repair"));
        for (i, &tab) in tabs::TABS.iter().enumerate() {
            visit(tab, tabs::global_page(i, 0), &m, |h| {
                let token = h.target.encode().unwrap();
                assert_eq!(Fav::decode(&token), Some(h.target), "{token}");
                assert_eq!(h.target.view(&m).label, h.label);
            });
        }
    }

    #[test]
    fn entry_without_registration_is_indexed_and_gets_a_default_identity() {
        struct Fixture;
        impl Tab for Fixture {
            fn id(&self) -> &'static str {
                "fixture"
            }
            fn pages(&self) -> &'static [PageDef] {
                const P: &[PageDef] = &[PageDef::new("New page", "NEW PAGE", false)];
                P
            }
            fn entries(&self, _: &Menu, _: usize) -> Vec<Entry> {
                vec![Entry::Header("Group"), Entry::Row(0)]
            }
            fn row_view(&self, _: &Menu, _: usize, _: usize) -> RowView {
                RowView::new(
                    "Added, automatically",
                    Widget::Action { verb: "Test" },
                    true,
                )
            }
        }
        let mut hits = vec![];
        visit(&Fixture, 1, &Menu::fake(), |h| hits.push(h));
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[1].label, "Added, automatically");
        assert_eq!(hits[1].parent, "New page / Group");
        assert!(matches!(hits[1].target, Fav::Local(..)));
    }

    #[test]
    fn default_token_resolves_by_label_and_dispatches_from_favorites() {
        let mut m = Menu::fake();
        // Exercise the default lookup on a registered page, independently
        // of the explicit row token Settings normally provides.
        let page = tabs::SETTINGS_BASE;
        let target = Fav::local(page, "Menu Scale");
        let token = target.encode().unwrap();
        assert!(token.starts_with("item:settings."));
        m.favorites = crate::menu::decode_favorites(&token);
        assert_eq!(m.favorites, vec![target]);
        m.page = tabs::FAV_PAGE;
        assert_eq!(m.row_view(0).label, "Menu Scale");
        let old = m.menu_scale;
        m.press(RIGHT);
        assert_ne!(m.menu_scale, old);
        assert_eq!(m.page, tabs::FAV_PAGE);
    }

    #[test]
    fn typing_favorites_and_nested_back() {
        let mut m = Menu::fake();
        m.press(ENTER);
        assert!(m.typing());
        for c in b"F 2" {
            assert!(m.type_key(*c as u32));
        }
        assert_eq!(m.tabs.search.global.query, "f 2");
        assert!(m.favorites.is_empty());
        for _ in 0..3 {
            assert!(m.type_key(BACK));
        }
        for c in b"PLAYER" {
            assert!(m.type_key(*c as u32));
        }
        m.press(DOWN);
        assert!(!m.type_key(FAV));
        m.press(FAV);
        assert_eq!(m.favorites, vec![Fav::Page(tabs::PLAYER_BASE)]);
        m.press(ENTER);
        m.press(ENTER);
        m.press(BACK);
        assert_eq!(m.page, tabs::PLAYER_BASE);
        m.press(BACK);
        assert_eq!((m.page, m.row), (tabs::SEARCH_BASE, 1));
        assert_eq!(m.tabs.search.global.query, "player");
        assert!(m.type_key(ESC));
        assert_eq!(m.page, crate::menu::HOME_PAGE);
    }

    #[test]
    fn backspace_leaves_search_when_query_empty_or_on_hit() {
        let mut m = Menu::fake();
        m.press(ENTER);
        assert!(!m.type_key(BACK));
        m.press(BACK);
        assert_eq!(m.page, crate::menu::HOME_PAGE);
        m.press(ENTER);
        for c in b"REP" {
            assert!(m.type_key(*c as u32));
        }
        m.press(DOWN);
        assert!(!m.type_key(BACK));
        assert_eq!(m.tabs.search.global.query, "rep");
    }

    #[test]
    fn model_changer_search_page_and_global_index_share_model_rows() {
        let mut m = Menu::fake();
        let alligator =
            tabs::player::model_changer::model_index_by_id("a_c_alligator_01").unwrap();
        let row_id = tabs::player::model_changer::model_row_id(alligator);
        assert!(results(&m, "alligator")
            .iter()
            .any(|h| h.target == Fav::Row(row_id)));
        m.page = MODEL_CHANGER;
        m.row = 0;
        assert_eq!(m.row_view(0).label, "Type to search");
        for c in b"ALLIGATOR" {
            assert!(m.type_key(*c as u32));
        }
        assert!(m.count() > 1);
        let expected = tabs::player::model_changer::search("ALLIGATOR")[0];
        assert_eq!(
            m.fav_target_at(1),
            Some(Fav::Row(tabs::player::model_changer::model_row_id(expected)))
        );
        let search = tabs::TABS.iter().find(|t| t.id() == "search").unwrap();
        search.reset_defaults(&mut m);
        assert!(m.tabs.search.model_changer.query.is_empty());
        assert_eq!(m.count(), 1);
    }

    #[test]
    fn picker_and_inline_toggle() {
        let mut m = Menu::fake();
        m.using_pad = true;
        m.press(ENTER);
        m.press(ENTER);
        assert_eq!(m.tabs.search.global.query, "a");
        m.press(LEFT);
        m.press(ENTER);
        assert!(m.tabs.search.global.query.is_empty());
        update(&mut m, "invincible".into());
        m.press(DOWN);
        let id = m.focused_fav_target().unwrap();
        let before = id.view(&m);
        m.press(ENTER);
        assert!(
            matches!((before.widget,id.view(&m).widget),(Widget::Switch{on:a},Widget::Switch{on:b}) if a!=b)
        );
        assert_eq!((m.page, m.row), (tabs::SEARCH_BASE, 1));
        m.press(FAV);
        assert_eq!(m.favorites, vec![id]);
    }
}
