//! Ped scenario catalog, search, and ViceHook playback engine for `Animations > Scenarios`.
//!
//! Native IDs, 1.0.2.1 cell ABIs, and immediate-task-clear approach per VISE (MIT)
//! (`profiles/natives.1.0.2.1.json`, `docs/re-deep/ped-flags-anims-tasks-1.0.2.1.md`):
//! - `PLAYER::PLAYER_PED_ID` (`0x6471F11FF69D8A77`, RVA `0x04504480`)
//! - `TASK::TASK_START_SCENARIO_IN_PLACE_HASH` (`0xEDD6EAB0ADB4ABC9`, RVA `0x044C85F0`)
//! - `TASK::CLEAR_PED_TASKS_IMMEDIATELY` (`0x834CDF67555CB075`, RVA `0x044BD5C0`)
//! - `TASK::CLEAR_PED_TASKS` (`0xE9500D321E10C3ED`, RVA `0x044BD630`)
//! - `PED::IS_PED_USING_ANY_SCENARIO` (`0x7F07AEBCA854B5CF`, RVA `0x0445FC30`)
//! - `TASK::IS_PED_ACTIVE_IN_SCENARIO` (`0x7D37D33C55ECA06B`, RVA `0x0445FAB0`)
//! - `TASK::PED_HAS_USE_SCENARIO_TASK` (`0x37863328D6A1C331`, RVA `0x04460AF0`)
//!
//! Scenario name list (742 live-registry-verified 1.0.2.1 entries) sourced from
//! `shyncf-source/gta6-runtime-hashes` (via VISE MIT data); grouping, display
//! labels, and playback controller are original to this menu.

use super::catalog::joaat;
use super::game::{self, AUTO_STOP_GRACE, auto_stop_reason};
use crate::log;
use std::collections::HashSet;
use std::sync::{
    Mutex, OnceLock,
    atomic::{AtomicUsize, Ordering},
};
use std::time::{Duration, Instant};
use windows::{
    Win32::{Foundation::HMODULE, System::LibraryLoader::*},
    core::{PCWSTR, s},
};

type Entity = [u64; 2];

// Verified GTA VI build 1.0.2.1 script native hashes (per VISE MIT native DB).
pub const NAT_PLAYER_PED_ID: u64 = 0x6471_F11F_F69D_8A77;
pub const NAT_TASK_START_SCENARIO_IN_PLACE_HASH: u64 = 0xEDD6_EAB0_ADB4_ABC9;
pub const NAT_CLEAR_PED_TASKS_IMMEDIATELY: u64 = 0x834C_DF67_555C_B075;
pub const NAT_CLEAR_PED_TASKS: u64 = 0xE950_0D32_1E10_C3ED;
pub const NAT_IS_PED_USING_ANY_SCENARIO: u64 = 0x7F07_AEBC_A854_B5CF;
pub const NAT_IS_PED_ACTIVE_IN_SCENARIO: u64 = 0x7D37_D33C_55EC_A06B;
pub const NAT_PED_HAS_USE_SCENARIO_TASK: u64 = 0x3786_3328_D6A1_C331;

/// Infinite scenario duration (`< 0` = play indefinitely until cleared).
pub const SCENARIO_DURATION_LOOP_MS: i32 = -1;
/// Finite duration used when Loop Scenario is turned off (10 seconds).
pub const SCENARIO_DURATION_ONCE_MS: i32 = 10_000;
/// Grace window after starting a scenario before polling completion/loop state.
pub const SCENARIO_START_GRACE: Duration = Duration::from_millis(1500);
/// Poll cadence for checking whether the player ped is still in the scenario.
const SCENARIO_POLL_INTERVAL: Duration = Duration::from_millis(500);
/// Minimum interval between loop re-triggers so a failing scenario never spams.
const LOOP_RESTART_COOLDOWN: Duration = Duration::from_millis(1000);
const NONE_IDX: usize = usize::MAX;

#[derive(Clone, Copy, Debug)]
pub struct ScenarioGroupDef {
    pub name: &'static str,
    pub heading: &'static str,
    pub token: &'static str,
    pub key_name: &'static str,
}

