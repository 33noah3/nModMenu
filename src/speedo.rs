//! Speedometer HUD (task 123): our own instrument-style dial, bottom-right.
//!
//! Split in three parts so the HUD tab only has to wire it up:
//! - fiber side: `tick()` reads the player's vehicle speed (m/s) into two atomics;
//! - UI side: `Anim` smooths the value, fades on enter/leave and holds the number;
//! - drawing: `push_shapes()` adds the dial to an overlay `Layer` (absolute client px).
use crate::ui::{Layer, Shape};
use std::f32::consts::PI;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use windows_numerics::Vector2;

// ---------------------------------------------------------------------------
// Colours: matched to the game minimap panel (translucent grey face, no rim, dark ink, pink accent)
// ---------------------------------------------------------------------------

/// Dial face: the minimap panel's tone and opacity, sampled from an in-game 1440p shot
/// (panel ~#6E7174 over a ~#23251E world solves to ~#B4B8BD at ~52 %).
const FACE: u32 = 0xB4B8BD;
const FACE_ALPHA: f32 = 0.52;
/// Main ink: big number, needle, progress arc.
const INK: u32 = 0x111214;
/// Secondary ink: tick labels, ticks, unit label, empty track (dark enough for the translucent face).
const INK2: u32 = 0x2A2D32;
/// The only accent: soft pink, used for the redline zone.
const ACCENT: u32 = 0xE8799B;

// ---------------------------------------------------------------------------
// Settings (INI keys for the HUD tab)
// ---------------------------------------------------------------------------

pub(crate) const KEY_ON: &str = "Speedometer";
pub(crate) const KEY_UNITS: &str = "SpeedUnits";

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Units {
    #[default]
    Kmh,
    Mph,
}

impl Units {
    pub(crate) const ALL: [Units; 2] = [Units::Kmh, Units::Mph];
    pub(crate) fn ini(self) -> &'static str {
        match self {
            Units::Kmh => "kmh",
            Units::Mph => "mph",
        }
    }
    pub(crate) fn from_ini(s: &str) -> Self {
        if s.trim().eq_ignore_ascii_case("mph") { Units::Mph } else { Units::Kmh }
    }
    /// Menu label and the unit printed under the number.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Units::Kmh => "km/h",
            Units::Mph => "mph",
        }
    }
    pub(crate) fn from_mps(self, mps: f32) -> f32 {
        mps * match self {
            Units::Kmh => 3.6,
            Units::Mph => 2.236_936,
        }
    }
    /// Dial range: full scale, minor tick step, major tick step, number step.
    fn scale(self) -> (f32, f32, f32, f32) {
        match self {
            Units::Kmh => (280., 10., 20., 40.),
            Units::Mph => (180., 5., 10., 20.),
        }
    }
}

// ---------------------------------------------------------------------------
// Fiber side
// ---------------------------------------------------------------------------

static ENABLED: AtomicBool = AtomicBool::new(false);
static IN_VEHICLE: AtomicBool = AtomicBool::new(false);
static SPEED_MPS: AtomicU32 = AtomicU32::new(0);
static SEEN_VEHICLE: AtomicBool = AtomicBool::new(false);

/// Called by the HUD tab when the switch or the units change (also on INI load).
pub(crate) fn set_enabled(on: bool, units: Units) {
    if ENABLED.swap(on, Ordering::AcqRel) != on {
        crate::log(format!(
            "speedo: {} units={} source=GET_ENTITY_SPEED(GET_VEHICLE_PED_IS_USING(PLAYER_PED_ID))",
            if on { "on" } else { "off" },
            units.ini()
        ));
        if !on {
            IN_VEHICLE.store(false, Ordering::Release);
        }
    }
}
pub(crate) fn enabled() -> bool {
    ENABLED.load(Ordering::Acquire)
}

/// Script fiber only. One cached value, no per-frame logging.
pub(crate) fn tick() {
    if !enabled() {
        return;
    }
    use crate::tabs::sandbox::natives as n;
    let reading = n::player_ped()
        .ok()
        .filter(|&ped| n::is_in_any_vehicle(ped))
        .and_then(n::current_vehicle)
        .map(n::speed);
    IN_VEHICLE.store(reading.is_some(), Ordering::Release);
    if let Some(mps) = reading {
        SPEED_MPS.store(mps.max(0.).to_bits(), Ordering::Release);
        if !SEEN_VEHICLE.swap(true, Ordering::AcqRel) {
            crate::log(format!("speedo: first vehicle seen speed_mps={mps:.2}"));
        }
    }
}

