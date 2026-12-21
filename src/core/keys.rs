pub const UP: u32 = 38;
pub const DOWN: u32 = 40;
pub const LEFT: u32 = 37;
pub const RIGHT: u32 = 39;
pub const ENTER: u32 = 13;
pub const BACK: u32 = 8;
pub const ESC: u32 = 27;
pub const FAV: u32 = 70; // 'F'
pub const RESET: u32 = 82; // 'R' — workbench camera pose reset
pub const F12: u32 = 123;
pub const DEFAULT_TOGGLE: u32 = 113; // F2
pub const BIND:u32=75;
pub const DELETE:u32=46;
/// Synthetic menu keys for cycling the fullscreen workbench tabs with LB/RB.
/// They sit above the Windows virtual-key range so they never collide with a
/// physical keyboard key or a persisted bind.
pub const TAB_PREV: u32 = 0x10001;
pub const TAB_NEXT: u32 = 0x10002;
pub const NAV: [u32; 9] = [UP, DOWN, LEFT, RIGHT, ENTER, BACK, FAV, BIND, DELETE];

/// Toggle key actually used at runtime. F12 is reserved by Windows for the debugger
/// break and is often intercepted by overlays/runners, so a saved F12 falls back to F2.
pub fn usable_toggle_key(vk: u32) -> u32 {
    if vk == F12 { DEFAULT_TOGGLE } else { vk }
}

/// Preset keyboard toggle keys cycled with Left/Right in Settings.
pub const TOGGLE_KEYS: [u32; 16] = [
    112, 113, 114, 115, 116, 117, 118, 119, 120, 121, 122, 123, // F1..F12
    45,  // Insert
    46,  // Delete
    36,  // Home
    106, // Numpad *
];

/// Gameplay movement/action keys swallowed while the menu is open so the player stays still.
pub fn is_swallowed_game_key(vk: u32) -> bool {
    matches!(vk, 87 | 65 | 83 | 68 | 32 | 69 | 81 | 82) // W A S D Space E Q R
}

pub fn is_valid_toggle_key(vk: u32) -> bool {
    matches!(
        vk,
        112..=135      // F1..F24
        | 33..=36      // PgUp, PgDn, End, Home
        | 45..=46      // Insert, Delete
        | 48..=57      // 0..9
        | 65..=90      // A..Z (except F which is FAV)
        | 96..=107     // Numpad 0..9, *, +
        | 109          // Numpad -
    ) && !matches!(vk,FAV|BIND)
}

pub fn key_label(vk: u32) -> String {
    match vk {
        112..=135 => format!("F{}", vk - 111),
        33 => "PgUp".into(),
        34 => "PgDn".into(),
        35 => "End".into(),
        36 => "Home".into(),
        45 => "Insert".into(),
        46 => "Delete".into(),
        96..=105 => format!("Num {}", vk - 96),
        106 => "Num *".into(),
        107 => "Num +".into(),
        109 => "Num -".into(),
        48..=57 | 65..=90 => char::from_u32(vk).unwrap_or('?').to_string(),
        _ => format!("Key {vk}"),
    }
}

pub fn key_ini_name(vk: u32) -> String {
    match vk {
        112..=135 => format!("F{}", vk - 111),
        33 => "PgUp".into(),
        34 => "PgDn".into(),
        35 => "End".into(),
        36 => "Home".into(),
        45 => "Insert".into(),
        46 => "Delete".into(),
        96..=105 => format!("Num{}", vk - 96),
        106 => "Num*".into(),
        107 => "Num+".into(),
        109 => "Num-".into(),
        48..=57 | 65..=90 => char::from_u32(vk).unwrap_or('?').to_string(),
        _ => "F2".into(),
    }
}

pub fn parse_key(s: &str) -> Option<u32> {
    let v = s.trim().to_ascii_uppercase();
    if let Some(n) = v
        .strip_prefix('F')
        .and_then(|n| n.parse::<u32>().ok())
        .filter(|n| (1..=24).contains(n))
    {
        return Some(111 + n);
    }
    match v.as_str() {
        "INSERT" | "INS" => return Some(45),
        "DELETE" | "DEL" => return Some(46),
        "HOME" => return Some(36),
        "END" => return Some(35),
        "PGUP" | "PAGEUP" => return Some(33),
        "PGDN" | "PAGEDOWN" => return Some(34),
        "NUM*" | "NUM *" | "MULTIPLY" => return Some(106),
        "NUM+" | "NUM +" | "ADD" => return Some(107),
        "NUM-" | "NUM -" | "SUBTRACT" => return Some(109),
        _ => {}
    }
    if let Some(d) = v
        .strip_prefix("NUM")
        .map(str::trim)
        .and_then(|n| n.parse::<u32>().ok())
        .filter(|n| *n <= 9)
    {
        return Some(96 + d);
    }
    if v.len() == 1 && v.as_bytes()[0].is_ascii_alphanumeric() {
        return Some(v.as_bytes()[0] as u32);
    }
    None
}

