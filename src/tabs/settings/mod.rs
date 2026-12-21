use crate::core::tab::{
    DecodedFav, HomeEntry, HomeGroup, HomeStyle, PageDef, Parent, RowView, Shot, Tab, Widget,
};
pub mod presets;
use crate::i18n::{ButtonIcons, ConnectedPad, Language};
use crate::keys::{cycle_toggle_key, is_valid_toggle_key, key_ini_name, key_label, DEFAULT_TOGGLE, ESC};
use crate::menu::Menu;
use crate::pad::PadCombo;
use presets::{PresetAction, PresetInfo, Rename};
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const PAGE_COUNT: usize = 3;
pub const LOCAL_PAGE: usize = 0;
pub const SETTINGS_PAGE: usize = crate::tabs::SETTINGS_BASE + LOCAL_PAGE;
pub const SETTINGS_KB_KEY: usize = crate::tabs::ROW_BASE_SETTINGS;
pub const SETTINGS_PAD_COMBO: usize = SETTINGS_KB_KEY + 1;
pub const SETTINGS_MENU_SCALE: usize = SETTINGS_KB_KEY + 2;
pub const SETTINGS_LANGUAGE: usize = SETTINGS_KB_KEY + 3;
pub const SETTINGS_BUTTON_ICONS: usize = SETTINGS_KB_KEY + 4;
pub const SETTINGS_REMEMBER_OPTIONS: usize = SETTINGS_KB_KEY + 5;
pub const ROW_COUNT: usize = 7;
/// Seconds the Reset to Defaults row stays armed after the first press.
const RESET_ARM_SECS: u64 = 5;
/// Settings page rows: Menu Scale, Language, Button Icons, Remember Options,
/// Presets link, Keyboard Shortcuts link, Reset to Defaults.
pub const REMEMBER_ROW: usize = 3;
const PRESETS_LINK_ROW: usize = 4;
const KB_LINK_ROW: usize = 5;
const RESET_ROW: usize = 6;

pub const BINDS_PAGE:usize=SETTINGS_PAGE+1;
pub const PRESETS_PAGE:usize=SETTINGS_PAGE+2;
const PAGES: &[PageDef] = &[
    PageDef::new("Settings", "MODS / SETTINGS", false),
    PageDef::new("Keyboard Shortcuts","MODS / SETTINGS / KEYBOARD SHORTCUTS",false),
    PageDef::new("Presets","MODS / SETTINGS / PRESETS",false),
];
// True on the UI thread while a preset name is being typed, so text keys are
// routed to the menu (the Tab trait's text_input() has no Menu argument).
thread_local! {
    static RENAMING: Cell<bool> = const { Cell::new(false) };
}
fn renaming_active() -> bool {
    RENAMING.with(|c| c.get())
}
fn set_renaming(on: bool) {
    RENAMING.with(|c| c.set(on));
}

/// A reset action that could not be applied yet because a game-facing module was not ready.
/// The UI thread retries it from Settings poll_session/poll_idle once the game/module is ready.
struct ResetRetry {
    tab: &'static str,
    item: &'static str,
    reason: &'static str,
    attempts: u32,
    last_try: Instant,
    retry: fn() -> Result<(), &'static str>,
}
static RESET_RETRIES: Mutex<Vec<ResetRetry>> = Mutex::new(Vec::new());
const RESET_RETRY_INTERVAL: Duration = Duration::from_millis(250);
const RESET_RETRY_MAX_ATTEMPTS: u32 = 120;

/// Registers one live reset step that was not ready during Settings > Reset to Defaults.
pub(crate) fn add_reset_retry(
    tab: &'static str,
    item: &'static str,
    reason: &'static str,
    retry: fn() -> Result<(), &'static str>,
) {
    let mut list = RESET_RETRIES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(entry) = list.iter_mut().find(|e| e.tab == tab && e.item == item) {
        entry.reason = reason;
        entry.retry = retry;
        entry.attempts = 0;
        entry.last_try = Instant::now();
        return;
    }
    list.push(ResetRetry {
        tab,
        item,
        reason,
        attempts: 0,
        last_try: Instant::now(),
        retry,
    });
}

pub(crate) fn clear_reset_retries() {
    RESET_RETRIES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
}

pub(crate) fn pending_reset_count() -> usize {
    RESET_RETRIES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .len()
}

fn retry_pending_resets_at(now: Instant) {
    let mut resolved = Vec::new();
    let mut gave_up = Vec::new();
    {
        let mut list = RESET_RETRIES.lock().unwrap_or_else(|e| e.into_inner());
        if list.is_empty() {
            return;
        }
        list.retain_mut(|entry| {
            if now.saturating_duration_since(entry.last_try) < RESET_RETRY_INTERVAL {
                return true;
            }
            entry.last_try = now;
            entry.attempts += 1;
            match (entry.retry)() {
                Ok(()) => {
                    resolved.push((entry.tab, entry.item, entry.attempts));
                    false
                }
                Err(reason) => {
                    entry.reason = reason;
                    if entry.attempts >= RESET_RETRY_MAX_ATTEMPTS {
                        gave_up.push((entry.tab, entry.item, reason, entry.attempts));
                        false
                    } else {
                        true
                    }
                }
            }
        });
    }
    for (tab, item, attempts) in resolved {
        crate::log(format!(
            "ui: reset retry tab={tab} item={item} attempts={attempts} result=ok"
        ));
    }
    for (tab, item, reason, attempts) in gave_up {
        crate::log(format!(
            "ui: reset retry tab={tab} item={item} attempts={attempts} result=gave_up reason={reason}"
        ));
    }
}

fn retry_pending_resets() {
    retry_pending_resets_at(Instant::now());
}

#[derive(Clone, PartialEq, Default, Debug)]
pub struct State {
    pub dirty: bool,
    /// Set by the first press on Reset to Defaults; a second press within RESET_ARM_SECS confirms.
    pub reset_armed: Option<std::time::Instant>,
    pub presets: Vec<PresetInfo>,
    pub preset_action: PresetAction,
    /// Preset id whose Delete action was armed by the first Enter press.
    pub preset_delete_armed: Option<u32>,
    /// Set by the first press on Delete All Presets; a second press within RESET_ARM_SECS confirms.
    pub preset_delete_all_armed: Option<std::time::Instant>,
    pub preset_renaming: Option<Rename>,
}

