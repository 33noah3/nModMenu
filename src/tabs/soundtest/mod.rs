//! Sound Test feature page + UI audio capture (behind feature `soundtest`).

use crate::core::tab::{
    Entry, HomeEntry, HomeStyle, PageDef, Parent, RowView, Shot, Tab, Widget,
};
use crate::keys::ENTER;
use crate::menu::Menu;
use std::{
    ffi::c_void,
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        Mutex, OnceLock,
    },
};

pub const PAGE_COUNT: usize = 1;
pub const LOCAL_PAGE: usize = 0;
pub const SOUND_TEST_PAGE: usize = crate::tabs::SOUNDTEST_BASE;
pub const ROW_COUNT: usize = 0;

const PAGES: &[PageDef] = &[PageDef::new("Sound Test", "MODS / SOUND TEST", false)];

const RVA_UI_AUDIO_MGR: usize = 0x07bc7ec0;
const RVA_VT_RULE_ARR1: usize = 0x061cddd0;
const RVA_VT_RULE_ARR2: usize = 0x061cde10;
const RVA_VT_RULE_ARR3: usize = 0x061cde50;
const RVA_VT_HAPTIC_ARR1: usize = 0x061cddf0;
const RVA_VT_HAPTIC_ARR2: usize = 0x061cde30;
const RVA_VT_HAPTIC_ARR3: usize = 0x061cde70;
const RVA_VT_SOUND_INFO: usize = 0x061cdda8;
const MAX_CAPTURED: usize = 48;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Candidate {
    pub sound: u32,
    pub set: u32,
    pub captured: bool,
    pub slot: u8,
}
impl Candidate {
    pub fn label(self) -> String {
        if self.captured {
            format!("Menu {}", self.slot)
        } else {
            format!("Sound {}", self.slot)
        }
    }
}

pub const FIXED_CANDIDATES: [Candidate; 8] = [
    Candidate { sound: 0x8869c087, set: 0x028c8633, captured: false, slot: 1 },
    Candidate { sound: 0x9d8cddc8, set: 0xc39b8368, captured: false, slot: 2 },
    Candidate { sound: 0x2505a370, set: 0xc39b8368, captured: false, slot: 3 },
    Candidate { sound: 0xb18082d7, set: 0xc39b8368, captured: false, slot: 4 },
    Candidate { sound: 0x229093e8, set: 0xc39b8368, captured: false, slot: 5 },
    Candidate { sound: 0xdb83dcdb, set: 0x17bd10f1, captured: false, slot: 6 },
    Candidate { sound: 0x427ac52f, set: 0x17bd10f1, captured: false, slot: 7 },
    Candidate { sound: 0x37418674, set: 0x17bd10f1, captured: false, slot: 8 },
];

fn known_hash_name(hash: u32) -> Option<&'static str> {
    match hash {
        0xc39b8368 => Some("FRONTEND_MENU_SOUNDS"),
        0x17bd10f1 => Some("HUD_FRONTEND_DEFAULT_SOUNDSET"),
        0x54c522ad => Some("HUD_FREEMODE_SOUNDSET"),
        0x028c8633 => Some("Phone_SoundSet_Default"),
        0x991ac95e => Some("HUD_Map_Expand_Reveal_Sounds"),
        0xb08a516c => Some("MAP_MENU_SOUNDSET"),
        0xa7389cf6 => Some("HUD_Toast_Soundset"),
        0xf4da925b => Some("PLAYER_SWITCH_SOUNDS"),
        0xe5fcd677 => Some("PLAYER_SWITCH_CUSTOM_SOUNDSET"),
        0x8c7d50b1 => Some("HUD_FRONTEND_WEAPONS_PICKUPS_SOUNDSET"),
        0x9d8cddc8 => Some("pause"),
        0x2505a370 => Some("resume"),
        0xb18082d7 => Some("ENTER"),
        0x728e4b44 => Some("EXIT"),
        0x8869c087 => Some("KEYPRESS"),
        0x66ec5eb3 => Some("Expand_Enter"),
        0x51ac241b => Some("Expand_Exit"),
        0x428f7c6a => Some("Reveal"),
        0xd424b9ea => Some("RESET"),
        0x5afbafcc => Some("WAYPOINT_SET"),
        0xacda34f4 => Some("WAYPOINT_REMOVE"),
        0xdb83dcdb => Some("NAV_UP_DOWN"),
        0x427ac52f => Some("NAV_LEFT_RIGHT"),
        0x45021b6f => Some("SELECT"),
        0x37418674 => Some("BACK"),
        0xdc1c69dd => Some("CANCEL"),
        0xcb8793a1 => Some("FOCUS_START"),
        0x6a310dbf => Some("horse_breaking_start"),
        _ => None,
    }
}
fn fmt_hash(hash: u32) -> String {
    if let Some(name) = known_hash_name(hash) {
        format!("0x{hash:08x} ({name})")
    } else {
        format!("0x{hash:08x}")
    }
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn ReadProcessMemory(
        process: *mut c_void,
        base_address: *const c_void,
        buffer: *mut c_void,
        size: usize,
        bytes_read: *mut usize,
    ) -> i32;
}