/// Latest fiber reading: `Some(m/s)` while the player is in a vehicle.
pub(crate) fn reading() -> Option<f32> {
    IN_VEHICLE
        .load(Ordering::Acquire)
        .then(|| f32::from_bits(SPEED_MPS.load(Ordering::Acquire)))
}

// ---------------------------------------------------------------------------
// Motion (pure, time based)
// ---------------------------------------------------------------------------

/// Needle settle time in seconds (critically damped, no overshoot).
const SMOOTH_TIME: f32 = 0.16;
/// Fade in/out duration in seconds.
const FADE_TIME: f32 = 0.2;

/// Critically damped spring step (Game Programming Gems 4, 1.10); frame-rate independent.
fn smooth_damp(x: f32, v: f32, target: f32, dt: f32) -> (f32, f32) {
    let omega = 2. / SMOOTH_TIME;
    let k = omega * dt;
    let e = 1. / (1. + k + 0.48 * k * k + 0.235 * k * k * k);
    let change = x - target;
    let temp = (v + omega * change) * dt;
    let v2 = (v - omega * temp) * e;
    let mut x2 = target + (change + temp) * e;
    // Never cross the target: the approximation could overshoot on very long frames.
    if (target - x) * (x2 - target) > 0. {
        x2 = target;
    }
    (x2, v2)
}

/// Integer shown under hysteresis: it only moves once the value is 0.6 past it.
fn hold(shown: i32, v: f32) -> i32 {
    if (v - shown as f32).abs() >= 0.6 || v < 0.5 { v.round().max(0.) as i32 } else { shown }
}

fn fade_step(alpha: f32, visible: bool, dt: f32) -> f32 {
    let step = dt / FADE_TIME;
    if visible { (alpha + step).min(1.) } else { (alpha - step).max(0.) }
}

/// UI-thread animation state.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Anim {
    value: f32,
    vel: f32,
    shown: i32,
    alpha: f32,
    units: Units,
}

impl Anim {
    /// Advances by `dt` seconds. `mps` is None on foot (fades out, keeps the last value).
    pub(crate) fn update(&mut self, mps: Option<f32>, units: Units, dt: f32) {
        let dt = dt.clamp(0., 0.25);
        if units != self.units {
            // Unit switch: jump straight to the new scale instead of sweeping across it.
            self.units = units;
            self.value = mps.map_or(0., |s| units.from_mps(s));
            self.vel = 0.;
            self.shown = self.value.round() as i32;
        }
        if let Some(s) = mps {
            let target = units.from_mps(s);
            if self.alpha == 0. {
                // Entering a vehicle: start from the real speed, no sweep from the old value.
                self.value = target;
                self.vel = 0.;
            }
            (self.value, self.vel) = smooth_damp(self.value, self.vel, target, dt);
            self.shown = hold(self.shown, self.value);
        }
        self.alpha = fade_step(self.alpha, mps.is_some(), dt);
    }
    /// Smoothstep of the linear fade.
    pub(crate) fn opacity(&self) -> f32 {
        self.alpha * self.alpha * (3. - 2. * self.alpha)
    }
    pub(crate) fn visible(&self) -> bool {
        self.alpha > 0.
    }
}

// ---------------------------------------------------------------------------
// Geometry (pure)
// ---------------------------------------------------------------------------

/// Dial sweep in radians, measured clockwise from 12 o'clock: 240 degrees, open at the bottom.
const START: f32 = -2. * PI / 3.;
const SWEEP: f32 = 4. * PI / 3.;
/// Last part of the scale drawn with the accent.
const REDLINE: f32 = 0.86;

/// Angle for a value on the dial (clamped to the scale).
fn angle(value: f32, full: f32) -> f32 {
    START + SWEEP * (value / full).clamp(0., 1.)
}
/// Point at `r` and clock angle `a` around (cx, cy); screen y grows downwards.
fn polar(cx: f32, cy: f32, r: f32, a: f32) -> Vector2 {
    Vector2 { X: cx + r * a.sin(), Y: cy - r * a.cos() }
}
/// Polyline of an arc, about one point per 4 degrees.
fn arc(cx: f32, cy: f32, r: f32, a0: f32, a1: f32) -> Vec<Vector2> {
    let n = (((a1 - a0).abs() / (PI / 45.)).ceil() as usize).max(1);
    (0..=n).map(|i| polar(cx, cy, r, a0 + (a1 - a0) * i as f32 / n as f32)).collect()
}