impl State {
    pub fn armed(&self) -> bool {
        self.reset_armed.is_some_and(|t| t.elapsed().as_secs() < RESET_ARM_SECS)
    }
    pub fn delete_all_armed(&self) -> bool {
        self.preset_delete_all_armed.is_some_and(|t| t.elapsed().as_secs() < RESET_ARM_SECS)
    }
}

fn stop_renaming(m: &mut Menu) {
    m.tabs.settings.preset_renaming = None;
    set_renaming(false);
}

fn commit_rename(m: &mut Menu) {
    let Some(r) = m.tabs.settings.preset_renaming.take() else {
        return;
    };
    set_renaming(false);
    let Some(ini) = page_ini() else { return };
    let Some(info) = m.tabs.settings.presets.iter().find(|p| p.id == r.id).cloned() else {
        return;
    };
    let name = r.text.trim().to_string();
    if presets::rename(&presets::dir_for(&ini), &info, &name).is_some() {
        presets::refresh_state(m, &ini);
        m.tabs.settings.preset_action = PresetAction::Load;
    }
}

fn page_ini() -> Option<PathBuf> {
    crate::core::log::DIR.get().map(|d| d.join("ModMenu.ini"))
}

fn save_new_preset(m: &mut Menu) {
    let Some(ini) = page_ini() else {
        crate::log("ui: preset action=save name=\"\" keys=0 result=failed:no_dir");
        return;
    };
    let dir = presets::dir_for(&ini);
    if let Some(info) = presets::save_new(m, &ini, &dir) {
        presets::refresh_state(m, &ini);
        m.tabs.settings.preset_delete_armed = None;
        if let Some(pos) = m.tabs.settings.presets.iter().position(|p| p.id == info.id) {
            m.row = 1 + pos;
            m.top = m.row.saturating_sub(crate::menu::page_rows(m) - 1);
        }
    }
}

fn presets_press(m: &mut Menu, k: u32) {
    use crate::keys::{BACK, ENTER, LEFT, RIGHT};
    if m.tabs.settings.preset_renaming.is_some() {
        // Keyboard edits go through type_key; pad presses commit or cancel.
        if k == ENTER {
            commit_rename(m);
        } else if k == BACK || k == ESC {
            stop_renaming(m);
        }
        return;
    }
    let n = m.tabs.settings.presets.len();
    let last = 1 + n.max(1);
    if m.row == 0 {
        if k == ENTER {
            save_new_preset(m);
        }
        return;
    }
    if m.row == last {
        if k == ENTER {
            if !m.tabs.settings.delete_all_armed() {
                m.tabs.settings.preset_delete_all_armed = Some(std::time::Instant::now());
                return;
            }
            m.tabs.settings.preset_delete_all_armed = None;
            let Some(ini) = page_ini() else {
                crate::log("ui: preset action=delete_all name=\"all\" presets=0/0 keys=0 result=failed:no_dir");
                return;
            };
            let dir = presets::dir_for(&ini);
            let list = presets::list(&dir);
            presets::delete_all(&dir, &list);
            presets::refresh_state(m, &ini);
            m.row = 0;
            m.top = 0;
        }
        return;
    }
    if n == 0 || m.row > n {
        return;
    }
    let Some(info) = m.tabs.settings.presets.get(m.row - 1).cloned() else {
        return;
    };
    if m.tabs.settings.preset_delete_armed == Some(info.id) {
        if k == ENTER {
            m.tabs.settings.preset_delete_armed = None;
            let Some(ini) = page_ini() else {
                crate::log(format!(
                    "ui: preset action=delete name=\"{}\" keys={} result=failed:no_dir",
                    info.name, info.keys
                ));
                return;
            };
            let dir = presets::dir_for(&ini);
            presets::delete(&dir, &info);
            presets::refresh_state(m, &ini);
            m.tabs.settings.preset_action = PresetAction::Load;
            m.row = m.row.min(m.count().saturating_sub(1));
            m.top = m.top.min(m.row);
        } else if matches!(k, LEFT | RIGHT) {
            m.tabs.settings.preset_delete_armed = None;
            m.tabs.settings.preset_action = m.tabs.settings.preset_action.step(k == RIGHT);
        }
        return;
    }
    match k {
        LEFT | RIGHT => {
            m.tabs.settings.preset_action = m.tabs.settings.preset_action.step(k == RIGHT);
            m.tabs.settings.preset_delete_armed = None;
        }
        ENTER => match m.tabs.settings.preset_action {
            PresetAction::Load => {
                if let Some(ini) = page_ini() {
                    let dir = presets::dir_for(&ini);
                    presets::load(m, &ini, &info, &dir);
                }
            }
            PresetAction::Overwrite => {
                if let Some(ini) = page_ini() {
                    let dir = presets::dir_for(&ini);
                    if presets::overwrite(m, &ini, &info, &dir).is_some() {
                        presets::refresh_state(m, &ini);
                        m.tabs.settings.preset_action = PresetAction::Load;
                    }
                }
            }
            PresetAction::Delete => {
                m.tabs.settings.preset_delete_armed = Some(info.id);
            }
            PresetAction::Rename => {
                if m.using_pad {
                    crate::log(format!(
                        "ui: preset action=rename name=\"{}\" keys={} result=failed:keyboard_only",
                        info.name, info.keys
                    ));
                } else {
                    m.tabs.settings.preset_renaming = Some(Rename {
                        id: info.id,
                        text: String::new(),
                    });
                    set_renaming(true);
                }
            }
        },
        _ => {}
    }
}

