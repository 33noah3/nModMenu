//! Missions pages (main menu entry after World, hosted by the World tab): browse the story missions by chapter.
//! Browsing never changes game state. Starting a mission (confirm, guard, hold
//! saves, automatic save backup, guard again, jump) needs ViceHook's story-flow
//! exports (`vh`); without them (older ViceHook, unknown game build) the Start
//! row stays greyed and only reports why.
mod backup;
mod catalogue;
mod confirm;
mod facts;
mod guard;
mod live;
mod probe;
mod start;
mod vh;

use crate::{
    core::tab::*,
    keys::ENTER,
    menu::{Fav, Menu},
    tabs,
};
use catalogue::{MISSIONS, Mission};
use start::Env;
use std::sync::{
    Mutex,
    atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering},
};
use vh::{Api, Avail};

/// First local page of this module inside the World tab.
pub const ROOT: usize = 12;
/// Root, five chapter pages, Other Missions, Mission.
pub const PAGE_COUNT: usize = 8;
const OTHER_PAGE: usize = ROOT + 6;
const MISSION_PAGE: usize = ROOT + 7;

#[cfg(test)]
pub(crate) fn titles() -> impl Iterator<Item = &'static str> {
    MISSIONS.iter().map(|m| m.title)
}

/// The longest Status texts the page shows, for the row-width test in `ui`.
#[cfg(test)]
pub(crate) fn longest_status_texts() -> Vec<&'static str> {
    start::Status::OTHER.iter().map(|s| s.text()).chain(guard::Refusal::ALL.iter().map(|r| r.text())).collect()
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
static LAST_WATCH: AtomicU64 = AtomicU64::new(0);
/// The mission flag is watched this often on every page and with the menu closed.
const WATCH_MS: u64 = 1000;
/// Guard facts and ViceHook availability are read at most this often (never per frame).
const SAMPLE_MS: u64 = 500;
/// Active story nodes (a heap search in ViceHook) are read this often while a page is open.
const ACTIVE_MS: u64 = 4000;
/// Older node lists are not shown.
const ACTIVE_STALE_MS: u64 = 10_000;
/// 0 not checked yet, 1 ready, 2 ViceHook too old, 3 unsupported here.
static AVAIL: AtomicU8 = AtomicU8::new(0);
static LAST_ACTIVE: AtomicU64 = AtomicU64::new(0);
static ACTIVE: Mutex<Option<(u64, Vec<u32>)>> = Mutex::new(None);

fn check_avail() -> Avail {
    let a = vh::availability(&vh::Real);
    AVAIL.store(a as u8 + 1, Ordering::Relaxed);
    a
}

/// Start is possible: ViceHook exports, a known build, no earlier script fault.
fn start_ready() -> bool {
    AVAIL.load(Ordering::Relaxed) == Avail::Ready as u8 + 1 && !starter().faulted()
}

/// "Active" or "Offered" while the mission's story node is active; nothing otherwise.
fn story_text(i: usize) -> Option<&'static str> {
    let g = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
    let (at, nodes) = g.as_ref()?;
    if live::now_ms().saturating_sub(*at) > ACTIVE_STALE_MS || !live::holds_node(nodes, &MISSIONS[i]) {
        return None;
    }
    Some(if probe::live_flag() == Some(1) { "Active" } else { "Offered" })
}

/// Story nodes seen active recently by the page's own sampling; `None` when
/// unknown (never read, or too old).
fn fresh_active_nodes() -> Option<Vec<u32>> {
    let g = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
    let (at, nodes) = g.as_ref()?;
    (live::now_ms().saturating_sub(*at) <= ACTIVE_STALE_MS).then(|| nodes.clone())
}

/// Warning rule for the first Enter: starting this mission may leave characters
/// missing. No warning only when the story offers this very mission, or it is a
/// chapter mission later in story order than every offered chapter mission.
/// Everything else warns: earlier or in between (parallel offers), Other Missions
/// (no story order), nothing offered, or active nodes unknown. Wrong when the
/// story offers missions out of catalogue order, or the node list lags behind.
fn warn_missing(i: usize, active: Option<&[u32]>) -> bool {
    let Some(nodes) = active else { return true };
    let offered = |k: usize| live::holds_node(nodes, &MISSIONS[k]);
    if offered(i) {
        return false;
    }
    let latest = (0..MISSIONS.len()).filter(|&k| MISSIONS[k].chapter.is_some() && offered(k)).max();
    !(MISSIONS[i].chapter.is_some() && latest.is_some_and(|l| i > l))
}

