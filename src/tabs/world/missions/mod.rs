//! Missions pages (World > Missions): browse the story missions by chapter.
//! Browsing never changes game state. Starting a mission (confirm, guard,
//! automatic save backup, guard again, jump) is built but switched off
//! (`START_ENABLED`): the story-flow jump itself is not verified yet (see
//! `jump`), and nothing is written to story state.
mod backup;
mod catalogue;
mod confirm;
mod facts;
mod guard;
mod jump;
mod live;
mod probe;
mod start;

use crate::{
    core::tab::*,
    keys::ENTER,
    menu::{Fav, Menu},
    tabs,
};
use catalogue::{MISSIONS, Mission};
use std::sync::{
    Mutex,
    atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
};

/// Start switch. Keep off until an in-game run proves the story-flow jump and
/// that the save is intact (see `jump`).
pub const START_ENABLED: bool = false;

/// First local page of this module inside the World tab.
pub const ROOT: usize = 12;
/// Root, five chapter pages, Other Missions, Mission.
pub const PAGE_COUNT: usize = 8;
const OTHER_PAGE: usize = ROOT + 6;
const MISSION_PAGE: usize = ROOT + 7;
/// Hub row of the Missions link (index into the World hub links).
pub const HUB_ROW: usize = 8;

#[cfg(test)]
pub(crate) fn titles() -> impl Iterator<Item = &'static str> {
    MISSIONS.iter().map(|m| m.title)
}

/// Preview/test hook: selects a mission without navigating.
pub(super) fn preview_select(i: usize) {
    SELECTED.store(i, Ordering::Relaxed);
}

pub fn owns(p: usize) -> bool {
    (ROOT..ROOT + PAGE_COUNT).contains(&p)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Group {
    Chapter(u8),
    Other,
}

impl Group {
    fn page(self) -> usize {
        match self {
            Group::Chapter(n) => ROOT + n as usize,
            Group::Other => OTHER_PAGE,
        }
    }
    fn of_page(p: usize) -> Option<Group> {
        match p.checked_sub(ROOT)? {
            n @ 1..=5 => Some(Group::Chapter(n as u8)),
            6 => Some(Group::Other),
            _ => None,
        }
    }
    fn label(self) -> String {
        match self {
            Group::Chapter(n) => format!("Chapter {n}"),
            Group::Other => "Other Missions".into(),
        }
    }
    fn holds(self, m: &Mission) -> bool {
        match (self, m.chapter) {
            (Group::Chapter(n), Some(c)) => n == c,
            (Group::Other, None) => true,
            _ => false,
        }
    }
    /// Indices into `MISSIONS`, in story order.
    fn members(self) -> Vec<usize> {
        MISSIONS.iter().enumerate().filter(|(_, m)| self.holds(m)).map(|(i, _)| i).collect()
    }
}

/// Groups that have entries; empty ones stay hidden.
fn visible_groups() -> Vec<Group> {
    (1..=5u8)
        .map(Group::Chapter)
        .chain([Group::Other])
        .filter(|g| MISSIONS.iter().any(|m| g.holds(m)))
        .collect()
}

static SELECTED: AtomicUsize = AtomicUsize::new(usize::MAX);
static STARTER: Mutex<start::Starter> = Mutex::new(start::Starter::new());
static ON_PAGE: AtomicBool = AtomicBool::new(false);
/// Any Missions page is open: guard facts are sampled on the fiber meanwhile.
static OPEN: AtomicBool = AtomicBool::new(false);
static FACTS_LOGGED: AtomicBool = AtomicBool::new(false);
static LAST_SAMPLE: AtomicU64 = AtomicU64::new(0);
/// Guard facts are read at most this often (never per frame).
const SAMPLE_MS: u64 = 500;

fn starter() -> std::sync::MutexGuard<'static, start::Starter> {
    STARTER.lock().unwrap_or_else(|e| e.into_inner())
}

