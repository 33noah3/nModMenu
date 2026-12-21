use crate::core::tab::Widget;
use crate::input_block::XInputGamepad;
use crate::keys::*;
use crate::menu::{Fav, Menu};
use crate::pad::*;

const BUTTONS: [(u16, &str); 10] = [
    (BTN_A, "A"),
    (BTN_B, "B"),
    (BTN_X, "X"),
    (BTN_Y, "Y"),
    (BTN_DPAD_UP, "Up"),
    (BTN_DPAD_DOWN, "Down"),
    (BTN_DPAD_LEFT, "Left"),
    (BTN_DPAD_RIGHT, "Right"),
    (BTN_LEFT_THUMB, "LS"),
    (BTN_RIGHT_THUMB, "RS"),
];
// Triggers are tracked with synthetic bits 16/32 that no XInput button uses.
const MODS: &[(u16, &str)] = &[
    (BTN_LB, "LB"),
    (BTN_RB, "RB"),
    (BTN_LB | BTN_RB, "LB+RB"),
    (16, "LT"),
    (32, "RT"),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Combo(pub u16, pub u16);
impl Combo {
    pub fn label(self) -> String {
        let modifier = MODS.iter().find(|x| x.0 == self.0).map_or("?", |x| x.1);
        let button = BUTTONS.iter().find(|x| x.0 == self.1).map_or("?", |x| x.1);
        format!("{modifier}+{button}")
    }
    pub fn parse(s: &str) -> Option<Self> {
        let (a, b) = s.rsplit_once('+')?;
        Some(Self(
            MODS.iter().find(|x| x.1 == a.trim())?.0,
            BUTTONS.iter().find(|x| x.1 == b.trim())?.0,
        ))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Input {
    Key(u32),
    Pad(Combo),
}

#[derive(Clone, PartialEq, Debug)]
pub struct Binding {
    pub target: Fav,
    pub path: String,
    pub key: Option<u32>,
    pub pad: Option<Combo>,
}
impl Binding {
    fn matches(&self, i: Input) -> bool {
        match i {
            Input::Key(k) => self.key == Some(k),
            Input::Pad(c) => self.pad == Some(c),
        }
    }
    pub fn value(&self) -> String {
        let mut fields = Vec::new();
        if let Some(c) = self.pad {
            fields.push(format!("pad:{}", c.label()));
        }
        if let Some(k) = self.key {
            fields.push(format!(
                "key:{}",
                if is_valid_toggle_key(k) {
                    key_ini_name(k)
                } else {
                    format!("VK{k}")
                }
            ));
        }
        fields.join(";")
    }
}

#[derive(Clone, PartialEq, Debug)]
enum Stage {
    Listen,
    Hint,
    Reserved,
    Replace(Input, String),
}

#[derive(Clone, PartialEq, Debug)]
pub struct Capture {
    pub target: Fav,
    pub pad: bool,
    stage: Stage,
}
impl Capture {
    /// True while the capture prompt is showing a rejected trial input
    /// (reserved open-menu combination or missing modifier).
    pub(crate) fn rejected(&self) -> bool {
        matches!(self.stage, Stage::Hint | Stage::Reserved)
    }
    pub fn prompt(&self) -> String {
        let cancel = if self.pad { "B" } else { "Esc" };
        let accept = if self.pad { "A" } else { "Enter" };
        match &self.stage {
            Stage::Listen => format!(
                "Press {}… ({cancel} = Cancel)",
                if self.pad { "combo" } else { "key" }
            ),
            Stage::Hint => "Hold LB/RB/LT/RT + button".into(),
            Stage::Reserved => format!("Already used by Menu Open. {cancel} = Cancel"),
            Stage::Replace(_, path) => {
                format!("Already used by {path}. {accept} = Replace, {cancel} = Cancel")
            }
        }
    }
}

#[derive(Clone, PartialEq, Default)]
pub struct Binds {
    pub rows: Vec<Binding>,
    pub capture: Option<Capture>,
    changed: Vec<Fav>,
}
impl Binds {
    pub(crate) fn capture_rejected(&self) -> bool {
        self.capture.as_ref().is_some_and(Capture::rejected)
    }
    pub fn dirty(&self) -> bool {
        !self.changed.is_empty()
    }
    pub fn clear_dirty(&mut self) {
        self.changed.clear();
    }
    pub fn get(&self, t: Fav) -> Option<&Binding> {
        self.rows.iter().find(|b| b.target == t)
    }
    /// Target activated by a bound key/pad input, if any.
    pub fn target_for(&self, i: Input) -> Option<Fav> {
        self.rows.iter().find(|b| b.matches(i)).map(|b| b.target)
    }
    fn mark(&mut self, t: Fav) {
        if !self.changed.contains(&t) {
            self.changed.push(t);
        }
    }
    pub fn save(&self, s: &mut String) {
        for t in &self.changed {
            let Some(token) = t.encode() else { continue };
            match self.get(*t) {
                Some(binding) => {
                    crate::ini::patch(s, "Keybinds", &token, &binding.value());
                }
                None => crate::ini::remove(s, "Keybinds", &token),
            }
        }
    }
}

/// Keyboard/mouse keys accepted for binds (single key; mouse middle and side buttons).
pub fn valid_key(k: u32) -> bool {
    (1..=254).contains(&k)
        && !matches!(k, 1 | 2 | ESC | ENTER | BACK | LEFT..=DOWN | FAV | BIND)
}

pub fn label(k: u32) -> String {
    match k {
        1 => "LMB",
        2 => "RMB",
        4 => "MMB",
        5 => "MB4",
        6 => "MB5",
        16 => "Shift",
        17 => "Ctrl",
        18 => "Alt",
        32 => "Space",
        9 => "Tab",
        160 => "LShift",
        161 => "RShift",
        162 => "LCtrl",
        163 => "RCtrl",
        164 => "LAlt",
        165 => "RAlt",
        _ => return key_label(k),
    }
    .into()
}

/// The key a tab's row responds to for a bind. Only actions, switches and
/// choices are bindable; sliders, page links, headers/plain rows and settings
/// refuse binds. Tabs need no registration: their RowView widget decides.
pub fn bind_key(w: &Widget) -> Option<u32> {
    match w {
        Widget::Action { .. } | Widget::Switch { .. } => Some(ENTER),
        Widget::Choice { .. } => Some(RIGHT),
        _ => None,
    }
}

// The six Body Shape controls used to be choices. Keep their saved keyboard
// and pad shortcuts stepping right without enabling binds on other sliders.
fn target_key(target: Fav, widget: &Widget) -> Option<u32> {
    if let Fav::Row(id) = target
        && matches!(widget, Widget::Slider { .. })
        && crate::tabs::player::SHAPE.contains(&id)
    {
        return Some(RIGHT);
    }
    bind_key(widget)
}

/// Read-only "Open Menu" rows listed above the per-row keybinds on the Keyboard Shortcuts page.
pub const FIXED_ROWS: usize = 2;

impl Menu {
    pub fn managing(&self) -> bool {
        self.active_tab().is_some_and(|t| t.bind_list(self))
    }
    pub fn bind_target(&self) -> Option<Fav> {
        if self.managing() {
            return self.binds.rows.get(self.row.checked_sub(FIXED_ROWS)?).map(|b| b.target);
        }
        let t = self.focused_fav_target()?;
        target_key(t, &self.row_view(self.row).widget)?;
        t.encode()?;
        Some(t)
    }
    fn bind_path(&self, t: Fav) -> String {
        let mut page = match t {
            Fav::Local(p, _) | Fav::Page(p) => p,
            Fav::Row(id) => crate::tabs::TABS
                .iter()
                .enumerate()
                .find_map(|(i, tab)| {
                    if !tab.owns_row(id) || tab.projection() {
                        return None;
                    }
                    (0..tab.pages().len())
                        .find(|&p| {
                            (0..tab.count(self, p))
                                .any(|r| tab.fav_target(self, p, r) == Some(t))
                        })
                        .map(|p| crate::tabs::global_page(i, p))
                })
                .unwrap_or(0),
        };
        let mut names = vec![t.view(self).label];
        while page != 0 && names.len() < 9 {
            names.push(crate::menu::page_name(page).into());
            page = self.parent_of(page).0;
        }
        names.reverse();
        names.join(" / ")
    }
    /// True when any stored bind still has an unresolved (single-segment) path.
    pub fn has_incomplete_bind_paths(&self) -> bool {
        self.binds.rows.iter().any(|b| !b.path.contains(" / "))
    }
    /// Keep stored paths current once tabs have loaded their runtime data.
    pub fn update_bind_paths(&mut self) {
        let targets: Vec<Fav> = self.binds.rows.iter().map(|b| b.target).collect();
        for (row, target) in targets.into_iter().enumerate() {
            let path = self.bind_path(target);
            let old = &self.binds.rows[row].path;
            if path.matches(" / ").count() >= old.matches(" / ").count() && !path.is_empty() {
                self.binds.rows[row].path = path;
            }
        }
    }
    pub fn load_binds(&mut self, values: Vec<(String, String)>) {
        self.binds = Binds::default();
        for (token, v) in values {
            let Some(t) = Fav::decode(&token) else { continue };
            if target_key(t, &t.view(self).widget).is_none() {
                continue;
            }
            for field in v.split([';', ',']).map(str::trim).filter(|s| !s.is_empty()) {
                let input = if let Some(k) = field.strip_prefix("key:") {
                    parse_key(k)
                        .or_else(|| k.strip_prefix("VK")?.parse().ok())
                        .filter(|k| valid_key(*k))
                        .map(Input::Key)
                } else {
                    field
                        .strip_prefix("pad:")
                        .and_then(Combo::parse)
                        .map(Input::Pad)
                };
                if let Some(i) = input {
                    self.assign(t, i);
                }
            }
        }
        self.binds.clear_dirty();
    }
    fn assign(&mut self, t: Fav, i: Input) {
        let replaced = self
            .binds
            .rows
            .iter()
            .position(|r| r.matches(i) && r.target != t);
        if let Some(pos) = replaced {
            let old = self.binds.rows[pos].target;
            match i {
                Input::Key(_) => self.binds.rows[pos].key = None,
                Input::Pad(_) => self.binds.rows[pos].pad = None,
            }
            self.binds.mark(old);
            self.binds.rows.retain(|r| r.pad.is_some() || r.key.is_some());
        }
        if self.binds.get(t).is_none() {
            let path = self.bind_path(t);
            self.binds.rows.push(Binding {
                target: t,
                path,
                pad: None,
                key: None,
            });
        }
        let row = self.binds.rows.iter_mut().find(|r| r.target == t).unwrap();
        match i {
            Input::Key(k) => row.key = Some(k),
            Input::Pad(c) => row.pad = Some(c),
        }
        self.binds.mark(t);
    }
    pub fn bind_press(&mut self, k: u32) -> bool {
        if let Some(capture) = &self.binds.capture {
            if !capture.pad {
                if k == ESC {
                    self.binds.capture = None;
                } else if k == ENTER {
                    self.confirm_bind();
                } else if valid_key(k) {
                    self.offer(Input::Key(k));
                }
            }
            return true;
        }
        if self.managing() && (k == DELETE || (k == BIND && self.using_pad)) {
            if let Some(t) = self.bind_target()
                && self.row >= FIXED_ROWS
                && self.row - FIXED_ROWS < self.binds.rows.len()
            {
                let old = self.binds.rows.remove(self.row - FIXED_ROWS);
                self.binds.mark(t);
                if self.live {
                    crate::log(format!("keybind {} removed", old.path));
                }
                self.clamp_cursor();
            }
            return true;
        }
        if k == BIND || (self.managing() && k == ENTER) {
            if let Some(target) = self.bind_target() {
                self.binds.capture = Some(Capture {
                    target,
                    pad: self.using_pad,
                    stage: Stage::Listen,
                });
                return true;
            }
            // Fixed Open Menu rows on the shortcuts page handle Enter themselves.
            return k == BIND;
        }
        false
    }
    fn confirm_bind(&mut self) {
        if let Some(Capture {
            target,
            stage: Stage::Replace(i, _),
            ..
        }) = self.binds.capture.clone()
        {
            self.finish_bind(target, i);
        }
    }
    fn finish_bind(&mut self, t: Fav, i: Input) {
        self.assign(t, i);
        self.binds.capture = None;
        if self.live {
            if let Some(row) = self.binds.get(t) {
                crate::log(format!("keybind {} set {}", row.path, row.value()));
            }
        }
        if self.managing() {
            if let Some(pos) = self.binds.rows.iter().position(|b| b.target == t) {
                self.row = pos + FIXED_ROWS;
            }
            self.clamp_cursor();
        }
    }
    fn offer(&mut self, i: Input) {
        let Some(capture) = self.binds.capture.clone() else {
            return;
        };
        if !matches!(capture.stage, Stage::Listen | Stage::Hint) {
            return;
        }
        let t = capture.target;
        let reserved = match i {
            Input::Key(k) => k == self.toggle_key,
            Input::Pad(Combo(a, b)) => self.pad_combo.pressed(a | b),
        };
        if reserved {
            if let Some(c) = &mut self.binds.capture {
                c.stage = Stage::Reserved;
            }
        } else if let Some(other) = self
            .binds
            .rows
            .iter()
            .find(|r| r.target != t && r.matches(i))
        {
            let path = other.path.clone();
            if let Some(c) = &mut self.binds.capture {
                c.stage = Stage::Replace(i, path);
            }
        } else {
            self.finish_bind(t, i);
        }
    }
    pub fn fire(&mut self, i: Input, open: bool) -> bool {
        if self.capturing_key || self.binds.capture.is_some() {
            return false;
        }
        if let Input::Key(k) = i {
            if k == self.toggle_key {
                return false;
            }
            if open && (self.typing() || (self.managing() && k == DELETE)) {
                return false;
            }
        }
        if let Input::Pad(Combo(a, b)) = i
            && self.pad_combo.pressed(a | b)
        {
            return false;
        }
        let Some(row) = self.binds.rows.iter().find(|r| r.matches(i)).cloned() else {
            return false;
        };
        if self.live && !open {
            self.refresh();
        }
        let view = row.target.view(self);
        let Some(k) = target_key(row.target, &view.widget) else {
            return false;
        };
        let source = match i {
            Input::Key(_) => "key",
            Input::Pad(_) => "pad",
        };
        if view.available {
            row.target.activate_named(self, k, Some((&row.path, source)));
        } else if self.live {
            let token = row.target.encode().unwrap_or_default();
            crate::log(format!("keybind {token} {} unavailable", row.path));
        }
        if self.live && !open {
            self.save();
        }
        true
    }
}

#[derive(Default)]
pub struct Edges {
    buttons: u16,
    keys: [u64; 4],
}
impl Edges {
    pub fn key(&mut self, k: u32, down: bool) -> bool {
        let bits = &mut self.keys[k as usize / 64];
        let bit = 1 << (k % 64);
        let edge = down && *bits & bit == 0;
        if down {
            *bits |= bit
        } else {
            *bits &= !bit
        }
        edge
    }
    // A modifier must already be held or arrive with the button. Never retrigger
    // by changing modifiers under a held face button.
    pub fn pad(&mut self, m: &mut Menu, p: XInputGamepad, focused: bool, open: bool) -> bool {
        let pressed = p.buttons & !self.buttons;
        self.buttons = p.buttons;
        if !focused {
            return false;
        }
        let button = BUTTONS
            .iter()
            .find(|x| pressed & x.0 != 0)
            .map(|x| x.0);
        let mods = (p.buttons & (BTN_LB | BTN_RB))
            | if p.left_trigger > 30 { 16 } else { 0 }
            | if p.right_trigger > 30 { 32 } else { 0 };
        let reserved = m.pad_combo.pressed(p.buttons);
        if let Some(capture) = m.binds.capture.clone() {
            if !capture.pad {
                return true;
            }
            let Some(button) = button else {
                return true;
            };
            if button == BTN_B && mods == 0 {
                m.binds.capture = None;
                return true;
            }
            match capture.stage {
                Stage::Replace(..) => {
                    if button == BTN_A && mods == 0 {
                        m.confirm_bind();
                    }
                }
                Stage::Reserved => {}
                Stage::Listen | Stage::Hint => {
                    if reserved {
                        if let Some(c) = &mut m.binds.capture {
                            c.stage = Stage::Reserved;
                        }
                    } else if MODS.iter().any(|x| x.0 == mods) {
                        m.offer(Input::Pad(Combo(mods, button)));
                    } else if let Some(c) = &mut m.binds.capture {
                        c.stage = Stage::Hint;
                    }
                }
            }
            return true;
        }
        if reserved {
            return false;
        }
        button.is_some_and(|b| m.fire(Input::Pad(Combo(mods, b)), open))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::tab::{Entry, PageDef, RowView, Tab};
    use crate::keys::{BACK, BIND, DELETE, ENTER, ESC, FAV, RIGHT};
    use crate::menu::page_name;
    use crate::pad::{PadCombo, BTN_A, BTN_B, BTN_DPAD_LEFT, BTN_DPAD_RIGHT, BTN_LB, BTN_RB, BTN_X};
    use crate::tabs::player::{
        CASH_ADD, CASH_AMOUNT, CASH_PAGE, FOOT_PAGE, HEALTH_PAGE, PLAYER_INVINCIBLE,
        PLAYER_RESTORE_VITALS, PROT_BULLETS,
    };
    use crate::tabs::settings::{BINDS_PAGE, SETTINGS_PAGE};

    fn health(row: usize) -> Menu {
        let mut m = Menu::fake();
        m.page = HEALTH_PAGE;
        m.row = row;
        m.top = 0;
        m
    }
    fn row_token(row: usize) -> String {
        Fav::Row(row).encode().unwrap()
    }
    fn pad(buttons: u16) -> XInputGamepad {
        XInputGamepad {
            buttons,
            ..Default::default()
        }
    }

    #[test]
    fn combo_and_key_storage_format_roundtrip() {
        let mut b = Binding {
            target: Fav::Row(PLAYER_INVINCIBLE),
            path: "Player / Health / Invincible".into(),
            key: Some(71),
            pad: Some(Combo::parse("LB+X").unwrap()),
        };
        assert_eq!(b.value(), "pad:LB+X;key:G");
        assert_eq!(Combo::parse("LB+X").unwrap().label(), "LB+X");
        assert_eq!(Combo::parse("LB+RB+Up").unwrap().label(), "LB+RB+Up");
        assert_eq!(Combo::parse("RT+LS").unwrap().label(), "RT+LS");
        assert!(Combo::parse("X").is_none());
        assert_eq!(label(5), "MB4");
        assert_eq!(label(4), "MMB");
        assert_eq!(label(32), "Space");
        // Keys that are not preset toggle names round-trip through VK<n>.
        b.key = Some(32);
        assert_eq!(b.value(), "pad:LB+X;key:VK32");
        let mut s = "[Keybinds]\r\nrow:Player.Invincible = pad:LB+X;key:G\r\n".to_string();
        crate::ini::patch(&mut s, "Keybinds", "row:Player.Invincible", "pad:RB+Up;key:H");
        assert_eq!(
            s,
            "[Keybinds]\r\nrow:Player.Invincible = pad:RB+Up;key:H\r\n"
        );
    }

    #[test]
    fn capture_accepts_combo_and_rejects_lone_button() {
        let mut m = health(0);
        m.using_pad = true;
        m.press(BIND);
        let capture = m.binds.capture.as_ref().unwrap();
        assert!(capture.pad);
        assert_eq!(capture.prompt(), "Press combo… (B = Cancel)");
        let mut edges = Edges::default();
        // A lone face button is rejected: capture keeps listening with the hint.
        assert!(edges.pad(&mut m, pad(BTN_X), true, true));
        assert!(m.binds.capture.is_some());
        assert_eq!(
            m.binds.capture.as_ref().unwrap().prompt(),
            "Hold LB/RB/LT/RT + button"
        );
        assert!(m.binds.rows.is_empty());
        edges.pad(&mut m, pad(0), true, true);
        // The full modifier+button combo is accepted.
        assert!(edges.pad(&mut m, pad(BTN_LB | BTN_X), true, true));
        assert!(m.binds.capture.is_none());
        let row = &m.binds.rows[0];
        assert_eq!(row.target, Fav::Row(PLAYER_INVINCIBLE));
        assert_eq!(row.pad, Some(Combo::parse("LB+X").unwrap()));
        assert_eq!(row.key, None);
        assert_eq!(row.path, "Player / Health / Invincible");
        // Plain B cancels a later capture.
        m.press(BIND);
        edges.pad(&mut m, pad(0), true, true);
        edges.pad(&mut m, pad(BTN_B), true, true);
        assert!(m.binds.capture.is_none());
        assert_eq!(m.binds.rows.len(), 1);
    }

    #[test]
    fn keyboard_capture_rules_and_prompt() {
        let mut m = health(0);
        m.press(BIND);
        assert_eq!(
            m.binds.capture.as_ref().unwrap().prompt(),
            "Press key… (Esc = Cancel)"
        );
        // Reserved keys do nothing and do not reach the menu.
        for k in [FAV, BIND, ENTER, LEFT, RIGHT, BACK] {
            m.press(k);
            assert!(m.binds.capture.is_some(), "{k}");
            assert!(m.binds.rows.is_empty(), "{k}");
        }
        assert!(m.favorites.is_empty());
        m.press(71); // G
        assert!(m.binds.capture.is_none());
        assert_eq!(m.binds.rows[0].key, Some(71));
        assert_eq!(m.binds.rows[0].value(), "key:G");
        // Esc cancels without storing.
        m.press(BIND);
        m.press(ESC);
        assert!(m.binds.capture.is_none());
        assert_eq!(m.binds.rows.len(), 1);
        // Mouse middle/side buttons are valid single keys; left/right click are not.
        assert!(valid_key(4) && valid_key(5) && valid_key(6));
        assert!(!valid_key(1) && !valid_key(2));
        m.press(BIND);
        m.press(5);
        assert!(m.binds.capture.is_none());
        assert_eq!(m.binds.rows.len(), 1);
        assert_eq!(m.binds.rows[0].key, Some(5));
        assert_eq!(m.binds.rows[0].value(), "key:VK5");
        assert_eq!(label(5), "MB4");
    }

    #[test]
    fn conflict_prompt_replace_or_cancel() {
        let mut m = health(0);
        m.load_binds(vec![
            (row_token(PLAYER_INVINCIBLE), "key:G".into()),
            (row_token(PROT_BULLETS), "key:H".into()),
        ]);
        m.row = 1;
        m.press(BIND);
        m.press(71); // G conflicts with Invincible
        let prompt = m.binds.capture.as_ref().unwrap().prompt();
        assert_eq!(
            prompt,
            "Already used by Player / Health / Invincible. Enter = Replace, Esc = Cancel"
        );
        m.press(ESC);
        assert!(m.binds.capture.is_none());
        assert_eq!(
            m.binds.get(Fav::Row(PLAYER_INVINCIBLE)).unwrap().key,
            Some(71)
        );
        assert_eq!(
            m.binds.get(Fav::Row(PROT_BULLETS)).unwrap().key,
            Some(72)
        );

        // Enter accepts replacement and removes the old binding.
        m.press(BIND);
        m.press(71);
        m.press(ENTER);
        assert!(m.binds.capture.is_none());
        assert!(m.binds.get(Fav::Row(PLAYER_INVINCIBLE)).is_none());
        assert_eq!(
            m.binds.get(Fav::Row(PROT_BULLETS)).unwrap().key,
            Some(71)
        );
        assert!(m.binds.dirty());
    }

    #[test]
    fn pad_conflict_replace_or_cancel() {
        let mut m = health(0);
        m.load_binds(vec![(
            row_token(PLAYER_INVINCIBLE),
            "pad:LB+X".into(),
        )]);
        m.row = 1;
        m.using_pad = true;
        m.press(BIND);
        let mut edges = Edges::default();
        edges.pad(&mut m, pad(BTN_LB | BTN_X), true, true);
        assert_eq!(
            m.binds.capture.as_ref().unwrap().prompt(),
            "Already used by Player / Health / Invincible. A = Replace, B = Cancel"
        );
        // B cancels.
        edges.pad(&mut m, pad(0), true, true);
        edges.pad(&mut m, pad(BTN_B), true, true);
        assert!(m.binds.capture.is_none());
        assert!(m.binds.get(Fav::Row(PLAYER_INVINCIBLE)).is_some());
        assert!(m.binds.get(Fav::Row(PROT_BULLETS)).is_none());

        // A replaces.
        m.press(BIND);
        edges.pad(&mut m, pad(0), true, true);
        edges.pad(&mut m, pad(BTN_LB | BTN_X), true, true);
        edges.pad(&mut m, pad(0), true, true);
        edges.pad(&mut m, pad(BTN_A), true, true);
        assert!(m.binds.capture.is_none());
        assert!(m.binds.get(Fav::Row(PLAYER_INVINCIBLE)).is_none());
        assert_eq!(
            m.binds.get(Fav::Row(PROT_BULLETS)).unwrap().pad,
            Some(Combo::parse("LB+X").unwrap())
        );
    }

    #[test]
    fn menu_open_collision_cannot_be_replaced() {
        let mut m = health(0);
        m.toggle_key = 71; // G
        m.press(BIND);
        m.press(71);
        assert_eq!(
            m.binds.capture.as_ref().unwrap().prompt(),
            "Already used by Menu Open. Esc = Cancel"
        );
        m.press(ENTER);
        assert!(m.binds.capture.is_some());
        assert!(m.binds.rows.is_empty());
        assert_eq!(m.page, HEALTH_PAGE);
        m.press(ESC);
        assert!(m.binds.capture.is_none());

        m.pad_combo = PadCombo::RbRight;
        m.toggle_key = 113;
        m.using_pad = true;
        m.press(BIND);
        let mut edges = Edges::default();
        edges.pad(&mut m, pad(BTN_RB | BTN_DPAD_RIGHT), true, true);
        assert_eq!(
            m.binds.capture.as_ref().unwrap().prompt(),
            "Already used by Menu Open. B = Cancel"
        );
        edges.pad(&mut m, pad(0), true, true);
        edges.pad(&mut m, pad(BTN_A), true, true);
        assert!(m.binds.capture.is_some());
        assert!(m.binds.rows.is_empty());
        edges.pad(&mut m, pad(BTN_B), true, true);
        assert!(m.binds.capture.is_none());
    }

    #[test]
    fn ini_roundtrip_preserves_unknown_tokens() {
        let dir = std::env::temp_dir().join(format!("modmenu-binds-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("ModMenu.ini");
        std::fs::write(
            &path,
            "[ModMenu]\r\nToggleKey = F2\r\nControllerOpen = RB+Right\r\n\r\n[Keybinds]\r\nrow:Player.Invincible = pad:LB+X;key:G\r\nrow:Old.Feature = pad:RB+Up;key:H\r\nrow:Player.RestoreVitals = key:F6\r\nrow:Old.Malformed = nonsense\r\n",
        )
        .unwrap();
        let values = crate::ini::section_values(&path, "Keybinds").unwrap();
        assert_eq!(values.len(), 4);
        assert_eq!(values[0].1, "pad:LB+X;key:G");
        let mut m = health(0);
        m.load_binds(values);
        assert_eq!(m.binds.rows.len(), 2);
        let inv = m.binds.get(Fav::Row(PLAYER_INVINCIBLE)).unwrap();
        assert_eq!(inv.pad, Some(Combo::parse("LB+X").unwrap()));
        assert_eq!(inv.key, Some(71));
        assert_eq!(
            m.binds.get(Fav::Row(PLAYER_RESTORE_VITALS)).unwrap().key,
            Some(117)
        );
        // Rebind Invincible to key J and remove Restore Vitals; other lines stay byte-identical.
        m.row = 0;
        m.press(BIND);
        m.press(74);
        assert!(m.binds.dirty());
        let mut text = std::fs::read_to_string(&path).unwrap();
        m.binds.save(&mut text);
        assert!(
            text.contains("row:Player.Invincible = pad:LB+X;key:J\r\n"),
            "{text}"
        );
        assert!(text.contains("row:Old.Feature = pad:RB+Up;key:H\r\n"), "{text}");
        assert!(text.contains("row:Old.Malformed = nonsense\r\n"), "{text}");
        assert!(
            text.contains("[ModMenu]\r\nToggleKey = F2\r\nControllerOpen = RB+Right\r\n"),
            "{text}"
        );
        m.page = BINDS_PAGE;
        m.row = m
            .binds
            .rows
            .iter()
            .position(|b| b.target == Fav::Row(PLAYER_RESTORE_VITALS))
            .unwrap()
            + FIXED_ROWS;
        m.using_pad = false;
        m.press(DELETE);
        assert!(m.binds.get(Fav::Row(PLAYER_RESTORE_VITALS)).is_none());
        let mut text = std::fs::read_to_string(&path).unwrap();
        m.binds.save(&mut text);
        assert!(!text.contains("row:Player.RestoreVitals"), "{text}");
        assert!(text.contains("row:Old.Feature = pad:RB+Up;key:H\r\n"), "{text}");
        assert!(text.contains("row:Old.Malformed = nonsense\r\n"), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn shape_sliders_keep_keyboard_and_pad_steps() {
        let mut m = Menu::fake();
        for id in crate::tabs::player::SHAPE {
            let mut found = None;
            for local in 0..crate::tabs::player::PAGE_COUNT {
                m.page = crate::tabs::PLAYER_BASE + local;
                if let Some(row) = (0..m.count()).find(|&r| m.index(r) == id) {
                    found = Some(row);
                    break;
                }
            }
            let Some(row) = found else { panic!("shape row {id} on a player page") };
            m.row = row;
            assert_eq!(m.bind_target(), Some(Fav::Row(id)));
            m.load_binds(vec![(row_token(id), "key:G;pad:LB+Y".into())]);
            assert!(m.fire(Input::Key(71), false));
            assert!(m.fire(Input::Pad(Combo::parse("LB+Y").unwrap()), false));
            assert_eq!(m.tabs.player.values[id], Some(10.));
        }
    }

    #[test]
    fn firing_toggle_choice_and_action_binds() {
        let mut m = health(0);
        m.load_binds(vec![
            (row_token(PLAYER_INVINCIBLE), "key:G".into()),
            (row_token(PLAYER_RESTORE_VITALS), "pad:LB+Y".into()),
        ]);
        assert_eq!(m.tabs.player.values[PLAYER_INVINCIBLE], Some(0.));
        assert!(m.fire(Input::Key(71), false));
        assert_eq!(m.tabs.player.values[PLAYER_INVINCIBLE], Some(1.));
        assert!(m.fire(Input::Key(71), false));
        assert_eq!(m.tabs.player.values[PLAYER_INVINCIBLE], Some(0.));
        // Action bind resolves to the action row (Restore Vitals is an Action row).
        assert_eq!(bind_key(&m.row_view(8).widget), Some(ENTER));
        assert!(m.fire(Input::Pad(Combo::parse("LB+Y").unwrap()), false));

        let mut m = Menu::fake();
        m.page = CASH_PAGE;
        let cash_steps = crate::wallet::CASH_STEPS;
        let start_val = m.tabs.player.values[CASH_AMOUNT].unwrap() as i64;
        let start = cash_steps.iter().position(|&s| s == start_val).unwrap();
        m.load_binds(vec![(row_token(CASH_AMOUNT), "key:H".into())]);
        // Choice bind cycles the Cash Amount step ($5k -> $10k -> $15k -> $20k -> $500 ...).
        for step in 1..=cash_steps.len() {
            let expected_idx = (start + step) % cash_steps.len();
            assert!(m.fire(Input::Key(72), false));
            assert_eq!(
                m.tabs.player.values[CASH_AMOUNT],
                Some(cash_steps[expected_idx] as f64)
            );
        }
        // The new Add Cash action is an Action row bound to Enter.
        assert_eq!(bind_key(&m.row_view_by_id(CASH_ADD).unwrap().widget), Some(ENTER));
    }

    #[test]
    fn firing_edge_guards() {
        let mut m = health(0);
        m.load_binds(vec![
            (row_token(PLAYER_INVINCIBLE), "pad:LB+X;key:G".into()),
            (row_token(PROT_BULLETS), "key:H".into()),
        ]);
        let mut edges = Edges::default();
        // Pad edge fires once; holding does not repeat; unfocused does nothing.
        assert!(!edges.pad(&mut m, pad(BTN_LB | BTN_X), false, false));
        edges.pad(&mut m, pad(0), false, false);
        assert_eq!(m.tabs.player.values[PLAYER_INVINCIBLE], Some(0.));
        assert!(edges.pad(&mut m, pad(BTN_LB | BTN_X), true, false));
        assert_eq!(m.tabs.player.values[PLAYER_INVINCIBLE], Some(1.));
        assert!(!edges.pad(&mut m, pad(BTN_LB | BTN_X), true, false));
        assert_eq!(m.tabs.player.values[PLAYER_INVINCIBLE], Some(1.));
        // The menu-open combo never fires as a bind, even if a stale line uses it.
        assert!(!edges.pad(&mut m, pad(BTN_RB | BTN_DPAD_RIGHT), true, false));
        edges.pad(&mut m, pad(0), true, false);
        let mut colliding = health(0);
        colliding.load_binds(vec![(row_token(PLAYER_INVINCIBLE), "pad:RB+Left".into())]);
        assert!(!colliding.fire(Input::Pad(Combo::parse("RB+Left").unwrap()), false));
        let mut colliding_edges = Edges::default();
        assert!(!colliding_edges.pad(
            &mut colliding,
            pad(BTN_RB | BTN_DPAD_LEFT),
            true,
            false
        ));
        assert_eq!(colliding.tabs.player.values[PLAYER_INVINCIBLE], Some(0.));
        // Keyboard edges only fire on press; holding does not repeat.
        assert!(edges.key(71, true));
        assert!(!edges.key(71, true));
        assert!(!edges.key(71, false));
        assert!(edges.key(71, true));
        assert!(!edges.key(71, true));
        // Capture blocks firing.
        m.press(BIND);
        assert!(!m.fire(Input::Key(71), true));
        m.press(ESC);
        // Search text input blocks open-menu keyboard binds.
        m.page = crate::tabs::SEARCH_BASE;
        m.row = 0;
        assert!(!m.fire(Input::Key(71), true));
        assert!(m.fire(Input::Key(71), false));
    }

    #[test]
    fn slider_and_page_links_refuse_binds() {
        let mut m = Menu::fake();
        m.page = FOOT_PAGE;
        m.row = 0; // Run Speed slider
        assert!(matches!(m.row_view(m.row).widget, Widget::Slider { .. }));
        assert!(m.focused_fav_target().is_some());
        assert!(m.bind_target().is_none());
        m.press(BIND);
        assert!(m.binds.capture.is_none());

        m.page = crate::tabs::player::PLAYER_PAGE;
        m.row = 0; // Health subpage link
        assert!(matches!(m.row_view(m.row).widget, Widget::Link));
        assert!(m.focused_fav_target().is_some());
        assert!(m.bind_target().is_none());
        m.press(BIND);
        assert!(m.binds.capture.is_none());

        // Footer has no SET KEYBIND hint on a link row (or a slider row).
        let layers = crate::ui::scene(&m, "F8");
        assert!(!layers[0].shapes.iter().any(
            |s| matches!(s, crate::ui::Shape::Text(t, ..) if t == "SET KEYBIND")
        ));
        m.page = FOOT_PAGE;
        m.row = 0;
        let layers = crate::ui::scene(&m, "F8");
        assert!(!layers[0].shapes.iter().any(
            |s| matches!(s, crate::ui::Shape::Text(t, ..) if t == "SET KEYBIND")
        ));
    }

    #[test]
    fn keybinds_page_lists_and_removes() {
        // Settings row 5 (Keyboard Shortcuts link) opens the page and Back returns to it.
        let mut nav = Menu::fake();
        nav.row = nav.home_index("Settings");
        nav.press(ENTER);
        assert_eq!(nav.page, SETTINGS_PAGE);
        nav.row = 5;
        assert_eq!(nav.row_view(nav.row).label, "Keyboard Shortcuts");
        nav.press(ENTER);
        assert_eq!(nav.page, BINDS_PAGE);
        nav.press(BACK);
        assert_eq!((nav.page, nav.row), (SETTINGS_PAGE, 5));

        let mut m = Menu::fake();
        m.load_binds(vec![
            (row_token(PLAYER_INVINCIBLE), "pad:LB+X;key:G".into()),
            (
                row_token(PLAYER_RESTORE_VITALS),
                "pad:RB+Up;key:F6".into(),
            ),
            (row_token(CASH_ADD), "key:J".into()),
        ]);
        m.page = BINDS_PAGE;
        m.row = FIXED_ROWS;
        assert_eq!(page_name(BINDS_PAGE), "Keyboard Shortcuts");
        // Old favorite tokens of the page keep resolving after the rename.
        assert_eq!(Fav::decode(&Fav::Page(BINDS_PAGE).encode().unwrap()), Some(Fav::Page(BINDS_PAGE)));
        assert_eq!(m.count(), FIXED_ROWS + 3);
        // Fixed rows list what is configured and are read-only.
        assert_eq!(m.row_view(0).label, "Open Menu (Keyboard)");
        assert!(matches!(&m.row_view(0).widget, Widget::Setting { text, .. } if text == "F2"));
        assert_eq!(m.row_view(1).label, "Open Menu (Controller)");
        assert!(matches!(&m.row_view(1).widget, Widget::Setting { text, .. } if text == "RB + Left"));
        m.row = 0;
        m.press(ENTER);
        // Enter on a fixed row edits the open key (not a keybind capture).
        assert!(m.binds.capture.is_none());
        assert!(m.capturing_key);
        m.capturing_key = false;
        m.row = FIXED_ROWS;
        let paths: Vec<String> = (FIXED_ROWS..FIXED_ROWS + 3).map(|r| m.row_view(r).label).collect();
        assert_eq!(paths[0], "Player / Health / Invincible");
        assert_eq!(paths[1], "Player / Health / Restore Vitals");
        assert_eq!(paths[2], "Player / Cash / Add Cash");
        // Old AddCash keybinds migrate to the new Cash page's Add Cash action.
        assert_eq!(
            crate::tabs::player::decode_page_token("Extras"),
            Some(crate::tabs::player::CASH_PAGE)
        );
        // Enter/A rebinds the listed entry (capture starts).
        m.using_pad = false;
        m.press(ENTER);
        assert!(m.binds.capture.is_some());
        m.press(ESC);
        // Keyboard Delete removes.
        m.row = FIXED_ROWS + 1;
        m.press(DELETE);
        assert_eq!(m.binds.rows.len(), 2);
        assert_eq!(m.count(), FIXED_ROWS + 2);
        // Pad X removes; keyboard K does rebind.
        m.using_pad = true;
        m.row = FIXED_ROWS;
        m.press(BIND);
        assert_eq!(m.binds.rows.len(), 1);
        assert_eq!(m.binds.rows[0].target, Fav::Row(CASH_ADD));
        // Keyboard K on an entry starts a rebind capture.
        m.using_pad = false;
        m.row = FIXED_ROWS;
        m.press(BIND);
        assert!(m.binds.capture.is_some());
        m.press(ESC);
        // Removing the last one shows the empty-state hint.
        m.row = FIXED_ROWS;
        m.press(DELETE);
        assert_eq!(m.binds.rows.len(), 0);
        assert_eq!(m.count(), FIXED_ROWS + 1);
        assert_eq!(
            m.row_view(FIXED_ROWS).label,
            "No keybinds yet. Press X (K) on any row to add one."
        );
        assert!(m.bind_target().is_none());
    }

    #[test]
    fn fixture_page_row_gets_bind_support_without_registration() {
        struct Fixture;
        impl Tab for Fixture {
            fn id(&self) -> &'static str {
                "fixture"
            }
            fn pages(&self) -> &'static [PageDef] {
                const P: &[PageDef] = &[PageDef::new("New page", "NEW PAGE", false)];
                P
            }
            fn entries(&self, _: &Menu, _: usize) -> Vec<Entry> {
                vec![Entry::Row(0)]
            }
            fn count(&self, _: &Menu, _: usize) -> usize {
                1
            }
            fn row_view(&self, _: &Menu, _: usize, _: usize) -> RowView {
                RowView::new("Added, automatically", Widget::Action { verb: "Test" }, true)
            }
        }
        let m = Menu::fake();
        let view = Fixture.row_view(&m, 0, 0);
        assert_eq!(bind_key(&view.widget), Some(ENTER));
        let target = Fav::for_row(&Fixture, &m, 1, 0, 0, &view).unwrap();
        assert!(matches!(target, Fav::Local(..)));
        let slider = RowView::new(
            "Slider",
            Widget::Slider {
                fraction: 0.5,
                text: "1".into(),
                show_handle: true,
            },
            true,
        );
        assert_eq!(bind_key(&slider.widget), None);
        let link = RowView::new("Link", Widget::Link, true);
        assert_eq!(bind_key(&link.widget), None);
    }
}
