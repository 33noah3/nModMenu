//! HUD tab: clean GTA VI-style on-screen overlays (FPS Counter, Speedometer, Hide Game HUD, Hide Minimap).

pub(crate) mod fps;
pub(crate) mod hide;

use crate::core::tab::{
    DecodedFav, FrameShot, HomeEntry, HomeGroup, HomeStyle, PageDef, Parent, RowView, Shot, Tab,
    Widget,
};
use crate::core::ui::Layer;
use crate::keys::{ENTER, LEFT, RIGHT};
use crate::menu::{Fav, Menu};
use crate::speedo::{self, Units};
use std::path::Path;
use windows::Win32::Foundation::HMODULE;

pub const PAGE_COUNT: usize = 1;
pub const LOCAL_PAGE: usize = 0;
pub const HUD_PAGE: usize = crate::tabs::HUD_BASE + LOCAL_PAGE;

pub const ROW_COUNT: usize = 6;
pub const HUD_FPS_COUNTER: usize = crate::tabs::ROW_BASE_HUD;
pub const HUD_FPS_POSITION: usize = HUD_FPS_COUNTER + 1;
pub const HUD_SPEEDOMETER: usize = HUD_FPS_COUNTER + 2;
pub const HUD_SPEED_UNITS: usize = HUD_FPS_COUNTER + 3;
pub const HUD_HIDE_GAME_HUD: usize = HUD_FPS_COUNTER + 4;
pub const HUD_HIDE_MINIMAP: usize = HUD_FPS_COUNTER + 5;

const SECTION: &str = "Hud";
const KEY_FPS_COUNTER: &str = "FpsCounter";
const KEY_FPS_POSITION: &str = "FpsPosition";
const KEY_HIDE_GAME_HUD: &str = "HideGameHud";
const KEY_HIDE_MINIMAP: &str = "HideMinimap";
const KEY_SPEEDOMETER: &str = speedo::KEY_ON;
const KEY_SPEED_UNITS: &str = speedo::KEY_UNITS;

const PAGES: &[PageDef] = &[PageDef::new("HUD", "MODS / HUD", false)];

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Position {
    #[default]
    TopLeft,
    TopRight,
}

impl Position {
    pub const ALL: [Self; 2] = [Self::TopLeft, Self::TopRight];

    pub const fn label(self) -> &'static str {
        match self {
            Self::TopLeft => "Top Left",
            Self::TopRight => "Top Right",
        }
    }

    pub const fn ini_value(self) -> &'static str {
        match self {
            Self::TopLeft => "TopLeft",
            Self::TopRight => "TopRight",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "topright" | "top_right" | "top-right" | "top right" | "1" => Self::TopRight,
            _ => Self::TopLeft,
        }
    }

    pub fn step(self, forward: bool) -> Self {
        let i = Self::ALL.iter().position(|&p| p == self).unwrap_or(0);
        Self::ALL[(i + if forward { 1 } else { Self::ALL.len() - 1 }) % Self::ALL.len()]
    }
}

#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub struct State {
    pub fps_enabled: bool,
    pub position: Position,
    pub hide_game_hud: bool,
    pub hide_minimap: bool,
    pub speedometer: bool,
    pub units: Units,
    pub dirty: bool,
}

pub static TAB: HudTab = HudTab;
pub struct HudTab;

fn set_fps(m: &mut Menu, on: bool) {
    if m.tabs.hud.fps_enabled == on {
        return;
    }
    m.tabs.hud.fps_enabled = on;
    m.tabs.hud.dirty = true;
    fps::set_active(on);
    crate::log(format!(
        "ui: hud fps={} pos={} source={} result=ok",
        if on { "on" } else { "off" },
        m.tabs.hud.position.ini_value(),
        fps::source_name(),
    ));
}

fn toggle_fps(m: &mut Menu, key: u32) {
    let next = match key {
        LEFT => false,
        RIGHT => true,
        ENTER => !m.tabs.hud.fps_enabled,
        _ => return,
    };
    set_fps(m, next);
}

fn step_position(m: &mut Menu, key: u32) {
    if !matches!(key, LEFT | RIGHT | ENTER) {
        return;
    }
    let next = m.tabs.hud.position.step(key != LEFT);
    if next == m.tabs.hud.position {
        return;
    }
    m.tabs.hud.position = next;
    m.tabs.hud.dirty = true;
    crate::log(format!(
        "ui: hud pos={} fps={} result=ok",
        next.ini_value(),
        if m.tabs.hud.fps_enabled { "on" } else { "off" },
    ));
}

fn set_speedometer(m: &mut Menu, on: bool) {
    if m.tabs.hud.speedometer == on {
        return;
    }
    m.tabs.hud.speedometer = on;
    m.tabs.hud.dirty = true;
    speedo::set_enabled(on, m.tabs.hud.units);
}