pub const SCENARIO_GROUPS: &[ScenarioGroupDef] = &[
    ScenarioGroupDef {
        name: "Dance & Club",
        heading: "ANIMATIONS / SCENARIOS / DANCE & CLUB",
        token: "AnimationsScenariosDanceClub",
        key_name: "Scenarios / Dance & Club",
    },
    ScenarioGroupDef {
        name: "Sitting",
        heading: "ANIMATIONS / SCENARIOS / SITTING",
        token: "AnimationsScenariosSitting",
        key_name: "Scenarios / Sitting",
    },
    ScenarioGroupDef {
        name: "Standing",
        heading: "ANIMATIONS / SCENARIOS / STANDING",
        token: "AnimationsScenariosStanding",
        key_name: "Scenarios / Standing",
    },
    ScenarioGroupDef {
        name: "Leaning",
        heading: "ANIMATIONS / SCENARIOS / LEANING",
        token: "AnimationsScenariosLeaning",
        key_name: "Scenarios / Leaning",
    },
    ScenarioGroupDef {
        name: "Lounging",
        heading: "ANIMATIONS / SCENARIOS / LOUNGING",
        token: "AnimationsScenariosLounging",
        key_name: "Scenarios / Lounging",
    },
    ScenarioGroupDef {
        name: "Carrying",
        heading: "ANIMATIONS / SCENARIOS / CARRYING",
        token: "AnimationsScenariosCarrying",
        key_name: "Scenarios / Carrying",
    },
    ScenarioGroupDef {
        name: "World Props",
        heading: "ANIMATIONS / SCENARIOS / WORLD PROPS",
        token: "AnimationsScenariosWorldProps",
        key_name: "Scenarios / World Props",
    },
    ScenarioGroupDef {
        name: "Vehicle Actions",
        heading: "ANIMATIONS / SCENARIOS / VEHICLE ACTIONS",
        token: "AnimationsScenariosVehicleActions",
        key_name: "Scenarios / Vehicle Actions",
    },
    ScenarioGroupDef {
        name: "Action & Swim",
        heading: "ANIMATIONS / SCENARIOS / ACTION & SWIM",
        token: "AnimationsScenariosActionSwim",
        key_name: "Scenarios / Action & Swim",
    },
    ScenarioGroupDef {
        name: "Ambient Variants",
        heading: "ANIMATIONS / SCENARIOS / AMBIENT VARIANTS",
        token: "AnimationsScenariosAmbientVariants",
        key_name: "Scenarios / Ambient Variants",
    },
];

