use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use super::log::log_info;

pub const DEFAULT_INI_CONTENT: &str = include_str!("ClothingHider.ini");

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub hide: [bool; SWITCHES.len()],
    pub extra: Vec<u32>,
    pub other: bool,
    pub enabled: bool,
    /// Menu quick switches, independent of `enabled`; hide only their own categories.
    pub hide_hat: bool,
    pub hide_glasses: bool,
    /// Undress nearby human NPCs independently of the player's Undress
    /// (`enabled`) switch.
    pub include_npcs: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: false,
            hide: std::array::from_fn(|i| SWITCHES[i].2),
            extra: Vec::new(),
            other: true,
            hide_hat: false,
            hide_glasses: false,
            include_npcs: false,
        }
    }
}

include!("categories.rs");

static ATOMIC_ENABLED: AtomicBool = AtomicBool::new(false);
static ATOMIC_HIDE_HAT: AtomicBool = AtomicBool::new(false);
static ATOMIC_HIDE_GLASSES: AtomicBool = AtomicBool::new(false);
static ATOMIC_INCLUDE_NPCS: AtomicBool = AtomicBool::new(false);
static READY: AtomicBool = AtomicBool::new(false);

pub fn is_enabled() -> bool {
    ATOMIC_ENABLED.load(Ordering::Acquire)
}

pub fn set_enabled(on: bool) {
    ATOMIC_ENABLED.store(on, Ordering::Release);
}

pub fn hide_hat() -> bool {
    ATOMIC_HIDE_HAT.load(Ordering::Acquire)
}

pub fn hide_glasses() -> bool {
    ATOMIC_HIDE_GLASSES.load(Ordering::Acquire)
}

pub fn set_hide_hat(on: bool) {
    ATOMIC_HIDE_HAT.store(on, Ordering::Release);
}

pub fn set_hide_glasses(on: bool) {
    ATOMIC_HIDE_GLASSES.store(on, Ordering::Release);
}

pub fn include_npcs() -> bool {
    ATOMIC_INCLUDE_NPCS.load(Ordering::Acquire)
}

pub fn set_include_npcs(on: bool) {
    ATOMIC_INCLUDE_NPCS.store(on, Ordering::Release);
}

/// True only after `hooks::install_all` returned true, i.e. the patches are live.
pub fn is_ready() -> bool {
    READY.load(Ordering::Acquire)
}

pub fn set_ready() {
    READY.store(true, Ordering::Release);
}

fn switch_value(v: f64) -> Option<bool> {
    if v == 0.0 {
        Some(false)
    } else if v == 1.0 {
        Some(true)
    } else {
        None
    }
}

/// Reads one key of the menu interface; `None` = unknown key.
pub fn menu_get(key: &str) -> Option<f64> {
    let bit = |on: bool| if on { 1.0 } else { 0.0 };
    Some(match key {
        "Enabled" => bit(is_enabled()),
        "HideHat" => bit(hide_hat()),
        "HideGlasses" => bit(hide_glasses()),
        "IncludeNpcs" => bit(include_npcs()),
        _ => return None,
    })
}

/// Applies one key of the menu interface live, without writing the ini.
/// `false` = unknown key or a refused value; the state is then unchanged.
pub fn menu_set(key: &str, value: f64) -> bool {
    let Some(on) = switch_value(value) else {
        return false;
    };
    match key {
        "Enabled" => set_enabled(on),
        "HideHat" => set_hide_hat(on),
        "HideGlasses" => set_hide_glasses(on),
        "IncludeNpcs" => set_include_npcs(on),
        _ => return false,
    }
    true
}

/// Startup load of `[ClothingHider]` from `ModMenu.ini` (importing once from
/// `ClothingHider.ini` if missing, or writing defaults if neither exists).
/// When Remember Options is OFF, saved values are ignored and defaults are used.
pub fn init() -> Config {
    load_config(true)
}

/// Re-reads `[ClothingHider]` even when Remember Options is OFF (explicit preset load).
pub fn reload() -> Config {
    load_config(false)
}