fn selected() -> Option<usize> {
    Some(SELECTED.load(Ordering::Relaxed)).filter(|&i| i < MISSIONS.len())
}

fn status_for(i: usize) -> Option<&'static str> {
    starter().status_for(i).map(|s| s.text())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Detail {
    Title,
    Chapter,
    Start,
    Status,
}

fn details() -> Vec<Detail> {
    let Some(i) = selected() else { return vec![Detail::Title] };
    let mut rows = vec![Detail::Title];
    if MISSIONS[i].chapter.is_some() {
        rows.push(Detail::Chapter);
    }
    rows.push(Detail::Start);
    if status_for(i).is_some() {
        rows.push(Detail::Status);
    }
    rows
}

pub fn count(p: usize) -> usize {
    match p {
        ROOT => 1 + visible_groups().len(),
        MISSION_PAGE => details().len(),
        _ => Group::of_page(p).map_or(0, |g| g.members().len()),
    }
}

fn info(label: &str, text: impl Into<String>) -> RowView {
    RowView::new(label, Widget::Choice { text: text.into() }, true).read_only()
}

fn active_text() -> &'static str {
    match probe::live_flag() {
        Some(0) => "None",
        Some(1) => "Active",
        _ => "Unknown",
    }
}

pub fn row_view(p: usize, r: usize) -> RowView {
    if p == ROOT {
        return match r {
            0 => info("Active Mission", active_text()),
            _ => match visible_groups().get(r - 1) {
                Some(g) => RowView::new(format!("{} ({})", g.label(), g.members().len()), Widget::Link, true),
                None => RowView::new("", Widget::Plain, false),
            },
        };
    }
    if p == MISSION_PAGE {
        let Some(&d) = details().get(r) else { return RowView::new("", Widget::Plain, false) };
        let m = selected().map(|i| &MISSIONS[i]);
        return match d {
            Detail::Title => info("Mission", m.map_or("None", |m| m.title)),
            Detail::Chapter => info("Chapter", format!("Chapter {}", m.and_then(|m| m.chapter).unwrap_or(0))),
            Detail::Start => RowView::new("Start Mission", Widget::Action { verb: "Start" }, START_ENABLED),
            Detail::Status => info("Status", selected().and_then(status_for).unwrap_or("")),
        };
    }
    match Group::of_page(p).and_then(|g| g.members().get(r).copied()) {
        Some(i) => RowView::new(MISSIONS[i].title, Widget::Link, true),
        None => RowView::new("", Widget::Plain, false),
    }
}

pub fn fav_target(p: usize, r: usize) -> Option<Fav> {
    (p == ROOT && r > 0)
        .then(|| visible_groups().get(r - 1).map(|g| Fav::Page(tabs::WORLD_BASE + g.page())))
        .flatten()
}

pub fn favoritable(p: usize, r: usize) -> bool {
    !(p == MISSION_PAGE || (p == ROOT && r == 0))
}

pub fn parent(p: usize) -> Parent {
    if p == ROOT {
        return Parent::Local { page: 0, row: HUB_ROW };
    }
    if p == MISSION_PAGE {
        return match selected() {
            Some(i) => {
                let g = MISSIONS[i].chapter.map_or(Group::Other, Group::Chapter);
                Parent::Local { page: g.page(), row: g.members().iter().position(|&x| x == i).unwrap_or(0) }
            }
            None => Parent::Local { page: ROOT, row: 0 },
        };
    }
    let row = Group::of_page(p).and_then(|g| visible_groups().iter().position(|v| *v == g)).map_or(0, |i| i + 1);
    Parent::Local { page: ROOT, row }
}

fn open(m: &mut Menu, page: usize) {
    m.nav.push((m.page, m.row));
    m.page = tabs::WORLD_BASE + page;
    m.row = 0;
    m.top = 0;
}