pub const SCENARIO_GROUP_COUNT: usize = SCENARIO_GROUPS.len();

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ScenarioEntry {
    pub group: usize,
    pub label: String,
    pub raw_name: String,
    pub hash: u32,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ScenarioCatalog {
    pub entries: Vec<ScenarioEntry>,
    pub by_group: Vec<Vec<usize>>,
}

impl ScenarioCatalog {
    pub fn entries_in_group(&self, group: usize) -> &[usize] {
        self.by_group.get(group).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn group_count(&self, group: usize) -> usize {
        self.entries_in_group(group).len()
    }

    pub fn get(&self, idx: usize) -> Option<&ScenarioEntry> {
        self.entries.get(idx)
    }

    pub fn find_by_hash(&self, hash: u32) -> Option<usize> {
        self.entries.iter().position(|e| e.hash == hash)
    }
}

pub fn group_index(name: &str) -> Option<usize> {
    SCENARIO_GROUPS.iter().position(|g| g.name == name)
}

pub fn parse_catalog(src: &str) -> Result<ScenarioCatalog, String> {
    let mut entries = Vec::new();
    let mut by_group: Vec<Vec<usize>> = vec![Vec::new(); SCENARIO_GROUP_COUNT];
    let mut seen_labels: HashSet<String> = HashSet::new();
    let mut seen_names: HashSet<String> = HashSet::new();
    let mut seen_hashes: HashSet<u32> = HashSet::new();

    for (line_idx, raw_line) in src.lines().enumerate() {
        let line_no = line_idx + 1;
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = line.split('|').map(str::trim).collect();
        if parts.len() != 3 {
            return Err(format!(
                "line {line_no}: expected 3 '|'-separated fields, got {}",
                parts.len()
            ));
        }
        let (group_name, label, raw_name) = (parts[0], parts[1], parts[2]);
        let group = group_index(group_name)
            .ok_or_else(|| format!("line {line_no}: unknown scenario group '{group_name}'"))?;
        if label.is_empty() || raw_name.is_empty() {
            return Err(format!("line {line_no}: empty label or raw_name"));
        }
        if !seen_labels.insert(label.to_ascii_lowercase()) {
            return Err(format!("line {line_no}: duplicate scenario label '{label}'"));
        }
        if !seen_names.insert(raw_name.to_ascii_lowercase()) {
            return Err(format!(
                "line {line_no}: duplicate scenario raw_name '{raw_name}'"
            ));
        }
        let hash = joaat(raw_name);
        if hash == 0 || !seen_hashes.insert(hash) {
            return Err(format!(
                "line {line_no}: invalid or colliding hash 0x{hash:08x} for '{raw_name}'"
            ));
        }

        let idx = entries.len();
        entries.push(ScenarioEntry {
            group,
            label: label.to_string(),
            raw_name: raw_name.to_string(),
            hash,
        });
        by_group[group].push(idx);
    }

    for (gi, bucket) in by_group.iter().enumerate() {
        if bucket.is_empty() {
            return Err(format!(
                "scenario group '{}' is empty",
                SCENARIO_GROUPS[gi].name
            ));
        }
    }

    Ok(ScenarioCatalog { entries, by_group })
}

const RAW_SCENARIO_CATALOG: &str = include_str!("scenarios_catalog.txt");
static SCENARIO_CATALOG: OnceLock<ScenarioCatalog> = OnceLock::new();

pub fn catalog() -> &'static ScenarioCatalog {
    SCENARIO_CATALOG.get_or_init(|| {
        parse_catalog(RAW_SCENARIO_CATALOG)
            .expect("embedded scenarios_catalog.txt must be valid")
    })
}

/// Case-insensitive ranked search across display labels, raw scenario names, and groups:
/// 0 = label prefix, 1 = label word prefix, 2 = label substring,
/// 3 = raw name / group substring or all query tokens match label/raw/group.
pub fn search(query: &str) -> Vec<usize> {
    let query = query.trim().to_ascii_lowercase();
    if query.is_empty() {
        return Vec::new();
    }
    let tokens: Vec<&str> = query.split_whitespace().collect();
    let multi_token = tokens.len() > 1;
    let mut ranked = Vec::new();
    for (idx, entry) in catalog().entries.iter().enumerate() {
        let label = entry.label.to_ascii_lowercase();
        let raw = entry.raw_name.to_ascii_lowercase();
        let group = SCENARIO_GROUPS[entry.group].name.to_ascii_lowercase();
        let rank = if label.starts_with(&query) {
            0
        } else if label.split_whitespace().any(|w| w.starts_with(&query)) {
            1
        } else if label.contains(&query) {
            2
        } else if raw.contains(&query) || group.contains(&query) {
            3
        } else if multi_token
            && tokens
                .iter()
                .all(|t| label.contains(t) || raw.contains(t) || group.contains(t))
        {
            4
        } else {
            continue;
        };
        ranked.push((rank, idx));
    }
    ranked.sort_by_key(|&(rank, _)| rank);
    ranked.into_iter().map(|(_, idx)| idx).collect()
}

/// Exact 8-cell argument vector for `TASK::TASK_START_SCENARIO_IN_PLACE_HASH` (`0xEDD6EAB0ADB4ABC9`):
/// `(Ped[16B], u32 scenHash, i32 durationMs, BOOL playEnterAnim, u32 condAnimHash, f32 heading, BOOL p6)`.
/// Passes `-1.0f` for heading so the game keeps the ped's current heading (per VISE 1.0.2.1 ABI audit).
pub fn build_start_args(
    ped: [u64; 2],
    scenario_hash: u32,
    loop_on: bool,
    play_enter_anim: bool,
) -> [u64; 8] {
    let duration_ms: i32 = if loop_on {
        SCENARIO_DURATION_LOOP_MS
    } else {
        SCENARIO_DURATION_ONCE_MS
    };
    let heading: f32 = -1.0;
    [
        ped[0],
        ped[1],
        scenario_hash as u64,
        (duration_ms as u32) as u64,
        u64::from(play_enter_anim),
        0,
        heading.to_bits() as u64,
        0,
    ]
}

/// Pure decision function for polling an active scenario on the script fiber.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PollDecision {
    /// Still within start grace or waiting; keep active without changing state.
    KeepWaiting,
    /// Ped is confirmed using a scenario; mark observed-active.
    ObservedActive,
    /// Scenario finished naturally while Loop is ON (after having been observed active); re-trigger it.
    RestartLoop,
    /// Scenario is no longer active and should not be restarted; clear active UI tracking.
    ClearFinished,
}