/// Design size at 1080p (scale 1): dial radius and margin to the screen corner.
const R: f32 = 92.;
const BACK_R: f32 = R + 22.;
const MARGIN: f32 = 44.;

/// Dial size factor: diameter 2 * BACK_R * DIAL ~ 194 px at 1080p (a bit above the minimap panel height).
const DIAL: f32 = 0.85;
/// HUD scale for a client size: 1080p = DIAL, follows the menu-size setting.
pub(crate) fn hud_scale(w: f32, h: f32, menu_scale: crate::menu::MenuScale) -> f32 {
    (h / 1080.).min(w / 1920.).max(0.3) * DIAL * menu_scale.factor() / crate::menu::STANDARD_FACTOR
}
/// Dial centre: bottom-right corner, clear of the minimap (bottom-left).
pub(crate) fn centre(w: f32, h: f32, s: f32) -> (f32, f32) {
    let off = (MARGIN + BACK_R) * s;
    (w - off, h - off)
}

/// Width of the box the big number is centred in (at scale 1); wider than "888" at 56 px.
const NUMBER_BOX: f32 = 150.;

/// Adds the dial to an overlay layer in absolute client pixels.
pub(crate) fn push_shapes(layer: &mut Layer, anim: &Anim, w: f32, h: f32, s: f32) {
    if !anim.visible() {
        return;
    }
    let o = anim.opacity();
    let (cx, cy) = centre(w, h, s);
    // Shapes are layer-local: a small dial layer sits at (layer.x, layer.y).
    let (cx, cy) = (cx - layer.x, cy - layer.y);
    let (full, minor, major, number) = anim.units.scale();
    let red = full * REDLINE;
    let sh = &mut layer.shapes;
    // Face: translucent grey like the minimap panel, no rim (the minimap has none).
    sh.push(Shape::Ellipse(cx, cy, BACK_R * s, BACK_R * s, FACE, FACE_ALPHA * o, 0.));
    // Track, then the accent zone at the top of the scale.
    let r = R * s;
    let (a0, ar, a1) = (angle(0., full), angle(red, full), angle(full, full));
    sh.push(Shape::Path(arc(cx, cy, r, a0, ar), false, INK2, 0.35 * o, 3. * s));
    sh.push(Shape::Path(arc(cx, cy, r, ar, a1), false, ACCENT, 0.55 * o, 3. * s));
    // Progress: dark ink, accent only past the redline.
    let v = anim.value.max(0.);
    let av = angle(v, full);
    if v > 0.2 {
        sh.push(Shape::Path(arc(cx, cy, r, a0, av.min(ar)), false, INK, 0.9 * o, 3. * s));
        if av > ar {
            sh.push(Shape::Path(arc(cx, cy, r, ar, av), false, ACCENT, 0.95 * o, 3. * s));
        }
    }
    // Ticks inside the track; numbers on the number step.
    let steps = (full / minor).round() as i32;
    for i in 0..=steps {
        let tv = i as f32 * minor;
        let a = angle(tv, full);
        let is_major = (tv / major).fract().abs() < 1e-3;
        let (len, alpha, width) = if is_major { (10., 0.78, 1.6) } else { (5., 0.34, 1.2) };
        let c = if tv > red + 1e-3 { ACCENT } else { INK2 };
        sh.push(Shape::Path(
            vec![polar(cx, cy, r - 7. * s, a), polar(cx, cy, r - (7. + len) * s, a)],
            false,
            c,
            alpha * o,
            width * s,
        ));
        if (tv / number).fract().abs() < 1e-3 {
            let p = polar(cx, cy, r - 29. * s, a);
            sh.push(Shape::Centered(
                format!("{}", tv as i32),
                p.X,
                p.Y,
                13. * s,
                40. * s,
                INK2,
                0.95 * o,
            ));
        }
    }
    // Needle: a short pointer across the track at the current value.
    let nc = if av > ar { ACCENT } else { INK };
    sh.push(Shape::Path(
        vec![polar(cx, cy, r - 6. * s, av), polar(cx, cy, r + 8. * s, av)],
        false,
        nc,
        o,
        3.2 * s,
    ));
    // Big tabular number centred on the dial by DirectWrite, unit underneath on the same centre.
    let text = anim.shown.max(0).to_string();
    // Three digits get a smaller size so they keep clear of the 40 / 240 labels.
    let size = if text.len() > 2 { 48. } else { 56. } * s;
    sh.push(Shape::CenteredNumber(text, cx, cy + 2. * s, size, NUMBER_BOX * s, INK, o));
    sh.push(Shape::Centered(
        anim.units.label().to_owned(),
        cx,
        cy + 58. * s,
        14. * s,
        80. * s,
        INK2,
        o,
    ));
}