unsafe fn safe_read<T: Copy>(addr: usize) -> Option<T> {
    if addr < 0x10000 || addr.checked_add(std::mem::size_of::<T>()).is_none() {
        return None;
    }
    let mut out = std::mem::MaybeUninit::<T>::uninit();
    let mut read = 0usize;
    let ok = ReadProcessMemory(
        windows::Win32::System::Threading::GetCurrentProcess().0,
        addr as *const c_void,
        out.as_mut_ptr().cast(),
        std::mem::size_of::<T>(),
        &mut read,
    ) != 0
        && read == std::mem::size_of::<T>();
    if ok {
        Some(out.assume_init())
    } else {
        None
    }
}

static LAST_SEQ: AtomicU32 = AtomicU32::new(0);
static LOGGED_SEQ: AtomicU32 = AtomicU32::new(0);
static LAST_META: AtomicU32 = AtomicU32::new(0);
static LAST_SOUND: AtomicU32 = AtomicU32::new(0);
static LAST_SET: AtomicU32 = AtomicU32::new(0);
static LAST_FLAG: AtomicU32 = AtomicU32::new(0);
static LAST_Q_BEFORE: AtomicU32 = AtomicU32::new(0);
static LAST_Q_AFTER: AtomicU32 = AtomicU32::new(0);
static CAPTURED: OnceLock<Mutex<Vec<Candidate>>> = OnceLock::new();
static LOGGED_CAPTURE_DIAG: AtomicBool = AtomicBool::new(false);
static UNKNOWN_VTS: OnceLock<Mutex<Vec<usize>>> = OnceLock::new();

fn captured_store() -> &'static Mutex<Vec<Candidate>> {
    CAPTURED.get_or_init(|| Mutex::new(Vec::new()))
}

fn log_unknown_vt(base: usize, vt: usize, arr_idx: usize) {
    let store = UNKNOWN_VTS.get_or_init(|| Mutex::new(Vec::new()));
    let Ok(mut list) = store.lock() else {
        return;
    };
    if list.len() >= 8 || list.contains(&vt) {
        return;
    }
    list.push(vt);
    if vt >= base {
        crate::log(format!(
            "soundtest: unknown rule vt in arr{arr_idx}: base+0x{:08x}",
            vt - base
        ));
    } else {
        crate::log(format!(
            "soundtest: unknown rule vt in arr{arr_idx}: 0x{vt:x}"
        ));
    }
}

fn record_captured_pair(sound: u32, set: u32) {
    if sound == 0 || set == 0 {
        return;
    }
    let Ok(mut list) = captured_store().lock() else {
        return;
    };
    if list.len() >= MAX_CAPTURED || list.iter().any(|c| c.sound == sound && c.set == set) {
        return;
    }
    let slot = (list.len() + 1) as u8;
    let cand = Candidate {
        sound,
        set,
        captured: true,
        slot,
    };
    list.push(cand);
    crate::log(format!(
        "soundtest: captured {} sound={} set={}",
        cand.label(),
        fmt_hash(sound),
        fmt_hash(set)
    ));
}