pub fn evaluate_scenario_poll(
    loop_on: bool,
    was_observed_active: bool,
    is_using_scenario: bool,
    elapsed: Duration,
    since_last_restart: Duration,
) -> PollDecision {
    if is_using_scenario {
        return PollDecision::ObservedActive;
    }
    if elapsed < SCENARIO_START_GRACE {
        return PollDecision::KeepWaiting;
    }
    if loop_on && was_observed_active && since_last_restart >= LOOP_RESTART_COOLDOWN {
        return PollDecision::RestartLoop;
    }
    if loop_on && was_observed_active {
        return PollDecision::KeepWaiting;
    }
    PollDecision::ClearFinished
}

// --- ViceHook script-fiber runtime ---

struct Api {
    init: unsafe extern "C-unwind" fn(u64),
    push: unsafe extern "C-unwind" fn(u64),
    call: unsafe extern "C-unwind" fn() -> *const u64,
    exists: unsafe extern "C-unwind" fn(u64) -> u8,
}

static API: OnceLock<Api> = OnceLock::new();
static PENDING: Mutex<Option<Command>> = Mutex::new(None);
static RUNTIME: Mutex<Runtime> = Mutex::new(Runtime::new());
static ACTIVE_INDEX: AtomicUsize = AtomicUsize::new(NONE_IDX);

#[derive(Clone, Copy, Debug)]
enum Command {
    Play { idx: usize, loop_on: bool },
    Stop { reason: &'static str },
}

#[derive(Clone, Copy, Debug)]
struct PlayingScenario {
    idx: usize,
    loop_on: bool,
    started_at: Instant,
    last_restart: Instant,
    last_poll: Instant,
    observed_active: bool,
}

struct Runtime {
    playing: Option<PlayingScenario>,
}

impl Runtime {
    const fn new() -> Self {
        Self { playing: None }
    }
}

pub fn request_play(idx: usize, loop_on: bool) {
    if let Ok(mut slot) = PENDING.lock() {
        *slot = Some(Command::Play { idx, loop_on });
    }
}

pub fn request_stop_with_reason(reason: &'static str) {
    if let Ok(mut slot) = PENDING.lock() {
        *slot = Some(Command::Stop { reason });
    }
}

pub fn active_index() -> Option<usize> {
    let v = ACTIVE_INDEX.load(Ordering::Acquire);
    (v != NONE_IDX).then_some(v)
}

/// Clears scenario runtime state when the user switches to a scripted animation clip.
pub(super) fn take_was_active_for_animation() -> bool {
    if let Ok(mut slot) = PENDING.lock() {
        *slot = None;
    }
    let prev = ACTIVE_INDEX.swap(NONE_IDX, Ordering::AcqRel);
    let mut was = prev != NONE_IDX;
    if let Ok(mut rt) = RUNTIME.try_lock()
        && rt.playing.take().is_some()
    {
        was = true;
    }
    was
}

pub fn available() -> bool {
    API.get().is_some()
        && has(NAT_PLAYER_PED_ID)
        && has(NAT_TASK_START_SCENARIO_IN_PLACE_HASH)
        && (has(NAT_CLEAR_PED_TASKS_IMMEDIATELY) || has(NAT_CLEAR_PED_TASKS))
}

pub fn stop_available() -> bool {
    API.get().is_some()
        && has(NAT_PLAYER_PED_ID)
        && (has(NAT_CLEAR_PED_TASKS_IMMEDIATELY) || has(NAT_CLEAR_PED_TASKS))
}

pub fn init(vh: HMODULE) {
    unsafe {
        macro_rules! export {
            ($name:literal, $ty:ty) => {
                GetProcAddress(vh, s!($name)).map(|f| std::mem::transmute::<_, $ty>(f))
            };
        }
        let (Some(init), Some(push), Some(call), Some(exists)) = (
            export!("nativeInit", unsafe extern "C-unwind" fn(u64)),
            export!("nativePush64", unsafe extern "C-unwind" fn(u64)),
            export!("nativeCall", unsafe extern "C-unwind" fn() -> *const u64),
            export!("nativeExists", unsafe extern "C-unwind" fn(u64) -> u8),
        ) else {
            log("scenarios: ViceHook native exports unavailable");
            return;
        };
        if API.set(Api { init, push, call, exists }).is_err() {
            return;
        }
        let mut module = HMODULE::default();
        let mut unload_ok = false;
        if let Some(register) = export!(
            "unloadHandlerRegister",
            unsafe extern "C" fn(HMODULE, extern "C" fn())
        ) && GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            PCWSTR(unload as *const () as *const u16),
            &mut module,
        )
        .is_ok()
        {
            register(module, unload);
            unload_ok = true;
        }
        let n_ped = has(NAT_PLAYER_PED_ID);
        let n_start = has(NAT_TASK_START_SCENARIO_IN_PLACE_HASH);
        let n_clear_imm = has(NAT_CLEAR_PED_TASKS_IMMEDIATELY);
        let n_clear = has(NAT_CLEAR_PED_TASKS);
        let n_using = has(NAT_IS_PED_USING_ANY_SCENARIO);
        let n_active = has(NAT_IS_PED_ACTIVE_IN_SCENARIO);
        let n_task = has(NAT_PED_HAS_USE_SCENARIO_TASK);
        log(format!(
            "scenarios: init catalog={} groups={} ped={n_ped} start_hash={n_start} clear_imm={n_clear_imm} clear={n_clear} using={n_using} active={n_active} has_task={n_task} unload={unload_ok}",
            catalog().entries.len(),
            SCENARIO_GROUP_COUNT,
        ));
    }
}