fn presets_row_view(m: &Menu, row: usize) -> RowView {
    let n = m.tabs.settings.presets.len();
    let last = 1 + n.max(1);
    if row == 0 {
        return RowView::new("Save Current Settings", Widget::Action { verb: "Save" }, true);
    }
    if row == last {
        let verb = if m.tabs.settings.delete_all_armed() {
            "Press again to delete"
        } else {
            "Delete all"
        };
        return RowView::new("Delete All Presets", Widget::Action { verb }, true);
    }
    if n == 0 {
        return RowView::new("No presets saved yet", Widget::EmptyHint, true);
    }
    let Some(info) = m.tabs.settings.presets.get(row - 1) else {
        return RowView::new("", Widget::EmptyHint, true);
    };
    if let Some(r) = &m.tabs.settings.preset_renaming
        && r.id == info.id
    {
        return RowView::new(
            format!("Rename {}", info.name),
            Widget::Setting {
                text: format!("{}_", r.text),
                capturing: true,
            },
            true,
        );
    }
    let text = if m.tabs.settings.preset_delete_armed == Some(info.id) {
        "Delete?"
    } else {
        m.tabs.settings.preset_action.label()
    };
    RowView::new(info.name.clone(), Widget::Choice { text: text.into() }, true)
}

fn reset_row(m: &mut Menu, k: u32) {
    use crate::keys::ENTER;
    if k != ENTER {
        return;
    }
    if !m.tabs.settings.armed() {
        m.tabs.settings.reset_armed = Some(std::time::Instant::now());
        return;
    }
    m.tabs.settings.reset_armed = None;
    let ini = crate::core::log::DIR.get().map(|d| d.join("ModMenu.ini"));
    reset_everything(m, ini.as_deref());
}

/// True when `text` contains at least one non-comment, non-empty INI line. Used to avoid
/// replacing a real settings backup with the comment-only file left by a previous reset.
fn ini_has_settings(text: &str) -> bool {
    text.trim_start_matches('\u{feff}').lines().any(|line| {
        let t = line.trim();
        !t.is_empty() && !t.starts_with(';') && !t.starts_with('#')
    })
}

fn backup_free(path: &std::path::Path) -> bool {
    !path.exists() || std::fs::metadata(path).map(|m| m.len() == 0).unwrap_or(false)
}

/// Pick the backup destination without ever overwriting a non-empty previous backup:
/// `<ini>.before-reset.bak` first, then `<ini>.before-reset.1.bak`, `.2.bak`, ...
fn next_backup_path(ini: &Path) -> PathBuf {
    let primary = PathBuf::from(format!("{}.before-reset.bak", ini.display()));
    if backup_free(&primary) {
        return primary;
    }
    for n in 1..=9999u32 {
        let cand = PathBuf::from(format!("{}.before-reset.{n}.bak", ini.display()));
        if backup_free(&cand) {
            return cand;
        }
    }
    PathBuf::from(format!("{}.before-reset.{}.bak", ini.display(), std::process::id()))
}

/// Resets every persisted value of the whole menu (all tabs, menu settings, favourites,
/// per-row keybinds) to defaults, applies it live and rewrites the ini. The old ini is
/// atomically kept as `<ini>.before-reset.bak` (or a numbered `.before-reset.N.bak` when
/// that backup already holds settings); an existing good backup is never overwritten by
/// a repeated reset. One-shot actions are never run.
pub fn reset_everything(m: &mut Menu, ini: Option<&Path>) -> bool {
    let mut backup = "none".to_string();
    if let Some(p) = ini.filter(|p| p.exists()) {
        let default_bak = PathBuf::from(format!("{}.before-reset.bak", p.display()));
        let raw = match std::fs::read(p) {
            Ok(raw) => raw,
            Err(e) => {
                crate::log(format!("ui: settings reset_defaults scope=all backup={} result=failed error={e} (nothing was reset)", default_bak.display()));
                return false;
            }
        };
        let has_settings = match std::str::from_utf8(&raw) {
            Ok(text) => ini_has_settings(text),
            // Unreadable text may still hold settings; keep a raw copy.
            Err(_) => raw.iter().any(|b| !b.is_ascii_whitespace()),
        };
        if has_settings {
            let bak = next_backup_path(p);
            if let Err(e) = crate::core::ini::write_atomic_bytes(&bak, &raw) {
                crate::log(format!("ui: settings reset_defaults scope=all backup={} result=failed error={e} (nothing was reset)", bak.display()));
                return false;
            }
            backup = bak.display().to_string();
        } else if default_bak.exists() {
            backup = format!("{} (kept existing)", default_bak.display());
        }
    }
    m.capturing_key = false;
    m.binds.capture = None;
    stop_renaming(m);
    m.tabs.settings.preset_delete_armed = None;
    m.tabs.settings.preset_delete_all_armed = None;
    clear_reset_retries();
    let mut names = Vec::new();
    for tab in crate::tabs::TABS {
        tab.reset_defaults(m);
        names.push(tab.id());
    }
    m.menu_scale = Default::default();
    m.language = Language::default();
    m.button_icons = ButtonIcons::default();
    m.remember_options = true;
    m.detected_pad = None;
    m.toggle_key = DEFAULT_TOGGLE;
    m.pad_combo = PadCombo::RbLeft;
    m.favorites.clear();
    m.binds.rows.clear();
    // The ini is rewritten with only a self-describing reset header plus game-derived
    // story-outfit memory, which is not a setting/modification and must survive Reset to
    // Defaults (research/STORY_OUTFIT.md). Keep the file non-empty so a successful reset is
    // never mistaken for a truncated/corrupt zero-byte config.
    let written = match ini {
        Some(p) => crate::ini::update(p, |s| {
            let story = crate::ini::extract_section(s, "StoryOutfit");
            s.clear();
            s.push_str("; ModMenu settings were reset to defaults.\r\n");
            s.push_str("; Previous settings are kept in ModMenu.ini.before-reset.bak (or a numbered .before-reset.N.bak).\r\n");
            if let Some(body) = story {
                let lines: Vec<&str> = body.lines().filter(|l| !l.trim().is_empty()).collect();
                if !lines.is_empty() {
                    s.push_str("[StoryOutfit]\r\n");
                    for line in lines {
                        s.push_str(line.trim_end());
                        s.push_str("\r\n");
                    }
                }
            }
            // Also flush a just-captured in-memory story outfit/hair baseline
            // that had not hit the ini yet.
            crate::tabs::player::story_outfit::save(s);
            crate::player::hair::save(s);
        })
        .map_err(|e| e.to_string()),
        None => Ok(()),
    };
    m.fav_dirty = false;
    m.binds.clear_dirty();
    crate::tabs::clear_all_dirty(m);
    m.tabs.settings.dirty = false;
    let result = match &written {
        Ok(()) => "ok".to_string(),
        Err(e) => format!("ini_write_failed:{e}"),
    };
    crate::log(format!(
        "ui: settings reset_defaults scope=all presets=kept story_outfit=kept tabs=[{}] favourites=cleared keybinds=cleared MenuScale={} Language={} ButtonIcons={} RememberOptions={} ToggleKey={} ControllerOpen={} retries_pending={} backup={backup} result={result}",
        names.join(","),
        m.menu_scale.label(),
        m.language.code(),
        m.button_icons.ini_value(),
        m.remember_options,
        key_ini_name(m.toggle_key),
        m.pad_combo.ini_value(),
        pending_reset_count()
    ));
    written.is_ok()
}

