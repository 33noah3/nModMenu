//! Settings presets: snapshots of everything persisted in ModMenu.ini.
//!
//! Storage is separate from ModMenu.ini: one file per preset under
//! `<mod dir>/presets/preset-<n>.ini`, written atomically (temp file + rename).
//! A snapshot is the whole ModMenu.ini after flushing pending changes, so every
//! tab and mod section (also ones added later) is included without a key list.
//! Loading writes the snapshot (minus the `[Preset]` metadata section) back to
//! ModMenu.ini and runs the same per-tab `load` + keybind + mod-config reload
//! paths the menu uses at startup, so every tab applies the values live.
//! Keybinds belong to a preset; the menu open key falls back to its default
//! when a preset has none, so a load never leaves the menu without an open key.

use crate::keys::{ENTER, ESC};
use crate::menu::Menu;
use crate::core::tab::Tab;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub const MAX_NAME_LEN: usize = 24;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PresetInfo {
    pub id: u32,
    pub name: String,
    pub keys: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum PresetAction {
    #[default]
    Load,
    Overwrite,
    Delete,
    Rename,
}

impl PresetAction {
    pub const ALL: [Self; 4] = [Self::Load, Self::Overwrite, Self::Delete, Self::Rename];
    pub fn label(self) -> &'static str {
        match self {
            Self::Load => "Load",
            Self::Overwrite => "Overwrite",
            Self::Delete => "Delete",
            Self::Rename => "Rename",
        }
    }
    pub fn step(self, forward: bool) -> Self {
        let i = Self::ALL.iter().position(|&a| a == self).unwrap_or(0);
        Self::ALL[(i + if forward { 1 } else { Self::ALL.len() - 1 }) % Self::ALL.len()]
    }
}

/// Inline rename buffer while the user types a new preset name.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Rename {
    pub id: u32,
    pub text: String,
}

pub fn dir_for(ini: &Path) -> PathBuf {
    ini.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .join("presets")
}

pub fn file_for(dir: &Path, id: u32) -> PathBuf {
    dir.join(format!("preset-{id}.ini"))
}

fn strip_comment(line: &str) -> &str {
    let b = line.as_bytes();
    for (i, &c) in b.iter().enumerate() {
        if (c == b';' || c == b'#') && (i == 0 || b[i - 1].is_ascii_whitespace()) {
            return &line[..i];
        }
    }
    line
}

/// Removes the `[Preset]` metadata section (and a UTF-8 BOM) from snapshot text.
pub fn strip_meta(text: &str) -> String {
    let mut out = String::new();
    let mut skip = false;
    for line in text.trim_start_matches('\u{feff}').lines() {
        let t = line.trim();
        if t.starts_with('[') && t.ends_with(']') {
            skip = t[1..t.len() - 1].trim().eq_ignore_ascii_case("Preset");
        }
        if !skip {
            out.push_str(line);
            out.push_str("\r\n");
        }
    }
    out
}

/// Number of `Key = Value` entries outside the `[Preset]` metadata section.
pub fn count_keys(text: &str) -> usize {
    let mut active = true;
    let mut n = 0;
    for line in text.trim_start_matches('\u{feff}').lines() {
        let t = strip_comment(line).trim();
        if t.starts_with('[') && t.ends_with(']') {
            active = !t[1..t.len() - 1].trim().eq_ignore_ascii_case("Preset");
        } else if active && t.contains('=') {
            n += 1;
        }
    }
    n
}

fn parse_name(content: &str) -> Option<String> {
    let mut active = false;
    for line in content.trim_start_matches('\u{feff}').lines() {
        let t = strip_comment(line).trim();
        if t.starts_with('[') && t.ends_with(']') {
            active = t[1..t.len() - 1].trim().eq_ignore_ascii_case("Preset");
        } else if active
            && let Some((k, v)) = t.split_once('=')
            && k.trim().eq_ignore_ascii_case("Name")
        {
            let v = v.trim();
            if !v.is_empty() {
                return Some(v.to_string());
            }
        }
    }
    None
}

fn parse_id(path: &Path) -> Option<u32> {
    let name = path.file_name()?.to_str()?;
    let stem = name.strip_prefix("preset-")?.strip_suffix(".ini")?;
    if stem.is_empty() || !stem.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    stem.parse().ok().filter(|n| *n >= 1)
}

/// Lists the presets in `dir`, sorted by id. Unrelated files are ignored.
pub fn list(dir: &Path) -> Vec<PresetInfo> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let path = entry.path();
        let Some(id) = parse_id(&path) else {
            continue;
        };
        let Ok(content) = fs::read_to_string(&path) else {
            continue;
        };
        let name = parse_name(&content).unwrap_or_else(|| format!("Preset {id}"));
        out.push(PresetInfo {
            id,
            name,
            keys: count_keys(&strip_meta(&content)),
        });
    }
    out.sort_by_key(|p| p.id);
    out
}

/// Reloads the preset list from disk into the settings tab state.
pub fn refresh_state(m: &mut Menu, ini: &Path) {
    m.tabs.settings.presets = list(&dir_for(ini));
}