extern "C" fn unload() {
    if let Ok(mut rt) = RUNTIME.try_lock() {
        stop_inner(&mut rt, "unload");
    }
}

fn has(h: u64) -> bool {
    API.get().is_some_and(|a| unsafe { (a.exists)(h) != 0 })
}

fn call(h: u64, args: &[u64]) -> Option<Entity> {
    let api = API.get()?;
    if unsafe { (api.exists)(h) == 0 } {
        return None;
    }
    unsafe {
        (api.init)(h);
        for &a in args {
            (api.push)(a);
        }
        let p = (api.call)();
        if p.is_null() {
            return None;
        }
        Some([p.read_unaligned(), p.add(1).read_unaligned()])
    }
}

fn call_bool(h: u64, args: &[u64]) -> Option<bool> {
    Some((call(h, args)?[0] & 0xFF) != 0)
}

fn player_ped() -> Option<Entity> {
    let ent = call(NAT_PLAYER_PED_ID, &[])?;
    (ent[0] != 0 || ent[1] != 0).then_some(ent)
}

fn clear_ped_tasks_cleanly(ped: Entity) -> bool {
    let mut cleared = false;
    if has(NAT_CLEAR_PED_TASKS_IMMEDIATELY) {
        cleared |= call(NAT_CLEAR_PED_TASKS_IMMEDIATELY, &[ped[0], ped[1], 0, 0]).is_some();
    }
    if (!cleared || is_using_scenario(ped) == Some(true)) && has(NAT_CLEAR_PED_TASKS) {
        cleared |= call(NAT_CLEAR_PED_TASKS, &[ped[0], ped[1], 1, 0]).is_some();
    }
    cleared
}

fn is_using_scenario(ped: Entity) -> Option<bool> {
    let using = call_bool(NAT_IS_PED_USING_ANY_SCENARIO, &[ped[0], ped[1], 0]);
    if using == Some(true) {
        return Some(true);
    }
    let active = call_bool(NAT_IS_PED_ACTIVE_IN_SCENARIO, &[ped[0], ped[1], 0]);
    if active == Some(true) {
        return Some(true);
    }
    let has_task = call_bool(NAT_PED_HAS_USE_SCENARIO_TASK, &[ped[0], ped[1]]);
    if has_task == Some(true) {
        return Some(true);
    }
    using.or(active).or(has_task)
}

fn stop_inner(rt: &mut Runtime, reason: &str) {
    let prev = rt.playing.take();
    ACTIVE_INDEX.store(NONE_IDX, Ordering::Release);
    game::clear_state_for_scenario();

    let prev_name = prev
        .and_then(|p| catalog().get(p.idx))
        .map(|e| e.raw_name.as_str())
        .unwrap_or("-");

    let (using_after, result) = if let Some(ped) = player_ped() {
        let cleared = clear_ped_tasks_cleanly(ped);
        let after = is_using_scenario(ped);
        let res = if cleared { "ok" } else { "no_clear_native" };
        (after, res)
    } else {
        (None, "no_ped")
    };

    log(format!(
        "scenarios: action=stop reason={reason} name={prev_name} using_after={using_after:?} result={result}"
    ));
}