/// Overlay layer id of the dial (the FPS badge is 901).
pub(crate) const LAYER_ID: usize = 902;

/// UI thread, once per overlay paint: advances the animation from the fiber reading and
/// returns the dial in its own small layer, or None once it has faded out.
pub(crate) fn layer(units: Units, menu_scale: crate::menu::MenuScale, w: f32, h: f32) -> Option<Layer> {
    static UI: std::sync::Mutex<(Anim, Option<std::time::Instant>)> =
        std::sync::Mutex::new((Anim { value: 0., vel: 0., shown: 0, alpha: 0., units: Units::Kmh }, None));
    let mps = if enabled() { reading() } else { None };
    let mut ui = UI.lock().unwrap();
    let now = std::time::Instant::now();
    let dt = ui.1.map_or(0., |t| now.duration_since(t).as_secs_f32());
    ui.1 = Some(now);
    ui.0.update(mps, units, dt);
    ui.0.visible().then(|| dial_layer(&ui.0, w, h, hud_scale(w, h, menu_scale)))
}

/// The dial in a layer just big enough for the backing disc (plus a 2 px edge).
fn dial_layer(anim: &Anim, w: f32, h: f32, s: f32) -> Layer {
    let (cx, cy) = centre(w, h, s);
    let half = BACK_R * s + 2.;
    let mut l = Layer::overlay_at(LAYER_ID, (cx - half).floor(), (cy - half).floor(), (2. * half).ceil() + 1., (2. * half).ceil() + 1.);
    push_shapes(&mut l, anim, w, h, s);
    l
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Face circle (centre x, centre y, radius) in layer-local pixels: the first shape is the face.
    fn face_circle(l: &Layer) -> Option<(f32, f32, f32)> {
        match l.shapes.first() {
            Some(Shape::Ellipse(x, y, r, ..)) => Some((*x, *y, *r)),
            _ => None,
        }
    }

    #[test]
    fn units_convert_and_parse() {
        assert!((Units::Kmh.from_mps(10.) - 36.).abs() < 1e-4);
        assert!((Units::Mph.from_mps(10.) - 22.369_36).abs() < 1e-4);
        assert!((Units::Mph.from_mps(44.704) - 100.).abs() < 1e-2);
        for u in Units::ALL {
            assert_eq!(Units::from_ini(u.ini()), u);
        }
        assert_eq!(Units::from_ini(" MPH "), Units::Mph);
        assert_eq!(Units::from_ini("garbage"), Units::Kmh);
    }

    #[test]
    fn angle_maps_scale_to_240_degrees() {
        assert!((angle(0., 280.) - START).abs() < 1e-6);
        assert!((angle(280., 280.) - (START + SWEEP)).abs() < 1e-6);
        assert!(angle(140., 280.).abs() < 1e-6, "mid scale points straight up");
        assert_eq!(angle(-5., 280.), angle(0., 280.));
        assert_eq!(angle(900., 280.), angle(280., 280.));
        let up = polar(0., 0., 10., 0.);
        assert!(up.X.abs() < 1e-5 && (up.Y + 10.).abs() < 1e-5);
        let start = polar(0., 0., 10., START);
        assert!(start.X < 0. && start.Y > 0., "0 sits lower left");
        let pts = arc(0., 0., 10., START, START + SWEEP);
        assert!(pts.len() >= 61 && pts[0] == start);
    }

    #[test]
    fn smoothing_is_critically_damped_and_frame_rate_independent() {
        let run = |fps: f32| {
            let (mut x, mut v) = (0., 0.);
            let mut peak: f32 = 0.;
            for _ in 0..(fps * 0.2).round() as usize {
                (x, v) = smooth_damp(x, v, 100., 1. / fps);
                peak = peak.max(x);
            }
            assert!(peak <= 100., "no overshoot at {fps} fps");
            x
        };
        let (a, b) = (run(30.), run(120.));
        assert!(a > 60. && b > 60., "mostly settled after 200 ms: {a} {b}");
        assert!((a - b).abs() < 1.5, "30 vs 120 fps differ by {}", (a - b).abs());
    }

    #[test]
    fn number_holds_against_jitter() {
        let mut shown = 87;
        for v in [87.4, 86.5, 87.55, 86.45] {
            shown = hold(shown, v);
            assert_eq!(shown, 87, "jitter at {v}");
        }
        assert_eq!(hold(87, 87.7), 88);
        assert_eq!(hold(87, 86.3), 86);
        assert_eq!(hold(1, 0.3), 0, "standing still reads 0");
    }

    #[test]
    fn fade_takes_about_200_ms_both_ways() {
        let mut a = Anim::default();
        for _ in 0..6 {
            a.update(Some(20.), Units::Kmh, 1. / 30.);
        }
        assert!(a.alpha > 0.99 && a.alpha <= 1.);
        assert!((a.value - 72.).abs() < 0.01, "enters at the real speed, no sweep");
        for _ in 0..3 {
            a.update(None, Units::Kmh, 1. / 30.);
        }
        assert!(a.alpha > 0.4 && a.alpha < 0.6);
        for _ in 0..3 {
            a.update(None, Units::Kmh, 1. / 30.);
        }
        assert!(!a.visible());
        assert_eq!(a.opacity(), 0.);
    }

    #[test]
    fn unit_switch_rescales_without_sweep() {
        let mut a = Anim::default();
        a.update(Some(44.704), Units::Kmh, 0.1);
        a.update(Some(44.704), Units::Mph, 0.1);
        assert_eq!(a.shown, 100);
    }

    #[test]
    fn dial_is_about_minimap_height() {
        // ~258 px across at 1440p, standard menu size.
        let d = 2. * BACK_R * hud_scale(2560., 1440., crate::menu::MenuScale::Standard);
        assert!((245. ..=270.).contains(&d), "diameter {d}");
    }

    #[test]
    fn dial_sits_bottom_right_inside_the_frame() {
        for (w, h) in [(1920., 1080.), (2560., 1440.), (3840., 2160.), (1280., 720.)] {
            let s = hud_scale(w, h, crate::menu::MenuScale::Standard);
            let (cx, cy) = centre(w, h, s);
            assert!(cx + BACK_R * s < w && cy + BACK_R * s < h);
            assert!(cx > w * 0.75 && cy > h * 0.65, "{w}x{h}");
        }
        let mut layer = Layer::overlay(0, 1920., 1080.);
        push_shapes(&mut layer, &Anim::default(), 1920., 1080., 1.);
        assert!(layer.shapes.is_empty(), "hidden draws nothing");
    }

    #[test]
    fn dial_layer_is_small_and_local() {
        let mut a = Anim::default();
        a.update(Some(25.), Units::Kmh, 0.1);
        let l = dial_layer(&a, 1920., 1080., 1.);
        assert_eq!(l.id, LAYER_ID);
        assert!(l.w < 240. && l.h < 240., "small surface: {}x{}", l.w, l.h);
        assert!(l.x + l.w <= 1920. && l.y + l.h <= 1080.);
        let (cx, cy) = centre(1920., 1080., 1.);
        assert!(l.shapes.iter().any(|s| matches!(s, Shape::Ellipse(x, y, ..)
            if (x - (cx - l.x)).abs() < 0.01 && (y - (cy - l.y)).abs() < 0.01)));
        assert!(l.shapes.iter().any(|s| matches!(s, Shape::CenteredNumber(t, ..) if t == "90")));
        let (fx, fy, fr) = face_circle(&l).expect("face first");
        assert!((fx - (cx - l.x)).abs() < 0.01 && (fy - (cy - l.y)).abs() < 0.01);
        assert!(fr > 0. && fx - fr >= 0. && fx + fr <= l.w && fy + fr <= l.h, "face inside the window");
    }

    #[test]
    fn number_and_unit_are_centred_on_the_dial() {
        for scale in crate::menu::MenuScale::ALL {
            for kmh in [0., 42., 188.] {
                let mut a = Anim::default();
                a.update(Some(kmh / 3.6), Units::Kmh, 0.1);
                let s = hud_scale(1920., 1080., scale);
                let l = dial_layer(&a, 1920., 1080., s);
                let (cx, _) = centre(1920., 1080., s);
                let cx = cx - l.x;
                let text = (kmh as i32).to_string();
                let (x, box_w) = l.shapes.iter().find_map(|sh| match sh {
                    Shape::CenteredNumber(t, x, _, _, w, ..) if *t == text => Some((*x, *w)),
                    _ => None,
                }).unwrap_or_else(|| panic!("number {text} drawn"));
                // The box [x - w/2, x + w/2] is symmetric around the dial centre.
                assert!((x - cx).abs() < 0.01, "{text} @ {s}: {x} vs {cx}");
                assert!(box_w > 0. && x - box_w / 2. >= 0. && x + box_w / 2. <= l.w, "box inside layer");
                assert!(l.shapes.iter().any(|sh| matches!(sh, Shape::Centered(t, x, ..)
                    if t == "km/h" && (x - cx).abs() < 0.01)), "unit on the same centre");
            }
        }
    }

    /// Renders preview PNGs into `preview/` or $SPEEDO_PREVIEW_DIR (run with `--ignored`).
    #[test]
    #[ignore]
    fn render_previews() {
        unsafe { preview::render().unwrap() }
    }
}

