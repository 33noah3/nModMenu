use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use super::log::log_info;
use super::win32::{VK_C, VK_CONTROL, VK_E, VK_Q, VK_SPACE};

pub const DEFAULT_INI_CONTENT: &str = "\
[Freecam]\r\n\
; Freecam configuration — edit and save; re-read automatically each time freecam toggles ON.\r\n\
; Unknown keys or invalid values are logged to ModMenu.log and fall back to defaults.\r\n\
; Key(s) to move camera straight up (comma-separated VK names, or None to disable)\r\n\
MoveUpKey = Space, E\r\n\
; Key(s) to move camera straight down (comma-separated VK names, or None to disable)\r\n\
MoveDownKey = Ctrl, Q, C\r\n\
; Freecam vertical field of view in degrees (default 70; 0 = keep game FOV unchanged; range 10..140)\r\n\
Fov = 70\r\n\
; Base movement speed in meters per second (range 0.5..500; default 5.0; mouse wheel scales live speed)\r\n\
BaseSpeed = 5.0\r\n\
; Gamepad L3 sprint speed in meters per second (range 0.5..500; default 20.0; scales with mouse wheel like BaseSpeed)\r\n\
SprintSpeed = 20.0\r\n\
; L3 sprint mode: true = click L3 to latch until left stick centers, false = hold L3 (default true)\r\n\
SprintToggle = true\r\n\
; Speed multiplier while holding Shift or gamepad RB (range 0.1..50)\r\n\
FastMultiplier = 4.0\r\n\
; Speed multiplier while holding Alt or gamepad LB (range 0.01..5)\r\n\
SlowMultiplier = 0.25\r\n\
; Mouse look sensitivity in degrees per raw mouse count (range 0.005..5.0; default 0.125)\r\n\
MouseSensitivity = 0.125\r\n\
; Invert vertical look axis for mouse and gamepad (true/false)\r\n\
InvertY = false\r\n\
; Gamepad right-stick turn speed in degrees per second (range 5..720; default 135)\r\n\
PadSensitivity = 135.0\r\n\
; Gamepad analog stick deadzone from 0.0 to 0.95 (default 0.15)\r\n\
PadDeadzone = 0.15\r\n\
; Always ON (kept for compatibility; false is ignored)\r\n\
FreezePlayerInput = true\r\n\
; Always ON (kept for compatibility; false is ignored)\r\n\
BlockIdleCam = true\r\n\
; Always ON (kept for compatibility; false is ignored)\r\n\
HairFix = true\r\n";

pub const NOCLIP_DEFAULT_INI_CONTENT: &str = "\
[NoClip]\r\n\
; NoClip configuration — independent from [Freecam]. Unknown keys or invalid values fall back to defaults.\r\n\
; Base movement speed in meters per second (range 0.5..500; default 5.0)\r\n\
BaseSpeed = 5.0\r\n\
; Gamepad L3 sprint speed in meters per second (range 0.5..500; default 20.0)\r\n\
SprintSpeed = 20.0\r\n\
; L3 sprint mode: true = click L3 to latch until left stick centers, false = hold L3 (default true)\r\n\
SprintToggle = true\r\n\
; Speed multiplier while holding Shift or gamepad RB (range 0.1..50)\r\n\
FastMultiplier = 4.0\r\n\
; Speed multiplier while holding Alt or gamepad LB (range 0.01..5)\r\n\
SlowMultiplier = 0.25\r\n\
; Invert vertical look axis for gamepad (true/false)\r\n\
InvertY = false\r\n\
; Gamepad right-stick turn speed in degrees per second (range 5..720; default 135)\r\n\
PadSensitivity = 135.0\r\n\
; Gamepad analog stick deadzone from 0.0 to 0.95 (default 0.15)\r\n\
PadDeadzone = 0.15\r\n";

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub move_up_keys: Vec<i32>,
    pub move_down_keys: Vec<i32>,
    /// Optional vertical FOV override in degrees (`None` = keep game FOV unchanged).
    pub fov_deg: Option<f32>,
    pub base_speed: f64,
    pub sprint_speed: f64,
    pub sprint_toggle: bool,
    pub fast_mult: f64,
    pub slow_mult: f64,
    /// Mouse look sensitivity in degrees per raw mouse count.
    pub mouse_sens_deg: f64,
    pub invert_y: bool,
    /// Gamepad right-stick turn speed in degrees per second.
    pub pad_sens_deg: f64,
    pub pad_deadzone: f64,
    pub freeze_player_input: bool,
    pub block_idle_cam: bool,
    pub hair_fix: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            move_up_keys: vec![VK_SPACE, VK_E],
            move_down_keys: vec![VK_CONTROL, VK_Q, VK_C],
            fov_deg: Some(70.0),
            base_speed: 5.0,
            sprint_speed: 20.0,
            sprint_toggle: true,
            fast_mult: 4.0,
            slow_mult: 0.25,
            mouse_sens_deg: 0.125,
            invert_y: false,
            pad_sens_deg: 135.0,
            pad_deadzone: 0.15,
            freeze_player_input: true,
            block_idle_cam: true,
            hair_fix: true,
        }
    }
}

static CURRENT: OnceLock<Mutex<Config>> = OnceLock::new();

