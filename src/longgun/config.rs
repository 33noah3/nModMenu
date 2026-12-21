use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use super::log::log_info;

pub const DEFAULT_INI_CONTENT: &str = "\
[LongGunCarry]\r\n\
; Start with open-carry suppression disabled (1 = enabled, 0 = disabled)\r\n\
Enabled = 0\r\n";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub enabled: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self { enabled: false }
    }
}

static ATOMIC_ENABLED: AtomicBool = AtomicBool::new(false);
static READY: AtomicBool = AtomicBool::new(false);

pub fn is_enabled() -> bool {
    ATOMIC_ENABLED.load(Ordering::Acquire)
}

pub fn set_enabled(on: bool) {
    ATOMIC_ENABLED.store(on, Ordering::Release);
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
    match key {
        "Enabled" => Some(if is_enabled() { 1.0 } else { 0.0 }),
        _ => None,
    }
}

/// Applies one key of the menu interface live, without writing the ini.
/// `false` = unknown key or a refused value; the state is then unchanged.
pub fn menu_set(key: &str, value: f64) -> bool {
    if !value.is_finite() {
        return false;
    }
    match key {
        "Enabled" => match switch_value(value) {
            Some(on) => {
                set_enabled(on);
                true
            }
            None => false,
        },
        _ => false,
    }
}

/// Startup load of `[LongGunCarry]` from `ModMenu.ini` (importing once from
/// `LongGunCarry.ini` if missing, or writing defaults if neither exists).
/// When Remember Options is OFF, saved values are ignored and defaults are used.
pub fn init() -> Config {
    load_config(true)
}

/// Re-reads `[LongGunCarry]` even when Remember Options is OFF (explicit preset load).
pub fn reload() -> Config {
    load_config(false)
}

fn load_config(feature_gate: bool) -> Config {
    let dir = crate::DIR
        .get()
        .cloned()
        .unwrap_or_else(|| PathBuf::from("."));
    let ini_path = dir.join("ModMenu.ini");
    let old_path = dir.join("LongGunCarry.ini");
    let ensure = if feature_gate {
        crate::ini::ensure_feature_section
    } else {
        crate::ini::ensure_section
    };

    let (cfg, warnings) = match ensure(
        &ini_path,
        "LongGunCarry",
        Some(&old_path),
        DEFAULT_INI_CONTENT,
        &["ToggleKey"],
    ) {
        Ok((body, source)) => {
            match source {
                crate::ini::SectionSource::Imported => {
                    log_info!("config: imported [LongGunCarry] from {}", old_path.display());
                }
                crate::ini::SectionSource::Defaulted => {
                    log_info!("config: added default [LongGunCarry] to {}", ini_path.display());
                }
                crate::ini::SectionSource::Existing
                | crate::ini::SectionSource::RememberOff => {}
            }
            parse_ini(&body)
        }
        Err(e) => {
            log_info!(
                "config: failed to load [LongGunCarry] from {} ({e}); using defaults",
                ini_path.display()
            );
            (Config::default(), Vec::new())
        }
    };

    for w in &warnings {
        log_info!("config: {w}");
    }

    ATOMIC_ENABLED.store(cfg.enabled, Ordering::Release);

    log_info!(
        "config: loaded Enabled={}",
        if cfg.enabled { 1 } else { 0 }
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
    }

    #[test]
    fn custom_ini_values() {
        let ini = "\u{FEFF}[LongGunCarry]\nEnabled = 0 ; off at boot\n";
        let (cfg, warnings) = parse_ini(ini);
        assert!(warnings.is_empty(), "warnings: {warnings:?}");
        assert!(!cfg.enabled);
    }

    #[test]
    fn invalid_values_warn_and_fallback() {
        let ini = "Enabled = maybe\nExtra = 1\nBadLine\n";
        let (cfg, warnings) = parse_ini(ini);
        assert_eq!(warnings.len(), 3);
        assert_eq!(cfg, Config::default());
    }

    #[test]
    fn menu_interface_roundtrip_and_ranges() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        assert!(menu_set("Enabled", 0.0));
        assert_eq!(menu_get("Enabled"), Some(0.0));
        assert!(menu_set("Enabled", 1.0));
        assert_eq!(menu_get("Enabled"), Some(1.0));

        // A switch accepts only 0.0 and 1.0.
        for bad in [2.0, -1.0, 0.5, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(!menu_set("Enabled", bad), "{bad}");
            assert_eq!(menu_get("Enabled"), Some(1.0), "{bad}");
        }

        // Unknown keys, wrong case and empty keys are refused.
        assert!(!menu_set("enabled", 0.0));
        assert!(!menu_set("", 0.0));
        assert!(!menu_set("Bogus", 1.0));
        assert_eq!(menu_get("enabled"), None);
        assert_eq!(menu_get(""), None);
        assert_eq!(menu_get("Bogus"), None);
        assert_eq!(menu_get("Enabled"), Some(1.0));
        assert!(menu_set("Enabled", 0.0));
    }
}