pub fn press(m: &mut Menu, p: usize, key: u32) {
    if key != ENTER {
        return;
    }
    if p == ROOT {
        if let Some(g) = m.row.checked_sub(1).and_then(|r| visible_groups().get(r).copied()) {
            open(m, g.page());
        }
    } else if p == MISSION_PAGE {
        if details().get(m.row) == Some(&Detail::Start)
            && let Some(i) = selected()
        {
            starter().press(&live::Live, i, START_ENABLED);
        }
    } else if let Some(i) = Group::of_page(p).and_then(|g| g.members().get(m.row).copied()) {
        SELECTED.store(i, Ordering::Relaxed);
        open(m, MISSION_PAGE);
    }
}

/// Fiber tick: samples the guard facts (throttled) and advances a running start.
pub fn tick() {
    let now = live::now_ms();
    let running = starter().running();
    if !(OPEN.load(Ordering::Relaxed) || running) {
        return;
    }
    if now.saturating_sub(LAST_SAMPLE.load(Ordering::Relaxed)) >= SAMPLE_MS {
        LAST_SAMPLE.store(now, Ordering::Relaxed);
        let snap = facts::sample(now);
        if !FACTS_LOGGED.swap(true, Ordering::Relaxed) {
            crate::log(format!("missions: guard facts {snap:?}"));
        }
    }
    starter().tick(&live::Live);
}

/// The World tab needs the script fiber while a Missions page is open or a
/// start is running.
pub fn wants_fiber() -> bool {
    OPEN.load(Ordering::Relaxed) || starter().running()
}

/// Called on every menu refresh: one read-only probe per opening of the page.
pub fn refresh(m: &Menu) {
    OPEN.store(owns(m.page.wrapping_sub(tabs::WORLD_BASE)), Ordering::Relaxed);
    if !OPEN.load(Ordering::Relaxed) {
        FACTS_LOGGED.store(false, Ordering::Relaxed);
    }
    let on = m.page == tabs::WORLD_BASE + ROOT;
    if on && !ON_PAGE.swap(true, Ordering::Relaxed) {
        probe::start_once();
    } else if !on {
        ON_PAGE.store(false, Ordering::Relaxed);
    }
}

pub fn set_base(base: usize) {
    probe::set_base(base);
}