// Fast lock-free mirrors for hot hook callbacks.
static ATOMIC_FOV_BITS: AtomicU32 = AtomicU32::new(70.0f32.to_bits());
static ATOMIC_FREEZE_INPUT: AtomicBool = AtomicBool::new(true);
static ATOMIC_BLOCK_IDLE: AtomicBool = AtomicBool::new(true);
static ATOMIC_HAIR_FIX: AtomicBool = AtomicBool::new(true);

fn store_lock() -> &'static Mutex<Config> {
    CURRENT.get_or_init(|| Mutex::new(Config::default()))
}

static NOCLIP_CURRENT: OnceLock<Mutex<Config>> = OnceLock::new();

fn noclip_store_lock() -> &'static Mutex<Config> {
    NOCLIP_CURRENT.get_or_init(|| Mutex::new(Config::default()))
}

pub fn noclip_snapshot() -> Config {
    noclip_store_lock().lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn publish_atomics(cfg: &Config) {
    ATOMIC_FOV_BITS.store(cfg.fov_deg.map_or(0, f32::to_bits), Ordering::Release);
    ATOMIC_FREEZE_INPUT.store(cfg.freeze_player_input, Ordering::Release);
    ATOMIC_BLOCK_IDLE.store(cfg.block_idle_cam, Ordering::Release);
    ATOMIC_HAIR_FIX.store(cfg.hair_fix, Ordering::Release);
}

pub fn fov_override() -> Option<f32> {
    let bits = ATOMIC_FOV_BITS.load(Ordering::Acquire);
    if bits == 0 { None } else { Some(f32::from_bits(bits)) }
}

pub fn freeze_player_input() -> bool {
    ATOMIC_FREEZE_INPUT.load(Ordering::Acquire)
}

pub fn block_idle_cam() -> bool {
    ATOMIC_BLOCK_IDLE.load(Ordering::Acquire)
}

pub fn hair_fix() -> bool {
    ATOMIC_HAIR_FIX.load(Ordering::Acquire)
}

pub fn snapshot() -> Config {
    store_lock().lock().unwrap_or_else(|e| e.into_inner()).clone()
}

// ---------------------------------------------------------------------------
// Direct menu interface
// ---------------------------------------------------------------------------

static READY: AtomicBool = AtomicBool::new(false);
/// -1 = no request, 0 = switch off, 1 = switch on. Executed by the 16 ms worker thread.
static PENDING_ACTIVE: AtomicI32 = AtomicI32::new(-1);
/// f64 bits of a live `BaseSpeed` change the per-frame camera code has not applied yet.
static BASE_SPEED_CHANGE: AtomicU64 = AtomicU64::new(0);

/// True only after `hooks::install_all` returned true, i.e. the patches are live.
pub fn is_ready() -> bool {
    READY.load(Ordering::Acquire)
}

pub fn set_ready() {
    READY.store(true, Ordering::Release);
}

/// Asks the worker thread to switch freecam on/off.
/// Never calls into the camera from the caller's thread.
pub fn request_active(on: bool) {
    PENDING_ACTIVE.store(if on { 1 } else { 0 }, Ordering::Release);
}

/// Takes the pending request; the worker acts only if the live state differs.
pub fn take_active_request() -> Option<bool> {
    match PENDING_ACTIVE.swap(-1, Ordering::AcqRel) {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

/// Shows the pending target while one is pending, otherwise the live state.
pub fn active_target() -> bool {
    match PENDING_ACTIVE.load(Ordering::Acquire) {
        0 => false,
        1 => true,
        _ => super::input::FREECAM_ACTIVE.load(Ordering::Acquire),
    }
}

/// Returns a live `BaseSpeed` change once; the camera code resets the wheel scale with it.
/// 0 bits is never a valid value here, `BaseSpeed` starts at 0.5.
pub fn take_base_speed_change() -> Option<f64> {
    let bits = BASE_SPEED_CHANGE.swap(0, Ordering::AcqRel);
    if bits == 0 { None } else { Some(f64::from_bits(bits)) }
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

fn range(v: f64, min: f64, max: f64) -> Option<f64> {
    if v.is_finite() && v >= min && v <= max { Some(v) } else { None }
}

/// Reads one key of the menu interface; `None` = unknown key.
pub fn menu_get(key: &str) -> Option<f64> {
    let cfg = snapshot();
    let bit = |on: bool| if on { 1.0 } else { 0.0 };
    Some(match key {
        "Active" => bit(active_target()),
        "BaseSpeed" => cfg.base_speed,
        "SprintSpeed" => cfg.sprint_speed,
        "FastMultiplier" => cfg.fast_mult,
        "SlowMultiplier" => cfg.slow_mult,
        "SprintToggle" => bit(cfg.sprint_toggle),
        "Fov" => cfg.fov_deg.map_or(0.0, |v| v as f64),
        "MouseSensitivity" => cfg.mouse_sens_deg,
        "PadSensitivity" => cfg.pad_sens_deg,
        "PadDeadzone" => cfg.pad_deadzone,
        "InvertY" => bit(cfg.invert_y),
        // Always ON (kept readable for compatibility).
        "FreezePlayerInput" | "BlockIdleCam" | "HairFix" => 1.0,
        _ => return None,
    })
}

/// Applies one key of the menu interface live, without writing the ini.
/// `false` = unknown key or a refused value; the state is then unchanged.
pub fn menu_set(key: &str, value: f64) -> bool {
    if !value.is_finite() {
        return false;
    }
    if key == "Active" {
        return match switch_value(value) {
            Some(on) => {
                request_active(on);
                true
            }
            None => false,
        };
    }
    let mut guard = store_lock().lock().unwrap_or_else(|e| e.into_inner());
    let cfg = &mut *guard;
    match key {
        "BaseSpeed" => match range(value, 0.5, 500.0) {
            Some(v) => {
                cfg.base_speed = v;
                BASE_SPEED_CHANGE.store(v.to_bits(), Ordering::Release);
            }
            None => return false,
        },
        "SprintSpeed" => match range(value, 0.5, 500.0) {
            Some(v) => cfg.sprint_speed = v,
            None => return false,
        },
        "FastMultiplier" => match range(value, 0.1, 50.0) {
            Some(v) => cfg.fast_mult = v,
            None => return false,
        },
        "SlowMultiplier" => match range(value, 0.01, 5.0) {
            Some(v) => cfg.slow_mult = v,
            None => return false,
        },
        "SprintToggle" => match switch_value(value) {
            Some(v) => cfg.sprint_toggle = v,
            None => return false,
        },
        "Fov" => {
            if value == 0.0 {
                cfg.fov_deg = None;
            } else {
                match range(value, 10.0, 140.0) {
                    Some(v) => cfg.fov_deg = Some(v as f32),
                    None => return false,
                }
            }
        }
        "MouseSensitivity" => match range(value, 0.005, 5.0) {
            Some(v) => cfg.mouse_sens_deg = v,
            None => return false,
        },
        "PadSensitivity" => match range(value, 5.0, 720.0) {
            Some(v) => cfg.pad_sens_deg = v,
            None => return false,
        },
        "PadDeadzone" => match range(value, 0.0, 0.95) {
            Some(v) => cfg.pad_deadzone = v,
            None => return false,
        },
        "InvertY" => match switch_value(value) {
            Some(v) => cfg.invert_y = v,
            None => return false,
        },
        "FreezePlayerInput" | "BlockIdleCam" | "HairFix" => {
            // Always ON; the menu no longer exposes these, but true remains accepted.
            match switch_value(value) {
                Some(true) => {}
                _ => return false,
            }
        }
        _ => return false,
    }
    publish_atomics(cfg);
    true
}

/// Reads one NoClip setting from the independent `[NoClip]` config.
pub fn noclip_menu_get(key: &str) -> Option<f64> {
    let cfg = noclip_snapshot();
    let bit = |on: bool| if on { 1.0 } else { 0.0 };
    Some(match key {
        "BaseSpeed" => cfg.base_speed,
        "SprintSpeed" => cfg.sprint_speed,
        "FastMultiplier" => cfg.fast_mult,
        "SlowMultiplier" => cfg.slow_mult,
        "SprintToggle" => bit(cfg.sprint_toggle),
        "PadSensitivity" => cfg.pad_sens_deg,
        "PadDeadzone" => cfg.pad_deadzone,
        "InvertY" => bit(cfg.invert_y),
        _ => return None,
    })
}

/// Applies one NoClip setting to the independent `[NoClip]` config.
pub fn noclip_menu_set(key: &str, value: f64) -> bool {
    if !value.is_finite() {
        return false;
    }
    let mut guard = noclip_store_lock().lock().unwrap_or_else(|e| e.into_inner());
    let cfg = &mut *guard;
    match key {
        "BaseSpeed" => match range(value, 0.5, 500.0) {
            Some(v) => cfg.base_speed = v,
            None => return false,
        },
        "SprintSpeed" => match range(value, 0.5, 500.0) {
            Some(v) => cfg.sprint_speed = v,
            None => return false,
        },
        "FastMultiplier" => match range(value, 0.1, 50.0) {
            Some(v) => cfg.fast_mult = v,
            None => return false,
        },
        "SlowMultiplier" => match range(value, 0.01, 5.0) {
            Some(v) => cfg.slow_mult = v,
            None => return false,
        },
        "SprintToggle" => match switch_value(value) {
            Some(v) => cfg.sprint_toggle = v,
            None => return false,
        },
        "PadSensitivity" => match range(value, 5.0, 720.0) {
            Some(v) => cfg.pad_sens_deg = v,
            None => return false,
        },
        "PadDeadzone" => match range(value, 0.0, 0.95) {
            Some(v) => cfg.pad_deadzone = v,
            None => return false,
        },
        "InvertY" => match switch_value(value) {
            Some(v) => cfg.invert_y = v,
            None => return false,
        },
        _ => return false,
    }
    true
}

/// Loads `[Freecam]` from `ModMenu.ini` (importing once from `Freecam.ini` if missing,
/// or writing defaults if neither exists).
pub fn init() -> Config {
    reload_with("startup", true)
}

/// Loads `[NoClip]` from `ModMenu.ini` (writing defaults if missing).
/// Respects Settings > Remember Options, like [`reload_noclip`].
pub fn init_noclip() -> Config {
    reload_noclip("startup")
}

/// Re-reads `[NoClip]` from `ModMenu.ini` and publishes the independent NoClip settings.
/// When Remember Options is OFF, the saved section is ignored and defaults are used.
pub fn reload_noclip(reason: &str) -> Config {
    reload_noclip_with(reason, true)
}

/// Re-reads `[NoClip]` even when Remember Options is OFF (explicit preset load).
pub fn reload_noclip_unconditional(reason: &str) -> Config {
    reload_noclip_with(reason, false)
}

fn reload_noclip_with(reason: &str, feature_gate: bool) -> Config {
    let dir = crate::DIR
        .get()
        .cloned()
        .unwrap_or_else(|| PathBuf::from("."));
    let ini_path = dir.join("ModMenu.ini");
    let ensure = if feature_gate {
        crate::ini::ensure_feature_section
    } else {
        crate::ini::ensure_section
    };
    let (cfg, warnings) = match ensure(
        &ini_path,
        "NoClip",
        None,
        NOCLIP_DEFAULT_INI_CONTENT,
        &[],
    ) {
        Ok((body, source)) => {
            match source {
                crate::ini::SectionSource::Defaulted => {
                    log_info!("config: added default [NoClip] to {}", ini_path.display());
                }
                crate::ini::SectionSource::Existing
                | crate::ini::SectionSource::Imported
                | crate::ini::SectionSource::RememberOff => {}
            }
            parse_ini(&body)
        }
        Err(e) => {
            log_info!(
                "config: failed to load [NoClip] from {} ({e}); using defaults",
                ini_path.display()
            );
            (Config::default(), Vec::new())
        }
    };
    for w in &warnings {
        log_info!("config: NoClip {w}");
    }
    {
        let mut guard = noclip_store_lock().lock().unwrap_or_else(|e| e.into_inner());
        *guard = cfg.clone();
    }
    log_info!(
        "config: NoClip loaded ({reason}) BaseSpeed={:.1} SprintSpeed={:.1} SprintToggle={} Fast={:.2}x Slow={:.2}x InvertY={} PadSens={:.1} Deadzone={:.2}",
        cfg.base_speed,
        cfg.sprint_speed,
        cfg.sprint_toggle,
        cfg.fast_mult,
        cfg.slow_mult,
        cfg.invert_y,
        cfg.pad_sens_deg,
        cfg.pad_deadzone
    );
    cfg
}

/// Re-reads `[Freecam]` from `ModMenu.ini` (importing or writing defaults if missing),
/// logs any parse warnings, and publishes the updated settings atomically.
/// When Remember Options is OFF, the saved section is not loaded; the live
/// in-session settings stay unchanged.
pub fn reload(reason: &str) -> Config {
    let dir = crate::DIR
        .get()
        .cloned()
        .unwrap_or_else(|| PathBuf::from("."));
    if !crate::ini::remember_options(&dir.join("ModMenu.ini")) {
        return snapshot();
    }
    reload_with(reason, false)
}

/// Re-reads `[Freecam]` even when Remember Options is OFF (explicit preset load).
pub fn reload_unconditional(reason: &str) -> Config {
    reload_with(reason, false)
}

fn reload_with(reason: &str, feature_gate: bool) -> Config {
    let dir = crate::DIR
        .get()
        .cloned()
        .unwrap_or_else(|| PathBuf::from("."));
    let ini_path = dir.join("ModMenu.ini");
    let old_path = dir.join("Freecam.ini");
    let ensure = if feature_gate {
        crate::ini::ensure_feature_section
    } else {
        crate::ini::ensure_section
    };

    let (cfg, warnings) = match ensure(
        &ini_path,
        "Freecam",
        Some(&old_path),
        DEFAULT_INI_CONTENT,
        &["ToggleKey"],
    ) {
        Ok((body, source)) => {
            match source {
                crate::ini::SectionSource::Imported => {
                    log_info!("config: imported [Freecam] from {}", old_path.display());
                }
                crate::ini::SectionSource::Defaulted => {
                    log_info!("config: added default [Freecam] to {}", ini_path.display());
                }
                crate::ini::SectionSource::Existing
                | crate::ini::SectionSource::RememberOff => {}
            }
            parse_ini(&body)
        }
        Err(e) => {
            log_info!(
                "config: failed to load [Freecam] from {} ({e}); using defaults",
                ini_path.display()
            );
            (Config::default(), Vec::new())
        }
    };

    for w in &warnings {
        log_info!("config: {w}");
    }

    {
        let mut guard = store_lock().lock().unwrap_or_else(|e| e.into_inner());
        *guard = cfg.clone();
    }
    publish_atomics(&cfg);

    let fov_str = match cfg.fov_deg {
        Some(v) => format!("{v:.1}deg"),
        None => "game".to_string(),
    };
    log_info!(
        "config: loaded ({reason}) Fov={} BaseSpeed={:.1} SprintSpeed={:.1} SprintToggle={} Fast={:.2}x Slow={:.2}x MouseSens={:.3} InvertY={} PadSens={:.1} Deadzone={:.2} FreezeInput={} BlockIdle={} HairFix={} (always on)",
        fov_str,
        cfg.base_speed,
        cfg.sprint_speed,
        cfg.sprint_toggle,
        cfg.fast_mult,
        cfg.slow_mult,
        cfg.mouse_sens_deg,
        cfg.invert_y,
        cfg.pad_sens_deg,
        cfg.pad_deadzone,
        cfg.freeze_player_input,
        cfg.block_idle_cam,
        cfg.hair_fix
    );

    cfg
}

/// Strips an inline `;` or `#` comment from a value string.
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

fn parse_f64_range(val: &str, min: f64, max: f64) -> Option<f64> {
    let v: f64 = val.trim().parse().ok()?;
    if v.is_finite() && v >= min && v <= max {
        Some(v)
    } else {
        None
    }
}

/// Parses a Windows Virtual-Key name (e.g. `Space`, `Ctrl`, `PageUp`, `A`, `Numpad0`, `0x20`).
pub fn parse_vk_name(raw: &str) -> Option<i32> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let upper = s.to_ascii_uppercase();
    let name = upper.strip_prefix("VK_").unwrap_or(&upper);

    // Hex VK code (e.g. 0x7A)
    if let Some(hex) = name.strip_prefix("0X") {
        let code = i32::from_str_radix(hex, 16).ok()?;
        return if (1..=254).contains(&code) { Some(code) } else { None };
    }

    // Single ASCII letter A..Z or digit 0..9
    if name.len() == 1 {
        let b = name.as_bytes()[0];
        if b.is_ascii_uppercase() || b.is_ascii_digit() {
            return Some(b as i32);
        }
    }

    // Function keys F1..F24
    if let Some(num) = name.strip_prefix('F') {
        if let Ok(n) = num.parse::<i32>() {
            if (1..=24).contains(&n) {
                return Some(0x70 + (n - 1));
            }
        }
    }

    // Numpad digits NUMPAD0..NUMPAD9 / NUM0..NUM9
    if let Some(num) = name.strip_prefix("NUMPAD").or_else(|| name.strip_prefix("NUM")) {
        if let Ok(n) = num.parse::<i32>() {
            if (0..=9).contains(&n) {
                return Some(0x60 + n);
            }
        }
    }

    let vk = match name {
        "BACKSPACE" | "BACK" => 0x08,
        "TAB" => 0x09,
        "ENTER" | "RETURN" => 0x0D,
        "SHIFT" => 0x10,
        "LSHIFT" | "LEFTSHIFT" => 0xA0,
        "RSHIFT" | "RIGHTSHIFT" => 0xA1,
        "CTRL" | "CONTROL" => 0x11,
        "LCTRL" | "LCONTROL" | "LEFTCTRL" | "LEFTCONTROL" => 0xA2,
        "RCTRL" | "RCONTROL" | "RIGHTCTRL" | "RIGHTCONTROL" => 0xA3,
        "ALT" | "MENU" => 0x12,
        "LALT" | "LMENU" | "LEFTALT" => 0xA4,
        "RALT" | "RMENU" | "RIGHTALT" => 0xA5,
        "PAUSE" | "BREAK" => 0x13,
        "CAPSLOCK" | "CAPITAL" | "CAPS" => 0x14,
        "ESC" | "ESCAPE" => 0x1B,
        "SPACE" | "SPACEBAR" => 0x20,
        "PAGEUP" | "PGUP" | "PRIOR" => 0x21,
        "PAGEDOWN" | "PGDN" | "NEXT" => 0x22,
        "END" => 0x23,
        "HOME" => 0x24,
        "LEFT" => 0x25,
        "UP" => 0x26,
        "RIGHT" => 0x27,
        "DOWN" => 0x28,
        "PRINTSCREEN" | "PRTSC" | "SNAPSHOT" => 0x2C,
        "INSERT" | "INS" => 0x2D,
        "DELETE" | "DEL" => 0x2E,
        "MULTIPLY" | "NUMMULTIPLY" | "NUMSTAR" => 0x6A,
        "ADD" | "NUMADD" | "NUMPLUS" => 0x6B,
        "SUBTRACT" | "NUMSUBTRACT" | "NUMMINUS" => 0x6D,
        "DECIMAL" | "NUMDECIMAL" | "NUMDOT" => 0x6E,
        "DIVIDE" | "NUMDIVIDE" | "NUMSLASH" => 0x6F,
        "NUMLOCK" => 0x90,
        "SCROLLLOCK" | "SCROLL" => 0x91,
        "SEMICOLON" | "OEM_1" => 0xBA,
        "PLUS" | "EQUALS" | "OEM_PLUS" => 0xBB,
        "COMMA" | "OEM_COMMA" => 0xBC,
        "MINUS" | "OEM_MINUS" => 0xBD,
        "PERIOD" | "DOT" | "OEM_PERIOD" => 0xBE,
        "SLASH" | "OEM_2" => 0xBF,
        "TILDE" | "GRAVE" | "BACKTICK" | "OEM_3" => 0xC0,
        "LBRACKET" | "OEM_4" => 0xDB,
        "BACKSLASH" | "OEM_5" => 0xDC,
        "RBRACKET" | "OEM_6" => 0xDD,
        "QUOTE" | "APOSTROPHE" | "OEM_7" => 0xDE,
        _ => {
            // Fall back to decimal VK code (1..=254)
            if let Ok(code) = name.parse::<i32>() {
                if (1..=254).contains(&code) {
                    return Some(code);
                }
            }
            return None;
        }
    };
    Some(vk)
}

fn parse_key_list(val: &str) -> Result<Vec<i32>, String> {
    let trimmed = val.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") || trimmed.eq_ignore_ascii_case("off") {
        return Ok(Vec::new());
    }
    let mut keys = Vec::new();
    for part in trimmed.split(',') {
        let tok = part.trim();
        if tok.is_empty() {
            continue;
        }
        match parse_vk_name(tok) {
            Some(vk) => keys.push(vk),
            None => return Err(format!("unknown key '{tok}'")),
        }
    }
    Ok(keys)
}

/// Pure INI parser returning `(Config, warnings)`. Never panics on malformed input.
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
            warnings.push(format!("line {line_no}: malformed entry '{line}' (expected Key = Value)"));
            continue;
        };
        let key = raw_key.trim();
        let val = strip_inline_comment(raw_val);

        match key.to_ascii_lowercase().as_str() {
            "moveupkey" => match parse_key_list(val) {
                Ok(keys) => cfg.move_up_keys = keys,
                Err(e) => warnings.push(format!(
                    "line {line_no}: invalid MoveUpKey '{val}' ({e}) — using default (Space, E)"
                )),
            },
            "movedownkey" => match parse_key_list(val) {
                Ok(keys) => cfg.move_down_keys = keys,
                Err(e) => warnings.push(format!(
                    "line {line_no}: invalid MoveDownKey '{val}' ({e}) — using default (Ctrl, Q, C)"
                )),
            },
            "fov" => {
                let lower = val.to_ascii_lowercase();
                if lower.is_empty()
                    || lower == "0"
                    || lower == "0.0"
                    || lower == "default"
                    || lower == "unchanged"
                    || lower == "none"
                    || lower == "game"
                {
                    cfg.fov_deg = None;
                } else if let Some(v) = parse_f64_range(val, 10.0, 140.0) {
                    cfg.fov_deg = Some(v as f32);
                } else if val.trim().parse::<f64>().ok() == Some(0.0) {
                    cfg.fov_deg = None;
                } else {
                    warnings.push(format!(
                        "line {line_no}: invalid Fov '{val}' (expected 0 or 10..140) — using default (70)"
                    ));
                }
            }
            "basespeed" => match parse_f64_range(val, 0.5, 500.0) {
                Some(v) => cfg.base_speed = v,
                None => warnings.push(format!(
                    "line {line_no}: invalid BaseSpeed '{val}' (expected 0.5..500) — using default ({})",
                    defaults.base_speed
                )),
            },
            "sprintspeed" => match parse_f64_range(val, 0.5, 500.0) {
                Some(v) => cfg.sprint_speed = v,
                None => warnings.push(format!(
                    "line {line_no}: invalid SprintSpeed '{val}' (expected 0.5..500) — using default ({})",
                    defaults.sprint_speed
                )),
            },
            "sprinttoggle" => match parse_bool(val) {
                Some(b) => cfg.sprint_toggle = b,
                None => warnings.push(format!(
                    "line {line_no}: invalid SprintToggle '{val}' (expected true/false) — using default ({})",
                    defaults.sprint_toggle
                )),
            },
            "fastmultiplier" => match parse_f64_range(val, 0.1, 50.0) {
                Some(v) => cfg.fast_mult = v,
                None => warnings.push(format!(
                    "line {line_no}: invalid FastMultiplier '{val}' (expected 0.1..50) — using default ({})",
                    defaults.fast_mult
                )),
            },
            "slowmultiplier" => match parse_f64_range(val, 0.01, 5.0) {
                Some(v) => cfg.slow_mult = v,
                None => warnings.push(format!(
                    "line {line_no}: invalid SlowMultiplier '{val}' (expected 0.01..5) — using default ({})",
                    defaults.slow_mult
                )),
            },
            "mousesensitivity" => match parse_f64_range(val, 0.005, 5.0) {
                Some(v) => cfg.mouse_sens_deg = v,
                None => warnings.push(format!(
                    "line {line_no}: invalid MouseSensitivity '{val}' (expected 0.005..5.0) — using default ({})",
                    defaults.mouse_sens_deg
                )),
            },
            "inverty" => match parse_bool(val) {
                Some(b) => cfg.invert_y = b,
                None => warnings.push(format!(
                    "line {line_no}: invalid InvertY '{val}' (expected true/false) — using default ({})",
                    defaults.invert_y
                )),
            },
            "padsensitivity" => match parse_f64_range(val, 5.0, 720.0) {
                Some(v) => cfg.pad_sens_deg = v,
                None => warnings.push(format!(
                    "line {line_no}: invalid PadSensitivity '{val}' (expected 5..720) — using default ({})",
                    defaults.pad_sens_deg
                )),
            },
            "paddeadzone" => match parse_f64_range(val, 0.0, 0.95) {
                Some(v) => cfg.pad_deadzone = v,
                None => warnings.push(format!(
                    "line {line_no}: invalid PadDeadzone '{val}' (expected 0.0..0.95) — using default ({})",
                    defaults.pad_deadzone
                )),
            },
            "freezeplayerinput" | "blockidlecam" | "hairfix" => {
                let key = key.to_string();
                match parse_bool(val) {
                    Some(false) => {
                        cfg.freeze_player_input = true;
                        cfg.block_idle_cam = true;
                        cfg.hair_fix = true;
                        warnings.push(format!(
                            "line {line_no}: {key}={val} ignored (always ON)"
                        ));
                    }
                    Some(true) => {
                        // Always ON; keep fields true regardless.
                    }
                    None => {
                        let default = true;
                        warnings.push(format!(
                            "line {line_no}: invalid {key} '{val}' (expected true/false) — using default ({default})"
                        ));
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
        assert_eq!(cfg.fov_deg, Some(70.0));
        assert!((cfg.base_speed - 5.0).abs() < 1e-9);
        assert!((cfg.sprint_speed - 20.0).abs() < 1e-9);
        assert!(cfg.sprint_toggle);
    }

    #[test]
    fn custom_ini_values_and_comments() {
        let ini = "\u{FEFF}\
            [Freecam]\n\
            MoveUpKey = PageUp\n\
            MoveDownKey = PageDown, C\n\
            Fov = 75.5 # wider vertical fov\n\
            BaseSpeed = 30\n\
            SprintSpeed = 60.5\n\
            SprintToggle = false\n\
            FastMultiplier = 6.0\n\
            SlowMultiplier = 0.1\n\
            MouseSensitivity = 0.25\n\
            InvertY = yes\n\
            PadSensitivity = 200\n\
            PadDeadzone = 0.2\n\
            FreezePlayerInput = 0\n\
            BlockIdleCam = off\n\
            HairFix = false\n";
        let (cfg, warnings) = parse_ini(ini);
        assert_eq!(warnings.len(), 3, "unexpected warnings: {warnings:?}");
        assert_eq!(cfg.move_up_keys, vec![0x21]); // VK_PRIOR
        assert_eq!(cfg.move_down_keys, vec![0x22, 0x43]); // VK_NEXT, C
        assert_eq!(cfg.fov_deg, Some(75.5));
        assert!((cfg.base_speed - 30.0).abs() < 1e-9);
        assert!((cfg.sprint_speed - 60.5).abs() < 1e-9);
        assert!(!cfg.sprint_toggle);
        assert!((cfg.fast_mult - 6.0).abs() < 1e-9);
        assert!((cfg.slow_mult - 0.1).abs() < 1e-9);
        assert!((cfg.mouse_sens_deg - 0.25).abs() < 1e-9);
        assert!(cfg.invert_y);
        assert!((cfg.pad_sens_deg - 200.0).abs() < 1e-9);
        assert!((cfg.pad_deadzone - 0.2).abs() < 1e-9);
        assert!(cfg.freeze_player_input);
        assert!(cfg.block_idle_cam);
        assert!(cfg.hair_fix);

        let (cfg_game_fov, w2) = parse_ini("Fov = 0\n");
        assert!(w2.is_empty());
        assert_eq!(cfg_game_fov.fov_deg, None);
    }

    #[test]
    fn invalid_and_unknown_entries_warn_and_fallback() {
        let ini = "\
            MoveUpKey = Space, BogusKey\n\
            Fov = 999\n\
            BaseSpeed = -5\n\
            SprintSpeed = 9999\n\
            SprintToggle = sometimes\n\
            InvertY = maybe\n\
            PadDeadzone = 1.5\n\
            UnknownOption = 123\n\
            BadLineWithoutEquals\n";
        let (cfg, warnings) = parse_ini(ini);
        assert_eq!(warnings.len(), 9, "warnings: {warnings:?}");
        assert_eq!(cfg, Config::default());
        assert_eq!(cfg.fov_deg, Some(70.0));
    }

    #[test]
    fn vk_name_resolution() {
        assert_eq!(parse_vk_name("F1"), Some(0x70));
        assert_eq!(parse_vk_name("f8"), Some(0x77));
        assert_eq!(parse_vk_name("F11"), Some(0x7A));
        assert_eq!(parse_vk_name("VK_F12"), Some(0x7B));
        assert_eq!(parse_vk_name("Insert"), Some(0x2D));
        assert_eq!(parse_vk_name("0x7A"), Some(0x7A));
        assert_eq!(parse_vk_name("Numpad5"), Some(0x65));
        assert_eq!(parse_vk_name("z"), Some(0x5A));
        assert_eq!(parse_vk_name("0x00"), None);
        assert_eq!(parse_vk_name("F25"), None);
    }

    #[test]
    fn menu_interface_roundtrip_and_ranges() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        for (key, value, min, max) in [
            ("BaseSpeed", 7.5, 0.5, 500.0),
            ("SprintSpeed", 33.0, 0.5, 500.0),
            ("FastMultiplier", 2.5, 0.1, 50.0),
            ("SlowMultiplier", 0.5, 0.01, 5.0),
            ("MouseSensitivity", 0.25, 0.005, 5.0),
            ("PadSensitivity", 90.0, 5.0, 720.0),
            ("PadDeadzone", 0.2, 0.0, 0.95),
        ] {
            assert!(menu_set(key, value), "{key}");
            assert_eq!(menu_get(key), Some(value), "{key}");
            for bad in [min - 1.0, max + 1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
                assert!(!menu_set(key, bad), "{key} {bad}");
                assert_eq!(menu_get(key), Some(value), "{key} {bad}");
            }
        }
        // Fov: 0 means "keep the game FOV", otherwise 10..140.
        assert!(menu_set("Fov", 0.0));
        assert_eq!(menu_get("Fov"), Some(0.0));
        assert!(menu_set("Fov", 100.0));
        assert_eq!(menu_get("Fov"), Some(100.0));
        for bad in [9.99, 140.5, -1.0, f64::NAN] {
            assert!(!menu_set("Fov", bad), "{bad}");
            assert_eq!(menu_get("Fov"), Some(100.0), "{bad}");
        }
        for key in ["SprintToggle", "InvertY"] {
            assert!(menu_set(key, 0.0), "{key}");
            assert_eq!(menu_get(key), Some(0.0), "{key}");
            assert!(menu_set(key, 1.0), "{key}");
            assert_eq!(menu_get(key), Some(1.0), "{key}");
            for bad in [2.0, -1.0, 0.5, f64::NAN, f64::INFINITY] {
                assert!(!menu_set(key, bad), "{key} {bad}");
                assert_eq!(menu_get(key), Some(1.0), "{key} {bad}");
            }
        }
        for key in ["FreezePlayerInput", "BlockIdleCam", "HairFix"] {
            assert_eq!(menu_get(key), Some(1.0), "{key}");
            assert!(!menu_set(key, 0.0), "{key} forced on");
            assert_eq!(menu_get(key), Some(1.0), "{key}");
            assert!(menu_set(key, 1.0), "{key}");
            for bad in [2.0, -1.0, 0.5, f64::NAN, f64::INFINITY] {
                assert!(!menu_set(key, bad), "{key} {bad}");
                assert_eq!(menu_get(key), Some(1.0), "{key} {bad}");
            }
        }
        assert!(!menu_set("basespeed", 5.0));
        assert!(!menu_set("Bogus", 1.0));
        assert_eq!(menu_get("basespeed"), None);
        assert_eq!(menu_get("Bogus"), None);
        // The live config the per-frame camera reads follows the menu.
        assert!(menu_set("BaseSpeed", 42.0));
        assert_eq!(snapshot().base_speed, 42.0);
    }

    #[test]
    fn active_is_a_pending_request_never_a_direct_toggle() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _ = take_active_request();
        assert_eq!(menu_get("Active"), Some(0.0));
        assert!(menu_set("Active", 1.0));
        assert_eq!(menu_get("Active"), Some(1.0), "the pending target is shown");
        assert_eq!(take_active_request(), Some(true));
        assert_eq!(menu_get("Active"), Some(0.0), "otherwise the live state");
        assert!(!menu_set("Active", 2.0));
        assert_eq!(take_active_request(), None);
        assert!(!menu_set("Active", f64::NAN));
        assert_eq!(take_active_request(), None);
        assert!(menu_set("Active", 0.0));
        assert_eq!(take_active_request(), Some(false));
    }

    #[test]
    fn base_speed_change_is_delivered_once() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _ = take_base_speed_change();
        assert_eq!(take_base_speed_change(), None);
        assert!(menu_set("BaseSpeed", 12.0));
        assert_eq!(take_base_speed_change(), Some(12.0));
        assert_eq!(take_base_speed_change(), None);
    }

    #[test]
    fn noclip_default_ini_and_independent_menu_settings() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (cfg, warnings) = parse_ini(NOCLIP_DEFAULT_INI_CONTENT);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!((cfg.base_speed - 5.0).abs() < 1e-9);
        assert!((cfg.sprint_speed - 20.0).abs() < 1e-9);
        assert!(cfg.sprint_toggle);
        assert!((cfg.fast_mult - 4.0).abs() < 1e-9);
        assert!((cfg.slow_mult - 0.25).abs() < 1e-9);
        assert!((cfg.pad_sens_deg - 135.0).abs() < 1e-9);
        assert!((cfg.pad_deadzone - 0.15).abs() < 1e-9);
        assert!(!cfg.invert_y);
        // Independent from [Freecam] settings.
        let freecam_before = snapshot().base_speed;
        assert!(menu_set("BaseSpeed", 33.0));
        assert_eq!(noclip_menu_get("BaseSpeed"), Some(5.0));
        assert!(noclip_menu_set("BaseSpeed", 7.25));
        assert_eq!(noclip_menu_get("BaseSpeed"), Some(7.25));
        assert_eq!(snapshot().base_speed, 33.0);
        let _ = freecam_before;
        for (key, value, min, max) in [
            ("SprintSpeed", 31.0, 0.5, 500.0),
            ("FastMultiplier", 2.5, 0.1, 50.0),
            ("SlowMultiplier", 0.5, 0.01, 5.0),
            ("PadSensitivity", 220.0, 5.0, 720.0),
            ("PadDeadzone", 0.25, 0.0, 0.95),
        ] {
            assert!(noclip_menu_set(key, value), "{key}");
            assert_eq!(noclip_menu_get(key), Some(value), "{key}");
            for bad in [min - 1.0, max + 1.0, f64::NAN, f64::INFINITY] {
                assert!(!noclip_menu_set(key, bad), "{key} {bad}");
                assert_eq!(noclip_menu_get(key), Some(value), "{key} {bad}");
            }
        }
        for key in ["SprintToggle", "InvertY"] {
            assert!(noclip_menu_set(key, 0.0), "{key}");
            assert_eq!(noclip_menu_get(key), Some(0.0), "{key}");
            assert!(noclip_menu_set(key, 1.0), "{key}");
            assert_eq!(noclip_menu_get(key), Some(1.0), "{key}");
            assert!(!noclip_menu_set(key, 0.5), "{key}");
        }
        assert!(!noclip_menu_set("Bogus", 1.0));
        // Restore defaults for other tests.
        let def = Config::default();
        assert!(noclip_menu_set("BaseSpeed", def.base_speed));
        assert!(noclip_menu_set("SprintSpeed", def.sprint_speed));
        assert!(noclip_menu_set("FastMultiplier", def.fast_mult));
        assert!(noclip_menu_set("SlowMultiplier", def.slow_mult));
        assert!(noclip_menu_set("PadSensitivity", def.pad_sens_deg));
        assert!(noclip_menu_set("PadDeadzone", def.pad_deadzone));
        assert!(noclip_menu_set("SprintToggle", 1.0));
        assert!(noclip_menu_set("InvertY", 0.0));
    }
}