unsafe fn capture_screen_cfg(base: usize, cfg: usize) {
    if cfg == 0 {
        return;
    }
    let default_set = safe_read::<u32>(cfg + 0x04).unwrap_or(0);
    let info_vt_expected = base + RVA_VT_SOUND_INFO;
    let arrays = [
        (
            1usize,
            0x08usize,
            0x10usize,
            base + RVA_VT_RULE_ARR1,
            base + RVA_VT_HAPTIC_ARR1,
            0x10usize,
            0x18usize,
            0x1cusize,
        ),
        (
            2usize,
            0x18usize,
            0x20usize,
            base + RVA_VT_RULE_ARR2,
            base + RVA_VT_HAPTIC_ARR2,
            0x18usize,
            0x20usize,
            0x24usize,
        ),
        (
            3usize,
            0x28usize,
            0x30usize,
            base + RVA_VT_RULE_ARR3,
            base + RVA_VT_HAPTIC_ARR3,
            0x10usize,
            0x18usize,
            0x1cusize,
        ),
    ];
    for (arr_idx, arr_off, cnt_off, vt_expected, _vt_haptic, info_off, snd_off, set_off) in arrays {
        let Some(items) = safe_read::<usize>(cfg + arr_off) else {
            continue;
        };
        let Some(count) = safe_read::<u16>(cfg + cnt_off) else {
            continue;
        };
        let n = (count as usize).min(256);
        if items == 0 || n == 0 {
            continue;
        }
        for i in 0..n {
            let Some(rule) = safe_read::<usize>(items + i * 8) else {
                continue;
            };
            if rule == 0 {
                continue;
            }
            let Some(vt) = safe_read::<usize>(rule) else {
                continue;
            };
            if vt == base + RVA_VT_HAPTIC_ARR1
                || vt == base + RVA_VT_HAPTIC_ARR2
                || vt == base + RVA_VT_HAPTIC_ARR3
            {
                continue;
            }
            if vt != vt_expected {
                log_unknown_vt(base, vt, arr_idx);
                continue;
            }
            let Some(info_vt) = safe_read::<usize>(rule + info_off) else {
                continue;
            };
            if info_vt != info_vt_expected {
                continue;
            }
            let (Some(snd), Some(mut set)) = (
                safe_read::<u32>(rule + snd_off),
                safe_read::<u32>(rule + set_off),
            ) else {
                continue;
            };
            if set == 0 {
                set = default_set;
            }
            record_captured_pair(snd, set);
        }
    }
}

pub unsafe fn poll_capture() {
    let base = crate::sound::game_base();
    if base == 0 {
        return;
    }
    let Some(mgr) = safe_read::<usize>(base + RVA_UI_AUDIO_MGR) else {
        return;
    };
    if mgr == 0 {
        return;
    }
    if let (Some(snd), Some(set)) = (safe_read::<u32>(mgr + 0x50), safe_read::<u32>(mgr + 0x54)) {
        if snd != 0 && set != 0 {
            record_captured_pair(snd, set);
        }
    }
    let active_cfg = safe_read::<usize>(mgr + 0x68).unwrap_or(0);
    capture_screen_cfg(base, active_cfg);

    let buckets = safe_read::<usize>(mgr + 0x30).unwrap_or(0);
    let bucket_count = safe_read::<u32>(mgr + 0x38).unwrap_or(0);
    if buckets != 0 && bucket_count > 0 {
        let nb = (bucket_count as usize).min(1024);
        for b in 0..nb {
            let mut node = safe_read::<usize>(buckets + b * 8).unwrap_or(0);
            let mut depth = 0usize;
            while node != 0 && depth < 64 {
                if let Some(cfg) = safe_read::<usize>(node + 0x08) {
                    capture_screen_cfg(base, cfg);
                }
                node = safe_read::<usize>(node + 0x10).unwrap_or(0);
                depth += 1;
            }
        }
    }
    if !LOGGED_CAPTURE_DIAG.swap(true, Ordering::AcqRel) {
        let n = captured_store().lock().map(|g| g.len()).unwrap_or(0);
        crate::log(format!(
            "soundtest: capture scan mgr=0x{mgr:x} buckets={bucket_count} active_cfg=0x{active_cfg:x} captured={n}"
        ));
    }
}

pub fn captured_snapshot() -> Vec<Candidate> {
    captured_store()
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default()
}

fn flush_test_log() {
    let seq = LAST_SEQ.load(Ordering::Acquire);
    if seq == LOGGED_SEQ.load(Ordering::Relaxed) {
        return;
    }
    LOGGED_SEQ.store(seq, Ordering::Relaxed);
    let meta = LAST_META.load(Ordering::Relaxed);
    let captured = (meta >> 8) != 0;
    let slot = (meta & 0xff) as u8;
    let label = if captured {
        format!("Menu {slot}")
    } else {
        format!("Sound {slot}")
    };
    let sound = LAST_SOUND.load(Ordering::Relaxed);
    let set = LAST_SET.load(Ordering::Relaxed);
    let flag = LAST_FLAG.load(Ordering::Relaxed);
    let q_before = LAST_Q_BEFORE.load(Ordering::Relaxed);
    let q_after = LAST_Q_AFTER.load(Ordering::Relaxed);
    let accepted = (flag & 1) != 0 && q_after > q_before;
    crate::log(format!(
        "soundtest: play {label} sound={} set={} queued_flag={flag} q_before={q_before} q_after={q_after} accepted={accepted}",
        fmt_hash(sound),
        fmt_hash(set)
    ));
}