fn play_inner(rt: &mut Runtime, idx: usize, loop_on: bool, is_loop_restart: bool) {
    let Some(entry) = catalog().get(idx) else {
        return;
    };
    let prev = rt.playing.take();
    let prev_name = prev
        .and_then(|p| catalog().get(p.idx))
        .map(|e| e.raw_name.as_str())
        .unwrap_or("none");

    game::clear_state_for_scenario();

    let Some(ped) = player_ped() else {
        ACTIVE_INDEX.store(NONE_IDX, Ordering::Release);
        log(format!(
            "scenarios: action=play name={} hash=0x{:08x} loop={loop_on} prev={prev_name} result=no_ped",
            entry.raw_name, entry.hash
        ));
        return;
    };

    // Always clear previous scenario / animation tasks cleanly before starting a new one.
    let _ = clear_ped_tasks_cleanly(ped);

    let args = build_start_args(ped, entry.hash, loop_on, true);
    let started = call(NAT_TASK_START_SCENARIO_IN_PLACE_HASH, &args).is_some();
    let using_now = call_bool(NAT_IS_PED_USING_ANY_SCENARIO, &[ped[0], ped[1], 0]);
    let has_task = call_bool(NAT_PED_HAS_USE_SCENARIO_TASK, &[ped[0], ped[1]]);

    if started {
        let now = Instant::now();
        rt.playing = Some(PlayingScenario {
            idx,
            loop_on,
            started_at: now,
            last_restart: now,
            last_poll: now,
            observed_active: using_now == Some(true) || has_task == Some(true),
        });
        ACTIVE_INDEX.store(idx, Ordering::Release);
    } else {
        ACTIVE_INDEX.store(NONE_IDX, Ordering::Release);
    }

    let action = if is_loop_restart { "loop_restart" } else { "play" };
    let result = if started { "ok" } else { "play_failed" };
    log(format!(
        "scenarios: action={action} name={} hash=0x{:08x} loop={loop_on} prev={prev_name} using={using_now:?} has_task={has_task:?} result={result}",
        entry.raw_name, entry.hash
    ));
}

pub fn tick() {
    if API.get().is_none() {
        return;
    }
    let cmd = PENDING.lock().ok().and_then(|mut s| s.take());
    let Ok(mut rt) = RUNTIME.lock() else {
        return;
    };

    if let Some(cmd) = cmd {
        match cmd {
            Command::Stop { reason } => {
                stop_inner(&mut rt, reason);
                return;
            }
            Command::Play { idx, loop_on } => {
                play_inner(&mut rt, idx, loop_on, false);
                return;
            }
        }
    }

    // Auto-stop active scenario when the player moves (honors Animations' Stop When Moving setting).
    if let Some(p) = rt.playing {
        let stop_enabled = game::stop_when_moving_enabled();
        let menu_open = crate::hook::OPEN.load(Ordering::Acquire);
        if stop_enabled && !menu_open && p.started_at.elapsed() >= AUTO_STOP_GRACE {
            let input = game::sample_move_input();
            if let Some(reason) = auto_stop_reason(
                stop_enabled,
                true,
                false,
                menu_open,
                p.started_at.elapsed(),
                input,
            ) {
                stop_inner(&mut rt, reason);
                return;
            }
        }
    }

    // Periodic readback: clear active indicator when a scenario ends, or re-trigger if Loop is ON.
    if let Some(mut p) = rt.playing
        && p.last_poll.elapsed() >= SCENARIO_POLL_INTERVAL
    {
        p.last_poll = Instant::now();
        if let Some(ped) = player_ped()
            && let Some(using) = is_using_scenario(ped)
        {
            match evaluate_scenario_poll(
                p.loop_on,
                p.observed_active,
                using,
                p.started_at.elapsed(),
                p.last_restart.elapsed(),
            ) {
                PollDecision::KeepWaiting => {
                    rt.playing = Some(p);
                }
                PollDecision::ObservedActive => {
                    p.observed_active = true;
                    rt.playing = Some(p);
                }
                PollDecision::RestartLoop => {
                    rt.playing = Some(p);
                    play_inner(&mut rt, p.idx, p.loop_on, true);
                }
                PollDecision::ClearFinished => {
                    rt.playing = None;
                    ACTIVE_INDEX.store(NONE_IDX, Ordering::Release);
                    if let Some(entry) = catalog().get(p.idx) {
                        log(format!(
                            "scenarios: action=finished name={} hash=0x{:08x} loop={} result=cleared",
                            entry.raw_name, entry.hash, p.loop_on
                        ));
                    }
                }
            }
        } else {
            rt.playing = Some(p);
        }
    }
}