pub(super) fn may_miss_characters(i: usize) -> bool {
    warn_missing(i, fresh_active_nodes().as_deref())
}

fn starter() -> std::sync::MutexGuard<'static, start::Starter> {
    STARTER.lock().unwrap_or_else(|e| e.into_inner())
}

fn selected() -> Option<usize> {
    Some(SELECTED.load(Ordering::Relaxed)).filter(|&i| i < MISSIONS.len())
}

/// Status value: the stored result of the last Start press, or the live wait
/// ("Ready in 12 s") while the 30 s pause runs. Nothing once the wait is over.
fn status_for(i: usize) -> Option<String> {
    let stored = starter().status_for(i);
    match stored {
        Some(start::Status::Refused(guard::Refusal::Cooldown)) => facts::cooldown_text(live::now_ms()),
        Some(s) => Some(s.text().to_string()),
        None if start_ready() => facts::cooldown_text(live::now_ms()),
        None => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Detail {
    Title,
    Chapter,
    Start,
    Status,
    Story,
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
    // Last, so the Start row never moves when it appears.
    if story_text(i).is_some() {
        rows.push(Detail::Story);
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
            Detail::Start => RowView::new("Start Mission", Widget::Action { verb: "Start" }, start_ready()),
            Detail::Status => info("Status", selected().and_then(status_for).unwrap_or_default()),
            Detail::Story => info("Story", selected().and_then(story_text).unwrap_or("")),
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
        return Parent::Home;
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
            starter().press(&live::Live::real(), i);
        }
    } else if let Some(i) = Group::of_page(p).and_then(|g| g.members().get(m.row).copied()) {
        SELECTED.store(i, Ordering::Relaxed);
        open(m, MISSION_PAGE);
    }
}

/// Fiber tick: availability, guard facts and active nodes (all throttled, never
/// per frame) and the running start.
pub fn tick() {
    let now = live::now_ms();
    watch_flag(now, &|| {
        probe::verify_flag_layout();
        probe::live_flag()
    });
    let running = starter().running();
    if !(OPEN.load(Ordering::Relaxed) || running) {
        return;
    }
    if now.saturating_sub(LAST_SAMPLE.load(Ordering::Relaxed)) >= SAMPLE_MS && !running {
        // While a start runs it asks for what it needs itself (fewer heap searches).
        LAST_SAMPLE.store(now, Ordering::Relaxed);
        LAST_WATCH.store(now, Ordering::Relaxed); // the sample reads the flag too
        let ready = check_avail() == Avail::Ready;
        let snap = facts::sample(now);
        if !FACTS_LOGGED.swap(true, Ordering::Relaxed) {
            crate::log(format!("missions: guard facts {snap:?} vicehook={ready}"));
        }
        if ready && now.saturating_sub(LAST_ACTIVE.load(Ordering::Relaxed)) >= ACTIVE_MS {
            LAST_ACTIVE.store(now, Ordering::Relaxed);
            let nodes = vh::Real.active_nodes();
            *ACTIVE.lock().unwrap_or_else(|e| e.into_inner()) = nodes.map(|n| (now, n));
        }
    }
    starter().tick(&live::Live::real());
}

/// Feeds the 30 s pause from the flag byte alone, about once a second, whatever
/// page is open (or none). `read` is two small reads of the game's memory (code
/// check and the byte); no natives, no snapshot, no thread. Without a verified
/// layout it yields nothing, which restarts the pause (fail closed).
fn watch_flag(now: u64, read: &dyn Fn() -> Option<u8>) {
    if now.saturating_sub(LAST_WATCH.load(Ordering::Relaxed)) < WATCH_MS {
        return;
    }
    LAST_WATCH.store(now, Ordering::Relaxed);
    facts::observe_flag(now, read());
}

/// ViceHook attached: look up its story exports (all optional).
pub fn init_fiber(vh_module: windows::Win32::Foundation::HMODULE) {
    vh::init(vh_module);
}

/// ViceHook unloads this module: let the saves go at once (script thread).
pub fn unload() {
    let live = live::Live::real();
    match STARTER.try_lock() {
        Ok(mut s) => s.abort(&live),
        Err(_) => live.release(0),
    }
}

/// The World tab needs the script fiber while a Missions page is open or a
/// start is running, and from the game's start when the loaded ViceHook can
/// start missions at all: the mission flag is watched meanwhile (see `watch_flag`).
pub fn wants_fiber() -> bool {
    OPEN.load(Ordering::Relaxed) || starter().running() || vh::installed()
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
    fn without_vicehook_exports_start_only_reports() {
        let _g = TEST_LOCK.lock().unwrap();
        *starter() = start::Starter::new();
        AVAIL.store(0, Ordering::Relaxed);
        // The test process has no ViceHook (like 0.3.4): nothing is held, backed up or jumped.
        assert_eq!(check_avail(), Avail::NeedsViceHook);
        assert!(!start_ready());
        starter().press(&live::Live::real(), 0);
        assert_eq!(starter().status_for(0), Some(start::Status::NeedsViceHook));
        assert!(!starter().running());
        assert!(!wants_fiber());
        assert!(guard::check(&Snapshot::EMPTY).is_err());
        // Menu unload with nothing running is harmless.
        unload();
        *starter() = start::Starter::new();
        AVAIL.store(0, Ordering::Relaxed);
    }

    fn fresh_watch() {
        facts::reset_for_test();
        LAST_WATCH.store(0, Ordering::Relaxed);
        OPEN.store(false, Ordering::Relaxed);
    }

    #[test]
    fn the_flag_is_watched_once_a_second_with_no_page_open() {
        use std::cell::Cell;
        let _g = TEST_LOCK.lock().unwrap();
        fresh_watch();
        let reads = Cell::new(0u32);
        let off = || {
            reads.set(reads.get() + 1);
            Some(0u8)
        };
        let t0 = 1_000_000;
        // A fiber tick every 100 ms for 31 s: one read per second, nothing else.
        for k in 0..=310 {
            watch_flag(t0 + k * 100, &off);
        }
        assert_eq!(reads.get(), 32);
        assert!(!OPEN.load(Ordering::Relaxed) && !starter().running());
        // The wait ran down in the background: 30 s after the first look it is over.
        assert_eq!(facts::cooldown_text(t0 + 100), Some("Ready in 30 s".into()));
        assert_eq!(facts::cooldown_text(t0 + 20_000), Some("Ready in 10 s".into()));
        assert_eq!(facts::cooldown_text(t0 + 30_000), None);
        // A mission seen restarts it when it ends; no countdown while it runs.
        let on = || Some(1u8);
        watch_flag(t0 + 32_000, &on);
        assert_eq!(facts::cooldown_text(t0 + 32_500), None);
        watch_flag(t0 + 33_000, &off);
        assert_eq!(facts::cooldown_text(t0 + 33_000), Some("Ready in 30 s".into()));
        // Seen again every second, it runs out 30 s after the end.
        for k in 34..=63 {
            watch_flag(t0 + k * 1000, &off);
        }
        assert_eq!(facts::cooldown_text(t0 + 62_999), Some("Ready in 1 s".into()));
        assert_eq!(facts::cooldown_text(t0 + 63_000), None);
        // A blind gap (no ticks for more than 3 s) starts it over; so does an unreadable flag.
        watch_flag(t0 + 70_000, &off);
        assert_eq!(facts::cooldown_text(t0 + 70_000), Some("Ready in 30 s".into()));
        let unknown = || None;
        watch_flag(t0 + 71_000, &off);
        watch_flag(t0 + 72_000, &unknown);
        assert_eq!(facts::cooldown_text(t0 + 72_000), None);
        watch_flag(t0 + 73_000, &off);
        assert_eq!(facts::cooldown_text(t0 + 73_000), Some("Ready in 30 s".into()));
        fresh_watch();
    }

    #[test]
    fn status_shows_the_live_wait_and_returns_to_normal_by_itself() {
        let _g = TEST_LOCK.lock().unwrap();
        fresh_watch();
        *starter() = start::Starter::new();
        // Start possible: a wait that runs shows as the Status value, no press needed.
        AVAIL.store(Avail::Ready as u8 + 1, Ordering::Relaxed);
        SELECTED.store(1, Ordering::Relaxed);
        let now = live::now_ms();
        facts::note_jump(now);
        let text = status_for(1).expect("wait is shown");
        assert!(text.starts_with("Ready in ") && text.ends_with(" s"), "{text}");
        assert!(details().contains(&Detail::Status));
        assert_eq!(row_view(MISSION_PAGE, 3).label, "Status");
        // No wait running (the countdown running out is covered by `facts::cooldown_text`
        // above): the row is gone again by itself.
        facts::reset_for_test();
        assert_eq!(status_for(1), None);
        assert!(!details().contains(&Detail::Status));
        // A refusal for the wait stores no text of its own: it is the live countdown.
        facts::note_jump(live::now_ms());
        assert!(status_for(1).is_some());
        AVAIL.store(0, Ordering::Relaxed);
        assert_eq!(status_for(1), None);
        facts::reset_for_test();
    }

    #[test]
    fn warning_rule_offered_later_earlier_and_unknown() {
        let node = |i: usize| MISSIONS[i].node;
        let nodes = [node(10)];
        // Offered in the story: the old text.
        assert!(!warn_missing(10, Some(&nodes)));
        // Later than everything offered: no warning. Earlier: warning.
        assert!(!warn_missing(11, Some(&nodes)) && !warn_missing(40, Some(&nodes)));
        assert!(warn_missing(1, Some(&nodes)) && warn_missing(9, Some(&nodes)));
        // Two offered at once: between them is ambiguous, so it warns.
        let two = [node(10), node(15)];
        assert!(!warn_missing(15, Some(&two)) && !warn_missing(10, Some(&two)));
        assert!(warn_missing(12, Some(&two)) && warn_missing(3, Some(&two)));
        assert!(!warn_missing(16, Some(&two)));
        // A second node of the mission counts as offered too.
        let also = MISSIONS.iter().position(|m| !m.also.is_empty()).unwrap();
        assert!(!warn_missing(also, Some(&[MISSIONS[also].also[0]])));
        // Nothing offered or no list at all: unknown position, so it warns.
        assert!(warn_missing(10, Some(&[])) && warn_missing(10, None));
        assert!(warn_missing(10, Some(&[0xDEAD_BEEF])));
    }

    #[test]
    fn the_warning_reads_the_menus_own_fresh_node_list_only() {
        let _g = TEST_LOCK.lock().unwrap();
        *ACTIVE.lock().unwrap() = None;
        assert!(may_miss_characters(5));
        *ACTIVE.lock().unwrap() = Some((live::now_ms(), vec![MISSIONS[5].node]));
        assert!(!may_miss_characters(5) && !may_miss_characters(6) && may_miss_characters(4));
        // An old list is unknown again.
        if live::now_ms() > ACTIVE_STALE_MS {
            *ACTIVE.lock().unwrap() = Some((live::now_ms() - ACTIVE_STALE_MS - 1, vec![MISSIONS[5].node]));
            assert!(may_miss_characters(5));
        }
        *ACTIVE.lock().unwrap() = None;
    }

    #[test]
    fn active_story_node_shows_active_or_offered_only() {
        let _g = TEST_LOCK.lock().unwrap();
        *starter() = start::Starter::new();
        SELECTED.store(1, Ordering::Relaxed);
        let rows = |n| (0..n).map(|r| row_view(MISSION_PAGE, r).label).collect::<Vec<_>>();
        assert_eq!(rows(count(MISSION_PAGE)), ["Mission", "Chapter", "Start Mission"]);
        *ACTIVE.lock().unwrap() = Some((live::now_ms(), vec![MISSIONS[1].node]));
        // No mission flag readable in tests: not "Active", so it is offered.
        assert_eq!(story_text(1), Some("Offered"));
        assert_eq!(story_text(2), None);
        let n = count(MISSION_PAGE);
        assert_eq!(rows(n), ["Mission", "Chapter", "Start Mission", "Story"]);
        assert_eq!(row_view(MISSION_PAGE, 3).widget, Widget::Choice { text: "Offered".into() });
        // Stale lists are not shown.
        *ACTIVE.lock().unwrap() = Some((live::now_ms().saturating_sub(ACTIVE_STALE_MS + 1), vec![MISSIONS[1].node]));
        if live::now_ms() > ACTIVE_STALE_MS {
            assert_eq!(story_text(1), None);
        }
        *ACTIVE.lock().unwrap() = None;
        assert_eq!(story_text(1), None);
    }

    #[test]
    fn navigation_breadcrumb_selection_and_back() {
        use crate::keys::{BACK, DOWN};
        let _g = TEST_LOCK.lock().unwrap();
        let mut m = Menu::fake();
        m.row = m.home_index("Missions");
        let home_row = m.row;
        assert_eq!(m.home_index("World") + 1, home_row);
        m.press(ENTER);
        assert_eq!(m.page, tabs::WORLD_BASE + ROOT);
        assert_eq!(m.breadcrumb(), "MODS / MISSIONS");
        m.press(DOWN);
        assert_eq!(m.row, 1);
        m.press(ENTER);
        assert_eq!(m.page, tabs::WORLD_BASE + ROOT + 1);
        assert_eq!(m.breadcrumb(), "MODS / MISSIONS / CHAPTER 1");
        assert_eq!(m.row_view(0).label, MISSIONS[0].title);
        m.press(DOWN);
        m.press(ENTER);
        assert_eq!(m.page, tabs::WORLD_BASE + MISSION_PAGE);
        assert_eq!(m.breadcrumb(), "MODS / MISSIONS / CHAPTER 1 / MISSION");
        assert_eq!(m.row_view(0).label, "Mission");
        assert_eq!(m.row_view(0).widget, Widget::Choice { text: MISSIONS[1].title.into() });
        assert_eq!(m.row_view(1).widget, Widget::Choice { text: "Chapter 1".into() });
        let start = m.row_view(2);
        assert_eq!((start.label.as_str(), start.available), ("Start Mission", false));
        m.row = 2;
        *starter() = start::Starter::new();
        m.press(ENTER);
        assert_eq!(m.row_view(3).label, "Status");
        assert_eq!(m.row_view(3).widget, Widget::Choice { text: "Newer ViceHook required".into() });
        m.press(BACK);
        assert_eq!((m.page, m.row), (tabs::WORLD_BASE + ROOT + 1, 1));
        m.press(BACK);
        assert_eq!((m.page, m.row), (tabs::WORLD_BASE + ROOT, 1));
        m.press(BACK);
        assert_eq!((m.page, m.row), (crate::menu::HOME_PAGE, home_row));
        assert!(m.nav.is_empty());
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
    fn missions_is_its_own_main_entry_right_after_world() {
        use crate::menu::{Entry, HOME_PAGE};
        let _g = TEST_LOCK.lock().unwrap();
        let m = Menu::fake();
        let labels: Vec<&str> = (0..m.home_count()).map(|r| m.home_name(r)).collect();
        let w = labels.iter().position(|l| *l == "World").unwrap();
        assert_eq!(labels[w + 1], "Missions");
        assert_eq!(labels.iter().filter(|l| **l == "Missions").count(), 1);
        assert!(w + 1 < m.home_menu_start(), "Missions belongs to Browse, not to the menu area");
        assert_eq!(m.home_enter_page(w), Some(tabs::WORLD_BASE));
        assert_eq!(m.home_enter_page(w + 1), Some(tabs::WORLD_BASE + ROOT));
        assert_eq!(m.fav_target_at(w + 1), Some(Fav::Page(tabs::WORLD_BASE + ROOT)));
        assert_eq!(m.row_view(w + 1).widget, Widget::Link);
        // The World page keeps every other row, section and order.
        let mut m = Menu::fake();
        m.page = tabs::WORLD_BASE;
        let mut shown = Vec::new();
        for e in m.entries() {
            match e {
                Entry::Header(h) => shown.push(format!("# {h}")),
                Entry::Row(r) => shown.push(m.row_view(r).label),
            }
        }
        assert_eq!(
            shown,
            [
                "# Environment", "Time", "Weather", "# People & Traffic", "Bodyguards", "Traffic & Population",
                "# Tools", "Physics", "ESP", "Clean Up", "Filters", "# Create", "Spawner",
            ]
        );
        assert_eq!(m.page_name(), "World");
        assert_eq!(m.breadcrumb(), "MODS / WORLD");
        assert_eq!(m.parent_of(m.page), (HOME_PAGE, w));
    }

    #[test]
    fn headings_follow_the_other_main_entries() {
        let headings: Vec<&str> = (ROOT..ROOT + PAGE_COUNT).map(|p| crate::tabs::world::TAB.pages()[p].heading).collect();
        assert_eq!(
            headings,
            [
                "MODS / MISSIONS", "MISSIONS / CHAPTER 1", "MISSIONS / CHAPTER 2", "MISSIONS / CHAPTER 3",
                "MISSIONS / CHAPTER 4", "MISSIONS / CHAPTER 5", "MISSIONS / OTHER MISSIONS", "MISSIONS / MISSION",
            ]
        );
    }

    #[test]
    fn back_from_every_missions_page_ends_on_the_main_menu_row() {
        use crate::keys::BACK;
        use crate::menu::HOME_PAGE;
        let _g = TEST_LOCK.lock().unwrap();
        let mut m = Menu::fake();
        let home_row = m.home_index("Missions");
        // Entered from the main menu: root, chapter, mission, and all the way back.
        m.row = home_row;
        m.press(ENTER);
        assert_eq!((m.page, m.row), (tabs::WORLD_BASE + ROOT, 0));
        for chapter in 1..=5usize {
            m.row = chapter;
            m.press(ENTER);
            assert_eq!(m.page, tabs::WORLD_BASE + ROOT + chapter);
            m.row = 0;
            m.press(ENTER);
            assert_eq!(m.page, tabs::WORLD_BASE + MISSION_PAGE);
            m.press(BACK);
            assert_eq!((m.page, m.row), (tabs::WORLD_BASE + ROOT + chapter, 0));
            m.press(BACK);
            assert_eq!((m.page, m.row), (tabs::WORLD_BASE + ROOT, chapter));
        }
        m.press(BACK);
        assert_eq!((m.page, m.row), (HOME_PAGE, home_row));
        // Pages reached without a history (favourite, saved page) still back out the same way.
        for p in ROOT..ROOT + PAGE_COUNT {
            let mut m = Menu::fake();
            SELECTED.store(0, Ordering::Relaxed);
            m.page = tabs::WORLD_BASE + p;
            let mut hops = 0;
            while m.page != HOME_PAGE {
                m.press(BACK);
                hops += 1;
                assert!(hops <= 3, "page {p} does not reach the main menu");
                if m.page == tabs::WORLD_BASE {
                    panic!("page {p} backs out into World");
                }
            }
            assert_eq!(m.row, home_row, "page {p}");
        }
    }

    #[test]
    fn favourites_and_search_open_missions_and_back_like_other_entries() {
        use crate::keys::{BACK, DOWN};
        use crate::menu::{HOME_PAGE, decode_favorites, encode_favorites};
        let _g = TEST_LOCK.lock().unwrap();
        // Tokens saved by earlier versions (pages kept their names) stay valid.
        let old = decode_favorites("page:Missions,page:Chapter 1,page:Other Missions");
        assert_eq!(
            old,
            [ROOT, ROOT + 1, OTHER_PAGE].map(|p| Fav::Page(tabs::WORLD_BASE + p))
        );
        assert_eq!(encode_favorites(&old), "page:Missions,page:Chapter 1,page:Other Missions");
        // A saved Missions favourite opens the root; Back returns to Favorites, then the main menu.
        let mut m = Menu::fake();
        m.favorites = vec![Fav::Page(tabs::WORLD_BASE + ROOT)];
        let home_fav = m.home_index("Favorites");
        m.row = home_fav;
        m.press(ENTER);
        let fav_page = m.page;
        m.row = 0;
        m.press(ENTER);
        assert_eq!(m.page, tabs::WORLD_BASE + ROOT);
        m.press(BACK);
        assert_eq!((m.page, m.row), (fav_page, 0));
        m.press(BACK);
        assert_eq!((m.page, m.row), (HOME_PAGE, home_fav));
        // Search finds the root and opens it; Back returns to the search page.
        let mut m = Menu::fake();
        let home_search = m.home_index("Search");
        m.row = home_search;
        m.press(ENTER);
        let search_page = m.page;
        for c in "MISSIONS".bytes() {
            assert!(m.type_key(c as u32));
        }
        m.press(DOWN);
        m.row = (0..m.count())
            .find(|&r| m.fav_target_at(r) == Some(Fav::Page(tabs::WORLD_BASE + ROOT)))
            .expect("search misses the Missions page");
        m.press(ENTER);
        assert_eq!(m.page, tabs::WORLD_BASE + ROOT);
        m.press(BACK);
        assert_eq!(m.page, search_page);
    }

    #[test]
    fn translations_exist_in_all_languages() {
        use crate::i18n::{Language, path_is_translated};
        let mut keys: Vec<String> = [
            "Missions", "Mission", "Chapter", "Other Missions", "Active Mission", "Start Mission", "Status",
            "Active", "None", "Unknown", "Start", "Press Enter again", "Story", "Offered", "Start failed",
            "Started", "Story progress will change, press Enter again", "Backing up", "Backup failed",
            "Jump accepted", "Offered in story", "Not started", "Ready in",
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