pub static TAB: SettingsTab = SettingsTab;

pub struct SettingsTab;

fn set_key_row(m: &mut Menu, k: u32) {
    use crate::keys::{ENTER, LEFT, RIGHT};
    if k == ENTER {
        m.capturing_key = !m.capturing_key;
    } else if matches!(k, LEFT | RIGHT) {
        m.capturing_key = false;
        let next = cycle_toggle_key(m.toggle_key, k == RIGHT);
        m.toggle_key = next;
        m.tabs.settings.dirty = true;
        crate::log(format!("ui: ToggleKey={} (vk={next})", key_ini_name(next)));
    }
}

fn set_scale_row(m: &mut Menu, k: u32) {
    use crate::keys::{ENTER, LEFT, RIGHT};
    if matches!(k, LEFT | RIGHT | ENTER) {
        m.menu_scale = m.menu_scale.step(k != LEFT);
        m.tabs.settings.dirty = true;
        // Applied live by the overlay window on its next frame.
        crate::log(format!(
            "ui: MenuScale={} factor={:.3}",
            m.menu_scale.label(),
            m.menu_scale.factor()
        ));
    }
}

fn set_pad_row(m: &mut Menu, k: u32) {
    use crate::keys::{ENTER, LEFT, RIGHT};
    if matches!(k, LEFT | RIGHT | ENTER) {
        let idx = m.pad_combo as usize;
        let next_idx = (idx + if k == LEFT { PadCombo::COUNT - 1 } else { 1 }) % PadCombo::COUNT;
        m.pad_combo = PadCombo::from_index(next_idx);
        m.tabs.settings.dirty = true;
        crate::log(format!("ui: ControllerOpen={}", m.pad_combo.ini_value()));
    }
}

fn set_language_row(m: &mut Menu, k: u32) {
    use crate::keys::{ENTER, LEFT, RIGHT};
    if !matches!(k, LEFT | RIGHT | ENTER) {
        return;
    }
    let next = m.language.step(k != LEFT);
    if next != m.language {
        m.language = next;
        m.tabs.settings.dirty = true;
        crate::log(format!(
            "ui: Language={} ({})",
            m.language.code(),
            m.language.native_name()
        ));
    }
}

fn set_button_icons_row(m: &mut Menu, k: u32) {
    use crate::keys::{ENTER, LEFT, RIGHT};
    if !matches!(k, LEFT | RIGHT | ENTER) {
        return;
    }
    let next = m.button_icons.step(k != LEFT);
    if next == m.button_icons {
        return;
    }
    m.button_icons = next;
    if m.button_icons == ButtonIcons::Auto {
        // Re-detect when the user selects Auto so a connected pad is followed immediately.
        m.detected_pad = crate::pad::detect_connected_pad();
    }
    m.tabs.settings.dirty = true;
    crate::log(format!(
        "ui: ButtonIcons={} pad_style={} detected={}",
        m.button_icons.ini_value(),
        m.pad_style().label(),
        match m.detected_pad {
            Some(ConnectedPad::Xbox) => "Xbox",
            Some(ConnectedPad::PlayStation) => "PlayStation",
            None => "none",
        }
    ));
}

fn set_remember_options_row(m: &mut Menu, k: u32) {
    use crate::keys::{ENTER, LEFT, RIGHT};
    if !matches!(k, LEFT | RIGHT | ENTER) {
        return;
    }
    m.remember_options = !m.remember_options;
    m.tabs.settings.dirty = true;
    crate::log(format!(
        "ui: RememberOptions={}",
        if m.remember_options { "on" } else { "off" }
    ));
}

impl Menu {
    pub fn apply_captured_key(&mut self, vk: u32) -> bool {
        self.capturing_key = false;
        if vk == ESC || !is_valid_toggle_key(vk) {
            return false;
        }
        self.toggle_key = vk;
        self.tabs.settings.dirty = true;
        crate::log(format!("ui: ToggleKey={} (vk={vk}) captured", key_ini_name(vk)));
        true
    }
}