fn load_config(feature_gate: bool) -> Config {
    let dir = crate::DIR
        .get()
        .cloned()
        .unwrap_or_else(|| PathBuf::from("."));
    let ini_path = dir.join("ModMenu.ini");
    let old_path = dir.join("ClothingHider.ini");
    let ensure = if feature_gate {
        crate::ini::ensure_feature_section
    } else {
        crate::ini::ensure_section
    };

    let (cfg, warnings) = match ensure(
        &ini_path,
        "ClothingHider",
        Some(&old_path),
        DEFAULT_INI_CONTENT,
        &["ToggleKey"],
    ) {
        Ok((body, source)) => {
            match source {
                crate::ini::SectionSource::Imported => {
                    log_info!("config: imported [ClothingHider] from {}", old_path.display());
                }
                crate::ini::SectionSource::Defaulted => {
                    log_info!("config: added default [ClothingHider] to {}", ini_path.display());
                }
                crate::ini::SectionSource::Existing
                | crate::ini::SectionSource::RememberOff => {}
            }
            parse_ini(&body)
        }
        Err(e) => {
            log_info!(
                "config: failed to load [ClothingHider] from {} ({e}); using defaults",
                ini_path.display()
            );
            (Config::default(), Vec::new())
        }
    };

    for w in &warnings {
        log_info!("config: {w}");
    }

    ATOMIC_ENABLED.store(cfg.enabled, Ordering::Release);
    ATOMIC_HIDE_HAT.store(cfg.hide_hat, Ordering::Release);
    ATOMIC_HIDE_GLASSES.store(cfg.hide_glasses, Ordering::Release);
    ATOMIC_INCLUDE_NPCS.store(cfg.include_npcs, Ordering::Release);

    log_info!(
        "config: loaded Enabled={} HideHat={} HideGlasses={} IncludeNpcs={}",
        if cfg.enabled { 1 } else { 0 },
        if cfg.hide_hat { 1 } else { 0 },
        if cfg.hide_glasses { 1 } else { 0 },
        if cfg.include_npcs { 1 } else { 0 }
    );

    cfg
}

fn strip_inline_comment(s: &str) -> &str {
    match s.find([';', '#']) {
        Some(idx) => s[..idx].trim(),
        None => s.trim(),
    }
}

fn parse_bool(val: &str) -> Option<bool> {
    match val.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Some(true),
        "false" | "0" | "no" | "off" => Some(false),
        _ => None,
    }
}

pub fn parse_ini(text: &str) -> (Config, Vec<String>) {
    let mut cfg = Config::default();
    let defaults = Config::default();
    let mut warnings = Vec::new();

    let clean = text.strip_prefix('\u{FEFF}').unwrap_or(text);

    for (idx, raw_line) in clean.lines().enumerate() {
        let line_no = idx + 1;
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            continue;
        }
        let Some((raw_key, raw_val)) = line.split_once('=') else {
            warnings.push(format!(
                "line {line_no}: malformed entry '{line}' (expected Key = Value)"
            ));
            continue;
        };
        let key = raw_key.trim();
        let val = strip_inline_comment(raw_val);

        match key.to_ascii_lowercase().as_str() {
            "enabled" => match parse_bool(val) {
                Some(b) => cfg.enabled = b,
                None => warnings.push(format!(
                    "line {line_no}: invalid Enabled '{val}' (expected 0/1/true/false) — using default ({})",
                    if defaults.enabled { 1 } else { 0 }
                )),
            },
            "hidehat" | "hideglasses" | "includenpcs" => match val {
                "0" | "1" => {
                    let on = val == "1";
                    if key.eq_ignore_ascii_case("hidehat") {
                        cfg.hide_hat = on;
                    } else if key.eq_ignore_ascii_case("hideglasses") {
                        cfg.hide_glasses = on;
                    } else {
                        cfg.include_npcs = on;
                    }
                }
                _ => warnings.push(format!("line {line_no}: expected 0 or 1 for {key}")),
            },
            "otherclothing" => match val {
                "0" => cfg.other = false,
                "1" => cfg.other = true,
                _ => warnings.push(format!("line {line_no}: expected 0 or 1 for {key}")),
            },
            "extracategoryhashes" => {
                cfg.extra.clear();
                for token in val.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                    let hex = token
                        .strip_prefix("0x")
                        .or_else(|| token.strip_prefix("0X"))
                        .unwrap_or(token);
                    match u32::from_str_radix(hex, 16) {
                        Ok(h)
                            if hex.len() <= 8
                                && hex.bytes().all(|c| c.is_ascii_hexdigit())
                                && extra_allowed(h) =>
                        {
                            if !cfg.extra.contains(&h) {
                                cfg.extra.push(h);
                            }
                        }
                        _ => warnings.push(format!(
                            "line {line_no}: invalid, protected or named category {token}"
                        )),
                    }
                }
            }
            _ if SWITCHES.iter().any(|v| v.0.eq_ignore_ascii_case(key)) => {
                if let Some(i) = SWITCHES.iter().position(|v| v.0.eq_ignore_ascii_case(key)) {
                    match val {
                        "0" => cfg.hide[i] = false,
                        "1" => cfg.hide[i] = true,
                        _ => warnings.push(format!("line {line_no}: expected 0 or 1 for {key}")),
                    }
                }
            }
            _ => {
                warnings.push(format!("line {line_no}: unknown key '{key}' (ignored)"));
            }
        }
    }

    (cfg, warnings)
}