fn play_candidate(c: Candidate) {
    if c.sound == 0 || c.set == 0 {
        return;
    }
    if !crate::sound::is_ready() {
        crate::log(format!(
            "soundtest: {} sound={} set={} skipped (sound not ready)",
            c.label(),
            fmt_hash(c.sound),
            fmt_hash(c.set)
        ));
        return;
    }
    let meta = ((c.captured as u32) << 8) | (c.slot as u32);
    crate::sound::play_tagged(c.sound, c.set, meta);
}

#[derive(Clone, PartialEq, Default, Debug)]
pub struct State {
    pub sounds: Vec<Candidate>,
}
pub static TAB: SoundTestTab = SoundTestTab;
pub struct SoundTestTab;

impl Menu {
    pub fn init_sound_test(&mut self) {
        if self.tabs.soundtest.sounds.is_empty() {
            self.tabs.soundtest.sounds = FIXED_CANDIDATES.to_vec();
        }
    }
    pub fn sync_captured(&mut self, captured: &[Candidate]) {
        self.init_sound_test();
        for &c in captured {
            if !self
                .tabs
                .soundtest
                .sounds
                .iter()
                .any(|x| x.captured && x.sound == c.sound && x.set == c.set)
            {
                self.tabs.soundtest.sounds.push(c);
            }
        }
    }
    pub fn has_sound_test(&self) -> bool {
        !self.tabs.soundtest.sounds.is_empty()
    }
    pub fn sound_test_trigger(&self, k: u32) -> Option<Candidate> {
        if k == ENTER {
            self.tabs.soundtest.sounds.get(self.source_row(SOUND_TEST_PAGE)?).copied()
        } else {
            None
        }
    }
}

impl Tab for SoundTestTab {
    fn id(&self) -> &'static str {
        "soundtest"
    }
    fn pages(&self) -> &'static [PageDef] {
        PAGES
    }
    fn home(&self) -> Option<HomeEntry> {
        Some(HomeEntry {
            label: "Sound Test",
            target_page: LOCAL_PAGE,
            style: HomeStyle::NoStarLink,
            favoritable: true,
        })
    }
    fn home_active(&self, m: &Menu) -> bool {
        m.has_sound_test()
    }
    fn count(&self, m: &Menu, _page: usize) -> usize {
        m.tabs.soundtest.sounds.len()
    }
    fn entries(&self, m: &Menu, page: usize) -> Vec<Entry> {
        (0..self.count(m, page)).map(Entry::Row).collect()
    }
    fn row_view(&self, m: &Menu, _page: usize, row: usize) -> RowView {
        let label = m
            .tabs
            .soundtest
            .sounds
            .get(row)
            .map(|c| c.label())
            .unwrap_or_default();
        RowView::new(label, Widget::Plain, true)
    }
    fn parent(&self, _m: &Menu, _page: usize) -> Parent {
        Parent::Home
    }
    fn init_menu(&self, m: &mut Menu) {
        m.init_sound_test();
    }
    fn poll_session(&self, m: &mut Menu) {
        unsafe { poll_capture() };
        let snap = captured_snapshot();
        m.sync_captured(&snap);
        flush_test_log();
    }
    fn poll_idle(&self) {
        unsafe { poll_capture() };
        flush_test_log();
    }
    fn on_open(&self, m: &mut Menu) {
        let snap = captured_snapshot();
        m.sync_captured(&snap);
    }
    fn after_key(&self, m: &Menu, key: u32, closed: bool) {
        if !closed
            && let Some(cand) = m.sound_test_trigger(key)
        {
            play_candidate(cand);
        }
    }
    fn on_session_end(&self) {
        flush_test_log();
    }
    fn sound_played(
        &self,
        meta: u32,
        sound: u32,
        set: u32,
        flag: u32,
        q_before: u32,
        q_after: u32,
    ) {
        if meta == 0 {
            return;
        }
        LAST_META.store(meta, Ordering::Relaxed);
        LAST_SOUND.store(sound, Ordering::Relaxed);
        LAST_SET.store(set, Ordering::Relaxed);
        LAST_FLAG.store(flag, Ordering::Relaxed);
        LAST_Q_BEFORE.store(q_before, Ordering::Relaxed);
        LAST_Q_AFTER.store(q_after, Ordering::Relaxed);
        LAST_SEQ.fetch_add(1, Ordering::Release);
    }
    fn shots(&self) -> Vec<Shot> {
        vec![Shot {
            name: "soundtest",
            setup: |m| {
                m.page = SOUND_TEST_PAGE;
                m.init_sound_test();
                m.row = 2;
            },
        }]
    }
}