impl Tab for SettingsTab {
    fn id(&self) -> &'static str {
        "settings"
    }
    fn reset_defaults(&self, m: &mut Menu) {
        stop_renaming(m);
        m.tabs.settings.reset_armed = None;
        m.tabs.settings.preset_delete_armed = None;
        m.tabs.settings.preset_delete_all_armed = None;
        m.tabs.settings.dirty = false;
        m.capturing_key = false;
        m.binds.capture = None;
        m.binds.rows.clear();
        m.binds.clear_dirty();
        m.menu_scale = Default::default();
        m.language = Language::default();
        m.button_icons = ButtonIcons::default();
        m.remember_options = true;
        m.detected_pad = None;
        m.toggle_key = DEFAULT_TOGGLE;
        m.pad_combo = PadCombo::RbRight;
        let presets = m.tabs.settings.presets.len();
        crate::log(format!(
            "ui: reset tab=settings keys=MenuScale,Language,ButtonIcons,RememberOptions,ToggleKey,ControllerOpen keybinds=cleared presets=kept:{presets} not_ready=none result=ok"
        ));
    }
    fn poll_session(&self, _m: &mut Menu) {
        retry_pending_resets();
    }
    fn poll_idle(&self) {
        retry_pending_resets();
    }
    fn pages(&self) -> &'static [PageDef] {
        PAGES
    }
    fn home(&self) -> Option<HomeEntry> {
        Some(HomeEntry {
            label: "Settings",
            target_page: LOCAL_PAGE,
            style: HomeStyle::Normal,
            favoritable: true,
        })
    }
    fn home_group(&self) -> HomeGroup {
        HomeGroup::Menu
    }
    // Old favorites stored the page as "Keybinds"; keep that identity after the rename.
    fn page_key_name(&self, local: usize) -> &'static str {
        if local == 1 { "Keybinds" } else { PAGES[local].name }
    }
    fn bind_list(&self,m:&Menu)->bool {m.page==BINDS_PAGE}
    fn text_input(&self) -> bool {
        renaming_active()
    }
    fn type_key(&self, m: &mut Menu, k: u32) -> bool {
        if m.page != PRESETS_PAGE {
            return false;
        }
        presets::type_key(m, k)
    }
    fn count(&self, m: &Menu, page: usize) -> usize {
        if page == 1 {
            crate::core::binds::FIXED_ROWS + m.binds.rows.len().max(1)
        } else if page == 2 {
            2 + m.tabs.settings.presets.len().max(1)
        } else {
            ROW_COUNT
        }
    }
    fn entries(&self, m: &Menu, page: usize) -> Vec<crate::menu::Entry> {
        use crate::menu::Entry::{Header, Row};
        let n = self.count(m, page);
        if page == 1 {
            let f = crate::core::binds::FIXED_ROWS;
            let mut out = vec![Header("Open Menu")];
            out.extend((0..f).map(Row));
            out.push(Header("Keybinds"));
            out.extend((f..n).map(Row));
            return out;
        }
        if page == 2 {
            let last = n - 1;
            let mut out = vec![Row(0), Header("Presets")];
            out.extend((1..last).map(Row));
            out.push(Header("Manage"));
            out.push(Row(last));
            return out;
        }
        (0..n).map(Row).collect()
    }
    fn row_view(&self, m: &Menu, _page: usize, row: usize) -> RowView {
        if _page == 2 {
            return presets_row_view(m, row);
        }
        if _page==1{
            let f = crate::core::binds::FIXED_ROWS;
            if row < f {
                return if row == 0 {
                    let (text, capturing) = if m.capturing_key {
                        ("Press a key...".to_string(), true)
                    } else {
                        (key_label(m.toggle_key), false)
                    };
                    RowView::new("Open Menu (Keyboard)", Widget::Setting { text, capturing }, true)
                } else {
                    RowView::new(
                        "Open Menu (Controller)",
                        Widget::Setting { text: m.pad_combo.label().to_string(), capturing: false },
                        true,
                    )
                };
            }
            return RowView::new(m.binds.rows.get(row-f).map_or("No keybinds yet. Press X (K) on any row to add one.",|b|b.path.as_str()),Widget::EmptyHint,true)
        }
        if row == REMEMBER_ROW {
            return RowView::new(
                "Remember Options",
                Widget::Switch { on: m.remember_options },
                true,
            );
        }
        if row == PRESETS_LINK_ROW {
            return RowView::new("Presets", Widget::Link, true);
        }
        if row == KB_LINK_ROW {
            return RowView::new("Keyboard Shortcuts", Widget::Link, true);
        }
        if row == RESET_ROW {
            let verb = if m.tabs.settings.armed() { "Press again to reset everything" } else { "Reset everything" };
            return RowView::new("Reset to Defaults", Widget::Action { verb }, true);
        }
        if row == 1 {
            return RowView::new(
                "Language",
                Widget::Choice { text: m.language.native_name().to_string() },
                true,
            );
        }
        if row == 2 {
            return RowView::new(
                "Button Icons",
                Widget::Choice { text: m.button_icons.label().to_string() },
                true,
            );
        }
        RowView::new(
            "Menu Scale",
            Widget::Choice { text: m.menu_scale.label().to_string() },
            true,
        )
    }
    fn favoritable(&self, _m: &Menu, page: usize, row: usize) -> bool {
        if page == 1 { row >= crate::core::binds::FIXED_ROWS } else { page == 0 && row == 0 }
    }
    fn row_view_by_id(&self, m: &Menu, row_id: usize) -> Option<RowView> {
        match row_id {
            SETTINGS_MENU_SCALE => Some(self.row_view(m, LOCAL_PAGE, 0)),
            _ => None,
        }
    }
    fn index(&self, _m: &Menu, _page: usize, _row: usize) -> usize {
        // Menu Scale is the only favourite/bindable row id; Remember Options still
        // needs a stable non-MAX index for the switch knob layer.
        match (_page, _row) {
            (LOCAL_PAGE, 0) => SETTINGS_MENU_SCALE,
            (LOCAL_PAGE, REMEMBER_ROW) => SETTINGS_REMEMBER_OPTIONS,
            _ => usize::MAX,
        }
    }
    fn fav_target(&self, _m: &Menu, _page: usize, row: usize) -> Option<crate::menu::Fav> {
        (_page == 0 && row == 0).then_some(crate::menu::Fav::Row(SETTINGS_MENU_SCALE))
    }
    fn owns_row(&self, row_id: usize) -> bool {
        row_id == SETTINGS_MENU_SCALE
    }
    fn value_at(&self, m: &Menu, row_id: usize) -> Option<f64> {
        match row_id {
            SETTINGS_MENU_SCALE => Some(m.menu_scale as usize as f64),
            _ => None,
        }
    }
    fn row_label(&self, row_id: usize) -> Option<&'static str> {
        match row_id {
            SETTINGS_MENU_SCALE => Some("Menu Scale"),
            _ => None,
        }
    }
    fn interact_row(&self, m: &mut Menu, row_id: usize, k: u32) {
        match row_id {
            SETTINGS_MENU_SCALE => set_scale_row(m, k),
            _ => {}
        }
    }
    fn press(&self, m: &mut Menu, _tab: usize, _page: usize, k: u32) {
        if _page == 2 {
            presets_press(m, k);
            return;
        }
        if _page == 1 {
            match m.row {
                0 => set_key_row(m, k),
                1 => set_pad_row(m, k),
                _ => {}
            }
            return;
        }
        match m.row {
            0 => set_scale_row(m, k),
            1 => set_language_row(m, k),
            2 => set_button_icons_row(m, k),
            REMEMBER_ROW => set_remember_options_row(m, k),
            PRESETS_LINK_ROW | KB_LINK_ROW => {
                if k == crate::keys::ENTER {
                    m.nav.push((m.page, m.row));
                    m.page = if m.row == PRESETS_LINK_ROW { PRESETS_PAGE } else { BINDS_PAGE };
                    m.row = 0;
                    m.top = 0;
                }
            }
            RESET_ROW => reset_row(m, k),
            _ => {}
        }
    }
    fn parent(&self, _m: &Menu, _page: usize) -> Parent {
        match _page {
            1 => Parent::Local { page: LOCAL_PAGE, row: KB_LINK_ROW },
            2 => Parent::Local { page: LOCAL_PAGE, row: PRESETS_LINK_ROW },
            _ => Parent::Home,
        }
    }
    fn encode_page(&self, local: usize) -> Option<&'static str> {
        (local == LOCAL_PAGE).then_some("Settings")
    }
    fn decode_page(&self, token: &str) -> Option<DecodedFav> {
        (token == "Settings").then_some(DecodedFav::Page(LOCAL_PAGE))
    }
    fn encode_row(&self, row_id: usize) -> Option<String> {
        let key = match row_id {
            SETTINGS_MENU_SCALE => "MenuScale",
            _ => return None,
        };
        Some(format!("row:Settings.{key}"))
    }
    fn decode_row(&self, owner: &str, key: &str) -> Option<usize> {
        if owner != "Settings" {
            return None;
        }
        match key {
            // Old favourites/keybinds on the removed Settings rows are dropped (kept in the ini).
            "MenuScale" => Some(SETTINGS_MENU_SCALE),
            _ => None,
        }
    }
    fn favorite_row_ids(&self) -> Vec<usize> {
        vec![SETTINGS_MENU_SCALE]
    }
    fn changed(&self, before: &Menu, after: &Menu) -> bool {
        before.toggle_key != after.toggle_key
            || before.pad_combo != after.pad_combo
            || before.menu_scale != after.menu_scale
            || before.language != after.language
            || before.button_icons != after.button_icons
            || before.remember_options != after.remember_options
            || before.detected_pad != after.detected_pad
            || before.capturing_key != after.capturing_key
    }
    fn load_priority(&self) -> u8 {
        0
    }
    fn always_load(&self) -> bool {
        true
    }
    fn save_priority(&self) -> u8 {
        0
    }
    fn load(&self, m: &mut Menu, path: &Path) {
        let saved_key = crate::ini::toggle(path).unwrap_or_else(|e| {
            crate::log(e);
            DEFAULT_TOGGLE
        });
        m.toggle_key = crate::keys::usable_toggle_key(saved_key);
        if m.toggle_key != saved_key {
            crate::log(format!(
                "ui: ToggleKey F12 (vk={saved_key}) is not usable here; falling back to {} (vk={}); pick another key in Settings",
                key_ini_name(m.toggle_key),
                m.toggle_key
            ));
        }
        m.pad_combo = crate::ini::pad_combo(path);
        m.menu_scale = crate::ini::menu_scale(path);
        m.language = crate::ini::language(path);
        m.button_icons = crate::ini::button_icons(path);
        m.remember_options = crate::ini::remember_options(path);
        presets::refresh_state(m, path);
    }
    fn on_open(&self, m: &mut Menu) {
        stop_renaming(m);
        m.tabs.settings.preset_delete_armed = None;
        m.tabs.settings.preset_delete_all_armed = None;
        if let Some(dir) = crate::core::log::DIR.get() {
            presets::refresh_state(m, &dir.join("ModMenu.ini"));
        }
    }
    fn save(&self, m: &Menu, s: &mut String) {
        m.binds.save(s);
        if m.tabs.settings.dirty {
            let kb_name = key_ini_name(m.toggle_key);
            let pad_name = m.pad_combo.ini_value();
            crate::ini::patch(s, "ModMenu", "ToggleKey", &kb_name);
            crate::ini::patch(s, "ModMenu", "ControllerOpen", pad_name);
            crate::ini::patch(s, "ModMenu", "MenuScale", m.menu_scale.label());
            crate::ini::patch(s, "ModMenu", "Language", m.language.code());
            crate::ini::patch(s, "ModMenu", "ButtonIcons", m.button_icons.ini_value());
            crate::ini::patch(
                s,
                "ModMenu",
                "RememberOptions",
                if m.remember_options { "true" } else { "false" },
            );
        }
    }
    fn dirty(&self, m: &Menu) -> bool {
        m.tabs.settings.dirty||m.binds.dirty()
    }
    fn clear_dirty(&self, m: &mut Menu) {
        m.binds.clear_dirty();
        m.tabs.settings.dirty = false;
    }
    fn capture_key(&self, m: &mut Menu, vk: u32) -> Option<bool> {
        Some(m.apply_captured_key(vk))
    }
    fn shots(&self) -> Vec<Shot> {
        use crate::menu::Fav;
        use crate::tabs::player::*;
        fn row_token(m: &Menu, row: usize) -> String {
            m.fav_target_at(row).unwrap().encode().unwrap()
        }
        fn demo(m: &mut Menu) {
            m.page = HEALTH_PAGE;
            m.load_binds(vec![
                (
                    Fav::Row(PLAYER_INVINCIBLE).encode().unwrap(),
                    "pad:LB+X;key:G".into(),
                ),
                (
                    Fav::Row(PLAYER_RESTORE_VITALS).encode().unwrap(),
                    "pad:RB+Up;key:F6".into(),
                ),
                (Fav::Row(ADD_CASH).encode().unwrap(), "key:J".into()),
            ]);
            m.row = 0;
            m.top = 0;
        }
        fn demo_shortcuts(m: &mut Menu) {
            demo(m);
            m.page = BINDS_PAGE;
            m.row = 0;
        }
        use crate::menu::MenuScale;
        // kind 0 = Home, 1 = Settings, 2 = Keyboard Shortcuts
        fn at(m: &mut Menu, scale: MenuScale, kind: u8) {
            m.menu_scale = scale;
            match kind {
                0 => m.page = crate::menu::HOME_PAGE,
                1 => {
                    m.page = SETTINGS_PAGE;
                    m.row = 0;
                }
                2 => demo_shortcuts(m),
                3 => {
                    m.favorites = vec![Fav::Page(SETTINGS_PAGE), Fav::Page(HEALTH_PAGE)];
                    m.page = crate::menu::HOME_PAGE;
                    m.row = 0;
                }
                _ => {
                    m.favorites = vec![Fav::Row(PLAYER_INVINCIBLE), Fav::Row(PROT_FIRE)];
                    m.page = HEALTH_PAGE;
                    m.row = 0;
                    m.top = 0;
                }
            }
        }
        vec![
            Shot {
                name: "bind-badge",
                setup: demo,
            },
            Shot {
                name: "bind-switch",
                setup: |m| {
                    m.page = HEALTH_PAGE;
                    m.row = 0;
                    m.top = 0;
                    m.load_binds(vec![
                        (
                            Fav::Row(PLAYER_INVINCIBLE).encode().unwrap(),
                            "pad:LB+X".into(),
                        ),
                        (
                            Fav::Row(PROT_BULLETS).encode().unwrap(),
                            "key:G".into(),
                        ),
                        (
                            Fav::Row(PROT_FIRE).encode().unwrap(),
                            "pad:RB+Up;key:H".into(),
                        ),
                    ]);
                },
            },
            Shot {
                name: "bind-action",
                setup: |m| {
                    m.page = crate::tabs::player::OUTFITS_PAGE;
                    m.top = 0;
                    m.row = 0;
                    m.tabs.player.values[CLEAN_UP] = Some(0.);
                    m.tabs.player.values[OUTFIT_RANDOM] = Some(0.);
                    m.tabs.player.values[OUTFIT_JASON] = Some(0.);
                    m.load_binds(vec![
                        (Fav::Row(CLEAN_UP).encode().unwrap(), "pad:LB+X".into()),
                        (Fav::Row(OUTFIT_RANDOM).encode().unwrap(), "key:G".into()),
                        (
                            Fav::Row(OUTFIT_JASON).encode().unwrap(),
                            "pad:RB+Up;key:H".into(),
                        ),
                    ]);
                },
            },
            Shot {
                name: "bind-choice",
                setup: |m| {
                    m.page = crate::tabs::VEHICLES_BASE;
                    m.top = 0;
                    m.row = 5;
                    let entries = vec![
                        (row_token(m, 5), "pad:LB+X".into()),
                        (row_token(m, 6), "key:G".into()),
                        (row_token(m, 7), "pad:RB+Up;key:H".into()),
                    ];
                    m.load_binds(entries);
                },
            },
            Shot {
                name: "bind-search",
                setup: |m| {
                    m.page = crate::tabs::SEARCH_BASE;
                    m.row = 0;
                    m.top = 0;
                    for c in b"REPAIR" {
                        m.type_key(*c as u32);
                    }
                    m.row = 1;
                    let token = m.focused_fav_target().unwrap().encode().unwrap();
                    m.load_binds(vec![(token, "pad:LB+X;key:G".into())]);
                },
            },
            Shot {
                name: "bind-capture",
                setup: |m| {
                    demo(m);
                    m.row = 1;
                    m.using_pad = true;
                    m.press(crate::keys::BIND);
                },
            },
            Shot {
                name: "bind-key",
                setup: |m| {
                    demo(m);
                    m.row = 1;
                    m.using_pad = false;
                    m.press(crate::keys::BIND);
                },
            },
            Shot {
                name: "bind-conflict",
                setup: |m| {
                    demo(m);
                    m.row = 1;
                    m.using_pad = false;
                    m.press(crate::keys::BIND);
                    m.press(71);
                },
            },
            Shot {
                name: "bind-conflict-pad",
                setup: |m| {
                    demo(m);
                    m.row = 1;
                    m.using_pad = true;
                    m.press(crate::keys::BIND);
                    let mut edges = crate::core::binds::Edges::default();
                    let pad = crate::input_block::XInputGamepad {
                        buttons: crate::pad::BTN_LB | crate::pad::BTN_X,
                        ..Default::default()
                    };
                    edges.pad(m, pad, true, true);
                },
            },
            Shot {
                name: "bind-list",
                setup: |m| {
                    demo(m);
                    m.page = BINDS_PAGE;
                },
            },
            Shot {
                name: "bind-empty",
                setup: |m| {
                    m.page = BINDS_PAGE;
                    m.row = 0;
                    m.top = 0;
                },
            },
            Shot {
                name: "settings-reset-armed",
                setup: |m| {
                    m.page = SETTINGS_PAGE;
                    m.row = RESET_ROW;
                    m.press(crate::keys::ENTER);
                },
            },
            Shot { name: "home-menu", setup: |m| m.page = crate::menu::HOME_PAGE },
            Shot { name: "shortcuts", setup: demo_shortcuts },
            Shot { name: "scale-home-small", setup: |m| at(m, MenuScale::Small, 0) },
            Shot { name: "scale-home-standard", setup: |m| at(m, MenuScale::Standard, 0) },
            Shot { name: "scale-home-large", setup: |m| at(m, MenuScale::Large, 0) },
            Shot { name: "scale-settings-small", setup: |m| at(m, MenuScale::Small, 1) },
            Shot { name: "scale-settings-standard", setup: |m| at(m, MenuScale::Standard, 1) },
            Shot { name: "scale-settings-large", setup: |m| at(m, MenuScale::Large, 1) },
            Shot { name: "scale-shortcuts-small", setup: |m| at(m, MenuScale::Small, 2) },
            Shot { name: "scale-shortcuts-standard", setup: |m| at(m, MenuScale::Standard, 2) },
            Shot { name: "scale-shortcuts-large", setup: |m| at(m, MenuScale::Large, 2) },
            Shot { name: "scale-favhome-small", setup: |m| at(m, MenuScale::Small, 3) },
            Shot { name: "scale-favsub-small", setup: |m| at(m, MenuScale::Small, 4) },
            Shot { name: "scale-favhome-standard", setup: |m| at(m, MenuScale::Standard, 3) },
            Shot { name: "scale-favsub-standard", setup: |m| at(m, MenuScale::Standard, 4) },
            Shot { name: "scale-favhome-large", setup: |m| at(m, MenuScale::Large, 3) },
            Shot { name: "scale-favsub-large", setup: |m| at(m, MenuScale::Large, 4) },
            Shot {
                name: "settings",
                setup: |m| {
                    m.page = SETTINGS_PAGE;
                    m.row = RESET_ROW;
                },
            },
            Shot {
                name: "settings-presets",
                setup: |m| {
                    m.tabs.settings.presets = vec![
                        PresetInfo { id: 1, name: "Preset 1".into(), keys: 14 },
                        PresetInfo { id: 2, name: "Preset 2".into(), keys: 9 },
                        PresetInfo { id: 3, name: "Preset 3".into(), keys: 21 },
                    ];
                    m.page = PRESETS_PAGE;
                    m.row = 1;
                    m.top = 0;
                },
            },
            Shot {
                name: "settings-presets-delete",
                setup: |m| {
                    m.tabs.settings.presets = vec![
                        PresetInfo { id: 1, name: "Preset 1".into(), keys: 14 },
                        PresetInfo { id: 2, name: "Preset 2".into(), keys: 9 },
                    ];
                    m.tabs.settings.preset_action = PresetAction::Delete;
                    m.tabs.settings.preset_delete_armed = Some(2);
                    m.page = PRESETS_PAGE;
                    m.row = 2;
                    m.top = 0;
                },
            },
            Shot {
                name: "settings-presets-rename",
                setup: |m| {
                    m.tabs.settings.presets =
                        vec![PresetInfo { id: 1, name: "Preset 1".into(), keys: 14 }];
                    m.tabs.settings.preset_renaming = Some(Rename {
                        id: 1,
                        text: "my preset".into(),
                    });
                    set_renaming(true);
                    m.page = PRESETS_PAGE;
                    m.row = 1;
                    m.top = 0;
                },
            },
            Shot {
                name: "settings-presets-empty",
                setup: |m| {
                    set_renaming(false);
                    m.tabs.settings.presets.clear();
                    m.page = PRESETS_PAGE;
                    m.row = 0;
                    m.top = 0;
                },
            },
            Shot {
                name: "settings-presets-delete-all",
                setup: |m| {
                    m.tabs.settings.presets = vec![
                        PresetInfo { id: 1, name: "Preset 1".into(), keys: 14 },
                        PresetInfo { id: 2, name: "Preset 2".into(), keys: 9 },
                    ];
                    m.tabs.settings.preset_delete_all_armed = Some(std::time::Instant::now());
                    m.page = PRESETS_PAGE;
                    m.row = 3;
                    m.top = 0;
                },
            },
            Shot {
                name: "settings-de",
                setup: |m| {
                    m.page = SETTINGS_PAGE;
                    m.row = 1;
                    m.language = Language::De;
                },
            },
            Shot {
                name: "settings-ja",
                setup: |m| {
                    m.page = SETTINGS_PAGE;
                    m.row = 1;
                    m.language = Language::Ja;
                },
            },
            Shot {
                name: "settings-ar",
                setup: |m| {
                    m.page = SETTINGS_PAGE;
                    m.row = 1;
                    m.language = Language::Ar;
                },
            },
            Shot {
                name: "settings-th",
                setup: |m| {
                    m.page = SETTINGS_PAGE;
                    m.row = 1;
                    m.language = Language::Th;
                },
            },
            Shot {
                name: "settings-ko",
                setup: |m| {
                    m.page = SETTINGS_PAGE;
                    m.row = 1;
                    m.language = Language::Ko;
                },
            },
            Shot {
                name: "settings-zh-cn",
                setup: |m| {
                    m.page = SETTINGS_PAGE;
                    m.row = 1;
                    m.language = Language::ZhCn;
                },
            },
            Shot {
                name: "settings-zh-tw",
                setup: |m| {
                    m.page = SETTINGS_PAGE;
                    m.row = 1;
                    m.language = Language::ZhTw;
                },
            },
            Shot {
                name: "footer-playstation",
                setup: |m| {
                    m.page = crate::tabs::player::HEALTH_PAGE;
                    m.row = 0;
                    m.top = 0;
                    m.using_pad = true;
                    m.button_icons = ButtonIcons::PlayStation;
                },
            },
        ]
    }
}

#[cfg(test)]
mod reset_retry_tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static CALLS: AtomicU32 = AtomicU32::new(0);

    fn ready_after_first_attempt() -> Result<(), &'static str> {
        if CALLS.fetch_add(1, Ordering::AcqRel) == 0 {
            Err("module_not_ready")
        } else {
            Ok(())
        }
    }

    #[test]
    fn pending_reset_retries_until_ready_and_then_resolves() {
        clear_reset_retries();
        CALLS.store(0, Ordering::Release);
        add_reset_retry("test", "module", "module_not_ready", ready_after_first_attempt);
        assert_eq!(pending_reset_count(), 1);
        let start = Instant::now();
        retry_pending_resets_at(start + RESET_RETRY_INTERVAL);
        assert_eq!(CALLS.load(Ordering::Acquire), 1);
        assert_eq!(pending_reset_count(), 1);
        retry_pending_resets_at(start + RESET_RETRY_INTERVAL * 2);
        assert_eq!(CALLS.load(Ordering::Acquire), 2);
        assert_eq!(pending_reset_count(), 0);
        clear_reset_retries();
    }
}