#[cfg(test)]
pub(crate) static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_ini_parses_cleanly() {
        let (cfg, warnings) = parse_ini(DEFAULT_INI_CONTENT);
        assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
        assert_eq!(cfg, Config::default());
        assert!(!cfg.enabled);
        assert!(!cfg.hide_hat);
        assert!(!cfg.hide_glasses);
        assert!(!cfg.include_npcs);
    }

    #[test]
    fn custom_ini_values() {
        let ini = "\u{FEFF}[ClothingHider]\nEnabled = 1 ; on at boot\nHideHat = 1\nHideGlasses = 1\nIncludeNpcs = 1\n";
        let (cfg, warnings) = parse_ini(ini);
        assert!(warnings.is_empty(), "warnings: {warnings:?}");
        assert!(cfg.enabled);
        assert!(cfg.hide_hat && cfg.hide_glasses && cfg.include_npcs);
    }

    #[test]
    fn nearby_npcs_is_independent_of_player_undress() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        assert!(menu_set("Enabled", 0.0));
        assert!(menu_set("IncludeNpcs", 0.0));
        // Nearby NPCs On with player Undress Off: only the NPC switch is on.
        assert!(menu_set("IncludeNpcs", 1.0));
        assert_eq!(menu_get("IncludeNpcs"), Some(1.0));
        assert_eq!(menu_get("Enabled"), Some(0.0));
        assert!(include_npcs());
        assert!(!is_enabled());
        // Player Undress toggles independently; turning it off leaves NPCs on.
        assert!(menu_set("Enabled", 1.0));
        assert!(is_enabled() && include_npcs());
        assert!(menu_set("Enabled", 0.0));
        assert!(!is_enabled() && include_npcs());
        // Legacy INI key `IncludeNpcs` keeps the standalone Nearby NPCs state.
        let (cfg, warnings) =
            parse_ini("[ClothingHider]\nEnabled = 0\nIncludeNpcs = 1\n");
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(!cfg.enabled && cfg.include_npcs);
        assert!(menu_set("IncludeNpcs", 0.0));
        assert!(!include_npcs());
    }

    #[test]
    fn invalid_values_warn_and_fallback() {
        let ini = "Enabled = maybe\nHideHat = 2\nExtra = 1\nBadLine\n";
        let (cfg, warnings) = parse_ini(ini);
        assert_eq!(warnings.len(), 4);
        assert_eq!(cfg, Config::default());
    }

    #[test]
    fn menu_interface_roundtrip_and_ranges() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        for key in ["Enabled", "HideHat", "HideGlasses", "IncludeNpcs"] {
            assert!(menu_set(key, 1.0), "{key}");
            assert_eq!(menu_get(key), Some(1.0), "{key}");
            assert!(menu_set(key, 0.0), "{key}");
            assert_eq!(menu_get(key), Some(0.0), "{key}");
            // A switch accepts only 0.0 and 1.0 and never changes state otherwise.
            for bad in [2.0, -1.0, 0.5, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
                assert!(!menu_set(key, bad), "{key} {bad}");
                assert_eq!(menu_get(key), Some(0.0), "{key} {bad}");
            }
        }
        assert!(!menu_set("hidehat", 1.0));
        assert!(!menu_set("Bogus", 1.0));
        assert_eq!(menu_get("hidehat"), None);
        assert_eq!(menu_get("Bogus"), None);
    }
}

