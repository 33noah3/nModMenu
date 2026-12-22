//! ViceHook's story-flow exports (SDK 0.29.2, build 1.0.2.1). All eight are
//! optional and looked up by name, so an older ViceHook (0.3.4 has none of them)
//! only switches the story start off. Calls that need the script fiber are
//! marked; every other part of the menu works without any of this.
use std::{
    ffi::{CString, c_char, c_int},
    sync::{
        OnceLock,
        atomic::{AtomicU8, Ordering},
    },
};
use windows::{
    Win32::{
        Foundation::HMODULE,
        System::LibraryLoader::{GetModuleHandleW, GetProcAddress},
    },
    core::{s, w},
};

/// `holdGameSaves` answer when neither save native could be hooked (or off the script thread).
pub const HOLD_FAILED: u32 = u32::MAX;
/// Exports that must all work for a start (names are also `getHookFeature` names).
const FEATURES: [&str; 4] = ["flowRun", "getFlowState", "getFlowActiveNodes", "holdGameSaves"];

/// SDK `VhFlow`, 16 bytes for good (STABILITY.md).
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct VhFlow {
    running: i32,
    ticking: i32,
    busy: i32,
    active_nodes: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FlowState {
    pub running: bool,
    pub ticking: bool,
    pub busy: bool,
}

impl FlowState {
    /// The controller can take a jump: running, ticking, not busy.
    pub fn ready(self) -> bool {
        self.running && self.ticking && !self.busy
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Avail {
    Ready,
    /// An export is missing: the installed ViceHook is too old.
    NeedsViceHook,
    /// Exports exist but the game build is unknown or a feature cannot work here.
    Unsupported,
}

/// The ViceHook side; faked in tests.
pub trait Api {
    /// All eight exports were found.
    fn complete(&self) -> bool;
    fn story_known(&self) -> bool;
    /// `getHookFeature`: 1 works, 0 cannot work here, -1 not an export.
    fn feature(&self, name: &str) -> i32;
    /// Script fiber. `None` when ViceHook cannot read it (retry later).
    fn flow_state(&self) -> Option<FlowState>;
    /// Script fiber. `None` when unreadable.
    fn active_nodes(&self) -> Option<Vec<u32>>;
    /// Script fiber. `(no output line was an error, output text)`.
    fn flow_run(&self, line: &str) -> (bool, String);
    /// Script fiber. Bits of saves waiting, or `HOLD_FAILED`; 0 ms lets go.
    fn hold(&self, ms: u32) -> u32;
    fn drop_held(&self, bits: u32);
    /// 1 queued or being written, 0 not, -1 cannot tell.
    fn autosave_running(&self) -> i32;
}

pub fn availability(api: &dyn Api) -> Avail {
    if !api.complete() {
        Avail::NeedsViceHook
    } else if !api.story_known() || FEATURES.iter().any(|f| api.feature(f) != 1) {
        Avail::Unsupported
    } else {
        Avail::Ready
    }
}

pub fn controller_ready(api: &dyn Api) -> Option<bool> {
    api.flow_state().map(FlowState::ready)
}

pub fn autosave_running(api: &dyn Api) -> Option<bool> {
    match api.autosave_running() {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

type FlowRun = unsafe extern "C-unwind" fn(*const c_char, *mut c_char, c_int) -> c_int;
type FlowStateFn = unsafe extern "C-unwind" fn(*mut VhFlow) -> c_int;
type ActiveNodes = unsafe extern "C-unwind" fn(*mut u32, c_int) -> c_int;
type Known = unsafe extern "C-unwind" fn() -> u8;
type Feature = unsafe extern "C-unwind" fn(*const c_char) -> c_int;
type Hold = unsafe extern "C-unwind" fn(u32) -> u32;
type Drop_ = unsafe extern "C-unwind" fn(u32);
type Autosave = unsafe extern "C-unwind" fn() -> c_int;

struct Table {
    flow_run: FlowRun,
    flow_state: FlowStateFn,
    active_nodes: ActiveNodes,
    known: Known,
    feature: Feature,
    hold: Hold,
    drop_held: Drop_,
    autosave: Autosave,
}

static TABLE: OnceLock<Option<Table>> = OnceLock::new();

/// 0 not looked up yet, 1 the loaded ViceHook has `flowRun`, 2 it has not.
static INSTALLED: AtomicU8 = AtomicU8::new(0);

/// The loaded ViceHook has the story exports. One cheap lookup, kept for the
/// session once ViceHook is loaded. It lets
/// the menu watch the mission flag before any Missions page was ever opened.
pub fn installed() -> bool {
    match INSTALLED.load(Ordering::Relaxed) {
        0 => {
            // No ViceHook module yet: ask again next time (nothing is cached).
            let Ok(m) = (unsafe { GetModuleHandleW(w!("ViceHook.dll")) }) else { return false };
            let found = unsafe { GetProcAddress(m, s!("flowRun")) }.is_some();
            INSTALLED.store(if found { 1 } else { 2 }, Ordering::Relaxed);
            found
        }
        v => v == 1,
    }
}

/// Looks the exports up once, when ViceHook attaches. Missing ones are normal.
pub fn init(vh: HMODULE) {
    TABLE.get_or_init(|| unsafe {
        macro_rules! export {
            ($name:literal, $ty:ty) => {
                GetProcAddress(vh, s!($name)).map(|f| std::mem::transmute::<_, $ty>(f))
            };
        }
        let t = (|| {
            Some(Table {
                flow_run: export!("flowRun", FlowRun)?,
                flow_state: export!("getFlowState", FlowStateFn)?,
                active_nodes: export!("getFlowActiveNodes", ActiveNodes)?,
                known: export!("gameStoryKnown", Known)?,
                feature: export!("getHookFeature", Feature)?,
                hold: export!("holdGameSaves", Hold)?,
                drop_held: export!("dropHeldSaves", Drop_)?,
                autosave: export!("autosaveRunning", Autosave)?,
            })
        })();
        crate::log(format!("missions: ViceHook story exports {}", if t.is_some() { "present" } else { "missing" }));
        t
    });
}

pub struct Real;

fn table() -> Option<&'static Table> {
    TABLE.get()?.as_ref()
}

impl Api for Real {
    fn complete(&self) -> bool {
        table().is_some()
    }
    fn story_known(&self) -> bool {
        table().is_some_and(|t| unsafe { (t.known)() } != 0)
    }
    fn feature(&self, name: &str) -> i32 {
        let (Some(t), Ok(n)) = (table(), CString::new(name)) else { return -1 };
        unsafe { (t.feature)(n.as_ptr()) }
    }
    fn flow_state(&self) -> Option<FlowState> {
        let t = table()?;
        let mut s = VhFlow::default();
        (unsafe { (t.flow_state)(&mut s) } != 0)
            .then_some(FlowState { running: s.running != 0, ticking: s.ticking != 0, busy: s.busy != 0 })
    }
    fn active_nodes(&self) -> Option<Vec<u32>> {
        let t = table()?;
        let mut buf = [0u32; 256];
        let n = unsafe { (t.active_nodes)(buf.as_mut_ptr(), buf.len() as c_int) };
        (n >= 0).then(|| buf[..(n as usize).min(buf.len())].to_vec())
    }
    fn flow_run(&self, line: &str) -> (bool, String) {
        let (Some(t), Ok(l)) = (table(), CString::new(line)) else { return (false, String::new()) };
        let mut out = [0u8; 1024];
        let ok = unsafe { (t.flow_run)(l.as_ptr(), out.as_mut_ptr().cast(), out.len() as c_int) } != 0;
        let end = out.iter().position(|&b| b == 0).unwrap_or(out.len());
        (ok, String::from_utf8_lossy(&out[..end]).into_owned())
    }
    fn hold(&self, ms: u32) -> u32 {
        table().map_or(HOLD_FAILED, |t| unsafe { (t.hold)(ms) })
    }
    fn drop_held(&self, bits: u32) {
        if let Some(t) = table() {
            unsafe { (t.drop_held)(bits) }
        }
    }
    fn autosave_running(&self) -> i32 {
        table().map_or(-1, |t| unsafe { (t.autosave)() })
    }
}

/// One log line from ViceHook's output: lines joined, file paths dropped, capped.
pub fn one_line(out: &str) -> String {
    let joined: Vec<&str> = out
        .lines()
        .flat_map(str::split_whitespace)
        .map(|w| if w.contains('\\') || w.contains(":/") { "<path>" } else { w })
        .collect();
    joined.join(" ").chars().take(200).collect()
}

/// ViceHook's wording for a faulted story VM (docs/CONSOLE.md: later `flow` script
/// calls "are refused until the game is restarted"). Matched loosely on purpose.
pub fn is_fault(out: &str) -> bool {
    let o = out.to_ascii_lowercase();
    ["fault", "refused until", "does not return"].iter().any(|k| o.contains(k))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    /// Scriptable ViceHook for tests.
    pub struct Fake {
        pub complete: Cell<bool>,
        pub known: Cell<bool>,
        pub features: RefCell<Vec<(&'static str, i32)>>,
        pub state: Cell<Option<FlowState>>,
        pub nodes: RefCell<Option<Vec<u32>>>,
        pub run: RefCell<(bool, String)>,
        pub runs: RefCell<Vec<String>>,
        pub hold_ret: Cell<u32>,
        pub holds: RefCell<Vec<u32>>,
        pub dropped: RefCell<Vec<u32>>,
        pub autosave: Cell<i32>,
    }

    impl Fake {
        pub fn new() -> Self {
            Self {
                complete: Cell::new(true),
                known: Cell::new(true),
                features: RefCell::new(FEATURES.iter().map(|f| (*f, 1)).collect()),
                state: Cell::new(Some(FlowState { running: true, ticking: true, busy: false })),
                nodes: RefCell::new(Some(vec![])),
                run: RefCell::new((true, "jump started".into())),
                runs: RefCell::new(vec![]),
                hold_ret: Cell::new(0),
                holds: RefCell::new(vec![]),
                dropped: RefCell::new(vec![]),
                autosave: Cell::new(0),
            }
        }
    }

    impl Api for Fake {
        fn complete(&self) -> bool {
            self.complete.get()
        }
        fn story_known(&self) -> bool {
            self.known.get()
        }
        fn feature(&self, name: &str) -> i32 {
            self.features.borrow().iter().find(|(n, _)| *n == name).map_or(-1, |(_, v)| *v)
        }
        fn flow_state(&self) -> Option<FlowState> {
            self.state.get()
        }
        fn active_nodes(&self) -> Option<Vec<u32>> {
            self.nodes.borrow().clone()
        }
        fn flow_run(&self, line: &str) -> (bool, String) {
            self.runs.borrow_mut().push(line.to_string());
            self.run.borrow().clone()
        }
        fn hold(&self, ms: u32) -> u32 {
            self.holds.borrow_mut().push(ms);
            if ms == 0 { 0 } else { self.hold_ret.get() }
        }
        fn drop_held(&self, bits: u32) {
            self.dropped.borrow_mut().push(bits);
        }
        fn autosave_running(&self) -> i32 {
            self.autosave.get()
        }
    }

    #[test]
    fn availability_follows_exports_build_and_features() {
        let f = Fake::new();
        assert_eq!(availability(&f), Avail::Ready);
        // Old ViceHook (0.3.4): exports missing.
        f.complete.set(false);
        assert_eq!(availability(&f), Avail::NeedsViceHook);
        // Unknown game build.
        f.complete.set(true);
        f.known.set(false);
        assert_eq!(availability(&f), Avail::Unsupported);
        // A feature that exists but cannot work here, or is not an export.
        f.known.set(true);
        for v in [0, -1] {
            f.features.borrow_mut()[1].1 = v;
            assert_eq!(availability(&f), Avail::Unsupported);
        }
        f.features.borrow_mut().clear();
        assert_eq!(availability(&f), Avail::Unsupported);
    }

    #[test]
    fn controller_and_autosave_facts_fail_closed() {
        let f = Fake::new();
        assert_eq!(controller_ready(&f), Some(true));
        for (r, t, b, want) in [(false, true, false, false), (true, false, false, false), (true, true, true, false)] {
            f.state.set(Some(FlowState { running: r, ticking: t, busy: b }));
            assert_eq!(controller_ready(&f), Some(want));
        }
        f.state.set(None);
        assert_eq!(controller_ready(&f), None);
        for (v, want) in [(0, Some(false)), (1, Some(true)), (-1, None), (7, None)] {
            f.autosave.set(v);
            assert_eq!(autosave_running(&f), want);
        }
    }

    #[test]
    fn output_is_one_line_without_paths_and_faults_are_recognised() {
        assert_eq!(one_line("jump refused:\nbusy  now\n"), "jump refused: busy now");
        assert_eq!(one_line("cannot open C:\\Users\\x\\a.txt or D:/x/y"), "cannot open <path> or <path>");
        assert_eq!(one_line(&"a ".repeat(500)).chars().count(), 200);
        assert!(is_fault("flow: story VM faulted; refused until the game is restarted"));
        assert!(!is_fault("flow: controller is busy"));
    }

    #[test]
    fn real_api_without_exports_is_inert() {
        // The test process has no ViceHook: the table stays unset.
        assert!(!Real.complete());
        assert_eq!(availability(&Real), Avail::NeedsViceHook);
        assert_eq!((Real.flow_state(), Real.active_nodes(), Real.autosave_running(), Real.hold(1)), (None, None, -1, HOLD_FAILED));
        assert_eq!(Real.flow_run("jump 1"), (false, String::new()));
    }
}
