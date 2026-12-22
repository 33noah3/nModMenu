//! Missions pages (World > Missions): browse the story missions by chapter.
//! Browsing never changes game state. Starting a mission is compiled but
//! switched off (`START_ENABLED`): no verified way to start or replay a mission
//! exists yet, and nothing is written to story state.
mod catalogue;
mod confirm;
mod guard;
mod probe;

use crate::{
    core::tab::*,
    keys::ENTER,
    menu::{Fav, Menu},
    tabs,
};
use catalogue::{MISSIONS, Mission};
use guard::{Refusal, Snapshot};
use std::sync::{
    Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

/// Start/Replay switch. Keep off until an in-game run proves a start
/// mechanism and that the save is untouched (see the module notes).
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
static STATUS: Mutex<Option<(usize, &'static str)>> = Mutex::new(None);
static CONFIRM: Mutex<confirm::Confirm> = Mutex::new(confirm::Confirm::new());
static ON_PAGE: AtomicBool = AtomicBool::new(false);

fn selected() -> Option<usize> {
    Some(SELECTED.load(Ordering::Relaxed)).filter(|&i| i < MISSIONS.len())
}

fn status_for(i: usize) -> Option<&'static str> {
    STATUS.lock().unwrap().filter(|(m, _)| *m == i).map(|(_, s)| s)
}

fn set_status(i: usize, s: &'static str) {
    *STATUS.lock().unwrap() = Some((i, s));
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
            start_pressed(i);
        }
    } else if let Some(i) = Group::of_page(p).and_then(|g| g.members().get(m.row).copied()) {
        SELECTED.store(i, Ordering::Relaxed);
        open(m, MISSION_PAGE);
    }
}

// ---- Start / Replay (disabled) ------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    Disabled,
    Refused(Refusal),
    Armed,
    Started,
    Failed(&'static str),
}

impl Outcome {
    fn status(self) -> &'static str {
        match self {
            Outcome::Disabled => "Starting is not available yet",
            Outcome::Refused(r) => r.text(),
            Outcome::Armed => "Press Enter again",
            Outcome::Started => "Started",
            Outcome::Failed(_) => "Start failed",
        }
    }
}

/// No mechanism to start or replay a story mission is proven, so nothing is
/// called and nothing is written. Never replace this with a guess.
fn launch(_mission: &Mission) -> Result<(), &'static str> {
    Err("no verified start mechanism")
}

/// Safe-state facts. Only what a guarded read can establish is filled in; the
/// rest stays unknown, which refuses.
fn snapshot() -> Snapshot {
    Snapshot {
        layout_ok: probe::layout_verified(),
        mission_active: match probe::live_flag() {
            Some(0) => Some(false),
            Some(1) => Some(true),
            _ => None,
        },
        ..Snapshot::default()
    }
}

fn activate(
    mission: usize,
    enabled: bool,
    snap: &Snapshot,
    now_ms: u64,
    confirm: &mut confirm::Confirm,
    launch: impl FnOnce(&Mission) -> Result<(), &'static str>,
) -> Outcome {
    if !enabled {
        return Outcome::Disabled;
    }
    if let Err(why) = guard::check(snap) {
        confirm.clear();
        return Outcome::Refused(why);
    }
    match confirm.press(mission, now_ms) {
        confirm::Step::Armed => Outcome::Armed,
        confirm::Step::Confirmed => match launch(&MISSIONS[mission]) {
            Ok(()) => Outcome::Started,
            Err(e) => Outcome::Failed(e),
        },
    }
}

fn now_ms() -> u64 {
    static T0: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    T0.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
}

fn start_pressed(i: usize) {
    let out = activate(i, START_ENABLED, &snapshot(), now_ms(), &mut CONFIRM.lock().unwrap(), launch);
    set_status(i, out.status());
    let mission = &MISSIONS[i];
    let (step, result) = match out {
        Outcome::Disabled => ("disabled", "none".to_string()),
        Outcome::Refused(r) => ("refused", format!("{r:?}")),
        Outcome::Armed => ("armed", "waiting".into()),
        Outcome::Started => ("launch", "ok".into()),
        Outcome::Failed(e) => ("launch", format!("failed: {e}")),
    };
    crate::log(format!(
        "missions: start mission={:#010X} node={:#010X} step={step} result={result}",
        mission.title_key, mission.node
    ));
}

/// Called on every menu refresh: one read-only probe per opening of the page.
pub fn refresh(m: &Menu) {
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
    fn start_is_disabled_and_confirm_flow_works_when_enabled() {
        assert!(!START_ENABLED);
        let good = Snapshot {
            layout_ok: Some(true),
            mission_active: Some(false),
            cutscene: Some(false),
            player_down: Some(false),
            loading: Some(false),
            swapped_model: Some(false),
            right_protagonist: Some(true),
            save_in_progress: Some(false),
        };
        let mut c = confirm::Confirm::new();
        let no_launch = |_: &Mission| -> Result<(), &'static str> { panic!("must not launch") };
        assert_eq!(activate(0, false, &good, 0, &mut c, no_launch), Outcome::Disabled);
        // Enabled in a test only: first press arms, a refusal in between disarms.
        assert_eq!(activate(0, true, &good, 0, &mut c, no_launch), Outcome::Armed);
        let mut busy = good;
        busy.cutscene = Some(true);
        assert_eq!(activate(0, true, &busy, 1, &mut c, no_launch), Outcome::Refused(Refusal::Cutscene));
        assert_eq!(activate(0, true, &good, 2, &mut c, no_launch), Outcome::Armed);
        assert_eq!(activate(0, true, &good, 2 + confirm::WINDOW_MS + 1, &mut c, no_launch), Outcome::Armed);
        let mut calls = 0;
        assert_eq!(activate(0, true, &good, 2 + confirm::WINDOW_MS + 2, &mut c, |m| { calls += 1; assert_eq!(m.title, MISSIONS[0].title); Ok(()) }), Outcome::Started);
        assert_eq!(calls, 1);
        assert_eq!(activate(0, true, &good, 9999, &mut c, no_launch), Outcome::Armed);
        assert_eq!(activate(0, true, &good, 10000, &mut c, |_| Err("x")), Outcome::Failed("x"));
        // The shipped launcher never claims success.
        assert!(launch(&MISSIONS[0]).is_err());
        // Without any facts the real snapshot refuses.
        assert!(guard::check(&snapshot()).is_err());
        for o in [Outcome::Disabled, Outcome::Armed, Outcome::Started, Outcome::Failed("x")] {
            assert!(!o.status().is_empty());
        }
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
            "Started",
        ]
        .map(String::from)
        .into();
        keys.extend((1..=5).map(|n| format!("Chapter {n}")));
        keys.extend(Refusal::ALL.iter().map(|r| r.text().to_string()));
        for lang in Language::ALL.into_iter().filter(|l| *l != Language::En) {
            for k in &keys {
                assert!(path_is_translated(lang, k), "{} misses {k:?}", lang.code());
            }
        }
    }
}