#[cfg(test)]
mod category_tests {
    use super::*;
    #[test]
    fn switch_defaults_overrides_and_unknowns() {
        let defaults = Config::default();
        for &(name, hash, on) in SWITCHES {
            assert_eq!(defaults.hides(hash), on);
            let (cfg, w) = parse_ini(&format!("{name} = {}", (!on) as u8));
            assert!(w.is_empty());
            assert_ne!(cfg.hides(hash), on);
            assert!(DEFAULT_INI_CONTENT.contains(&format!("{name} = {}", on as u8)));
        }
        for h in [0x2a7a13a4, 0x8c8f5410, 0x775184b7, 0x904bb7ce] {
            assert!(!defaults.hides(h));
        }
        for (text, all) in [("Piercings = 1", true), ("Anklets = 1", true), ("Shoes = 0", false)] {
            assert_eq!(parse_ini(text).0.hides_everything(), all);
        }
        assert!(defaults.hides(0xdeadbeef));
        assert!(defaults.hides_everything());
        let (cfg, w) = parse_ini("OtherClothing = 0");
        assert!(w.is_empty() && !cfg.hides(0xdeadbeef) && !cfg.hides_everything());
        assert!(!defaults.hides(0));
        assert!(!defaults.hides(0x36f78b53));
    }

    #[test]
    fn headwear_and_jewelry_stay_visible_by_default() {
        let d = Config::default();
        for h in [
            0x9925c067, 0x119f1244, 0xd49a5421, 0x7a4cdfc3, 0xaa762282, 0xbcc9a791,
            0x284f1925, 0x7fe84e9e, 0x7939aa29, 0xe42fa6f7, 0x1b2ae76c, 0xc612ee21, 0x30a19102,
        ] {
            assert!(!d.hides(h), "{h:#x}");
        }
        for h in [0x7505ef42, 0xb8f8d0ae, 0x5fc29285, 0xeabe0032, 0x1d4c528a, 0xa997270c] {
            assert!(d.hides(h), "{h:#x}");
        }
        assert!(d.hides_everything());
        // Hiding headwear via its switch must not disable complete-body handling.
        let (cfg, w) = parse_ini("Hats = 1\nHelmets = 1\nShades = 1\nHeadphones = 1");
        assert!(w.is_empty());
        assert!(cfg.hides(0x9925c067) && cfg.hides(0x119f1244) && cfg.hides(0xd49a5421));
        assert!(cfg.hides(0xbcc9a791) && cfg.hides_everything());
        // Turning a clothing switch off does disable it, as before.
        assert!(!parse_ini("Masks = 0").0.hides_everything());
        assert!(!parse_ini("OtherClothing = 0").0.hides_everything());
        // Hair accessories/heads/face and reserved accessory categories survive OtherClothing=1.
        for h in [0x9d283797, 0xdc6b933b, 0x5438003c, 0x84533f51, 0xa44995a8] {
            assert!(!d.hides(h), "{h:#x}");
        }
    }

    #[test]
    fn extras_parse_and_protected_parts_stay_visible() {
        let (cfg, w) = parse_ini(
            "OtherClothing = 0\nExtraCategoryHashes = 0xDEADBEEF, abcd,0Xabcd, nope, 100000000, 0, 378ad10c, 864b03ae, d7c6badd",
        );
        assert_eq!(cfg.extra, vec![0xdeadbeef, 0xabcd]);
        assert_eq!(w.len(), 6);
        assert!(cfg.hides(0xabcd));
        assert!(!cfg.hides(0xabce));
        let cfg = Config::default();
        for h in [
            0x7c50ad43, 0x83a664e7, 0x9d283797, 0xc8bc4e01, 0xdc6b933b, 0x44925bfd, 0x560bfb65,
            0x378ad10c, 0x864b03ae, 0x3817131d, 0x96edae5c, 0xea24b45e, 0xb7f3eca1,
        ] {
            assert!(!cfg.hides(h));
        }
    }
}