pub fn cycle_toggle_key(cur: u32, up: bool) -> u32 {
    let pos = TOGGLE_KEYS.iter().position(|&k| k == cur);
    let len = TOGGLE_KEYS.len();
    match pos {
        Some(i) => TOGGLE_KEYS[(i + if up { 1 } else { len - 1 }) % len],
        None => if up { TOGGLE_KEYS[0] } else { TOGGLE_KEYS[len - 1] },
    }
}
#[derive(Default)]
pub struct KeyFilter {
    pub held: [u64; 4],
    swallowed: [u64; 4],
}
impl KeyFilter {
    pub fn pending(&self) -> bool {
        self.swallowed != [0; 4]
    }
    pub fn down(&self, k: u32) -> bool {
        self.held[(k / 64) as usize] & (1 << (k % 64)) != 0
    }
    pub fn event(&mut self, k: u32, down: bool, eligible: bool) -> bool {
        let i = (k / 64) as usize;
        let bit = 1 << (k % 64);
        if down && !self.down(k) {
            self.held[i] |= bit;
            if eligible {
                self.swallowed[i] |= bit
            }
        }
        let take = self.swallowed[i] & bit != 0;
        if !down {
            self.held[i] &= !bit;
            self.swallowed[i] &= !bit
        }
        take
    }
}
#[derive(Default)]
pub struct Repeat(u32, u64);
impl Repeat {
    pub fn start(&mut self, k: u32, t: u64) {
        if (LEFT..=DOWN).contains(&k) {
            *self = Self(k, t + 400)
        }
    }
    pub fn stop(&mut self, k: u32) {
        if k == self.0 {
            self.0 = 0
        }
    }
    pub fn tick(&mut self, t: u64) -> Option<u32> {
        if self.0 != 0 && t >= self.1 {
            self.1 = t + 40;
            Some(self.0)
        } else {
            None
        }
    }
}

pub fn is_text_key(k:u32)->bool {
    matches!(k, ESC | BACK | 32 | 48..=57 | 65..=90 | 96..=105)
}

pub fn eligible(k: u32, toggle: u32, open: bool, front: bool, modified: bool) -> bool {
    open && front && !modified && (k == toggle || NAV.contains(&k) || k == RESET)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r_reset_is_swallowed_and_eligible_only_while_menu_is_open_and_front() {
        assert_eq!(RESET, b'R' as u32);
        assert_eq!(RESET, 82);
        assert!(is_swallowed_game_key(RESET));
        assert!(eligible(RESET, DEFAULT_TOGGLE, true, true, false));
        assert!(!eligible(RESET, DEFAULT_TOGGLE, false, true, false));
        assert!(!eligible(RESET, DEFAULT_TOGGLE, true, false, false));
        assert!(!eligible(RESET, DEFAULT_TOGGLE, true, true, true));
        // WASD, Space, E and Q are also swallowed from gameplay while open.
        for vk in [b'W', b'A', b'S', b'D', b' ', b'E', b'Q'] {
            assert!(is_swallowed_game_key(vk as u32), "vk {vk}");
        }
        // Navigation + reset keys are menu eligible; ordinary gameplay letters are not.
        for vk in [UP, DOWN, LEFT, RIGHT, ENTER, BACK, FAV, BIND, DELETE, RESET] {
            assert!(eligible(vk, DEFAULT_TOGGLE, true, true, false), "vk {vk}");
        }
        assert!(!eligible(b'G' as u32, DEFAULT_TOGGLE, true, true, false));
        // The synthetic LB/RB tab keys never collide with a physical virtual key.
        assert!(TAB_PREV > 255 && TAB_NEXT > 255);
        assert!(!is_swallowed_game_key(TAB_PREV) && !is_swallowed_game_key(TAB_NEXT));
    }

    #[test]
    fn key_filter_takes_eligible_edges_and_waits_for_release() {
        let mut f = KeyFilter::default();
        assert!(f.event(RESET, true, true)); // key down -> swallowed by the menu
        assert!(f.pending());
        assert!(f.down(RESET));
        assert!(f.event(RESET, true, true)); // auto-repeat stays owned by the menu
        assert!(f.event(RESET, false, true)); // release clears the swallow
        assert!(!f.pending());
        assert!(!f.down(RESET));
        // Not eligible: passes through to gameplay and is never swallowed.
        assert!(!f.event(b'W' as u32, true, false));
        assert!(!f.event(b'W' as u32, false, false));
    }
}