#[cfg(test)]
mod preview {
    use super::*;
    use windows::{
        Win32::{
            Foundation::*,
            Graphics::{Direct2D::{Common::*, *}, DirectWrite::*, Dxgi::Common::*, Imaging::*},
            System::Com::*,
        },
        core::*,
    };

    fn anim(units: Units, kmh: f32) -> Anim {
        let mut a = Anim { units, ..Default::default() };
        a.update(Some(kmh / 3.6), units, 0.2);
        for _ in 0..60 {
            a.update(Some(kmh / 3.6), units, 1. / 60.);
        }
        a
    }

    pub(super) unsafe fn render() -> Result<()> {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let dir = std::env::var_os("SPEEDO_PREVIEW_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("preview"));
        std::fs::create_dir_all(&dir).map_err(|_| Error::from(E_FAIL))?;
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let d2: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let fonts = crate::ui::Fonts::shared(&dw);
        assert!(fonts.embedded(), "embedded GTAArtDeco fonts");
        let cases = [
            ("speedo-0-kmh", Units::Kmh, 0.),
            ("speedo-87-kmh", Units::Kmh, 87.),
            ("speedo-190-kmh", Units::Kmh, 190.),
            ("speedo-262-kmh", Units::Kmh, 262.),
            ("speedo-62-mph", Units::Mph, 62. * 1.609_344),
        ];
        let (w, h) = (2560u32, 1440u32);
        let s = hud_scale(w as f32, h as f32, crate::menu::MenuScale::Standard);
        for (name, units, kmh) in cases {
            // "clear" is transparent, for compositing over an in-game screenshot.
            for (bg, c) in [("grey", 0.42), ("bright", 0.86), ("clear", -1.)] {
                let mut layer = Layer::overlay(0, w as f32, h as f32);
                push_shapes(&mut layer, &anim(units, kmh), w as f32, h as f32, s);
                save(&wic, &d2, &dw, &fonts, &layer, w, h, c, &dir.join(format!("{name}-{bg}.png")))?;
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn save(
        wic: &IWICImagingFactory,
        d2: &ID2D1Factory,
        dw: &IDWriteFactory,
        fonts: &crate::ui::Fonts,
        layer: &Layer,
        w: u32,
        h: u32,
        bg: f32,
        path: &std::path::Path,
    ) -> Result<()> {
        let bmp = wic.CreateBitmap(w, h, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
        let rt = d2.CreateWicBitmapRenderTarget(
            &bmp,
            &D2D1_RENDER_TARGET_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.,
                dpiY: 96.,
                ..Default::default()
            },
        )?;
        rt.BeginDraw();
        if bg < 0. {
            rt.Clear(Some(&D2D1_COLOR_F::default()));
        } else {
            rt.Clear(Some(&D2D1_COLOR_F { r: bg, g: bg, b: bg * 1.02, a: 1. }));
        }
        layer.draw(&rt, dw, fonts)?;
        rt.EndDraw(None, None)?;
        let stream = wic.CreateStream()?;
        stream.InitializeFromFilename(&HSTRING::from(path.as_os_str()), GENERIC_WRITE.0)?;
        let enc = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        enc.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let (mut frame, mut props) = (None, None);
        enc.CreateNewFrame(&mut frame, &mut props)?;
        let f = frame.ok_or(Error::from(E_FAIL))?;
        f.Initialize(props.as_ref())?;
        f.SetSize(w, h)?;
        let mut format = GUID_WICPixelFormat32bppBGRA;
        f.SetPixelFormat(&mut format)?;
        f.WriteSource(&bmp, std::ptr::null())?;
        f.Commit()?;
        enc.Commit()
    }
}