fn toggle_speedometer(m: &mut Menu, key: u32) {
    let next = match key {
        LEFT => false,
        RIGHT => true,
        ENTER => !m.tabs.hud.speedometer,
        _ => return,
    };
    set_speedometer(m, next);
}

fn step_units(m: &mut Menu, key: u32) {
    if !matches!(key, LEFT | RIGHT | ENTER) {
        return;
    }
    let all = Units::ALL;
    let i = all.iter().position(|&u| u == m.tabs.hud.units).unwrap_or(0);
    let next = all[(i + if key == LEFT { all.len() - 1 } else { 1 }) % all.len()];
    m.tabs.hud.units = next;
    m.tabs.hud.dirty = true;
    crate::log(format!(
        "ui: hud speedo units={} speedometer={} result=ok",
        next.ini(),
        if m.tabs.hud.speedometer { "on" } else { "off" },
    ));
}

/// The speedometer dial in its own small overlay layer (id 902), only while it is
/// switched on and a vehicle reading is shown or fading out.
pub(crate) fn speedo_layer(m: &Menu, w: f32, h: f32) -> Option<Layer> {
    m.tabs.hud.speedometer.then(|| speedo::layer(m.tabs.hud.units, m.menu_scale, w, h))?
}

fn set_hide_game_hud(m: &mut Menu, on: bool) {
    if m.tabs.hud.hide_game_hud == on {
        return;
    }
    m.tabs.hud.hide_game_hud = on;
    m.tabs.hud.dirty = true;
    hide::request_state(m.tabs.hud.hide_game_hud, m.tabs.hud.hide_minimap);
    crate::log(format!(
        "hud: hide_game_hud={} path={} result=queued",
        if on { "on" } else { "off" },
        hide::PATH,
    ));
}

fn toggle_hide_game_hud(m: &mut Menu, key: u32) {
    let next = match key {
        LEFT => false,
        RIGHT => true,
        ENTER => !m.tabs.hud.hide_game_hud,
        _ => return,
    };
    set_hide_game_hud(m, next);
}

fn set_hide_minimap(m: &mut Menu, on: bool) {
    if m.tabs.hud.hide_minimap == on {
        return;
    }
    m.tabs.hud.hide_minimap = on;
    m.tabs.hud.dirty = true;
    hide::request_state(m.tabs.hud.hide_game_hud, m.tabs.hud.hide_minimap);
}

fn toggle_hide_minimap(m: &mut Menu, key: u32) {
    let next = match key {
        LEFT => false,
        RIGHT => true,
        ENTER => !m.tabs.hud.hide_minimap,
        _ => return,
    };
    set_hide_minimap(m, next);
}

fn preview_backdrop(w: u32, h: u32, dark: bool) -> Layer {
    let (wf, hf) = (w as f32, h as f32);
    let mut l = Layer::overlay(0, wf, hf);
    let (top, low) = if dark {
        (0x141a2b, 0x26324d)
    } else {
        (0x7fb4d9, 0xc9dde9)
    };
    l.overlay_fill(0.0, 0.0, wf, hf * 0.55, 0.0, top, 1.0);
    l.overlay_fill(0.0, hf * 0.55, wf, hf * 0.45, 0.0, low, 1.0);
    l
}