#[cfg(test)]
pub(super) static TEST_LOCK: Mutex<()> = Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;
    use guard::{Refusal, Snapshot};
    use std::collections::HashSet;

    #[test]
    fn catalogue_is_consistent() {
        let mut nodes = HashSet::new();
        let mut keys = HashSet::new();
        let mut titles = HashSet::new();
        for m in MISSIONS {
            assert!(nodes.insert(m.node), "{:#x}", m.node);
            for n in m.also {
                assert!(nodes.insert(*n), "{n:#x}");
            }
            assert!(keys.insert(m.title_key), "{}", m.title);
            assert!(titles.insert(m.title), "{}", m.title);
            assert!(!m.title.is_empty() && m.title.is_ascii());
            assert!(m.chapter.is_none_or(|c| (1..=5).contains(&c)));
        }
        // Every mission sits in exactly one group; counts add up.
        let all: Vec<Group> = (1..=5u8).map(Group::Chapter).chain([Group::Other]).collect();
        let mut seen = vec![0usize; MISSIONS.len()];
        for g in &all {
            for i in g.members() {
                seen[i] += 1;
            }
        }
        assert!(seen.iter().all(|&n| n == 1));
        assert_eq!(all.iter().map(|g| g.members().len()).sum::<usize>(), MISSIONS.len());
        // Story order: chapters never go backwards.
        let ch: Vec<u8> = MISSIONS.iter().filter_map(|m| m.chapter).collect();
        assert!(ch.windows(2).all(|w| w[0] <= w[1]));
        assert_eq!(MISSIONS.len(), 94);
        assert_eq!(Group::Chapter(1).members().len(), 21);
    }

    #[test]
    fn title_keys_are_the_hash_of_the_game_ids_where_known() {
        // Mission titles in the game text are keyed by joaat of the script id.
        assert_eq!(crate::vehicle_tools::garage::owner::joaat("int_chase"), 0x03DA_4607);
        let gone_fishing = MISSIONS.iter().find(|m| m.title == "Gone Fishing").unwrap();
        assert_eq!(gone_fishing.title_key, 0x03DA_4607);
    }

    #[test]
    fn empty_groups_stay_hidden() {
        assert_eq!(visible_groups(), (1..=5u8).map(Group::Chapter).collect::<Vec<_>>());
        assert_eq!(count(OTHER_PAGE), 0);
        assert_eq!(count(ROOT), 1 + 5);
    }

    #[test]
    fn root_rows_show_active_state_and_counts() {
        let v = row_view(ROOT, 0);
        assert_eq!(v.label, "Active Mission");
        assert!(v.read_only);
        assert_eq!(v.widget, Widget::Choice { text: "Unknown".into() });
        let v = row_view(ROOT, 1);
        assert_eq!(v.label, "Chapter 1 (21)");
        assert_eq!(v.widget, Widget::Link);
        assert_eq!(fav_target(ROOT, 1), Some(Fav::Page(tabs::WORLD_BASE + ROOT + 1)));
        assert_eq!(fav_target(ROOT, 0), None);
        assert!(!favoritable(ROOT, 0) && favoritable(ROOT, 1) && !favoritable(MISSION_PAGE, 0));
    }

    #[test]
    fn start_is_off_and_the_real_environment_never_jumps() {
        let _g = TEST_LOCK.lock().unwrap();
        assert!(!START_ENABLED);
        *starter() = start::Starter::new();
        // Pressing with the switch off only reports; no backup thread, no jump.
        starter().press(&live::Live, 0, START_ENABLED);
        assert_eq!(starter().status_for(0), Some(start::Status::Disabled));
        assert!(!starter().running());
        assert!(!wants_fiber());
        // The real jump refuses, the controller is never ready, the guard refuses.
        assert_eq!(jump::request(&MISSIONS[0]), start::Jump::Unavailable("no verified story-flow jump"));
        assert_eq!(jump::controller_ready(), Some(false));
        assert!(guard::check(&Snapshot::EMPTY).is_err());
        *starter() = start::Starter::new();
    }

    #[test]
    fn navigation_breadcrumb_selection_and_back() {
        use crate::keys::{BACK, DOWN};
        let _g = TEST_LOCK.lock().unwrap();
        let mut m = Menu::fake();
        m.page = tabs::WORLD_BASE;
        m.row = HUB_ROW;
        assert_eq!(m.row_view(m.row).label, "Missions");
        m.press(ENTER);
        assert_eq!(m.page, tabs::WORLD_BASE + ROOT);
        assert_eq!(m.breadcrumb(), "MODS / WORLD / MISSIONS");
        m.press(DOWN);
        assert_eq!(m.row, 1);
        m.press(ENTER);
        assert_eq!(m.page, tabs::WORLD_BASE + ROOT + 1);
        assert_eq!(m.breadcrumb(), "MODS / WORLD / MISSIONS / CHAPTER 1");
        assert_eq!(m.row_view(0).label, MISSIONS[0].title);
        m.press(DOWN);
        m.press(ENTER);
        assert_eq!(m.page, tabs::WORLD_BASE + MISSION_PAGE);
        assert_eq!(m.breadcrumb(), "MODS / WORLD / MISSIONS / CHAPTER 1 / MISSION");
        assert_eq!(m.row_view(0).label, "Mission");
        assert_eq!(m.row_view(0).widget, Widget::Choice { text: MISSIONS[1].title.into() });
        assert_eq!(m.row_view(1).widget, Widget::Choice { text: "Chapter 1".into() });
        let start = m.row_view(2);
        assert_eq!((start.label.as_str(), start.available), ("Start Mission", false));
        m.row = 2;
        *starter() = start::Starter::new();
        m.press(ENTER);
        assert_eq!(m.row_view(3).label, "Status");
        assert_eq!(m.row_view(3).widget, Widget::Choice { text: "Starting is not available yet".into() });
        m.press(BACK);
        assert_eq!((m.page, m.row), (tabs::WORLD_BASE + ROOT + 1, 1));
        m.press(BACK);
        assert_eq!((m.page, m.row), (tabs::WORLD_BASE + ROOT, 1));
        m.press(BACK);
        assert_eq!((m.page, m.row), (tabs::WORLD_BASE, HUB_ROW));
    }

    #[test]
    fn search_favourites_and_tokens() {
        use crate::keys::{DOWN, FAV};
        let _g = TEST_LOCK.lock().unwrap();
        let mut m = Menu::fake();
        m.row = m.home_index("Search");
        m.press(ENTER);
        for c in "GONE FISHING".bytes() {
            assert!(m.type_key(c as u32));
        }
        m.press(DOWN);
        let found = (0..m.count()).any(|r| m.row_view(r).label == "Gone Fishing" && m.fav_target_at(r).is_some());
        assert!(found, "search misses the mission row");
        // Page tokens by name round-trip.
        for p in ROOT..ROOT + PAGE_COUNT {
            let t = Fav::Page(tabs::WORLD_BASE + p);
            let enc = t.encode().unwrap();
            assert_eq!(Fav::decode(&enc), Some(t), "{enc}");
        }
        // A chapter row can be favourited through the default identity.
        let mut m = Menu::fake();
        m.page = tabs::WORLD_BASE + ROOT + 1;
        m.row = 0;
        m.press(FAV);
        assert_eq!(m.favorites.len(), 1);
        // Detail page rows cannot.
        SELECTED.store(0, Ordering::Relaxed);
        m.page = tabs::WORLD_BASE + MISSION_PAGE;
        m.row = 0;
        m.press(FAV);
        assert_eq!(m.favorites.len(), 1);
    }

    #[test]
    fn preview_shots_open_populated_missions_pages() {
        let _g = TEST_LOCK.lock().unwrap();
        for (name, page, rows) in [
            ("world-missions", ROOT, 6),
            ("world-missions-de", ROOT, 6),
            ("world-missions-chapter", ROOT + 2, Group::Chapter(2).members().len()),
            ("world-missions-mission", MISSION_PAGE, 3),
        ] {
            let mut m = Menu::fake();
            let shot = crate::tabs::shots().into_iter().find(|s| s.name == name).unwrap();
            (shot.setup)(&mut m);
            assert_eq!(m.page, tabs::WORLD_BASE + page, "{name}");
            assert_eq!(m.count(), rows, "{name}");
            for r in 0..rows {
                assert!(!m.row_view(r).label.is_empty(), "{name} row {r}");
            }
        }
    }

    #[test]
    fn translations_exist_in_all_languages() {
        use crate::i18n::{Language, path_is_translated};
        let mut keys: Vec<String> = [
            "Missions", "Mission", "Chapter", "Other Missions", "Active Mission", "Start Mission", "Status",
            "Active", "None", "Unknown", "Start", "Press Enter again", "Starting is not available yet", "Start failed",
            "Started", "Story progress will change, press Enter again", "Backing up", "Backup failed", "Queued",
            "Jump accepted", "Offered in story", "Not started",
        ]
        .map(String::from)
        .into();
        keys.extend((1..=5).map(|n| format!("Chapter {n}")));
        keys.extend(Refusal::ALL.iter().map(|r| r.text().to_string()));
        keys.extend(start::Status::OTHER.iter().map(|s| s.text().to_string()));
        for lang in Language::ALL.into_iter().filter(|l| *l != Language::En) {
            for k in &keys {
                assert!(path_is_translated(lang, k), "{} misses {k:?}", lang.code());
            }
        }
    }
}