fn next_preset(names: &[PresetInfo], dir: &Path) -> (u32, String) {
    let mut n = 1u32;
    loop {
        let name = format!("Preset {n}");
        let taken = names.iter().any(|p| p.name.eq_ignore_ascii_case(&name));
        if !taken && !file_for(dir, n).exists() {
            return (n, name);
        }
        n += 1;
    }
}

fn compose(name: &str, body: &str) -> String {
    let body = body.trim_start_matches('\u{feff}');
    let mut s = format!("; ModMenu settings preset\r\n[Preset]\r\nName = {name}\r\n");
    if !body.trim().is_empty() {
        s.push_str("\r\n");
        s.push_str(body);
        if !s.ends_with('\n') {
            s.push_str("\r\n");
        }
    }
    s
}

/// Writes `content` to `path` via a temp file in the same directory and a rename.
fn write_atomic(path: &Path, content: &str) -> io::Result<()> {
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("preset.ini");
    let tmp = path.with_file_name(format!("{file_name}.{}.tmp", std::process::id()));
    let mut f = fs::File::create(&tmp)?;
    let result = (|| {
        f.write_all(content.as_bytes())?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

fn read_current(ini: &Path) -> Result<String, String> {
    match fs::read_to_string(ini) {
        Ok(s) => Ok(strip_meta(&s)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(e.to_string()),
    }
}

fn log_line(action: &str, name: &str, keys: usize, path: &Path, result: &str) {
    crate::log(format!(
        "ui: preset action={action} name=\"{name}\" keys={keys} path=\"{}\" result={result}",
        path.display()
    ));
}

/// Saves all current settings as a new preset ("Preset 1", "Preset 2", ...).
pub fn save_new(m: &mut Menu, ini: &Path, dir: &Path) -> Option<PresetInfo> {
    let names = list(dir);
    let (id, name) = next_preset(&names, dir);
    let path = file_for(dir, id);
    if let Err(e) = fs::create_dir_all(dir) {
        log_line("save", &name, 0, &path, &format!("failed:{e}"));
        return None;
    }
    if !m.save_to(ini) {
        log_line("save", &name, 0, &path, "failed:ini_write");
        return None;
    }
    let body = match read_current(ini) {
        Ok(b) => b,
        Err(e) => {
            log_line("save", &name, 0, &path, &format!("failed:{e}"));
            return None;
        }
    };
    let keys = count_keys(&body);
    let content = compose(&name, &body);
    if let Err(e) = write_atomic(&path, &content) {
        log_line("save", &name, keys, &path, &format!("failed:{e}"));
        return None;
    }
    let ok = fs::read_to_string(&path).is_ok_and(|t| t == content);
    if !ok {
        log_line("save", &name, keys, &path, "failed:readback");
        return None;
    }
    log_line("save", &name, keys, &path, "ok");
    Some(PresetInfo { id, name, keys })
}

/// Replaces an existing preset with the current settings, keeping its name.
pub fn overwrite(m: &mut Menu, ini: &Path, info: &PresetInfo, dir: &Path) -> Option<PresetInfo> {
    let path = file_for(dir, info.id);
    if !path.exists() {
        log_line("overwrite", &info.name, 0, &path, "failed:missing");
        return None;
    }
    if !m.save_to(ini) {
        log_line("overwrite", &info.name, 0, &path, "failed:ini_write");
        return None;
    }
    let body = match read_current(ini) {
        Ok(b) => b,
        Err(e) => {
            log_line("overwrite", &info.name, 0, &path, &format!("failed:{e}"));
            return None;
        }
    };
    let keys = count_keys(&body);
    let content = compose(&info.name, &body);
    if let Err(e) = write_atomic(&path, &content) {
        log_line("overwrite", &info.name, keys, &path, &format!("failed:{e}"));
        return None;
    }
    let ok = fs::read_to_string(&path).is_ok_and(|t| t == content);
    if !ok {
        log_line("overwrite", &info.name, keys, &path, "failed:readback");
        return None;
    }
    log_line("overwrite", &info.name, keys, &path, "ok");
    Some(PresetInfo {
        id: info.id,
        name: info.name.clone(),
        keys,
    })
}

/// Applies the preset to the live menu through the startup load paths.
/// Loads into a fresh default Menu first, so every key missing from the preset
/// keeps its default instead of the value that happened to be set before.
/// Running effects the preset does not contain are switched off as well.
fn apply(m: &mut Menu, ini: &Path) {
    if m.live {
        // A pending Reset to Defaults step must not undo the preset afterwards.
        super::clear_reset_retries();
        crate::tabs::player::reset_missing(ini);
        crate::tabs::sandbox::TAB.reset_defaults(m);
        crate::vehicle_tools::garage::reset_defaults();
    }
    let mut fresh = Menu::fake();
    fresh.live = m.live;
    let mut order: Vec<usize> = (0..crate::tabs::TABS.len()).collect();
    order.sort_by_key(|&i| crate::tabs::TABS[i].load_priority());
    for i in order {
        crate::tabs::TABS[i].load(&mut fresh, ini);
    }
    match crate::ini::section_values(ini, "Keybinds") {
        Ok(values) => fresh.load_binds(values),
        Err(e) => crate::log(format!("ui: preset Keybinds: {e}")),
    }
    fresh.fav_dirty = false;
    fresh.binds.clear_dirty();
    // Copy the loaded state into the live menu, keeping only session/navigation fields.
    m.favorites = fresh.favorites;
    m.fav_dirty = false;
    m.binds = fresh.binds;
    m.toggle_key = fresh.toggle_key;
    m.pad_combo = fresh.pad_combo;
    m.menu_scale = fresh.menu_scale;
    m.language = fresh.language;
    m.button_icons = fresh.button_icons;
    m.remember_options = fresh.remember_options;
    m.tabs = fresh.tabs;
    m.tabs.settings.dirty = false;
    // [Freecam]/[NoClip]/[LongGunCarry]/[ClothingHider]/[FirstPerson] belong to the mod services, which
    // only read DIR/ModMenu.ini: re-run their existing reload paths when that is our ini.
    let live = crate::core::log::DIR.get().map(|d| d.join("ModMenu.ini"));
    if live.as_deref() == Some(ini) {
        crate::freecam::config::reload_unconditional("preset");
        crate::freecam::config::reload_noclip_unconditional("preset");
        crate::longgun::config::reload();
        crate::clothing::config::reload();
        crate::first_person::reload();
    }
}

/// Copies the preset back into ModMenu.ini and applies every tab live.
pub fn load(m: &mut Menu, ini: &Path, info: &PresetInfo, dir: &Path) -> bool {
    let path = file_for(dir, info.id);
    let raw = match fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) => {
            log_line("load", &info.name, 0, &path, &format!("failed:{e}"));
            return false;
        }
    };
    let body = strip_meta(&raw);
    let keys = count_keys(&body);
    if let Err(e) = crate::ini::update(ini, |s| {
        s.clear();
        s.push_str(&body);
    }) {
        log_line("load", &info.name, keys, &path, &format!("failed:{e}"));
        return false;
    }
    apply(m, ini);
    log_line("load", &info.name, keys, &path, "ok");
    true
}

/// Deletes one preset file.
pub fn delete(dir: &Path, info: &PresetInfo) -> bool {
    let path = file_for(dir, info.id);
    let err = match fs::remove_file(&path) {
        Ok(()) if !path.exists() => None,
        Ok(()) => Some("still_exists".to_string()),
        Err(e) => Some(e.to_string()),
    };
    match &err {
        None => {
            log_line("delete", &info.name, info.keys, &path, "ok");
            true
        }
        Some(e) => {
            log_line("delete", &info.name, info.keys, &path, &format!("failed:{e}"));
            false
        }
    }
}

/// Deletes every preset file in `dir` ("Delete all presets"). Other files are untouched.
pub fn delete_all(dir: &Path, items: &[PresetInfo]) -> (usize, bool) {
    let mut removed = 0usize;
    let mut failed = Vec::new();
    let mut keys = 0usize;
    for p in items {
        let path = file_for(dir, p.id);
        keys += p.keys;
        match fs::remove_file(&path) {
            Ok(()) if !path.exists() => removed += 1,
            Ok(()) => failed.push(format!("preset-{}.ini:still_exists", p.id)),
            Err(e) => failed.push(format!("preset-{}.ini:{e}", p.id)),
        }
    }
    let ok = failed.is_empty();
    let result = if ok {
        "ok".to_string()
    } else {
        format!("failed:{}", failed.join(","))
    };
    crate::log(format!(
        "ui: preset action=delete_all name=\"all\" presets={removed}/{} keys={keys} path=\"{}\" result={result}",
        items.len(),
        dir.display()
    ));
    (removed, ok)
}

/// Renames a preset by patching its `[Preset] Name` metadata.
pub fn rename(dir: &Path, info: &PresetInfo, new_name: &str) -> Option<PresetInfo> {
    let path = file_for(dir, info.id);
    let valid = !new_name.is_empty()
        && new_name.len() <= MAX_NAME_LEN
        && new_name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b' ');
    if !valid {
        log_line("rename", &info.name, info.keys, &path, "failed:invalid_name");
        return None;
    }
    if list(dir)
        .iter()
        .any(|p| p.id != info.id && p.name.eq_ignore_ascii_case(new_name))
    {
        log_line("rename", new_name, info.keys, &path, "failed:name_exists");
        return None;
    }
    let result = crate::ini::update(&path, |s| {
        crate::ini::patch(s, "Preset", "Name", new_name)
    });
    let ok = result.is_ok()
        && fs::read_to_string(&path)
            .ok()
            .and_then(|t| parse_name(&t))
            .as_deref()
            == Some(new_name);
    if !ok {
        log_line("rename", new_name, info.keys, &path, "failed:write");
        return None;
    }
    crate::log(format!(
        "ui: preset action=rename old=\"{}\" name=\"{new_name}\" keys={} path=\"{}\" result=ok",
        info.name,
        info.keys,
        path.display()
    ));
    Some(PresetInfo {
        id: info.id,
        name: new_name.to_string(),
        keys: info.keys,
    })
}

/// Handles ENTER/ESC/BACK and printable keys while a preset name is being edited.
/// Returns false only for keys the menu must still handle (e.g. the toggle key).
pub fn type_key(m: &mut Menu, k: u32) -> bool {
    use crate::keys::{BACK, BIND, DELETE, DOWN, FAV, LEFT, RIGHT, UP};
    let Some(mut r) = m.tabs.settings.preset_renaming.take() else {
        return false;
    };
    if k == ESC {
        super::stop_renaming(m);
        return true;
    }
    if k == BACK {
        if r.text.is_empty() {
            super::stop_renaming(m);
        } else {
            r.text.pop();
            m.tabs.settings.preset_renaming = Some(r);
        }
        return true;
    }
    if k == ENTER {
        m.tabs.settings.preset_renaming = Some(r);
        super::commit_rename(m);
        return true;
    }
    let ch = match k {
        32 => Some(' '),
        48..=57 => Some(k as u8 as char),
        65..=90 => Some((k as u8 + 32) as char),
        96..=105 => Some((b'0' + (k - 96) as u8) as char),
        _ => None,
    };
    if let Some(c) = ch {
        if r.text.len() < MAX_NAME_LEN {
            r.text.push(c);
        }
        m.tabs.settings.preset_renaming = Some(r);
        return true;
    }
    if matches!(k, UP | DOWN | LEFT | RIGHT | FAV | BIND | DELETE) {
        m.tabs.settings.preset_renaming = Some(r);
        return true;
    }
    m.tabs.settings.preset_renaming = Some(r);
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{ButtonIcons, Language};
    use crate::keys::{DEFAULT_TOGGLE, ENTER, LEFT, RIGHT};
    use crate::menu::{Fav, MenuScale};
    use crate::pad::PadCombo;
    use crate::tabs::player::{ADD_CASH, PLAYER_INVINCIBLE};
    use crate::tabs::vehicles::OPT_NO_DAMAGE;
    use crate::tabs::weapons::OPT_ENDLESS_AMMO;

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("modmenu-presets-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn full_ini() -> String {
        "\
[ModMenu]\r\n\
ToggleKey = F3\r\n\
ControllerOpen = LB+RB\r\n\
MenuScale = Large\r\n\
Language = ja\r\n\
ButtonIcons = PlayStation\r\n\
Favorites = row:Player.Invincible\r\n\
[Player]\r\n\
AddCash = 50000\r\n\
[Weapons]\r\n\
EndlessAmmo = 1\r\n\
[Vehicles]\r\n\
SpawnInside = 0\r\n\
NoVehicleDamage = 1\r\n\
[World]\r\n\
Traffic = 0\r\n\
People = 1\r\n\
[Teleport]\r\n\
Locations = 1|1,10,20,30\r\n\
[Keybinds]\r\n\
row:Player.Invincible = key:G\r\n"
            .to_string()
    }

    #[test]
    fn save_load_roundtrip_restores_every_tab_live() {
        let dir = temp("roundtrip");
        let ini = dir.join("ModMenu.ini");
        let pdir = dir_for(&ini);
        fs::write(&ini, full_ini()).unwrap();
        let mut m = Menu::fake();
        let info = save_new(&mut m, &ini, &pdir).unwrap();
        assert_eq!(info.name, "Preset 1");
        assert_eq!(info.id, 1);
        assert_eq!(info.keys, 14, "keys={}", info.keys);
        assert!(pdir.join("preset-1.ini").exists());
        let saved = fs::read_to_string(file_for(&pdir, 1)).unwrap();
        assert!(saved.contains("[Preset]") && saved.contains("Name = Preset 1"));
        assert!(saved.contains("EndlessAmmo = 1") && saved.contains("[Keybinds]"));
        assert!(saved.contains("Language = ja"), "{saved}");
        assert!(saved.contains("ButtonIcons = PlayStation"), "{saved}");

        // Change the ini to something else, then load the preset back.
        fs::write(&ini, "[ModMenu]\r\nToggleKey = Insert\r\nMenuScale = Small\r\nLanguage = en\r\nButtonIcons = Xbox\r\n").unwrap();
        let mut m = Menu::fake();
        m.toggle_key = 45;
        m.menu_scale = MenuScale::Small;
        m.language = Language::En;
        m.button_icons = ButtonIcons::Xbox;
        m.pad_combo = PadCombo::Off;
        m.favorites = vec![Fav::Row(ADD_CASH)];
        m.fav_dirty = true;
        m.load_binds(vec![]);
        assert!(load(&mut m, &ini, &info, &pdir));

        assert_eq!(m.toggle_key, 114); // F3
        assert_eq!(m.pad_combo, PadCombo::LbRb);
        assert_eq!(m.menu_scale, MenuScale::Large);
        assert_eq!(m.language, Language::Ja);
        assert_eq!(m.button_icons, ButtonIcons::PlayStation);
        assert_eq!(m.favorites, vec![Fav::Row(PLAYER_INVINCIBLE)]);
        assert_eq!(m.tabs.player.values[ADD_CASH], Some(50_000.));
        assert_eq!(m.tabs.weapons.values[OPT_ENDLESS_AMMO], 1.0);
        assert_eq!(m.tabs.vehicles.values[OPT_NO_DAMAGE], 1.0);
        assert!(m.tabs.teleport != Default::default());
        assert!(m.tabs.world != Default::default());
        let binding = m.binds.get(Fav::Row(PLAYER_INVINCIBLE)).unwrap();
        assert_eq!(binding.key, Some(71)); // G
        // Stale pending writes from before the load are gone; the ini matches the preset.
        assert!(!m.fav_dirty);
        assert!(!crate::tabs::any_dirty(&m));
        assert!(!m.binds.dirty());
        let written = fs::read_to_string(&ini).unwrap();
        assert!(written.contains("ToggleKey = F3"), "{written}");
        assert!(written.contains("Language = ja"), "{written}");
        assert!(written.contains("ButtonIcons = PlayStation"), "{written}");
        assert!(written.contains("EndlessAmmo = 1"), "{written}");
        assert!(!written.contains("[Preset]"), "metadata must not leak into ModMenu.ini");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_ignores_unknown_keys_and_missing_keys_keep_defaults() {
        let dir = temp("unknown");
        let ini = dir.join("ModMenu.ini");
        let pdir = dir_for(&ini);
        fs::create_dir_all(&pdir).unwrap();
        // Deliberately missing [ModMenu]/[Keybinds], plus unknown keys/sections.
        fs::write(
            file_for(&pdir, 1),
            "[Preset]\r\nName = Mixed\r\n\r\n\
[Player]\r\nAddCash = 10000\r\nNotARealSetting = 99\r\nMaxHealth = 500\r\nFastRegeneration = 1\r\n\
[Weapons]\r\nEndlessAmmo = 1\r\nBogusWeaponKey = yes\r\n\
[FutureFeature]\r\nSomeFutureKey = 42\r\n",
        )
        .unwrap();
        let list = list(&pdir);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "Mixed");
        assert_eq!(list[0].keys, 7);
        let mut m = Menu::fake();
        m.toggle_key = 45;
        m.pad_combo = PadCombo::Off;
        m.menu_scale = MenuScale::Large;
        m.favorites = vec![Fav::Row(PLAYER_INVINCIBLE)];
        m.load_binds(vec![(Fav::Row(PLAYER_INVINCIBLE).encode().unwrap(), "key:G".into())]);
        assert!(!m.binds.rows.is_empty());
        assert!(load(&mut m, &ini, &list[0], &pdir));
        // Known values are applied.
        assert_eq!(m.tabs.player.values[ADD_CASH], Some(10_000.));
        assert_eq!(m.tabs.weapons.values[OPT_ENDLESS_AMMO], 1.0);
        // Missing keys keep defaults.
        assert_eq!(m.toggle_key, DEFAULT_TOGGLE);
        assert_eq!(m.pad_combo, PadCombo::RbLeft);
        assert_eq!(m.menu_scale, MenuScale::Standard);
        assert!(m.favorites.is_empty());
        assert!(m.binds.rows.is_empty());
        // Removed health keys and unknown keys stay ignored; defaults stay intact.
        let defaults = Menu::fake();
        assert_eq!(m.tabs.player.values, defaults.tabs.player.values);
        assert_eq!(m.tabs.player.values[crate::tabs::player::RUN_SPEED], Some(1.));
        // Unknown keys are carried in the ini but ignored by every tab.
        assert!(fs::read_to_string(&ini).unwrap().contains("SomeFutureKey = 42"));
        assert!(!crate::tabs::any_dirty(&m));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_without_open_key_falls_back_to_default() {
        let dir = temp("openkey");
        let ini = dir.join("ModMenu.ini");
        let pdir = dir_for(&ini);
        fs::create_dir_all(&pdir).unwrap();
        for (id, body) in [
            (1, "[Player]\r\nAddCash = 1000\r\n"),
            (2, "[ModMenu]\r\nToggleKey = F12\r\n"),
            (3, "[ModMenu]\r\nToggleKey = Bogus\r\n"),
        ] {
            fs::write(file_for(&pdir, id), body).unwrap();
            let info = PresetInfo { id, name: format!("Preset {id}"), keys: 1 };
            let mut m = Menu::fake();
            m.toggle_key = 45;
            assert!(load(&mut m, &ini, &info, &pdir));
            assert_eq!(m.toggle_key, DEFAULT_TOGGLE, "preset {id}");
            assert!(m.tabs.settings.presets.len() >= 1);
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_new_flushes_pending_changes_and_numbers_presets() {
        let dir = temp("numbering");
        let ini = dir.join("ModMenu.ini");
        let pdir = dir_for(&ini);
        let mut m = Menu::fake();
        m.menu_scale = MenuScale::Large;
        m.toggle_key = 114;
        m.tabs.settings.dirty = true;
        let p1 = save_new(&mut m, &ini, &pdir).unwrap();
        assert_eq!((p1.id, p1.name.as_str()), (1, "Preset 1"));
        let content = fs::read_to_string(&ini).unwrap();
        assert!(content.contains("MenuScale = Large") && content.contains("ToggleKey = F3"));
        assert!(!m.tabs.settings.dirty);
        let p2 = save_new(&mut m, &ini, &pdir).unwrap();
        assert_eq!((p2.id, p2.name.as_str()), (2, "Preset 2"));
        assert!(delete(&pdir, &p1));
        let again = save_new(&mut m, &ini, &pdir).unwrap();
        assert_eq!((again.id, again.name.as_str()), (1, "Preset 1"));
        // Renaming keeps the file slot; a new preset skips the taken slot/name.
        let renamed = rename(&pdir, &again, "first").unwrap();
        assert_eq!(renamed.name, "first");
        let p3 = save_new(&mut m, &ini, &pdir).unwrap();
        assert_eq!((p3.id, p3.name.as_str()), (3, "Preset 3"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn overwrite_replaces_body_and_keeps_name() {
        let dir = temp("overwrite");
        let ini = dir.join("ModMenu.ini");
        let pdir = dir_for(&ini);
        fs::write(&ini, "[ModMenu]\r\nMenuScale = Large\r\n").unwrap();
        let mut m = Menu::fake();
        let info = save_new(&mut m, &ini, &pdir).unwrap();
        let before = fs::read_to_string(file_for(&pdir, 1)).unwrap();
        assert!(before.contains("MenuScale = Large"));
        fs::write(&ini, "[ModMenu]\r\nMenuScale = Small\r\n[Player]\r\nAddCash = 1000\r\n").unwrap();
        let updated = overwrite(&mut m, &ini, &info, &pdir).unwrap();
        assert_eq!(updated.id, 1);
        assert_eq!(updated.name, "Preset 1");
        let after = fs::read_to_string(file_for(&pdir, 1)).unwrap();
        assert!(after.contains("MenuScale = Small") && after.contains("AddCash = 1000"));
        assert!(!after.contains("MenuScale = Large"));
        assert_eq!(after.matches("Name = Preset 1").count(), 1);
        // Overwriting a missing preset fails without creating a file.
        let missing = PresetInfo { id: 99, name: "Gone".into(), keys: 0 };
        assert!(overwrite(&mut m, &ini, &missing, &pdir).is_none());
        assert!(!file_for(&pdir, 99).exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rename_updates_name_and_rejects_invalid_or_duplicate() {
        let dir = temp("rename");
        let ini = dir.join("ModMenu.ini");
        let pdir = dir_for(&ini);
        fs::write(&ini, "[ModMenu]\r\nMenuScale = Large\r\n").unwrap();
        let mut m = Menu::fake();
        let p1 = save_new(&mut m, &ini, &pdir).unwrap();
        let p2 = save_new(&mut m, &ini, &pdir).unwrap();
        let r = rename(&pdir, &p1, "my preset").unwrap();
        assert_eq!(r.name, "my preset");
        let listed = list(&pdir);
        assert_eq!(listed[0].name, "my preset");
        assert_eq!(listed[0].keys, p1.keys);
        assert!(rename(&pdir, &p1, "").is_none());
        assert!(rename(&pdir, &p1, "Bad!").is_none());
        assert!(rename(&pdir, &p1, "preset 2").is_none(), "duplicate name");
        assert_eq!(list(&pdir)[0].name, "my preset");
        assert_eq!(list(&pdir)[1].name, p2.name);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reset_to_defaults_keeps_presets() {
        let dir = temp("reset");
        let ini = dir.join("ModMenu.ini");
        let pdir = dir_for(&ini);
        fs::write(&ini, full_ini()).unwrap();
        let mut m = Menu::fake();
        let info = save_new(&mut m, &ini, &pdir).unwrap();
        let before = fs::read_to_string(file_for(&pdir, 1)).unwrap();
        m.language = Language::De;
        m.button_icons = ButtonIcons::PlayStation;
        assert!(crate::tabs::settings::reset_everything(&mut m, Some(&ini)));
        assert_eq!(m.language, Language::En, "reset must restore Language");
        assert_eq!(m.button_icons, ButtonIcons::Auto, "reset must restore Button Icons");
        let reset_text = fs::read_to_string(&ini).unwrap();
        assert!(reset_text.contains("reset to defaults"), "{reset_text}");
        assert!(!reset_text.contains("MenuScale") && !reset_text.contains("Language"), "{reset_text}");
        // Preset storage is untouched by Reset to Defaults.
        assert_eq!(fs::read_to_string(file_for(&pdir, 1)).unwrap(), before);
        assert_eq!(list(&pdir), vec![info.clone()]);
        // And the preset still restores the old settings after the reset.
        assert!(load(&mut m, &ini, &info, &pdir));
        assert_eq!(m.menu_scale, MenuScale::Large);
        assert_eq!(m.language, Language::Ja, "preset still restores Language after reset");
        assert_eq!(m.button_icons, ButtonIcons::PlayStation, "preset still restores Button Icons after reset");
        assert_eq!(m.tabs.player.values[ADD_CASH], Some(50_000.));
        assert_eq!(m.tabs.weapons.values[OPT_ENDLESS_AMMO], 1.0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn delete_all_empties_only_presets() {
        let dir = temp("deleteall");
        let ini = dir.join("ModMenu.ini");
        let pdir = dir_for(&ini);
        fs::write(&ini, full_ini()).unwrap();
        let mut m = Menu::fake();
        save_new(&mut m, &ini, &pdir).unwrap();
        save_new(&mut m, &ini, &pdir).unwrap();
        let ini_before = fs::read_to_string(&ini).unwrap();
        fs::write(pdir.join("keep.txt"), "not a preset").unwrap();
        fs::write(pdir.join("notes.ini"), "Keep = 1").unwrap();
        let items = list(&pdir);
        assert_eq!(items.len(), 2);
        let (removed, ok) = delete_all(&pdir, &items);
        assert!(ok);
        assert_eq!(removed, 2);
        assert!(list(&pdir).is_empty());
        assert!(!file_for(&pdir, 1).exists() && !file_for(&pdir, 2).exists());
        assert!(pdir.join("keep.txt").exists());
        assert_eq!(fs::read_to_string(pdir.join("notes.ini")).unwrap(), "Keep = 1");
        assert_eq!(fs::read_to_string(&ini).unwrap(), ini_before);
        // Deleting an empty list is a no-op success.
        let (removed, ok) = delete_all(&pdir, &[]);
        assert!(ok && removed == 0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn preset_writes_are_atomic() {
        let dir = temp("atomic");
        let clean = |d: &Path| {
            let leftovers: Vec<_> = fs::read_dir(d)
                .unwrap()
                .flatten()
                .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
                .collect();
            assert!(leftovers.is_empty(), "temp files left: {leftovers:?}");
        };
        // Failing write to a non-existent directory creates nothing.
        let missing = dir.join("missing").join("preset-1.ini");
        assert!(write_atomic(&missing, "x").is_err());
        assert!(!missing.exists());
        // Failing rename cleans up its temp file (target is an existing directory).
        let blocked = dir.join("blocked");
        fs::create_dir_all(&blocked).unwrap();
        fs::write(blocked.join("child"), "x").unwrap();
        assert!(write_atomic(&blocked, "x").is_err());
        assert!(blocked.is_dir());
        clean(&dir);
        // Normal save/overwrite keep no temp files and replace the file as a whole.
        let ini = dir.join("ModMenu.ini");
        let pdir = dir_for(&ini);
        let mut m = Menu::fake();
        fs::write(&ini, "[ModMenu]\r\nMenuScale = Large\r\n").unwrap();
        save_new(&mut m, &ini, &pdir).unwrap();
        clean(&pdir);
        fs::write(&ini, "[ModMenu]\r\nMenuScale = Small\r\n").unwrap();
        overwrite(&mut m, &ini, &PresetInfo { id: 1, name: "Preset 1".into(), keys: 1 }, &pdir).unwrap();
        clean(&pdir);
        assert_eq!(list(&pdir)[0].keys, 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn single_delete_removes_only_that_preset() {
        let dir = temp("deleteone");
        let ini = dir.join("ModMenu.ini");
        let pdir = dir_for(&ini);
        fs::write(&ini, "[ModMenu]\r\nMenuScale = Large\r\n").unwrap();
        let mut m = Menu::fake();
        let p1 = save_new(&mut m, &ini, &pdir).unwrap();
        let p2 = save_new(&mut m, &ini, &pdir).unwrap();
        assert!(delete(&pdir, &p1));
        assert_eq!(list(&pdir), vec![p2]);
        assert!(!delete(&pdir, &p1), "deleting twice fails");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn presets_page_navigation_and_actions() {
        use crate::core::tab::Widget;
        use crate::tabs::settings::{PRESETS_PAGE, SETTINGS_PAGE};
        let mut m = Menu::fake();
        m.page = SETTINGS_PAGE;
        assert_eq!(m.row_view(4).label, "Presets");
        assert!(matches!(m.row_view(4).widget, Widget::Link));
        assert!(m.fav_target_at(4).is_none());
        m.row = 4;
        m.press(ENTER);
        assert_eq!(m.page, PRESETS_PAGE);
        assert_eq!(m.breadcrumb(), "MODS / SETTINGS / PRESETS");
        assert_eq!(m.count(), 3); // Save, empty hint, Delete all
        assert_eq!(m.row_view(0).label, "Save Current Settings");
        assert!(matches!(m.row_view(0).widget, Widget::Action { verb: "Save" }));
        assert!(matches!(m.row_view(1).widget, Widget::EmptyHint));
        assert_eq!(m.row_view(2).label, "Delete All Presets");

        m.tabs.settings.presets = vec![
            PresetInfo { id: 1, name: "Preset 1".into(), keys: 3 },
            PresetInfo { id: 2, name: "Preset 2".into(), keys: 5 },
        ];
        assert_eq!(m.count(), 4);
        m.page = PRESETS_PAGE;
        m.row = 1;
        let preset = m.row_view(1);
        assert_eq!(preset.label, "Preset 1");
        assert!(matches!(preset.widget, Widget::Choice { ref text } if text == "Load"));
        // Left/Right cycles the action per preset.
        m.press(RIGHT);
        assert!(matches!(m.row_view(1).widget, Widget::Choice { ref text } if text == "Overwrite"));
        m.press(RIGHT);
        assert!(matches!(m.row_view(1).widget, Widget::Choice { ref text } if text == "Delete"));
        // Enter on Delete only arms; it does not need the filesystem yet.
        m.press(ENTER);
        assert_eq!(m.tabs.settings.preset_delete_armed, Some(1));
        assert!(matches!(m.row_view(1).widget, Widget::Choice { ref text } if text == "Delete?"));
        // Left/Right cancels the armed delete and cycles on from Delete.
        m.press(LEFT);
        assert_eq!(m.tabs.settings.preset_delete_armed, None);
        assert!(matches!(m.row_view(1).widget, Widget::Choice { ref text } if text == "Overwrite"));
        m.press(RIGHT);
        assert!(matches!(m.row_view(1).widget, Widget::Choice { ref text } if text == "Delete"));
        m.press(RIGHT);
        assert!(matches!(m.row_view(1).widget, Widget::Choice { ref text } if text == "Rename"));
        m.press(RIGHT);
        assert!(matches!(m.row_view(1).widget, Widget::Choice { ref text } if text == "Load"));
        // Non-favoritable rows on the presets page.
        for row in 0..m.count() {
            assert!(m.fav_target_at(row).is_none(), "row {row}");
        }
        // Back returns to the Settings page Presets link row.
        m.press(8);
        assert_eq!(m.page, SETTINGS_PAGE);
        assert_eq!(m.row, 4);
    }

    #[test]
    fn presets_page_delete_all_needs_two_step_confirm() {
        use crate::core::tab::Widget;
        use crate::tabs::settings::PRESETS_PAGE;
        let mut m = Menu::fake();
        m.tabs.settings.presets =
            vec![PresetInfo { id: 1, name: "Preset 1".into(), keys: 3 }];
        m.page = PRESETS_PAGE;
        m.row = 2; // last row: Delete All Presets
        assert_eq!(m.row_view(2).label, "Delete All Presets");
        assert!(matches!(m.row_view(2).widget, Widget::Action { verb: "Delete all" }));
        m.press(ENTER);
        assert!(m.tabs.settings.delete_all_armed());
        assert!(matches!(m.row_view(2).widget, Widget::Action { verb: "Press again to delete" }));
        // Disarm as the timeout would, then a fresh first press only arms again.
        m.tabs.settings.preset_delete_all_armed = None;
        m.press(ENTER);
        assert!(m.tabs.settings.delete_all_armed());
        assert!(m.tabs.settings.presets.len() == 1);
        m.tabs.settings.preset_delete_all_armed = None;
    }

    #[test]
    fn presets_page_rename_typing_and_cancel() {
        use crate::core::tab::Widget;
        use crate::keys::{BACK, ESC, RIGHT};
        use crate::tabs::settings::PRESETS_PAGE;
        let mut m = Menu::fake();
        m.tabs.settings.presets =
            vec![PresetInfo { id: 1, name: "Preset 1".into(), keys: 3 }];
        m.page = PRESETS_PAGE;
        m.row = 1;
        m.tabs.settings.preset_action = PresetAction::Rename;
        m.press(ENTER);
        assert_eq!(
            m.tabs.settings.preset_renaming,
            Some(Rename { id: 1, text: String::new() })
        );
        assert!(m.typing());
        use crate::sound::{Cue, decide_cue};
        let before = m.clone();
        assert!(m.type_key(72)); // H
        assert_eq!(decide_cue(72, 113, &before, &m, false), Some(Cue::Change));
        assert!(m.type_key(73)); // I
        assert!(m.type_key(32)); // space
        assert!(m.type_key(49)); // 1
        assert_eq!(m.tabs.settings.preset_renaming.as_ref().unwrap().text, "hi 1");
        assert!(matches!(
            m.row_view(1).widget,
            Widget::Setting { ref text, capturing: true } if text == "hi 1_"
        ));
        let before = m.clone();
        assert!(m.type_key(BACK));
        assert_eq!(decide_cue(BACK, 113, &before, &m, false), Some(Cue::Change));
        assert_eq!(m.tabs.settings.preset_renaming.as_ref().unwrap().text, "hi ");
        // Editing consumes cursor keys so the list does not move while typing.
        assert!(m.type_key(RIGHT));
        assert_eq!(m.row, 1);
        // Esc cancels without touching the preset list.
        let before = m.clone();
        assert!(m.type_key(ESC));
        assert_eq!(decide_cue(ESC, 113, &before, &m, false), Some(Cue::Back));
        assert_eq!(m.tabs.settings.preset_renaming, None);
        assert!(!m.typing());
        assert_eq!(m.tabs.settings.presets[0].name, "Preset 1");
        assert!(matches!(m.row_view(1).widget, Widget::Choice { ref text } if text == "Rename"));
    }
}