impl Tab for HudTab {
    fn id(&self) -> &'static str {
        "hud"
    }

    fn pages(&self) -> &'static [PageDef] {
        PAGES
    }

    fn home(&self) -> Option<HomeEntry> {
        Some(HomeEntry {
            label: "HUD",
            target_page: LOCAL_PAGE,
            style: HomeStyle::Normal,
            favoritable: true,
        })
    }

    fn home_group(&self) -> HomeGroup {
        HomeGroup::Browse
    }

    fn count(&self, _m: &Menu, _page: usize) -> usize {
        ROW_COUNT
    }

    fn row_view(&self, m: &Menu, _page: usize, row: usize) -> RowView {
        match row {
            0 => RowView::new(
                "FPS Counter",
                Widget::Switch {
                    on: m.tabs.hud.fps_enabled,
                },
                true,
            ),
            1 => RowView::new(
                "Position",
                Widget::Choice {
                    text: m.tabs.hud.position.label().to_string(),
                },
                true,
            ),
            2 => RowView::new(
                "Speedometer",
                Widget::Switch {
                    on: m.tabs.hud.speedometer,
                },
                true,
            ),
            3 => RowView::new(
                "Units",
                Widget::Choice {
                    text: m.tabs.hud.units.label().to_string(),
                },
                true,
            ),
            4 => RowView::new(
                "Hide Game HUD",
                Widget::Switch {
                    on: m.tabs.hud.hide_game_hud,
                },
                true,
            ),
            5 => RowView::new(
                "Hide Minimap",
                Widget::Switch {
                    on: m.tabs.hud.hide_minimap,
                },
                true,
            ),
            _ => RowView::new("", Widget::Plain, false),
        }
    }

    fn row_view_by_id(&self, m: &Menu, row_id: usize) -> Option<RowView> {
        let local = row_id.checked_sub(HUD_FPS_COUNTER)?;
        (local < ROW_COUNT).then(|| self.row_view(m, LOCAL_PAGE, local))
    }

    fn index(&self, _m: &Menu, _page: usize, row: usize) -> usize {
        HUD_FPS_COUNTER + row
    }

    fn fav_target(&self, _m: &Menu, _page: usize, row: usize) -> Option<Fav> {
        (row < ROW_COUNT).then_some(Fav::Row(HUD_FPS_COUNTER + row))
    }

    fn owns_row(&self, row_id: usize) -> bool {
        (HUD_FPS_COUNTER..HUD_FPS_COUNTER + ROW_COUNT).contains(&row_id)
    }

    fn value_at(&self, m: &Menu, row_id: usize) -> Option<f64> {
        match row_id {
            HUD_FPS_COUNTER => Some(if m.tabs.hud.fps_enabled { 1.0 } else { 0.0 }),
            HUD_FPS_POSITION => Some(m.tabs.hud.position as usize as f64),
            HUD_SPEEDOMETER => Some(if m.tabs.hud.speedometer { 1.0 } else { 0.0 }),
            HUD_SPEED_UNITS => Some(m.tabs.hud.units as usize as f64),
            HUD_HIDE_GAME_HUD => Some(if m.tabs.hud.hide_game_hud { 1.0 } else { 0.0 }),
            HUD_HIDE_MINIMAP => Some(if m.tabs.hud.hide_minimap { 1.0 } else { 0.0 }),
            _ => None,
        }
    }

    fn row_label(&self, row_id: usize) -> Option<&'static str> {
        match row_id {
            HUD_FPS_COUNTER => Some("FPS Counter"),
            HUD_FPS_POSITION => Some("Position"),
            HUD_SPEEDOMETER => Some("Speedometer"),
            HUD_SPEED_UNITS => Some("Units"),
            HUD_HIDE_GAME_HUD => Some("Hide Game HUD"),
            HUD_HIDE_MINIMAP => Some("Hide Minimap"),
            _ => None,
        }
    }

    fn interact_row(&self, m: &mut Menu, row_id: usize, key: u32) {
        match row_id {
            HUD_FPS_COUNTER => toggle_fps(m, key),
            HUD_FPS_POSITION => step_position(m, key),
            HUD_SPEEDOMETER => toggle_speedometer(m, key),
            HUD_SPEED_UNITS => step_units(m, key),
            HUD_HIDE_GAME_HUD => toggle_hide_game_hud(m, key),
            HUD_HIDE_MINIMAP => toggle_hide_minimap(m, key),
            _ => {}
        }
    }

    fn press(&self, m: &mut Menu, _tab: usize, _page: usize, key: u32) {
        self.interact_row(m, HUD_FPS_COUNTER + m.row, key);
    }

    fn parent(&self, _m: &Menu, _page: usize) -> Parent {
        Parent::Home
    }

    fn encode_page(&self, local: usize) -> Option<&'static str> {
        (local == LOCAL_PAGE).then_some("Hud")
    }

    fn decode_page(&self, token: &str) -> Option<DecodedFav> {
        (token == "Hud").then_some(DecodedFav::Page(LOCAL_PAGE))
    }

    fn encode_row(&self, row_id: usize) -> Option<String> {
        let key = match row_id {
            HUD_FPS_COUNTER => KEY_FPS_COUNTER,
            HUD_FPS_POSITION => KEY_FPS_POSITION,
            HUD_SPEEDOMETER => KEY_SPEEDOMETER,
            HUD_SPEED_UNITS => KEY_SPEED_UNITS,
            HUD_HIDE_GAME_HUD => KEY_HIDE_GAME_HUD,
            HUD_HIDE_MINIMAP => KEY_HIDE_MINIMAP,
            _ => return None,
        };
        Some(format!("row:Hud.{key}"))
    }

    fn decode_row(&self, owner: &str, key: &str) -> Option<usize> {
        if owner != "Hud" {
            return None;
        }
        match key {
            KEY_FPS_COUNTER => Some(HUD_FPS_COUNTER),
            KEY_FPS_POSITION => Some(HUD_FPS_POSITION),
            KEY_SPEEDOMETER => Some(HUD_SPEEDOMETER),
            KEY_SPEED_UNITS => Some(HUD_SPEED_UNITS),
            KEY_HIDE_GAME_HUD => Some(HUD_HIDE_GAME_HUD),
            KEY_HIDE_MINIMAP => Some(HUD_HIDE_MINIMAP),
            _ => None,
        }
    }

    fn favorite_row_ids(&self) -> Vec<usize> {
        vec![
            HUD_FPS_COUNTER,
            HUD_FPS_POSITION,
            HUD_SPEEDOMETER,
            HUD_SPEED_UNITS,
            HUD_HIDE_GAME_HUD,
            HUD_HIDE_MINIMAP,
        ]
    }

    fn changed(&self, before: &Menu, after: &Menu) -> bool {
        before.tabs.hud.fps_enabled != after.tabs.hud.fps_enabled
            || before.tabs.hud.position != after.tabs.hud.position
            || before.tabs.hud.hide_game_hud != after.tabs.hud.hide_game_hud
            || before.tabs.hud.hide_minimap != after.tabs.hud.hide_minimap
            || before.tabs.hud.speedometer != after.tabs.hud.speedometer
            || before.tabs.hud.units != after.tabs.hud.units
    }

    fn dirty(&self, m: &Menu) -> bool {
        m.tabs.hud.dirty
    }

    fn dirty_state(&self, m: &Menu) -> u64 {
        (m.tabs.hud.dirty as u64)
            | ((m.tabs.hud.fps_enabled as u64) << 1)
            | ((m.tabs.hud.position as u64) << 2)
            | ((m.tabs.hud.hide_game_hud as u64) << 3)
            | ((m.tabs.hud.speedometer as u64) << 4)
            | ((m.tabs.hud.units as u64) << 5)
            | ((m.tabs.hud.hide_minimap as u64) << 6)
    }

    fn clear_dirty(&self, m: &mut Menu) {
        m.tabs.hud.dirty = false;
    }

    fn load(&self, m: &mut Menu, path: &Path) {
        let mut enabled = false;
        let mut position = Position::default();
        let mut hide_game_hud = false;
        let mut hide_minimap = false;
        let mut speedometer = false;
        let mut units = Units::default();
        if let Ok(values) = crate::ini::section_values(path, SECTION) {
            for (k, v) in values {
                if k.eq_ignore_ascii_case(KEY_FPS_COUNTER) {
                    enabled = matches!(v.trim(), "1" | "true" | "True" | "on" | "On");
                } else if k.eq_ignore_ascii_case(KEY_FPS_POSITION) {
                    position = Position::parse(&v);
                } else if k.eq_ignore_ascii_case(KEY_HIDE_GAME_HUD) {
                    hide_game_hud = matches!(v.trim(), "1" | "true" | "True" | "on" | "On");
                } else if k.eq_ignore_ascii_case(KEY_HIDE_MINIMAP) {
                    hide_minimap = matches!(v.trim(), "1" | "true" | "True" | "on" | "On");
                } else if k.eq_ignore_ascii_case(KEY_SPEEDOMETER) {
                    speedometer = matches!(v.trim(), "1" | "true" | "True" | "on" | "On");
                } else if k.eq_ignore_ascii_case(KEY_SPEED_UNITS) {
                    units = Units::from_ini(&v);
                }
            }
        }
        m.tabs.hud.fps_enabled = enabled;
        m.tabs.hud.position = position;
        m.tabs.hud.hide_game_hud = hide_game_hud;
        m.tabs.hud.hide_minimap = hide_minimap;
        m.tabs.hud.speedometer = speedometer;
        m.tabs.hud.units = units;
        m.tabs.hud.dirty = false;
        fps::set_active(enabled);
        hide::request_state(hide_game_hud, hide_minimap);
        speedo::set_enabled(speedometer, units);
    }

    fn save(&self, m: &Menu, s: &mut String) {
        if !m.tabs.hud.dirty {
            return;
        }
        crate::ini::patch(
            s,
            SECTION,
            KEY_FPS_COUNTER,
            if m.tabs.hud.fps_enabled { "1" } else { "0" },
        );
        crate::ini::patch(s, SECTION, KEY_FPS_POSITION, m.tabs.hud.position.ini_value());
        crate::ini::patch(
            s,
            SECTION,
            KEY_HIDE_GAME_HUD,
            if m.tabs.hud.hide_game_hud { "1" } else { "0" },
        );
        crate::ini::patch(
            s,
            SECTION,
            KEY_HIDE_MINIMAP,
            if m.tabs.hud.hide_minimap { "1" } else { "0" },
        );
        crate::ini::patch(
            s,
            SECTION,
            KEY_SPEEDOMETER,
            if m.tabs.hud.speedometer { "1" } else { "0" },
        );
        crate::ini::patch(s, SECTION, KEY_SPEED_UNITS, m.tabs.hud.units.ini());
    }

    fn reset_defaults(&self, m: &mut Menu) {
        m.tabs.hud = State::default();
        fps::set_active(false);
        hide::request_state(false, false);
        speedo::set_enabled(false, Units::default());
        crate::log(format!(
            "ui: reset tab=hud keys=FpsCounter,FpsPosition,Speedometer,SpeedUnits,HideGameHud,HideMinimap path={} result=ok",
            hide::PATH
        ));
    }

    fn init_fiber(&self, vh: HMODULE, base: usize, image_size: usize) {
        fps::init_fiber(vh);
        hide::init_fiber(vh, base, image_size);
    }

    fn tick(&self, base: usize) {
        fps::tick();
        hide::tick(base);
        speedo::tick();
    }

    fn overlay_active(&self, m: &Menu) -> bool {
        // The dial layer itself is None on foot, so this only keeps the overlay loop polling.
        m.tabs.hud.fps_enabled || m.tabs.hud.speedometer
    }

    fn needs_fiber(&self, m: &Menu) -> bool {
        if m.tabs.hud.fps_enabled
            || m.tabs.hud.hide_game_hud
            || m.tabs.hud.hide_minimap
            || m.tabs.hud.speedometer
        {
            return true;
        }
        m.binds.rows.iter().any(|b| match b.target {
            Fav::Row(id) => self.owns_row(id),
            _ => false,
        })
    }

    fn overlay_layer(&self, m: &Menu, w: f32, h: f32) -> Option<Layer> {
        fps::build_layer(m, w, h)
    }

    fn shots(&self) -> Vec<Shot> {
        vec![Shot {
            name: "hud",
            setup: |m| {
                m.page = HUD_PAGE;
                m.tabs.hud.fps_enabled = true;
            },
        }]
    }

    fn frame_shots(&self) -> Vec<FrameShot> {
        vec![FrameShot {
            name: "hud-fps-overlay",
            width: 1280,
            height: 720,
            build: |w, h, dark| {
                vec![
                    preview_backdrop(w, h, dark),
                    fps::build_layer_with_value(
                        w as f32,
                        h as f32,
                        crate::menu::MenuScale::Standard,
                        Position::TopLeft,
                        Some(60),
                    ),
                ]
            },
        }]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::menu::MenuScale;

    #[test]
    fn fps_sampler_averages_over_half_second_and_throttles_updates() {
        let mut s = fps::FpsSampler::new();
        // 60 FPS steady: 6 frames every 100 ms (simulating intermittent ViceHook ticks).
        assert_eq!(s.record(0, 1000), None);
        assert_eq!(s.record(100, 1006), None);
        assert_eq!(s.record(200, 1012), None);
        // At 300 ms (>= MIN_SPAN_MS = 250 ms): first reading publishes immediately!
        assert_eq!(s.record(300, 1018), Some(60));
        assert_eq!(s.display_at(300), Some(60));
        // Within PUBLISH_INTERVAL_MS (300 ms): throttled, returns None.
        assert_eq!(s.record(400, 1024), None);
        assert_eq!(s.record(500, 1030), None);
        assert_eq!(s.display_at(500), Some(60));
        // At 600 ms (300 ms after last publish): publishes rolling ~500 ms average.
        assert_eq!(s.record(600, 1036), Some(60));

        // Frame rate drops to 30 FPS (3 frames per 100 ms): rolling 500 ms average converges.
        assert_eq!(s.record(700, 1039), None);
        assert_eq!(s.record(800, 1042), None);
        let mid = s.record(900, 1045).expect("publish at 900 ms");
        assert!(mid < 60 && mid > 30, "expected smoothed transition, got {mid}");
        assert_eq!(s.record(1000, 1048), None);
        assert_eq!(s.record(1100, 1051), None);
        assert_eq!(s.record(1200, 1054), Some(30));
    }

    #[test]
    fn fps_sampler_handles_wraparound_duplicates_and_pause_gaps() {
        let mut s = fps::FpsSampler::new();
        // u32 wraparound at 120 FPS (12 frames per 100 ms).
        let start = u32::MAX - 20;
        assert_eq!(s.record(0, start), None);
        assert_eq!(s.record(50, start), None); // duplicate frame ignored
        assert_eq!(s.record(100, start.wrapping_add(12)), None);
        assert_eq!(s.record(200, start.wrapping_add(24)), None);
        assert_eq!(s.record(300, start.wrapping_add(36)), Some(120));

        // Stale while paused (> STALE_MS = 1500 ms): displays None ("--").
        assert_eq!(s.display_at(1500), Some(120));
        assert_eq!(s.display_at(2000), None);

        // Resume after a 10-second pause: window resets cleanly (no 0 FPS artifact).
        assert_eq!(s.record(10_300, start.wrapping_add(37)), None);
        assert_eq!(s.display_at(10_300), None);
        assert_eq!(s.record(10_400, start.wrapping_add(43)), None);
        assert_eq!(s.record(10_600, start.wrapping_add(55)), Some(60));
    }

    #[test]
    fn hide_minimap_combined_state_never_fights_hide_game_hud() {
        use hide::{
            APPLIED_HIDDEN, APPLIED_SHOWN, APPLIED_UNKNOWN, HUD_HIDDEN_BIT, MINIMAP_HIDDEN_BIT,
            desired_flags, needs_change, pending_calls,
        };

        // Desired bits: HUD hidden only with Hide Game HUD; minimap hidden if either switch is on.
        assert_eq!(desired_flags(false, false), 0);
        assert_eq!(
            desired_flags(true, false),
            HUD_HIDDEN_BIT | MINIMAP_HIDDEN_BIT
        );
        assert_eq!(desired_flags(false, true), MINIMAP_HIDDEN_BIT);
        assert_eq!(
            desired_flags(true, true),
            HUD_HIDDEN_BIT | MINIMAP_HIDDEN_BIT
        );

        // Off before anything was applied never touches the game.
        assert!(!needs_change(false, APPLIED_UNKNOWN));
        assert!(!needs_change(false, APPLIED_SHOWN));
        assert!(needs_change(true, APPLIED_UNKNOWN));
        assert!(needs_change(true, APPLIED_SHOWN));
        assert!(!needs_change(true, APPLIED_HIDDEN));
        assert!(needs_change(false, APPLIED_HIDDEN));

        // Order A: Hide Minimap on first -> only minimap hook; HUD stays untouched.
        let mut hud = APPLIED_UNKNOWN;
        let mut minimap = APPLIED_UNKNOWN;
        assert_eq!(
            pending_calls(desired_flags(false, true), hud, minimap),
            (false, true)
        );
        minimap = APPLIED_HIDDEN;
        // Hide Game HUD on -> HUD disabled(false); minimap already hidden so no second call.
        assert_eq!(
            pending_calls(desired_flags(true, true), hud, minimap),
            (true, false)
        );
        hud = APPLIED_HIDDEN;
        // Hide Minimap off while Hide Game HUD is on -> minimap stays hidden, no call.
        assert_eq!(
            pending_calls(desired_flags(true, false), hud, minimap),
            (false, false)
        );
        // Hide Game HUD off -> both shown(true).
        assert_eq!(
            pending_calls(desired_flags(false, false), hud, minimap),
            (true, true)
        );
        hud = APPLIED_SHOWN;
        minimap = APPLIED_SHOWN;
        assert_eq!(
            pending_calls(desired_flags(false, false), hud, minimap),
            (false, false)
        );

        // Order B: Hide Game HUD on first -> both hooks once; then Hide Minimap toggles do not
        // re-enable the minimap while Hide Game HUD still hides it.
        hud = APPLIED_UNKNOWN;
        minimap = APPLIED_UNKNOWN;
        assert_eq!(
            pending_calls(desired_flags(true, false), hud, minimap),
            (true, true)
        );
        hud = APPLIED_HIDDEN;
        minimap = APPLIED_HIDDEN;
        assert_eq!(
            pending_calls(desired_flags(true, true), hud, minimap),
            (false, false)
        );
        assert_eq!(
            pending_calls(desired_flags(false, true), hud, minimap),
            (true, false)
        );
        hud = APPLIED_SHOWN;
        assert_eq!(
            pending_calls(desired_flags(false, true), hud, minimap),
            (false, false)
        );
        assert_eq!(
            pending_calls(desired_flags(false, false), hud, minimap),
            (false, true)
        );
        assert_eq!(hide::HUD_RVA, 0x0538A130);
        assert_eq!(hide::MINIMAP_RVA, 0x0530D618);
        assert!(hide::PATH.contains("0x0538A130"));
        assert!(hide::PATH.contains("0x0530D618"));
        assert!(hide::MINIMAP_PATH.contains("0x0530D618"));
        assert!(!hide::MINIMAP_PATH.contains("0x010DC990"));
    }

    #[test]
    fn hud_rows_ini_roundtrip_keybinds_and_reset() {
        let mut m = Menu::fake();
        assert!(!TAB.overlay_active(&m));
        assert!(!TAB.needs_fiber(&m));
        assert!(TAB.overlay_layer(&m, 1920.0, 1080.0).is_none());

        // Enter HUD from Home. It sits at the end of Browse, before Settings.
        let home_names: Vec<&str> = (0..m.home_count()).map(|r| m.home_name(r)).collect();
        let hud_home = m.home_index("HUD");
        assert_eq!(hud_home, m.home_count() - 2);
        assert_eq!(home_names.last().copied(), Some("Settings"));
        m.row = hud_home;
        assert!(!m.press(ENTER));
        assert_eq!(m.page, HUD_PAGE);
        assert_eq!(m.count(), 6);
        assert_eq!(m.row_view(0).label, "FPS Counter");
        assert_eq!(m.row_view(1).label, "Position");
        assert_eq!(m.row_view(2).label, "Speedometer");
        assert_eq!(m.row_view(3).label, "Units");
        assert_eq!(m.row_view(4).label, "Hide Game HUD");
        assert_eq!(m.row_view(5).label, "Hide Minimap");

        // Toggle FPS Counter on and switch Position to Top Right.
        m.press(ENTER);
        assert!(m.tabs.hud.fps_enabled);
        assert!(TAB.overlay_active(&m));
        assert!(TAB.needs_fiber(&m));
        m.row = 1;
        m.press(RIGHT);
        assert_eq!(m.tabs.hud.position, Position::TopRight);

        // Toggle Hide Game HUD on; FPS overlay stays drawn.
        m.row = 4;
        m.press(ENTER);
        assert!(m.tabs.hud.hide_game_hud);
        assert!(TAB.overlay_active(&m));
        assert!(TAB.overlay_layer(&m, 1920.0, 1080.0).is_some());
        assert!(TAB.needs_fiber(&m));

        // Toggle Hide Minimap on as a separate switch; both stay on.
        m.row = 5;
        m.press(ENTER);
        assert!(m.tabs.hud.hide_minimap);
        assert!(TAB.needs_fiber(&m));

        // Save and reload via INI.
        let path = std::env::temp_dir().join(format!("modmenu-hud-{}.ini", std::process::id()));
        let _ = std::fs::remove_file(&path);
        assert!(m.save_to(&path));
        let ini = std::fs::read_to_string(&path).unwrap();
        assert!(ini.contains("FpsCounter = 1"), "{ini}");
        assert!(ini.contains("FpsPosition = TopRight"), "{ini}");
        assert!(ini.contains("HideGameHud = 1"), "{ini}");
        assert!(ini.contains("HideMinimap = 1"), "{ini}");
        let mut loaded = Menu::fake();
        TAB.load(&mut loaded, &path);
        assert!(loaded.tabs.hud.fps_enabled);
        assert_eq!(loaded.tabs.hud.position, Position::TopRight);
        assert!(loaded.tabs.hud.hide_game_hud);
        assert!(loaded.tabs.hud.hide_minimap);
        assert!(TAB.needs_fiber(&loaded));
        let _ = std::fs::remove_file(&path);

        // Keybinds on FPS Counter, Hide Game HUD and Hide Minimap round-trip and keep fiber active.
        let mut bound = Menu::fake();
        let fps_tok = Fav::Row(HUD_FPS_COUNTER).encode().unwrap();
        let hide_tok = Fav::Row(HUD_HIDE_GAME_HUD).encode().unwrap();
        let mini_tok = Fav::Row(HUD_HIDE_MINIMAP).encode().unwrap();
        assert_eq!(hide_tok, "row:Hud.HideGameHud");
        assert_eq!(mini_tok, "row:Hud.HideMinimap");
        assert_eq!(Fav::decode(&fps_tok), Some(Fav::Row(HUD_FPS_COUNTER)));
        assert_eq!(Fav::decode(&hide_tok), Some(Fav::Row(HUD_HIDE_GAME_HUD)));
        assert_eq!(Fav::decode(&mini_tok), Some(Fav::Row(HUD_HIDE_MINIMAP)));
        bound.load_binds(vec![
            (fps_tok, "key:G".into()),
            (hide_tok, "key:H".into()),
            (mini_tok, "key:M".into()),
        ]);
        assert!(!TAB.overlay_active(&bound));
        assert!(TAB.needs_fiber(&bound));
        // Bound Hide Game HUD / Hide Minimap toggle through interact_row, like a hotkey fire.
        bound.interact_row(HUD_HIDE_GAME_HUD, ENTER);
        assert!(bound.tabs.hud.hide_game_hud);
        bound.interact_row(HUD_HIDE_GAME_HUD, ENTER);
        assert!(!bound.tabs.hud.hide_game_hud);
        bound.interact_row(HUD_HIDE_MINIMAP, ENTER);
        assert!(bound.tabs.hud.hide_minimap);
        bound.interact_row(HUD_HIDE_MINIMAP, ENTER);
        assert!(!bound.tabs.hud.hide_minimap);

        // Reset restores defaults for both hiding switches.
        TAB.reset_defaults(&mut loaded);
        assert!(!loaded.tabs.hud.fps_enabled);
        assert_eq!(loaded.tabs.hud.position, Position::TopLeft);
        assert!(!loaded.tabs.hud.hide_game_hud);
        assert!(!loaded.tabs.hud.hide_minimap);
        assert!(!TAB.needs_fiber(&loaded));
    }

    #[test]
    fn speedometer_rows_units_choice_ini_roundtrip_and_layer_gate() {
        let mut m = Menu::fake();
        m.page = HUD_PAGE;
        assert!(!m.tabs.hud.speedometer, "default off");
        assert_eq!(m.tabs.hud.units, Units::Kmh, "default km/h");
        assert!(speedo_layer(&m, 1920.0, 1080.0).is_none());

        // Speedometer switch: overlay loop and fiber on, still no dial on foot.
        m.row = 2;
        m.press(ENTER);
        assert!(m.tabs.hud.speedometer);
        assert!(TAB.overlay_active(&m) && TAB.needs_fiber(&m));
        assert!(!m.tabs.hud.fps_enabled);
        assert!(speedo_layer(&m, 1920.0, 1080.0).is_none(), "no vehicle reading in tests");
        assert!(TAB.overlay_layer(&m, 1920.0, 1080.0).is_none(), "FPS layer untouched");

        // Units choice cycles km/h <-> mph both ways and shows the label.
        m.row = 3;
        m.press(RIGHT);
        assert_eq!(m.tabs.hud.units, Units::Mph);
        assert_eq!(m.row_view(3).label, "Units");
        assert!(matches!(m.row_view(3).widget, Widget::Choice { ref text } if text == "mph"));
        m.press(RIGHT);
        assert_eq!(m.tabs.hud.units, Units::Kmh);
        m.press(LEFT);
        assert_eq!(m.tabs.hud.units, Units::Mph);

        // INI round trip.
        let path = std::env::temp_dir().join(format!("modmenu-hud-speedo-{}.ini", std::process::id()));
        let _ = std::fs::remove_file(&path);
        assert!(m.save_to(&path));
        let ini = std::fs::read_to_string(&path).unwrap();
        assert!(ini.contains("Speedometer = 1"), "{ini}");
        assert!(ini.contains("SpeedUnits = mph"), "{ini}");
        let mut loaded = Menu::fake();
        TAB.load(&mut loaded, &path);
        assert!(loaded.tabs.hud.speedometer);
        assert_eq!(loaded.tabs.hud.units, Units::Mph);
        let _ = std::fs::remove_file(&path);

        // Favorite/bind tokens and reset.
        let tok = Fav::Row(HUD_SPEED_UNITS).encode().unwrap();
        assert_eq!(tok, "row:Hud.SpeedUnits");
        assert_eq!(Fav::decode(&tok), Some(Fav::Row(HUD_SPEED_UNITS)));
        TAB.reset_defaults(&mut loaded);
        assert!(!loaded.tabs.hud.speedometer);
        assert_eq!(loaded.tabs.hud.units, Units::Kmh);
        speedo::set_enabled(false, Units::Kmh);
    }

    #[test]
    fn fps_badge_placement_scales_and_clears_open_menu() {
        for scale in MenuScale::ALL {
            let tl = fps::badge_rect(1920.0, 1080.0, scale, Position::TopLeft);
            let tr = fps::badge_rect(1920.0, 1080.0, scale, Position::TopRight);
            // Inset ~21-30 px at 1080p across Small/Standard/Large, always above open menu (oy=90).
            assert!(tl.x >= 20.0 && tl.x <= 32.0, "scale={scale:?} x={}", tl.x);
            assert!(tl.y >= 20.0 && tl.y <= 32.0, "scale={scale:?} y={}", tl.y);
            assert!(
                tl.y + tl.h < 90.0,
                "badge overlaps open menu at scale={scale:?}: bottom={}",
                tl.y + tl.h
            );
            assert!((tr.x + tr.w + tl.x - 1920.0).abs() < 1.5);
            assert_eq!(tr.y, tl.y);
        }

        // Layer equality catches steady FPS for zero-cost idle caching.
        let a = fps::build_layer_with_value(
            1920.0,
            1080.0,
            MenuScale::Standard,
            Position::TopLeft,
            Some(60),
        );
        let b = fps::build_layer_with_value(
            1920.0,
            1080.0,
            MenuScale::Standard,
            Position::TopLeft,
            Some(60),
        );
        let c = fps::build_layer_with_value(
            1920.0,
            1080.0,
            MenuScale::Standard,
            Position::TopLeft,
            Some(59),
        );
        assert_eq!(a.role, crate::core::ui::LayerRole::Overlay);
        assert_eq!(a.id, fps::HUD_FPS_LAYER_ID);
        assert!(a.same_overlay(&b));
        assert!(!a.same_overlay(&c));
    }

    #[test]
    fn embedded_gta_fonts_have_fps_badge_glyphs() {
        use windows::Win32::Graphics::DirectWrite::{DWriteCreateFactory, DWRITE_FACTORY_TYPE_SHARED};
        let dw = unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_MULTITHREADED,
            );
            DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).unwrap()
        };
        let fonts = unsafe { crate::core::ui::Fonts::load(&dw) };
        assert!(fonts.embedded(), "embedded GTAArtDeco fonts must be loaded");
    }
}
