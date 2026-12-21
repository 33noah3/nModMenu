//! World ESP overlay (task 84b): our own clean style, exact body-fit boxes,
//! health/armour bars, distance fade, optional labels and colour modes.
//!
//! Static facts for build 1.0.2.1 are recorded in `research/ESP.md`.
use super::clear::{self, EntityId, Kind};
use crate::core::ui::Layer;
use crate::log;
use std::sync::{
    Mutex, OnceLock,
    atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
};
use std::time::{Duration, Instant};

// --- Settings ----------------------------------------------------------------

pub(crate) const KEYS: [&str; 6] = [
    "EspEnabled",
    "EspShow",
    "EspRange",
    "EspHealthBar",
    "EspLabels",
    "EspColour",
];
pub(crate) const SHOWS: [&str; 3] = ["People", "Vehicles", "People & Vehicles"];
pub(crate) const RANGES: [(&str, f32); 5] = [
    ("25 m", 25.),
    ("50 m", 50.),
    ("100 m", 100.),
    ("150 m", 150.),
    ("250 m", 250.),
];
// "Name" appended last so saved EspLabels indices keep their meaning.
pub(crate) const LABELS: [&str; 4] = ["Off", "Distance", "Name & Distance", "Name"];
pub(crate) const COLOURS: [&str; 3] = ["Menu", "White", "By Relationship"];
/// `[EspEnabled, EspShow, EspRange, EspHealthBar, EspLabels, EspColour]`.
pub(crate) const DEFAULTS: [usize; 6] = [0, 2, 2, 1, 2, 0];

const LIMITS: [usize; 6] = [
    2,
    SHOWS.len(),
    RANGES.len(),
    2,
    LABELS.len(),
    COLOURS.len(),
];

pub(crate) fn parse_ini(key: &str, value: &str) -> Option<(usize, usize)> {
    let slot = KEYS.iter().position(|k| k.eq_ignore_ascii_case(key.trim()))?;
    let raw = value.trim().parse::<usize>().ok()?;
    Some((slot, raw.min(LIMITS[slot] - 1)))
}

pub(crate) fn choice_count(slot: usize) -> usize {
    LIMITS.get(slot).copied().unwrap_or(0)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct EspSettings {
    pub enabled: usize,
    pub show: usize,
    pub range: usize,
    pub health_bar: usize,
    pub labels: usize,
    pub colour: usize,
}

impl Default for EspSettings {
    fn default() -> Self {
        Self::from_slice(&DEFAULTS)
    }
}

impl EspSettings {
    pub(crate) fn from_slice(v: &[usize; 6]) -> Self {
        Self {
            enabled: v[0] % LIMITS[0],
            show: v[1] % LIMITS[1],
            range: v[2] % LIMITS[2],
            health_bar: v[3] % LIMITS[3],
            labels: v[4] % LIMITS[4],
            colour: v[5] % LIMITS[5],
        }
    }
    pub(crate) fn active(&self) -> bool {
        self.enabled % LIMITS[0] != 0
    }
    pub(crate) fn mode_mask(&self) -> u8 {
        match self.show % SHOWS.len() {
            0 => 1,
            1 => 2,
            _ => 3,
        }
    }
    pub(crate) fn range_m(&self) -> f32 {
        RANGES[self.range % RANGES.len()].1
    }
    pub(crate) fn health_bar_on(&self) -> bool {
        self.health_bar % LIMITS[3] != 0
    }
    pub(crate) fn show_label(&self) -> &'static str {
        SHOWS[self.show % SHOWS.len()]
    }
    pub(crate) fn range_label(&self) -> &'static str {
        RANGES[self.range % RANGES.len()].0
    }
    pub(crate) fn labels_label(&self) -> &'static str {
        LABELS[self.labels % LABELS.len()]
    }
    pub(crate) fn colour_label(&self) -> &'static str {
        COLOURS[self.colour % COLOURS.len()]
    }
    fn pack(&self) -> u64 {
        (self.enabled as u64)
            | ((self.show as u64) << 8)
            | ((self.range as u64) << 16)
            | ((self.health_bar as u64) << 24)
            | ((self.labels as u64) << 32)
            | ((self.colour as u64) << 40)
    }
    pub(crate) fn describe(&self) -> String {
        format!(
            "EspEnabled={} EspShow={} EspRange={} EspHealthBar={} EspLabels={} EspColour={} show={} range={} health_bar={} labels={} colour={}",
            self.enabled,
            self.show,
            self.range,
            self.health_bar,
            self.labels,
            self.colour,
            self.show_label(),
            self.range_label(),
            if self.health_bar_on() { "On" } else { "Off" },
            self.labels_label(),
            self.colour_label(),
        )
    }
}

// --- Camera / projection -----------------------------------------------------

/// `ms_CachedFrame` (camFrame copy updated by `camInterface::UpdateCachedFrame`).
pub(crate) const CAMERA_RVA: usize = 0x0a02_cf40;
/// Render width / height globals read by the game aspect helper at `0x3c2dd60`.
pub(crate) const RENDER_SIZE_RVA: usize = 0x092d_7924;
pub(crate) const CAMERA_READ_LEN: usize = 0x54;
const SECTOR_SIZE: f32 = 32.0;
const NEAR_DEPTH: f32 = 0.1;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Camera {
    pub right: [f32; 3],
    pub fwd: [f32; 3],
    pub up: [f32; 3],
    pub pos: [f32; 3],
    pub fov_deg: f32,
    pub render_w: u32,
    pub render_h: u32,
}

fn le_f32(b: &[u8], at: usize) -> f32 {
    f32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

/// GTA VI `camFrame + 0x30`: x, y local floats, z float, and a packed
/// `(sector_x, sector_y)` i16 pair scaled by 32 m sectors.
pub(crate) fn unpack_pos(row: [f32; 4]) -> [f32; 3] {
    let bits = row[3].to_bits();
    let sec_x = (bits & 0xFFFF) as i16;
    let sec_y = (bits >> 16) as i16;
    [
        row[0] + sec_x as f32 * SECTOR_SIZE,
        row[1] + sec_y as f32 * SECTOR_SIZE,
        row[2],
    ]
}

pub(crate) fn parse_camera(
    bytes: &[u8; CAMERA_READ_LEN],
    render_w: u32,
    render_h: u32,
) -> Option<Camera> {
    let fov_deg = le_f32(bytes, 0x50);
    if !(1.0..170.0).contains(&fov_deg) {
        return None;
    }
    let vec3 = |off: usize| [le_f32(bytes, off), le_f32(bytes, off + 4), le_f32(bytes, off + 8)];
    let right = vec3(0x00);
    let fwd = vec3(0x10);
    let up = vec3(0x20);
    let pos = unpack_pos([
        le_f32(bytes, 0x30),
        le_f32(bytes, 0x34),
        le_f32(bytes, 0x38),
        le_f32(bytes, 0x3c),
    ]);
    let unit_like = |v: [f32; 3]| {
        v.iter().all(|x| x.is_finite()) && {
            let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            (0.5..=1.5).contains(&n)
        }
    };
    (unit_like(right)
        && unit_like(fwd)
        && unit_like(up)
        && pos.iter().all(|x| x.is_finite() && x.abs() < 1.0e6))
    .then_some(Camera {
        right,
        fwd,
        up,
        pos,
        fov_deg,
        render_w,
        render_h,
    })
}

pub(crate) fn read_camera(base: usize) -> Option<Camera> {
    if base < 0x10000 {
        return None;
    }
    let b: [u8; CAMERA_READ_LEN] = clear::read(base.checked_add(CAMERA_RVA)?)?;
    let (render_w, render_h) = clear::read::<8>(base.checked_add(RENDER_SIZE_RVA)?)
        .map(|r| {
            (
                u32::from_le_bytes(r[0..4].try_into().unwrap()),
                u32::from_le_bytes(r[4..8].try_into().unwrap()),
            )
        })
        .unwrap_or((0, 0));
    parse_camera(&b, render_w, render_h)
}

impl Camera {
    pub(crate) fn aspect(&self, fallback: f32) -> f32 {
        let from_render = if self.render_w > 0 && self.render_h > 0 {
            self.render_w as f32 / self.render_h as f32
        } else {
            0.0
        };
        if from_render.is_finite() && (0.2..=5.0).contains(&from_render) {
            from_render
        } else if fallback.is_finite() && fallback > 0.05 {
            fallback
        } else {
            16.0 / 9.0
        }
    }
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Projects a world point to normalized screen coordinates `(x, y)` where
/// `(0, 0)` is top-left and `(1, 1)` bottom-right. Returns `None` behind the
/// camera or for degenerate input.
pub(crate) fn project(cam: &Camera, aspect: f32, p: [f32; 3]) -> Option<(f32, f32)> {
    project_reason(cam, aspect, p).ok()
}

/// Like [`project`], but names the exact step that failed for diagnostics.
pub(crate) fn project_reason(
    cam: &Camera,
    aspect: f32,
    p: [f32; 3],
) -> std::result::Result<(f32, f32), &'static str> {
    if !p.iter().all(|v| v.is_finite()) || !aspect.is_finite() || aspect <= 0.01 {
        return Err("bad_input");
    }
    let d = [p[0] - cam.pos[0], p[1] - cam.pos[1], p[2] - cam.pos[2]];
    if !d.iter().all(|v| v.is_finite()) {
        return Err("bad_camera_pos");
    }
    let depth = dot(d, cam.fwd);
    if !depth.is_finite() {
        return Err("nonfinite_depth");
    }
    if depth <= NEAR_DEPTH {
        return Err("behind_near");
    }
    let t = (cam.fov_deg.to_radians() * 0.5).tan();
    if !t.is_finite() || t <= 0.01 {
        return Err("bad_fov");
    }
    let x = 0.5 + 0.5 * dot(d, cam.right) / (depth * t * aspect);
    let y = 0.5 - 0.5 * dot(d, cam.up) / (depth * t);
    if x.is_finite() && y.is_finite() {
        Ok((x, y))
    } else {
        Err("nonfinite_screen")
    }
}

// --- Body bounds / geometry --------------------------------------------------

pub(crate) const MAX_BOUND_POINTS: usize = 8;
/// Raised above `SKEL_Head` along world Z. Extracted human skeleton rest pose
/// (`ambient_femalebody.zft`/`ambient_malebody.zft`): `SKEL_Head` sits 0.555 m
/// above the root/pelvis and the skull top is ~0.80 m above the root.
pub(crate) const HEAD_TIP_Z: f32 = 0.25;
/// Exact bone names of the GTA VI human rig (vicerpf glTF of the two
/// `metaped_fragments.rpf` `.zft` skeletons). Note `SKEL_Neck1`, not the
/// GTA V style `SKEL_Neck_1`; the latter is absent and returned -1 for every
/// ped, which previously failed the whole bone fit.
/// Head, neck, both hands, both feet, pelvis. Hashed as lowercase joaat.
pub(crate) const BONE_NAMES: [&str; 7] = [
    "SKEL_Head",
    "SKEL_Neck1",
    "SKEL_L_Hand",
    "SKEL_R_Hand",
    "SKEL_L_Foot",
    "SKEL_R_Foot",
    "SKEL_Pelvis",
];
/// Bones that must resolve for a bone fit; head gives the top, both feet the
/// bottom. Neck/hands/pelvis are optional and skipped when absent.
pub(crate) const REQUIRED_BONES: [usize; 3] = [0, 4, 5];
/// Root/pelvis height above the ground in the human rest pose: the skeleton's
/// `PH_L_GroundReference` sits at y = -1.000 relative to the model origin.
pub(crate) const PED_FALLBACK_FOOT_DROP: f32 = 1.0;
pub(crate) const PED_FALLBACK_HEIGHT: f32 = 1.8;
pub(crate) const PED_FALLBACK_HALF_WIDTH: f32 = 0.32;
const DIAG_INTERVAL_MS: u64 = 10_000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ScreenBox {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl ScreenBox {
    pub(crate) fn width(self) -> f32 {
        self.right - self.left
    }
    pub(crate) fn height(self) -> f32 {
        self.bottom - self.top
    }
    pub(crate) fn center_x(self) -> f32 {
        (self.left + self.right) * 0.5
    }
    pub(crate) fn intersects(self, w: f32, h: f32, margin: f32) -> bool {
        self.right >= -margin
            && self.left <= w + margin
            && self.bottom >= -margin
            && self.top <= h + margin
    }
}

/// 2D bounds from projected points (pixels) expanded by `pad` on every side.
pub(crate) fn bounds_from_points(points: &[[f32; 2]], pad: f32) -> Option<ScreenBox> {
    let mut iter = points.iter();
    let first = *iter.next()?;
    if !first[0].is_finite() || !first[1].is_finite() || !pad.is_finite() {
        return None;
    }
    let (mut left, mut top, mut right, mut bottom) = (first[0], first[1], first[0], first[1]);
    for p in iter {
        if !p[0].is_finite() || !p[1].is_finite() {
            return None;
        }
        left = left.min(p[0]);
        top = top.min(p[1]);
        right = right.max(p[0]);
        bottom = bottom.max(p[1]);
    }
    let pad = pad.max(0.0);
    Some(ScreenBox {
        left: left - pad,
        top: top - pad,
        right: right + pad,
        bottom: bottom + pad,
    })
}

fn project_points(
    cam: &Camera,
    aspect: f32,
    w: f32,
    h: f32,
    points: &[[f32; 3]],
    pad: f32,
) -> Option<ScreenBox> {
    project_points_reason(cam, aspect, w, h, points, pad).ok()
}

fn project_points_reason(
    cam: &Camera,
    aspect: f32,
    w: f32,
    h: f32,
    points: &[[f32; 3]],
    pad: f32,
) -> std::result::Result<ScreenBox, &'static str> {
    if points.is_empty() || points.len() > MAX_BOUND_POINTS {
        return Err("bad_point_count");
    }
    let mut px = [[0.0f32; 2]; MAX_BOUND_POINTS];
    for (i, p) in points.iter().enumerate() {
        let (nx, ny) = project_reason(cam, aspect, *p).map_err(|why| match why {
            "bad_input" => "bad_point",
            "bad_camera_pos" => "bad_camera",
            "behind_near" => "behind_near",
            "bad_fov" => "bad_fov",
            "nonfinite_depth" => "nonfinite_depth",
            _ => "nonfinite_screen",
        })?;
        px[i] = [nx * w, ny * h];
    }
    bounds_from_points(&px[..points.len()], pad).ok_or("bad_bounds")
}

pub(crate) fn ped_padding_px(view_h: f32, distance: f32) -> f32 {
    let base = (view_h * 0.0022).clamp(1.5, 4.0);
    let distance = if distance.is_finite() {
        distance.max(1.0)
    } else {
        1.0
    };
    base * (1.0 + 2.0 / distance).clamp(1.0, 1.6)
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn normalize(v: [f32; 3]) -> Option<[f32; 3]> {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if !len.is_finite() || len < 1.0e-5 {
        return None;
    }
    Some([v[0] / len, v[1] / len, v[2] / len])
}

/// Eight world corners of an axis-aligned local model box `[min, max]`,
/// rotated by the entity's forward vector (right = forward x world-up,
/// up = right x forward) and placed at `pos`.
pub(crate) fn vehicle_corners(
    pos: [f32; 3],
    forward: [f32; 3],
    min: [f32; 3],
    max: [f32; 3],
) -> Option<[[f32; 3]; 8]> {
    if !pos.iter().all(|v| v.is_finite()) || !forward.iter().all(|v| v.is_finite()) {
        return None;
    }
    for i in 0..3 {
        if !min[i].is_finite() || !max[i].is_finite() || min[i] >= max[i] {
            return None;
        }
    }
    if (0..3).any(|i| max[i] - min[i] > 100.0) {
        return None;
    }
    let fwd = normalize(forward)?;
    let world_up = [0.0, 0.0, 1.0];
    let right = normalize(cross(fwd, world_up)).or_else(|| normalize(cross(fwd, [0.0, 1.0, 0.0])))?;
    let up = normalize(cross(right, fwd))?;
    let mut out = [[0.0f32; 3]; 8];
    for (i, slot) in out.iter_mut().enumerate() {
        let x = if i & 1 == 0 { min[0] } else { max[0] };
        let y = if i & 2 == 0 { min[1] } else { max[1] };
        let z = if i & 4 == 0 { min[2] } else { max[2] };
        for k in 0..3 {
            slot[k] = pos[k] + right[k] * x + fwd[k] * y + up[k] * z;
        }
    }
    Some(out)
}

/// Offsets of the eight corners of the fixed human fallback box relative to
/// the ped root (pelvis): ±0.32 m horizontally, feet at -1.0 m (ground) and
/// head top at +0.8 m (1.8 m tall).
pub(crate) fn human_box_offsets() -> [[f32; 3]; 8] {
    let min = [-PED_FALLBACK_HALF_WIDTH, -PED_FALLBACK_HALF_WIDTH, -PED_FALLBACK_FOOT_DROP];
    let max = [
        PED_FALLBACK_HALF_WIDTH,
        PED_FALLBACK_HALF_WIDTH,
        PED_FALLBACK_HEIGHT - PED_FALLBACK_FOOT_DROP,
    ];
    let mut out = [[0.0f32; 3]; 8];
    for (i, slot) in out.iter_mut().enumerate() {
        slot[0] = if i & 1 == 0 { min[0] } else { max[0] };
        slot[1] = if i & 2 == 0 { min[1] } else { max[1] };
        slot[2] = if i & 4 == 0 { min[2] } else { max[2] };
    }
    out
}

/// World corners of the fixed human fallback box anchored at `pos` (ped root
/// near the pelvis). Non-finite input is sanitised to the origin so a ped is
/// never skipped.
pub(crate) fn human_corners(pos: [f32; 3]) -> [[f32; 3]; 8] {
    let pos = if pos.iter().all(|v| v.is_finite()) {
        pos
    } else {
        [0.0; 3]
    };
    let mut out = human_box_offsets();
    for p in &mut out {
        for k in 0..3 {
            p[k] += pos[k];
        }
    }
    out
}

/// Human-plausible model dimensions relative to the ped root/pelvis: feet
/// below the root around -1 m, head top above around +0.8 m, torso width and
/// depth human-sized. Bounds with a ground origin (`min.z ~ 0`) are rejected
/// because anchoring them at the root would float the box above the person.
pub(crate) fn ped_dims_plausible(min: [f32; 3], max: [f32; 3]) -> bool {
    if !min.iter().chain(max.iter()).all(|v| v.is_finite()) {
        return false;
    }
    if (0..3).any(|i| min[i] >= max[i]) {
        return false;
    }
    let sx = max[0] - min[0];
    let sy = max[1] - min[1];
    let sz = max[2] - min[2];
    let human_xy = |d: f32| (0.15..=1.2).contains(&d);
    human_xy(sx)
        && human_xy(sy)
        && (1.2..=2.3).contains(&sz)
        && (-1.4..=-0.6).contains(&min[2])
        && (0.5..=1.1).contains(&max[2])
}

// --- Diagnostics -------------------------------------------------------------

/// True when a diagnostic of this kind is due (never logged, or the interval
/// since the last line has elapsed). Pure for unit tests.
pub(crate) fn diag_due(last_ms: Option<u64>, now_ms: u64, interval_ms: u64) -> bool {
    match last_ms {
        Some(last) => now_ms >= last.saturating_add(interval_ms),
        None => true,
    }
}

static DIAG_LAST: OnceLock<Mutex<std::collections::HashMap<&'static str, u64>>> = OnceLock::new();

/// One rate-limited log line per failure kind, at most once per
/// `DIAG_INTERVAL_MS`, carrying the exact failing step in the message.
fn diag_log(kind: &'static str, msg: impl FnOnce() -> String) {
    let now = crate::core::perf::now_ms();
    let due = {
        let map = DIAG_LAST.get_or_init(|| Mutex::new(std::collections::HashMap::new()));
        match map.lock() {
            Ok(mut map) => {
                let last = map.get(kind).copied();
                if diag_due(last, now, DIAG_INTERVAL_MS) {
                    map.insert(kind, now);
                    true
                } else {
                    false
                }
            }
            Err(_) => false,
        }
    };
    if due {
        log(msg());
    }
}

// --- Colours / fade ----------------------------------------------------------

pub(crate) const HEALTH_GREEN: u32 = 0x5bd68a;
pub(crate) const HEALTH_AMBER: u32 = 0xf2b84b;
pub(crate) const HEALTH_RED: u32 = 0xe5534b;
pub(crate) const ARMOUR_BLUE: u32 = 0x6fb7ff;
pub(crate) const OUTLINE_ALPHA: f32 = 0.55;
pub(crate) const TRACK_ALPHA: f32 = 0.50;
pub(crate) const FADE_START_FRAC: f32 = 0.40;
pub(crate) const FADE_MIN: f32 = 0.35;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fit {
    Bones,
    Dims,
    Fallback,
}

fn fit_label(fit: Fit) -> &'static str {
    match fit {
        Fit::Bones => "bones",
        Fit::Dims => "dims",
        Fit::Fallback => "fallback",
    }
}

fn kind_label(kind: Kind) -> &'static str {
    match kind {
        Kind::Ped => "ped",
        Kind::Vehicle => "vehicle",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tone {
    Other,
    Hostile,
    Police,
    Friendly,
}

pub(crate) fn tone_colour(tone: Tone) -> u32 {
    match tone {
        Tone::Hostile => 0xff5a5f,
        Tone::Police => 0x4da6ff,
        Tone::Friendly => 0x5bd68a,
        Tone::Other => 0xffffff,
    }
}

fn lerp_rgb(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let ch = |sh: u32| {
        let av = ((a >> sh) & 0xff) as f32;
        let bv = ((b >> sh) & 0xff) as f32;
        ((av + (bv - av) * t).round().clamp(0.0, 255.0) as u32) << sh
    };
    ch(16) | ch(8) | ch(0)
}

/// Green at full health, amber at half, red at zero, linear in between.
pub(crate) fn health_colour(fraction: f32) -> u32 {
    let f = if fraction.is_finite() {
        fraction.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if f >= 0.5 {
        lerp_rgb(HEALTH_AMBER, HEALTH_GREEN, (f - 0.5) * 2.0)
    } else {
        lerp_rgb(HEALTH_RED, HEALTH_AMBER, f * 2.0)
    }
}

pub(crate) fn bar_fill_height(height: f32, fraction: f32) -> f32 {
    if !height.is_finite() || height <= 0.0 || !fraction.is_finite() {
        return 0.0;
    }
    height * fraction.clamp(0.0, 1.0)
}

/// 100 % opacity up to 40 % of the range, then linear down to 35 % at max range.
pub(crate) fn distance_fade(distance: f32, range: f32) -> f32 {
    if !distance.is_finite() || !range.is_finite() || range <= 0.0 {
        return 0.0;
    }
    let start = range * FADE_START_FRAC;
    if distance <= start {
        1.0
    } else if distance >= range {
        FADE_MIN
    } else {
        let t = (distance - start) / (range - start);
        1.0 + (FADE_MIN - 1.0) * t
    }
}

// --- Snapshot ----------------------------------------------------------------

pub(crate) const ENTITY_CAP: usize = 64;
const COLLECT_INTERVAL_MS: u64 = 100;
const SNAPSHOT_TTL_MS: u64 = 1500;
const STATUS_LOG_MS: u64 = 10_000;
pub(crate) const ESP_LAYER_ID: usize = 900;

const ENTITY_MODEL: u64 = 0x6DEF2C9A2589560C;
const ENTITY_HEALTH: u64 = 0x158C3F087DC97878;
const PED_MAX_HEALTH: u64 = 0x17CDB10CB8FF5BE9;
const ENTITY_MAX_HEALTH: u64 = 0x92E8F3C3EA28A89F;
const LOADING_SCREEN: u64 = 0x6F9A64F38E2B40A7;
const GET_ENTITY_BONE_INDEX_BY_NAME: u64 = 0x3893EDB145357016;
const GET_WORLD_POSITION_OF_ENTITY_BONE: u64 = 0xCB97E35A7D305AF1;
const GET_ENTITY_FORWARD_VECTOR: u64 = 0xA44F6468DBED263F;
const GET_MODEL_DIMENSIONS: u64 = 0x2FAB58182347222A;
const GET_PED_RELATIONSHIP_GROUP_HASH: u64 = 0x9D26A0FB82422FB7;
const GET_RELATIONSHIP_BETWEEN_PEDS: u64 = 0xF1508EDE145A52C5;
const IS_PED_IN_COMBAT: u64 = 0x9959D871B7A60E03;
const VI_GET_PED_VITAL: u64 = 0x8A0D044446E8FB87;
const VI_GET_PED_VITAL_MAX: u64 = 0x9B2B5774602469A3;
/// Armour is vital slot 1 in the six-entry ped vital table (`VI_GET_PED_VITAL`).
const VITAL_ARMOUR: usize = 1;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct EntityMarker {
    pub kind: Kind,
    pub pos: [f32; 3],
    pub distance: f32,
    pub model: u64,
    pub health: i32,
    pub max_health: i32,
    pub armour_frac: f32,
    pub tone: Tone,
    pub fit: Fit,
    pub bounds: [[f32; 3]; MAX_BOUND_POINTS],
    pub bounds_len: u8,
}

impl EntityMarker {
    fn bounds_slice(&self) -> &[[f32; 3]] {
        &self.bounds[..(self.bounds_len as usize).min(MAX_BOUND_POINTS)]
    }
}

struct Snapshot {
    entries: Vec<EntityMarker>,
    at: Instant,
    skipped: usize,
    fit_bones: usize,
    fit_dims: usize,
    fit_fallback: usize,
}

static SNAPSHOT: Mutex<Option<Snapshot>> = Mutex::new(None);
static HAS_SNAPSHOT: AtomicBool = AtomicBool::new(false);
static BASE: AtomicUsize = AtomicUsize::new(0);
static INIT_LOGGED: AtomicBool = AtomicBool::new(false);
static LAST_CONFIG: AtomicU64 = AtomicU64::new(u64::MAX);
static LAST_COLLECT_MS: AtomicU64 = AtomicU64::new(0);
static LAST_STATUS_MS: AtomicU64 = AtomicU64::new(0);
static LAST_ERR: Mutex<Option<&'static str>> = Mutex::new(None);
static FIT_SKIPPED_TOTAL: AtomicUsize = AtomicUsize::new(0);
static FIT_SKIPPED_LOGGED: AtomicBool = AtomicBool::new(false);
static BONE_INDEX_CACHE: OnceLock<Mutex<std::collections::HashMap<u64, [i32; 7]>>> =
    OnceLock::new();

pub(crate) fn set_base(base: usize) {
    BASE.store(base, Ordering::Release);
}

static AVAILABLE: OnceLock<bool> = OnceLock::new();

pub(crate) fn available() -> bool {
    *AVAILABLE.get_or_init(|| {
        clear::pool_ready()
            && [
                clear::PLAYER,
                clear::EXISTS,
                clear::COORDS,
                ENTITY_MODEL,
                ENTITY_HEALTH,
                PED_MAX_HEALTH,
                ENTITY_MAX_HEALTH,
                GET_ENTITY_BONE_INDEX_BY_NAME,
                GET_WORLD_POSITION_OF_ENTITY_BONE,
                GET_ENTITY_FORWARD_VECTOR,
                GET_MODEL_DIMENSIONS,
                GET_PED_RELATIONSHIP_GROUP_HASH,
                GET_RELATIONSHIP_BETWEEN_PEDS,
                IS_PED_IN_COMBAT,
                VI_GET_PED_VITAL,
                VI_GET_PED_VITAL_MAX,
            ]
            .iter()
            .all(|&hash| clear::has(hash))
    })
}

fn decode_vec3(raw: [u64; 2]) -> [f32; 3] {
    [
        f32::from_bits(raw[0] as u32),
        f32::from_bits((raw[0] >> 32) as u32),
        f32::from_bits(raw[1] as u32),
    ]
}

fn call_vec3(hash: u64, args: &[u64]) -> Option<[f32; 3]> {
    let raw = clear::call(hash, args).ok()?;
    let v = decode_vec3(raw);
    v.iter().all(|x| x.is_finite() && x.abs() < 1.0e5).then_some(v)
}

fn call_i32(hash: u64, args: &[u64]) -> Option<i32> {
    clear::call(hash, args)
        .ok()
        .map(|r| r[0] as u32 as i32)
}

fn call_f32(hash: u64, args: &[u64]) -> Option<f32> {
    clear::call(hash, args)
        .ok()
        .map(|r| f32::from_bits(r[0] as u32))
        .filter(|v| v.is_finite())
}

fn dist_sq(a: [f32; 3], b: [f32; 3]) -> f32 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    dx * dx + dy * dy + dz * dz
}

#[derive(Clone, Copy)]
struct Candidate {
    entity: clear::Entity,
    kind: Kind,
    pos: [f32; 3],
    dist: f32,
}

fn collect_kind(
    kind: Kind,
    player: EntityId,
    origin: [f32; 3],
    range: f32,
    out: &mut Vec<Candidate>,
) -> clear::Result<()> {
    let handles = clear::pool_handles(kind)?;
    for entity in handles {
        if EntityId::from_entity(entity) == player {
            continue;
        }
        if !clear::yes(clear::EXISTS, &entity)? {
            continue;
        }
        let Ok(pos) = clear::coords_of(entity) else {
            continue;
        };
        let d2 = dist_sq(pos, origin);
        if !d2.is_finite() || d2 > range * range {
            continue;
        }
        out.push(Candidate {
            entity,
            kind,
            pos,
            dist: d2.sqrt(),
        });
    }
    Ok(())
}

fn tone_for_ped(entity: clear::Entity, player: clear::Entity) -> Tone {
    let group = clear::call(GET_PED_RELATIONSHIP_GROUP_HASH, &[entity[0], entity[1]])
        .ok()
        .map(|r| r[0] as u32);
    if let Some(g) = group {
        if super::game::GUARD_HOSTILE_GROUPS
            .iter()
            .any(|&(_, hash)| hash == g)
        {
            return Tone::Police;
        }
        if g == super::game::GUARD_REL_GROUP {
            return Tone::Friendly;
        }
    }
    let relation = clear::call(
        GET_RELATIONSHIP_BETWEEN_PEDS,
        &[entity[0], entity[1], player[0], player[1]],
    )
    .ok()
    .map(|r| r[0] as u32);
    let in_combat =
        clear::yes(IS_PED_IN_COMBAT, &[entity[0], entity[1], 0, 0]).unwrap_or(false);
    if in_combat || relation.is_some_and(|r| r >= 4) {
        Tone::Hostile
    } else if relation.is_some_and(|r| r <= 2) {
        Tone::Friendly
    } else {
        Tone::Other
    }
}

/// Bone indices for the seven rig bones, cached per model hash (negative
/// values included: an absent bone is absent for every ped of that model).
/// Each missing/invalid index logs a rate-limited `bone_index` diagnostic once
/// per interval with the bone name, hash and returned index.
fn bone_indices(entity: clear::Entity, model: u64) -> [i32; 7] {
    let cache = BONE_INDEX_CACHE.get_or_init(|| Mutex::new(std::collections::HashMap::new()));
    if model != 0
        && let Ok(map) = cache.lock()
        && let Some(&indices) = map.get(&model)
    {
        return indices;
    }
    let mut indices = [-1i32; 7];
    for (i, name) in BONE_NAMES.iter().enumerate() {
        let name_hash = crate::vehicle_tools::garage::owner::joaat(name);
        match clear::call(
            GET_ENTITY_BONE_INDEX_BY_NAME,
            &[entity[0], entity[1], name_hash as u64],
        ) {
            Ok(raw) => {
                let index = raw[0] as u32 as i32;
                indices[i] = index;
                if index < 0 {
                    diag_log("bone_index", || {
                        format!(
                            "world esp: diag bone_index step=index name={name} hash=0x{name_hash:08x} index={index} model=0x{model:x}"
                        )
                    });
                }
            }
            Err(e) => {
                diag_log("bone_index", || {
                    format!(
                        "world esp: diag bone_index step=call name={name} hash=0x{name_hash:08x} error={e} model=0x{model:x}"
                    )
                });
            }
        }
    }
    if model != 0 && let Ok(mut map) = cache.lock() {
        if map.len() >= 512 {
            map.clear();
        }
        map.insert(model, indices);
    }
    indices
}

/// Validates a bone world-position readback: zero vector means the native
/// returned early (unresolved entity/skeleton or index out of range);
/// non-finite/huge or >3 m from the ped root means a bad readback.
pub(crate) fn bone_pos_problem(raw: [u64; 2], p: [f32; 3], root: [f32; 3]) -> Option<&'static str> {
    if raw == [0, 0] {
        return Some("zero_readback");
    }
    if !p.iter().all(|v| v.is_finite() && v.abs() < 1.0e5) {
        return Some("nonfinite_or_huge");
    }
    if dist_sq(p, root) > 9.0 {
        return Some("far_from_root");
    }
    None
}

/// Real-bone ped fit. Required bones: head and both feet; optional bones
/// (neck, hands, pelvis) are used when present and skipped otherwise.
fn ped_bone_bounds(
    entity: clear::Entity,
    model: u64,
    root: [f32; 3],
) -> Option<([[f32; 3]; MAX_BOUND_POINTS], u8)> {
    let indices = bone_indices(entity, model);
    let mut out = [[0.0f32; 3]; MAX_BOUND_POINTS];
    let mut len = 0usize;
    let mut required_ok = true;
    for (i, name) in BONE_NAMES.iter().enumerate() {
        let required = REQUIRED_BONES.contains(&i);
        let index = indices[i];
        if index < 0 {
            if required {
                required_ok = false;
            }
            continue;
        }
        let index_bits = (index as u32) as u64;
        let raw = match clear::call(
            GET_WORLD_POSITION_OF_ENTITY_BONE,
            &[entity[0], entity[1], index_bits],
        ) {
            Ok(raw) => raw,
            Err(e) => {
                if required {
                    required_ok = false;
                }
                diag_log("bone_pos", || {
                    format!(
                        "world esp: diag bone_pos step=call name={name} index={index} error={e}"
                    )
                });
                continue;
            }
        };
        let p = decode_vec3(raw);
        if let Some(reason) = bone_pos_problem(raw, p, root) {
            if required {
                required_ok = false;
            }
            diag_log("bone_pos", || {
                format!(
                    "world esp: diag bone_pos step=readback name={name} index={index} raw0=0x{:016x} raw1=0x{:016x} pos=({:.2},{:.2},{:.2}) root=({:.2},{:.2},{:.2}) reason={reason}",
                    raw[0], raw[1], p[0], p[1], p[2], root[0], root[1], root[2]
                )
            });
            continue;
        }
        let p = if i == 0 {
            [p[0], p[1], p[2] + HEAD_TIP_Z]
        } else {
            p
        };
        out[len] = p;
        len += 1;
    }
    (required_ok && len >= 2).then_some((out, len as u8))
}

/// Ped model-dimensions fit (same native as vehicles). Only accepted when the
/// bounds are human-plausible and root-relative (feet below, head above).
fn ped_dims_bounds(
    entity: clear::Entity,
    pos: [f32; 3],
    model: u64,
) -> Option<([[f32; 3]; MAX_BOUND_POINTS], u8)> {
    if model == 0 {
        diag_log("ped_dims", || {
            format!(
                "world esp: diag ped_dims step=model reason=no_model pos=({:.2},{:.2},{:.2})",
                pos[0], pos[1], pos[2]
            )
        });
        return None;
    }
    let Some(forward) = call_vec3(GET_ENTITY_FORWARD_VECTOR, &[entity[0], entity[1]]) else {
        diag_log("ped_dims", || {
            format!("world esp: diag ped_dims step=forward model=0x{model:x} reason=readback")
        });
        return None;
    };
    let mut min_buf = [0u64; 2];
    let mut max_buf = [0u64; 2];
    if let Err(e) = clear::call(
        GET_MODEL_DIMENSIONS,
        &[
            model,
            (&mut min_buf as *mut [u64; 2]) as u64,
            (&mut max_buf as *mut [u64; 2]) as u64,
        ],
    ) {
        diag_log("ped_dims", || {
            format!("world esp: diag ped_dims step=call model=0x{model:x} error={e}")
        });
        return None;
    }
    let min = decode_vec3(min_buf);
    let max = decode_vec3(max_buf);
    if !ped_dims_plausible(min, max) {
        diag_log("ped_dims", || {
            format!(
                "world esp: diag ped_dims step=plausible model=0x{model:x} min=({:.2},{:.2},{:.2}) max=({:.2},{:.2},{:.2})",
                min[0], min[1], min[2], max[0], max[1], max[2]
            )
        });
        return None;
    }
    let Some(corners) = vehicle_corners(pos, forward, min, max) else {
        diag_log("ped_dims", || {
            format!(
                "world esp: diag ped_dims step=corners model=0x{model:x} forward=({:.2},{:.2},{:.2})",
                forward[0], forward[1], forward[2]
            )
        });
        return None;
    };
    Some((corners, corners.len() as u8))
}

/// Chooses the ped fit: bones, else model dimensions, else the fixed human
/// box anchored at the root. Never returns nothing, so a ped is never skipped.
pub(crate) fn select_ped_fit(
    bones: Option<([[f32; 3]; MAX_BOUND_POINTS], u8)>,
    dims: Option<([[f32; 3]; MAX_BOUND_POINTS], u8)>,
    pos: [f32; 3],
) -> (Fit, [[f32; 3]; MAX_BOUND_POINTS], u8) {
    if let Some((bounds, len)) = bones {
        return (Fit::Bones, bounds, len);
    }
    if let Some((bounds, len)) = dims {
        return (Fit::Dims, bounds, len);
    }
    (Fit::Fallback, human_corners(pos), MAX_BOUND_POINTS as u8)
}

fn fit_ped(
    entity: clear::Entity,
    pos: [f32; 3],
    model: u64,
) -> (Fit, [[f32; 3]; MAX_BOUND_POINTS], u8) {
    let bones = ped_bone_bounds(entity, model, pos);
    let dims = if bones.is_none() {
        ped_dims_bounds(entity, pos, model)
    } else {
        None
    };
    let fallback = bones.is_none() && dims.is_none();
    let fit = select_ped_fit(bones, dims, pos);
    if fallback {
        let (_, bounds, len) = &fit;
        let (mut lo, mut hi) = (f32::MAX, f32::MIN);
        for p in &bounds[..(*len as usize).min(MAX_BOUND_POINTS)] {
            lo = lo.min(p[2]);
            hi = hi.max(p[2]);
        }
        diag_log("ped_fallback", || {
            format!(
                "world esp: diag ped_fallback step=fallback model=0x{model:x} pos=({:.2},{:.2},{:.2}) box_z=[{lo:.2},{hi:.2}]",
                pos[0], pos[1], pos[2]
            )
        });
    }
    fit
}

fn vehicle_bounds(
    entity: clear::Entity,
    pos: [f32; 3],
    model: u64,
) -> Option<([[f32; 3]; MAX_BOUND_POINTS], u8)> {
    let Some(forward) = call_vec3(GET_ENTITY_FORWARD_VECTOR, &[entity[0], entity[1]]) else {
        diag_log("vehicle_dims", || {
            format!("world esp: diag vehicle_dims step=forward model=0x{model:x} reason=readback")
        });
        return None;
    };
    let mut min_buf = [0u64; 2];
    let mut max_buf = [0u64; 2];
    if let Err(e) = clear::call(
        GET_MODEL_DIMENSIONS,
        &[
            model,
            (&mut min_buf as *mut [u64; 2]) as u64,
            (&mut max_buf as *mut [u64; 2]) as u64,
        ],
    ) {
        diag_log("vehicle_dims", || {
            format!("world esp: diag vehicle_dims step=call model=0x{model:x} error={e}")
        });
        return None;
    }
    let min = decode_vec3(min_buf);
    let max = decode_vec3(max_buf);
    let Some(corners) = vehicle_corners(pos, forward, min, max) else {
        diag_log("vehicle_dims", || {
            format!(
                "world esp: diag vehicle_dims step=corners model=0x{model:x} min=({:.2},{:.2},{:.2}) max=({:.2},{:.2},{:.2})",
                min[0], min[1], min[2], max[0], max[1], max[2]
            )
        });
        return None;
    };
    Some((corners, corners.len() as u8))
}

fn collect(settings: &EspSettings) -> clear::Result<Snapshot> {
    if clear::has(LOADING_SCREEN) && clear::yes(LOADING_SCREEN, &[])? {
        return Err("loading screen");
    }
    let player = clear::call(clear::PLAYER, &[])?;
    if player == [0; 2] || !clear::yes(clear::EXISTS, &player)? {
        return Err("no player");
    }
    let origin = clear::coords_of(player)?;
    let player_id = EntityId::from_entity(player);
    let mask = settings.mode_mask();
    let range = settings.range_m();
    let mut candidates = Vec::with_capacity(ENTITY_CAP);
    if mask & 1 != 0 {
        collect_kind(Kind::Ped, player_id, origin, range, &mut candidates)?;
    }
    if mask & 2 != 0 {
        collect_kind(Kind::Vehicle, player_id, origin, range, &mut candidates)?;
    }
    let capped = nearest_cap(candidates, |c| c.dist, ENTITY_CAP);
    let mut entries = Vec::with_capacity(capped.len());
    let mut skipped = 0usize;
    let mut fit_bones = 0usize;
    let mut fit_dims = 0usize;
    let mut fit_fallback = 0usize;
    let bars = settings.health_bar_on();
    let by_relationship = settings.colour % COLOURS.len() == 2;
    for c in capped {
        let model = clear::call(ENTITY_MODEL, &[c.entity[0], c.entity[1]])
            .ok()
            .map(|r| r[0])
            .unwrap_or(0);
        let (health, max_health) = if bars {
            let health = call_i32(ENTITY_HEALTH, &[c.entity[0], c.entity[1]]).unwrap_or(0);
            let max_raw = match c.kind {
                Kind::Ped => call_i32(PED_MAX_HEALTH, &[c.entity[0], c.entity[1]]),
                Kind::Vehicle => call_i32(ENTITY_MAX_HEALTH, &[c.entity[0], c.entity[1], 0]),
            }
            .unwrap_or(0);
            (health, max_raw.max(health).max(1))
        } else {
            (0, 1)
        };
        let (tone, armour_frac, bounds, bounds_len, fit) = match c.kind {
            Kind::Ped => {
                let (fit, bounds, len) = fit_ped(c.entity, c.pos, model);
                let armour_frac = if bars {
                    ped_armour_frac(c.entity)
                } else {
                    0.0
                };
                let tone = if by_relationship {
                    tone_for_ped(c.entity, player)
                } else {
                    Tone::Other
                };
                (tone, armour_frac, bounds, len, fit)
            }
            Kind::Vehicle => {
                let Some((corners, len)) = vehicle_bounds(c.entity, c.pos, model) else {
                    skipped += 1;
                    continue;
                };
                (Tone::Other, 0.0, corners, len, Fit::Dims)
            }
        };
        match fit {
            Fit::Bones => fit_bones += 1,
            Fit::Dims => fit_dims += 1,
            Fit::Fallback => fit_fallback += 1,
        }
        entries.push(EntityMarker {
            kind: c.kind,
            pos: c.pos,
            distance: c.dist,
            model,
            health,
            max_health,
            armour_frac,
            tone,
            fit,
            bounds,
            bounds_len,
        });
    }
    Ok(Snapshot {
        entries,
        at: Instant::now(),
        skipped,
        fit_bones,
        fit_dims,
        fit_fallback,
    })
}

fn ped_armour_frac(entity: clear::Entity) -> f32 {
    let max = call_f32(
        VI_GET_PED_VITAL_MAX,
        &[entity[0], entity[1], VITAL_ARMOUR as u64],
    )
    .unwrap_or(0.0);
    let cur = call_f32(
        VI_GET_PED_VITAL,
        &[entity[0], entity[1], VITAL_ARMOUR as u64],
    )
    .unwrap_or(0.0);
    if max.is_finite() && max > 0.0 && cur.is_finite() && cur > 0.0 {
        (cur / max).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Fit counters shown in the update line: `fit=bones=<n> dims=<n> fallback=<n>`.
pub(crate) fn fit_counts_text(fit_bones: usize, fit_dims: usize, fit_fallback: usize) -> String {
    format!("bones={fit_bones} dims={fit_dims} fallback={fit_fallback}")
}

fn camera_text(base: usize, fallback: f32) -> String {
    match read_camera(base) {
        Some(cam) => format!(
            "ok fov={:.1} aspect={:.3} render={}x{}",
            cam.fov_deg,
            cam.aspect(fallback),
            cam.render_w,
            cam.render_h
        ),
        None => "none".into(),
    }
}

/// Runs on the script fiber every tick. Native pool/entity queries happen at
/// most every 100 ms (or immediately after a setting change); the overlay
/// thread projects the cached world bounds every frame with the live camera.
pub(crate) fn tick(base: usize, size: usize, settings: EspSettings) {
    if !INIT_LOGGED.swap(true, Ordering::AcqRel) {
        log(format!(
            "world esp: init base=0x{base:x} size=0x{size:x} available={} camera_rva=0x{CAMERA_RVA:x} render_size_rva=0x{RENDER_SIZE_RVA:x}",
            available(),
        ));
    }
    if base != 0 {
        set_base(base);
    }
    let packed = settings.pack();
    let changed = LAST_CONFIG.swap(packed, Ordering::AcqRel) != packed;
    if changed {
        log(format!(
            "world esp: config {} active={} available={}",
            settings.describe(),
            settings.active(),
            available()
        ));
    }
    if !settings.active() {
        if HAS_SNAPSHOT.swap(false, Ordering::AcqRel)
            && let Ok(mut snap) = SNAPSHOT.lock()
        {
            *snap = None;
        }
        return;
    }
    if !available() {
        if HAS_SNAPSHOT.swap(false, Ordering::AcqRel)
            && let Ok(mut snap) = SNAPSHOT.lock()
        {
            *snap = None;
        }
        return;
    }
    let now = crate::core::perf::now_ms();
    let last = LAST_COLLECT_MS.load(Ordering::Relaxed);
    if !changed && now.saturating_sub(last) < COLLECT_INTERVAL_MS {
        return;
    }
    LAST_COLLECT_MS.store(now, Ordering::Relaxed);
    let started = Instant::now();
    match collect(&settings) {
        Ok(snapshot) => {
            let n = snapshot.entries.len();
            let peds = snapshot.entries.iter().filter(|e| e.kind == Kind::Ped).count();
            let vehicles = n - peds;
            let skipped = snapshot.skipped;
            let fit = fit_counts_text(
                snapshot.fit_bones,
                snapshot.fit_dims,
                snapshot.fit_fallback,
            );
            if let Ok(mut snap) = SNAPSHOT.lock() {
                *snap = Some(snapshot);
                HAS_SNAPSHOT.store(true, Ordering::Release);
            }
            if let Ok(mut err) = LAST_ERR.lock() {
                *err = None;
            }
            if skipped > 0 {
                let total = FIT_SKIPPED_TOTAL.fetch_add(skipped, Ordering::Relaxed) + skipped;
                if !FIT_SKIPPED_LOGGED.swap(true, Ordering::AcqRel) {
                    log(format!("world esp: fit skipped={total}"));
                }
            }
            let last_log = LAST_STATUS_MS.load(Ordering::Relaxed);
            if changed || now.saturating_sub(last_log) >= STATUS_LOG_MS {
                LAST_STATUS_MS.store(now, Ordering::Relaxed);
                log(format!(
                    "world esp: update entities={n} peds={peds} vehicles={vehicles} fit={fit} skipped={skipped} camera={} cost_us={} {}",
                    camera_text(base, 16.0 / 9.0),
                    started.elapsed().as_micros() as u64,
                    settings.describe()
                ));
            }
        }
        Err(e) => {
            if HAS_SNAPSHOT.swap(false, Ordering::AcqRel)
                && let Ok(mut snap) = SNAPSHOT.lock()
            {
                *snap = None;
            }
            let should_log = match LAST_ERR.lock() {
                Ok(mut last) => {
                    let seen = *last;
                    if seen != Some(e) {
                        *last = Some(e);
                        true
                    } else {
                        false
                    }
                }
                Err(_) => false,
            };
            if should_log {
                log(format!("world esp: update failed error={e} {}", settings.describe()));
            }
        }
    }
}

// --- Drawing -----------------------------------------------------------------

pub(crate) fn entity_name(marker: &EntityMarker) -> &'static str {
    match marker.kind {
        Kind::Ped => "Ped",
        Kind::Vehicle => crate::vehicle_tools::garage::owner::lookup_model_by_hash(marker.model)
            .map(|(_, title, _)| title)
            .unwrap_or("Vehicle"),
    }
}

pub(crate) fn label_text(marker: &EntityMarker, mode: usize) -> Option<String> {
    match mode % LABELS.len() {
        0 => None,
        1 => Some(format!("{:.0} m", marker.distance)),
        3 => Some(entity_name(marker).to_string()),
        _ => Some(format!("{} · {:.0} m", entity_name(marker), marker.distance)),
    }
}

fn marker_colour(settings: &EspSettings, marker: &EntityMarker) -> u32 {
    match settings.colour % COLOURS.len() {
        0 => crate::core::ui::PINK,
        1 => 0xffffff,
        _ => tone_colour(marker.tone),
    }
}

fn draw_vbar(
    layer: &mut Layer,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    frac: f32,
    fill: u32,
    fade: f32,
) {
    if w <= 0.0 || h <= 0.5 || fade <= 0.0 {
        return;
    }
    layer.overlay_fill(x - 1.0, y - 1.0, w + 2.0, h + 2.0, 0.0, 0x000000, OUTLINE_ALPHA * fade);
    layer.overlay_fill(x, y, w, h, 0.0, 0x000000, TRACK_ALPHA * fade);
    let fh = bar_fill_height(h, frac);
    if fh > 0.25 {
        layer.overlay_fill(x, y + h - fh, w, fh, 0.0, fill, fade);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_marker(
    layer: &mut Layer,
    marker: &EntityMarker,
    settings: &EspSettings,
    rect: ScreenBox,
    fade: f32,
    view_w: f32,
    view_h: f32,
) {
    let colour = marker_colour(settings, marker);
    let box_w = rect.width();
    let box_h = rect.height();
    // Thin 1.5 px rectangle with a 1 px dark outline behind it; sharp corners.
    layer.overlay_frame(rect.left, rect.top, box_w, box_h, 0.0, 0x000000, OUTLINE_ALPHA * fade, 3.5);
    layer.overlay_frame(rect.left, rect.top, box_w, box_h, 0.0, colour, fade, 1.5);

    if settings.health_bar_on() {
        let health_w = 3.0f32;
        let health_x = rect.left - 4.0 - health_w;
        let frac = if marker.max_health > 0 {
            marker.health as f32 / marker.max_health as f32
        } else {
            0.0
        };
        draw_vbar(
            layer,
            health_x,
            rect.top,
            health_w,
            box_h,
            frac,
            health_colour(frac),
            fade,
        );
        if marker.kind == Kind::Ped && marker.armour_frac > 0.001 {
            let armour_w = 2.0f32;
            let armour_x = health_x - 1.0 - armour_w;
            draw_vbar(
                layer,
                armour_x,
                rect.top,
                armour_w,
                box_h,
                marker.armour_frac,
                ARMOUR_BLUE,
                fade,
            );
        }
    }

    if let Some(text) = label_text(marker, settings.labels) {
        let size = (view_h * 0.0125).clamp(10.5, 15.0);
        let cx = rect.center_x().clamp(70.0, (view_w - 70.0).max(70.0));
        let cy = if rect.bottom + size + 7.0 <= view_h {
            rect.bottom + size * 0.55 + 4.0
        } else {
            (rect.top - size * 0.55 - 4.0).max(size * 0.55 + 2.0)
        };
        layer.overlay_text(&text, cx, cy, size, colour, fade);
    }
}

pub(crate) fn build_entities_layer(
    settings: &EspSettings,
    cam: &Camera,
    aspect: f32,
    markers: &[EntityMarker],
    w: f32,
    h: f32,
) -> Layer {
    let mut layer = Layer::overlay(ESP_LAYER_ID, w, h);
    let range = settings.range_m();
    for marker in markers {
        let fade = distance_fade(marker.distance, range);
        if fade <= 0.0 {
            continue;
        }
        let pad = match marker.fit {
            Fit::Bones => ped_padding_px(h, marker.distance),
            Fit::Dims | Fit::Fallback => 1.0,
        };
        let rect = match project_points_reason(cam, aspect, w, h, marker.bounds_slice(), pad) {
            Ok(rect) => rect,
            Err(why) => {
                diag_log("projection", || {
                    format!(
                        "world esp: diag projection step=project reason={why} fit={} kind={} points={} distance={:.1}",
                        fit_label(marker.fit),
                        kind_label(marker.kind),
                        marker.bounds_len,
                        marker.distance
                    )
                });
                continue;
            }
        };
        if !rect.intersects(w, h, 32.0) {
            continue;
        }
        if rect.width() <= 1.0 || rect.height() <= 1.0 {
            continue;
        }
        draw_marker(&mut layer, marker, settings, rect, fade, w, h);
    }
    layer
}

/// Builds the current ESP layer, or returns `None` while disabled, in a
/// loading state, or when the camera/snapshot is not usable. Called from the
/// UI thread every overlay frame; the perf counter is recorded here.
pub(crate) fn build_layer(settings: &EspSettings, w: f32, h: f32) -> Option<Layer> {
    if !settings.active() || w < 2.0 || h < 2.0 {
        return None;
    }
    let base = BASE.load(Ordering::Acquire);
    if base == 0 {
        return None;
    }
    let cam = read_camera(base)?;
    if !HAS_SNAPSHOT.load(Ordering::Acquire) {
        return None;
    }
    let snapshot = SNAPSHOT.lock().ok()?;
    let snap = snapshot.as_ref()?;
    if snap.at.elapsed() > Duration::from_millis(SNAPSHOT_TTL_MS) || snap.entries.is_empty() {
        return None;
    }
    let aspect = cam.aspect(w / h);
    let layer = build_entities_layer(settings, &cam, aspect, &snap.entries, w, h);
    if layer.shapes.is_empty() {
        None
    } else {
        Some(layer)
    }
}

// --- Preview fixtures --------------------------------------------------------

fn preview_backdrop(w: u32, h: u32, dark: bool) -> Layer {
    let (wf, hf) = (w as f32, h as f32);
    let mut l = Layer::overlay(0, wf, hf);
    let (sky_top, sky_low, ground, road, building, lanes) = if dark {
        (0x141a2b, 0x26324d, 0x18201f, 0x242b33, 0x0d1320, 0x39424d)
    } else {
        (0x7fb4d9, 0xc9dde9, 0x65735f, 0x3c4650, 0x8a9bb0, 0xd8dfe3)
    };
    let horizon = hf * 0.52;
    l.overlay_fill(0.0, 0.0, wf, horizon, 0.0, sky_top, 1.0);
    l.overlay_fill(0.0, horizon * 0.55, wf, horizon * 0.45, 0.0, sky_low, 1.0);
    // Simple skyline blocks sitting on the horizon.
    for &(x, bw, bh) in &[
        (0.03, 0.10, 0.22),
        (0.15, 0.08, 0.28),
        (0.25, 0.11, 0.18),
        (0.45, 0.07, 0.23),
        (0.55, 0.10, 0.27),
        (0.70, 0.12, 0.17),
        (0.86, 0.11, 0.24),
    ] {
        l.overlay_fill(wf * x, horizon - hf * bh, wf * bw, hf * bh, 0.0, building, 1.0);
    }
    l.overlay_fill(0.0, horizon, wf, hf - horizon, 0.0, ground, 1.0);
    // Road, shoulder and lane dashes.
    l.overlay_fill(wf * 0.30, horizon, wf * 0.40, hf - horizon, 0.0, road, 1.0);
    l.overlay_fill(wf * 0.30, horizon, 4.0, hf - horizon, 0.0, lanes, 0.35);
    l.overlay_fill(wf * 0.70 - 4.0, horizon, 4.0, hf - horizon, 0.0, lanes, 0.35);
    for k in 0..5 {
        let y = horizon + (hf - horizon) * (0.08 + 0.17 * k as f32);
        l.overlay_fill(wf * 0.497, y, wf * 0.006, (hf - horizon) * 0.05, 0.0, lanes, 0.85);
    }
    l
}

fn mock_ped(
    x: f32,
    y: f32,
    health_frac: f32,
    armour_frac: f32,
    tone: Tone,
) -> EntityMarker {
    let mut bounds = [[0.0f32; 3]; MAX_BOUND_POINTS];
    bounds[0] = [x, y, 1.82];
    bounds[1] = [x, y, 1.56];
    bounds[2] = [x - 0.26, y, 0.98];
    bounds[3] = [x + 0.26, y, 0.98];
    bounds[4] = [x - 0.14, y, 0.0];
    bounds[5] = [x + 0.14, y, 0.0];
    bounds[6] = [x, y, 0.95];
    let distance = (x * x + y * y).sqrt();
    EntityMarker {
        kind: Kind::Ped,
        pos: [x, y, 0.0],
        distance,
        model: 0,
        health: (health_frac * 200.0).round() as i32,
        max_health: 200,
        armour_frac,
        tone,
        fit: Fit::Bones,
        bounds,
        bounds_len: BONE_NAMES.len() as u8,
    }
}

fn mock_vehicle() -> EntityMarker {
    let pos = [5.5f32, 25.0, 0.0];
    let forward = [0.42f32, 0.9075, 0.0];
    let min = [-1.05f32, -2.35, 0.0];
    let max = [1.05f32, 2.35, 1.35];
    let corners = vehicle_corners(pos, forward, min, max).expect("mock vehicle corners");
    let model = crate::vehicle_preview::model_hash("furia");
    EntityMarker {
        kind: Kind::Vehicle,
        pos,
        distance: (pos[0] * pos[0] + pos[1] * pos[1]).sqrt(),
        model,
        health: 620,
        max_health: 1000,
        armour_frac: 0.0,
        tone: Tone::Other,
        fit: Fit::Dims,
        bounds: corners,
        bounds_len: corners.len() as u8,
    }
}

pub(crate) fn mock_frame_layers(w: u32, h: u32, dark: bool, colour: usize) -> Vec<Layer> {
    let backdrop = preview_backdrop(w, h, dark);
    let cam = Camera {
        right: [1.0, 0.0, 0.0],
        fwd: [0.0, 1.0, 0.0],
        up: [0.0, 0.0, 1.0],
        pos: [0.0, 0.0, 1.7],
        fov_deg: 60.0,
        render_w: w,
        render_h: h,
    };
    let settings = EspSettings {
        enabled: 1,
        show: 2,
        range: 2,
        health_bar: 1,
        labels: 2,
        colour,
    };
    let markers = [
        mock_vehicle(),
        mock_ped(0.8, 16.0, 0.46, 0.0, Tone::Friendly),
        mock_ped(-0.7, 13.0, 0.78, 0.0, Tone::Police),
        mock_ped(-2.5, 9.0, 0.22, 0.65, Tone::Hostile),
    ];
    let aspect = cam.aspect(w as f32 / h as f32);
    let overlay = build_entities_layer(&settings, &cam, aspect, &markers, w as f32, h as f32);
    vec![backdrop, overlay]
}

pub(crate) fn mock_frame_menu(w: u32, h: u32, dark: bool) -> Vec<Layer> {
    mock_frame_layers(w, h, dark, 0)
}

pub(crate) fn mock_frame_relationship(w: u32, h: u32, dark: bool) -> Vec<Layer> {
    mock_frame_layers(w, h, dark, 2)
}

// --- Pure helpers ------------------------------------------------------------

/// Keeps the `cap` nearest finite-distance items in ascending distance order.
pub(crate) fn nearest_cap<T>(
    mut items: Vec<T>,
    mut distance: impl FnMut(&T) -> f32,
    cap: usize,
) -> Vec<T> {
    items.retain(|item| distance(item).is_finite());
    items.sort_by(|a, b| distance(a).total_cmp(&distance(b)));
    items.truncate(cap);
    items
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::ui::Shape;

    fn widening() -> f32 {
        16.0 / 9.0
    }

    fn sample_bytes(fov: f32) -> [u8; CAMERA_READ_LEN] {
        let mut b = [0u8; CAMERA_READ_LEN];
        let mut put = |off: usize, vals: &[f32]| {
            for (i, v) in vals.iter().enumerate() {
                b[off + i * 4..off + i * 4 + 4].copy_from_slice(&v.to_le_bytes());
            }
        };
        put(0x00, &[1.0, 0.0, 0.0, 0.0]);
        put(0x10, &[0.0, 1.0, 0.0, 0.0]);
        put(0x20, &[0.0, 0.0, 1.0, 0.0]);
        put(0x30, &[0.0, 0.0, 0.0, 0.0]);
        put(0x50, &[fov]);
        b
    }

    fn front_cam() -> Camera {
        parse_camera(&sample_bytes(90.0), 1920, 1080).expect("camera")
    }

    fn ped_marker(low_health: bool) -> EntityMarker {
        let mut bounds = [[0.0f32; 3]; MAX_BOUND_POINTS];
        let x = -1.0f32;
        let y = 10.0f32;
        bounds[0] = [x, y, 1.82];
        bounds[1] = [x, y, 1.56];
        bounds[2] = [x - 0.26, y, 0.98];
        bounds[3] = [x + 0.26, y, 0.98];
        bounds[4] = [x - 0.14, y, 0.0];
        bounds[5] = [x + 0.14, y, 0.0];
        bounds[6] = [x, y, 0.95];
        EntityMarker {
            kind: Kind::Ped,
            pos: [x, y, 0.0],
            distance: 10.0,
            model: 0,
            health: if low_health { 35 } else { 160 },
            max_health: 200,
            armour_frac: if low_health { 0.65 } else { 0.0 },
            tone: if low_health { Tone::Hostile } else { Tone::Other },
            fit: Fit::Bones,
            bounds,
            bounds_len: 7,
        }
    }

    fn vehicle_marker() -> EntityMarker {
        let pos = [0.6f32, 14.0, 0.0];
        let corners = vehicle_corners(
            pos,
            [0.2f32, 0.9798, 0.0],
            [-1.0, -2.2, 0.0],
            [1.0, 2.2, 1.35],
        )
        .unwrap();
        EntityMarker {
            kind: Kind::Vehicle,
            pos,
            distance: 14.0,
            model: crate::vehicle_preview::model_hash("furia"),
            health: 620,
            max_health: 1000,
            armour_frac: 0.0,
            tone: Tone::Other,
            fit: Fit::Dims,
            bounds: corners,
            bounds_len: 8,
        }
    }

    #[test]
    fn camera_parse_and_projection() {
        let cam = front_cam();
        assert_eq!(cam.pos, [0.0, 0.0, 0.0]);
        assert_eq!(cam.aspect(widening()), 1920.0 / 1080.0);
        assert_eq!(project(&cam, 16.0 / 9.0, [0.0, 10.0, 0.0]), Some((0.5, 0.5)));
        let (x, y) = project(&cam, 16.0 / 9.0, [5.0, 10.0, 5.0]).unwrap();
        assert!((x - (0.5 + 0.5 * 5.0 / (10.0 * 16.0 / 9.0))).abs() < 1e-5);
        assert!((y - 0.25).abs() < 1e-5);
        assert_eq!(project(&cam, 16.0 / 9.0, [0.0, -10.0, 0.0]), None);
        assert_eq!(project(&cam, 16.0 / 9.0, [0.0, 0.05, 0.0]), None);
        assert!(parse_camera(&sample_bytes(0.0), 1920, 1080).is_none());
        assert!(parse_camera(&sample_bytes(180.0), 1920, 1080).is_none());
        let mut bad = sample_bytes(70.0);
        bad[0..4].copy_from_slice(&0.0f32.to_le_bytes());
        assert!(parse_camera(&bad, 1920, 1080).is_none());
    }

    #[test]
    fn sector_position_unpacks_world_coordinates() {
        let bits = |sec_x: i16, sec_y: i16| {
            f32::from_bits((sec_x as u16) as u32 | (((sec_y as u16) as u32) << 16))
        };
        assert_eq!(unpack_pos([1.0, 2.0, 3.0, bits(2, -1)]), [65.0, -30.0, 3.0]);
        assert_eq!(unpack_pos([-16.0, 16.0, -5.0, bits(-1, 1)]), [-48.0, 48.0, -5.0]);
        let mut b = sample_bytes(90.0);
        let row = [1.0f32, 2.0, 3.0, bits(2, -1)];
        for (i, v) in row.iter().enumerate() {
            b[0x30 + i * 4..0x30 + i * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
        let cam = parse_camera(&b, 0, 0).unwrap();
        assert_eq!(cam.pos, [65.0, -30.0, 3.0]);
        assert!((cam.aspect(1.5) - 1.5).abs() < 1e-6);
        assert_eq!(project(&cam, 1.5, [65.0, -20.0, 3.0]), Some((0.5, 0.5)));
    }

    #[test]
    fn bounds_from_projected_points_and_padding() {
        let pts = [[100.0, 200.0], [80.0, 150.0], [140.0, 260.0], [120.0, 180.0]];
        let b = bounds_from_points(&pts, 4.0).unwrap();
        assert_eq!((b.left, b.top, b.right, b.bottom), (76.0, 146.0, 144.0, 264.0));
        let raw = bounds_from_points(&pts, 0.0).unwrap();
        assert_eq!((raw.left, raw.top, raw.right, raw.bottom), (80.0, 150.0, 140.0, 260.0));
        assert!(bounds_from_points(&[], 4.0).is_none());
        assert!(bounds_from_points(&[[f32::NAN, 1.0]], 4.0).is_none());
        assert!(bounds_from_points(&[[1.0, 2.0]], f32::INFINITY).is_none());
        assert_eq!(bounds_from_points(&pts, -5.0), bounds_from_points(&pts, 0.0));
        let near = ped_padding_px(1080.0, 5.0);
        let far = ped_padding_px(1080.0, 150.0);
        assert!(near > far && near >= 1.5 && far >= 1.5);
        assert!(ped_padding_px(720.0, 10.0) < ped_padding_px(1080.0, 10.0));
    }

    #[test]
    fn vehicle_corners_rotate_with_forward_and_project() {
        let corners = vehicle_corners(
            [10.0, 20.0, 0.0],
            [0.0, 1.0, 0.0],
            [-1.0, -2.0, 0.0],
            [1.0, 2.0, 1.5],
        )
        .unwrap();
        assert_eq!(corners.len(), 8);
        let min = [corners.iter().map(|p| p[0]).fold(f32::MAX, f32::min),
                   corners.iter().map(|p| p[1]).fold(f32::MAX, f32::min),
                   corners.iter().map(|p| p[2]).fold(f32::MAX, f32::min)];
        let max = [corners.iter().map(|p| p[0]).fold(f32::MIN, f32::max),
                   corners.iter().map(|p| p[1]).fold(f32::MIN, f32::max),
                   corners.iter().map(|p| p[2]).fold(f32::MIN, f32::max)];
        assert!((min[0] - 9.0).abs() < 1e-4 && (max[0] - 11.0).abs() < 1e-4);
        assert!((min[1] - 18.0).abs() < 1e-4 && (max[1] - 22.0).abs() < 1e-4);
        assert!((min[2] - 0.0).abs() < 1e-4 && (max[2] - 1.5).abs() < 1e-4);
        // Rotated 90 degrees: length lies along world X and width along world -Y.
        let east = vehicle_corners(
            [10.0, 20.0, 0.0],
            [1.0, 0.0, 0.0],
            [-1.0, -2.0, 0.0],
            [1.0, 2.0, 1.5],
        )
        .unwrap();
        let xs: Vec<f32> = east.iter().map(|p| p[0]).collect();
        let ys: Vec<f32> = east.iter().map(|p| p[1]).collect();
        assert!((xs.iter().copied().fold(f32::MAX, f32::min) - 8.0).abs() < 1e-4);
        assert!((xs.iter().copied().fold(f32::MIN, f32::max) - 12.0).abs() < 1e-4);
        assert!((ys.iter().copied().fold(f32::MAX, f32::min) - 19.0).abs() < 1e-4);
        assert!((ys.iter().copied().fold(f32::MIN, f32::max) - 21.0).abs() < 1e-4);
        // Invalid bounds / forward are refused instead of guessed.
        assert!(vehicle_corners([0.; 3], [0.; 3], [-1.; 3], [1.; 3]).is_none());
        assert!(vehicle_corners([0.; 3], [0., 1., 0.], [1.; 3], [1.; 3]).is_none());
        assert!(vehicle_corners([0.; 3], [0., 1., 0.], [-1.; 3], [1000.; 3]).is_none());
        // 8 projected corners produce a 2D box enclosing every projected corner.
        let cam = front_cam();
        let corners = vehicle_corners(
            [0.0, 20.0, 0.0],
            [0.0, 1.0, 0.0],
            [-1.0, -2.0, 0.0],
            [1.0, 2.0, 1.5],
        )
        .unwrap();
        let box2d = project_points(&cam, 16.0 / 9.0, 1920.0, 1080.0, &corners, 0.0).unwrap();
        for c in corners {
            let (nx, ny) = project(&cam, 16.0 / 9.0, c).unwrap();
            let (px, py) = (nx * 1920.0, ny * 1080.0);
            assert!(px >= box2d.left && px <= box2d.right && py >= box2d.top && py <= box2d.bottom);
        }
    }

    #[test]
    fn distance_fade_and_health_bars() {
        assert_eq!(distance_fade(0.0, 100.0), 1.0);
        assert_eq!(distance_fade(40.0, 100.0), 1.0);
        assert!((distance_fade(70.0, 100.0) - 0.675).abs() < 1e-5);
        assert_eq!(distance_fade(100.0, 100.0), 0.35);
        assert_eq!(distance_fade(200.0, 100.0), 0.35);
        assert_eq!(distance_fade(f32::NAN, 100.0), 0.0);
        assert!(distance_fade(41.0, 100.0) > distance_fade(42.0, 100.0));
        assert_eq!(health_colour(f32::NAN), HEALTH_RED);
        assert_eq!(health_colour(-1.0), HEALTH_RED);
        assert_eq!(health_colour(0.0), HEALTH_RED);
        assert_eq!(health_colour(0.5), HEALTH_AMBER);
        assert_eq!(health_colour(1.0), HEALTH_GREEN);
        assert_eq!(health_colour(2.0), HEALTH_GREEN);
        let q = health_colour(0.25);
        assert_ne!(q, HEALTH_RED);
        assert_ne!(q, HEALTH_AMBER);
        // Green rises monotonically from red through amber to green.
        let g = |c: u32| (c >> 8) & 0xff;
        assert!(g(health_colour(0.0)) < g(health_colour(0.5)));
        assert!(g(health_colour(0.5)) < g(health_colour(1.0)));
        assert!(g(health_colour(0.25)) > g(HEALTH_RED) && g(health_colour(0.25)) < g(HEALTH_AMBER));
        assert_eq!(bar_fill_height(100.0, 0.5), 50.0);
        assert_eq!(bar_fill_height(100.0, 0.0), 0.0);
        assert_eq!(bar_fill_height(100.0, 2.0), 100.0);
        assert_eq!(bar_fill_height(100.0, f32::NAN), 0.0);
        assert_eq!(bar_fill_height(-1.0, 0.5), 0.0);
    }

    #[test]
    fn labels_and_tone_colours() {
        let ped = ped_marker(true);
        let car = vehicle_marker();
        assert_eq!(label_text(&ped, 0), None);
        assert_eq!(label_text(&ped, 1).as_deref(), Some("10 m"));
        assert_eq!(label_text(&ped, 2).as_deref(), Some("Ped · 10 m"));
        assert_eq!(label_text(&car, 2).as_deref(), Some("Furia · 14 m"));
        assert_ne!(tone_colour(Tone::Hostile), tone_colour(Tone::Police));
        assert_ne!(tone_colour(Tone::Police), tone_colour(Tone::Friendly));
        assert_ne!(tone_colour(Tone::Friendly), tone_colour(Tone::Other));
        assert_eq!(tone_colour(Tone::Other), 0xffffff);
    }

    #[test]
    fn layer_draws_clean_boxes_bars_and_labels() {
        let cam = front_cam();
        let settings = EspSettings {
            enabled: 1,
            show: 2,
            range: 2,
            health_bar: 1,
            labels: 2,
            colour: 0,
        };
        let markers = [ped_marker(true), vehicle_marker()];
        let layer = build_entities_layer(&settings, &cam, 16.0 / 9.0, &markers, 1920.0, 1080.0);
        assert!(layer.dynamic);
        assert_eq!(layer.id, ESP_LAYER_ID);
        let mut boxes = Vec::new();
        let mut texts = Vec::new();
        for s in &layer.shapes {
            match s {
                Shape::Box(r, radius, colour, alpha, stroke) => {
                    boxes.push((*r, *radius, *colour, *alpha, *stroke));
                }
                Shape::OverlayText(t, ..) => texts.push(t.clone()),
                _ => {}
            }
        }
        assert!(texts.iter().any(|t| t == "Ped · 10 m"));
        assert!(texts.iter().any(|t| t == "Furia · 14 m"));
        // Box outline is 1 px dark behind a 1.5 px accent line, radius 0.
        assert!(boxes.iter().any(|(_, r, c, a, w)| *r == 0.0 && *c == crate::core::ui::PINK && *w == 1.5 && *a > 0.9));
        assert!(boxes.iter().any(|(_, r, c, a, w)| *r == 0.0 && *c == 0 && *w == 3.5 && (*a - 0.55).abs() < 0.05));
        // Health bars: track/outline/fill shapes exist in green/amber/red and blue armour.
        assert!(boxes.iter().any(|(_, _, c, _, w)| *c == ARMOUR_BLUE && *w == 0.0));
        assert!(boxes.iter().any(|(_, _, c, a, w)| *c == 0 && *w == 0.0 && (*a - TRACK_ALPHA).abs() < 0.06));
        let fills: Vec<u32> = boxes
            .iter()
            .filter(|(_, _, c, _, w)| *w == 0.0 && *c != 0)
            .map(|(_, _, c, _, _)| *c)
            .collect();
        assert!(fills.contains(&ARMOUR_BLUE));
        assert!(fills.contains(&health_colour(35.0 / 200.0)));
        assert!(fills.contains(&health_colour(620.0 / 1000.0)));
        // Health Bar Off removes the bars.
        let no_bars = EspSettings { health_bar: 0, ..settings };
        let layer = build_entities_layer(&no_bars, &cam, 16.0 / 9.0, &markers, 1920.0, 1080.0);
        let no_bar_fills = layer.shapes.iter().filter(|s| {
            matches!(s, Shape::Box(_, _, c, _, 0.0) if *c != 0)
        }).count();
        assert!(no_bar_fills == 0);
        // Labels Off removes text.
        let no_labels = EspSettings { labels: 0, ..settings };
        let layer = build_entities_layer(&no_labels, &cam, 16.0 / 9.0, &markers, 1920.0, 1080.0);
        assert!(!layer.shapes.iter().any(|s| matches!(s, Shape::OverlayText(..))));
        // Labels Name shows only the name.
        assert_eq!(label_text(&markers[0], 3).as_deref(), Some("Ped"));
        assert_eq!(label_text(&markers[1], 3).as_deref(), Some("Furia"));
        // Behind-camera marker is skipped.
        let mut behind = ped_marker(false);
        behind.pos = [0.0, -10.0, 0.0];
        for b in &mut behind.bounds {
            b[1] = -10.0;
        }
        let layer = build_entities_layer(&settings, &cam, 16.0 / 9.0, &[behind], 1920.0, 1080.0);
        assert!(!layer.shapes.iter().any(|s| matches!(s, Shape::OverlayText(..))));
    }

    #[test]
    fn nearest_cap_sorts_and_keeps_only_closest() {
        let items: Vec<(usize, f32)> = (0..70).map(|i| (i, (70 - i) as f32)).collect();
        let capped = nearest_cap(items, |x| x.1, 64);
        assert_eq!(capped.len(), 64);
        assert!(capped.windows(2).all(|w| w[0].1 <= w[1].1));
        assert_eq!(capped[0], (69, 1.0));
        assert_eq!(capped[63], (6, 64.0));
        let bad = vec![(1, f32::NAN), (2, 5.0), (3, 1.0)];
        assert_eq!(nearest_cap(bad, |x| x.1, 10), vec![(3, 1.0), (2, 5.0)]);
        assert!(nearest_cap(vec![(1, 1.0)], |x| x.1, 0).is_empty());
    }

    #[test]
    fn ini_parse_clamps_and_ignores_old_keys() {
        assert_eq!(parse_ini("EspEnabled", "1"), Some((0, 1)));
        assert_eq!(parse_ini("espshow", "99"), Some((1, 2)));
        assert_eq!(parse_ini("EspRange", "5"), Some((2, 4)));
        assert_eq!(parse_ini("EspHealthBar", "1"), Some((3, 1)));
        assert_eq!(parse_ini("EspLabels", "2"), Some((4, 2)));
        assert_eq!(parse_ini("EspColour", "1"), Some((5, 1)));
        for old in ["EspMode", "EspBoxStyle", "EspBoxProportions", "EspColours", "EspTheme"] {
            assert_eq!(parse_ini(old, "1"), None, "{old} must be ignored");
        }
        assert_eq!(parse_ini("EspRange", "-1"), None);
        assert_eq!(parse_ini("Traffic", "1"), None);
        let s = EspSettings::from_slice(&[9, 9, 9, 9, 9, 9]);
        assert_eq!((s.enabled, s.show, s.range, s.health_bar, s.labels, s.colour), (1, 0, 4, 1, 1, 0));
        let d = EspSettings::default();
        assert_eq!((d.enabled, d.show, d.range, d.health_bar, d.labels, d.colour), (0, 2, 2, 1, 2, 0));
        assert!(!d.active());
        assert_eq!(d.range_m(), 100.0);
        assert_eq!(d.show_label(), "People & Vehicles");
        assert_eq!(d.labels_label(), "Name & Distance");
        assert_eq!(d.colour_label(), "Menu");
        for slot in 0..6 {
            assert_eq!(choice_count(slot), LIMITS[slot]);
        }
    }

    #[test]
    fn config_pack_distinguishes_each_field() {
        let base = EspSettings::default();
        assert_eq!(base.pack(), EspSettings::default().pack());
        let counts = [2usize, 3, 5, 2, 3, 3];
        for i in 0..6 {
            let mut v = DEFAULTS;
            v[i] = (v[i] + 1) % counts[i];
            assert_ne!(base.pack(), EspSettings::from_slice(&v).pack(), "slot {i}");
        }
    }

    #[test]
    fn mock_frame_has_three_people_and_a_vehicle() {
        let layers = mock_frame_layers(1280, 720, false, 0);
        assert_eq!(layers.len(), 2);
        let texts: Vec<&str> = layers[1]
            .shapes
            .iter()
            .filter_map(|s| match s {
                Shape::OverlayText(t, ..) => Some(t.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(texts.len(), 4, "{texts:?}");
        assert_eq!(texts.iter().filter(|t| t.starts_with("Ped · ")).count(), 3);
        assert!(texts.iter().any(|t| t.starts_with("Furia · ")));
        assert!(layers[1].shapes.iter().any(|s| matches!(s, Shape::Box(_, _, c, _, 0.0) if *c == ARMOUR_BLUE)));
    }

    #[test]
    fn bone_names_match_gta_vi_human_rig() {
        // Extracted ambient_femalebody.zft / ambient_malebody.zft both carry
        // SKEL_Neck1 (no SKEL_Neck_1), which is what broke every ped fit.
        assert_eq!(BONE_NAMES[0], "SKEL_Head");
        assert_eq!(BONE_NAMES[1], "SKEL_Neck1");
        assert!(!BONE_NAMES.contains(&"SKEL_Neck_1"));
        assert_eq!(BONE_NAMES[2], "SKEL_L_Hand");
        assert_eq!(BONE_NAMES[3], "SKEL_R_Hand");
        assert_eq!(BONE_NAMES[4], "SKEL_L_Foot");
        assert_eq!(BONE_NAMES[5], "SKEL_R_Foot");
        assert_eq!(BONE_NAMES[6], "SKEL_Pelvis");
        assert_eq!(REQUIRED_BONES, [0, 4, 5]);
        let h = crate::vehicle_tools::garage::owner::joaat;
        assert_eq!(h(BONE_NAMES[0]), 0x34c5_3e77); // engine immediate at 0x2ef950
        assert_eq!(h(BONE_NAMES[1]), 0x5f05_7d66);
        assert_ne!(h(BONE_NAMES[1]), h("SKEL_Neck_1"));
        assert_eq!(h(BONE_NAMES[6]), 0x8133_de19); // engine immediate at 0x2efb93
    }

    #[test]
    fn fallback_human_box_sits_on_ground_around_root() {
        // Rest skeleton: root/pelvis is 1.0 m above PH_L_GroundReference,
        // SKEL_Head +0.555, SKEL_L_Foot -0.920, toe -0.969.
        let root = [5.0f32, -3.0, 1.0];
        let corners = human_corners(root);
        assert_eq!(corners.len(), 8);
        let min_x = corners.iter().map(|p| p[0]).fold(f32::MAX, f32::min);
        let max_x = corners.iter().map(|p| p[0]).fold(f32::MIN, f32::max);
        let min_y = corners.iter().map(|p| p[1]).fold(f32::MAX, f32::min);
        let max_y = corners.iter().map(|p| p[1]).fold(f32::MIN, f32::max);
        let min_z = corners.iter().map(|p| p[2]).fold(f32::MAX, f32::min);
        let max_z = corners.iter().map(|p| p[2]).fold(f32::MIN, f32::max);
        assert!((min_z - 0.0).abs() < 1e-5, "bottom must be on the ground");
        assert!((max_z - 1.8).abs() < 1e-5, "height 1.8 m");
        assert!((max_z - min_z - PED_FALLBACK_HEIGHT).abs() < 1e-5);
        assert!((min_x - (5.0 - PED_FALLBACK_HALF_WIDTH)).abs() < 1e-5);
        assert!((max_x - (5.0 + PED_FALLBACK_HALF_WIDTH)).abs() < 1e-5);
        assert!((min_y - (-3.0 - PED_FALLBACK_HALF_WIDTH)).abs() < 1e-5);
        assert!((max_y - (-3.0 + PED_FALLBACK_HALF_WIDTH)).abs() < 1e-5);
        // Real skeleton rest points relative to the root lie inside the box.
        for p in [
            [root[0], root[1], root[2] + 0.555], // SKEL_Head
            [root[0], root[1], root[2]],         // pelvis/root
            [root[0] + 0.1485, root[1], root[2] - 0.9199], // SKEL_L_Foot
            [root[0] - 0.153, root[1], root[2] - 0.969],   // SKEL_R_Toe0
        ] {
            assert!(p[0] >= min_x && p[0] <= max_x);
            assert!(p[1] >= min_y && p[1] <= max_y);
            assert!(p[2] >= min_z && p[2] <= max_z, "{p:?}");
        }
        // Non-finite root is sanitised instead of skipping the ped.
        let safe = human_corners([f32::NAN, 0.0, 1.0]);
        assert!(safe.iter().all(|p| p.iter().all(|v| v.is_finite())));
    }

    #[test]
    fn fallback_box_projects_over_the_person() {
        let mut cam = front_cam();
        cam.pos = [0.0, 0.0, 1.7]; // standing eye height
        let root = [0.0, 10.0, 1.0]; // standing on z = 0
        let corners = human_corners(root);
        let b = project_points(&cam, 16.0 / 9.0, 1920.0, 1080.0, &corners, 0.0).unwrap();
        // The 2D bounds come from the near corners (y = 10 - half width).
        let near = 10.0 - PED_FALLBACK_HALF_WIDTH;
        let (_, ny_top) = project(&cam, 16.0 / 9.0, [0.0, near, PED_FALLBACK_HEIGHT]).unwrap();
        let (_, ny_bottom) = project(&cam, 16.0 / 9.0, [0.0, near, 0.0]).unwrap();
        let expect_top = ny_top * 1080.0;
        let expect_bottom = ny_bottom * 1080.0;
        assert!((b.top - expect_top).abs() < 1e-3, "{} vs {expect_top}", b.top);
        assert!((b.bottom - expect_bottom).abs() < 1e-3, "{} vs {expect_bottom}", b.bottom);
        assert!(b.top < b.bottom);
        // Root/pelvis (1 m above ground) and head bone (-1.0 + 0.555 -> 1.555? root+0.555)
        // both project inside the box.
        let (_, root_y) = project(&cam, 16.0 / 9.0, root).unwrap();
        let root_py = root_y * 1080.0;
        assert!(root_py > b.top && root_py < b.bottom);
        let (_, ground_y) = project(&cam, 16.0 / 9.0, [0.0, 10.0, 0.0]).unwrap();
        // Box reaches the ground (bottom is at/below the centre ground point,
        // never floating above it) and reaches head height.
        assert!(b.bottom > ground_y * 1080.0);
        let min_z = corners.iter().map(|p| p[2]).fold(f32::MAX, f32::min);
        assert!((min_z - 0.0).abs() < 1e-5);
        let head_top = root[2] + 0.8;
        let (_, head_y) = project(&cam, 16.0 / 9.0, [0.0, 10.0, head_top]).unwrap();
        assert!(b.top < head_y * 1080.0);
    }

    #[test]
    fn dims_plausibility_and_ped_fit_order() {
        let min = [-0.35f32, -0.35, -1.0];
        let max = [0.35f32, 0.35, 0.85];
        assert!(ped_dims_plausible(min, max));
        // Ground-origin bounds would float when anchored at the root.
        assert!(!ped_dims_plausible([-0.35, -0.35, 0.0], [0.35, 0.35, 1.8]));
        // Too-high origin floats above the ground and misses the legs.
        assert!(!ped_dims_plausible([-0.35, -0.35, -0.5], [0.35, 0.35, 1.3]));
        assert!(!ped_dims_plausible(min, [0.35, 0.35, 100.0]));
        assert!(!ped_dims_plausible(min, [0.05, 0.05, 0.05]));
        assert!(!ped_dims_plausible(max, min));
        assert!(!ped_dims_plausible([f32::NAN, -0.35, -1.0], max));
        assert!(!ped_dims_plausible([-0.35, -0.35, -1.0], [f32::INFINITY, 0.35, 0.85]));
        let pos = [1.0f32, 10.0, 1.0];
        let bones = ([[7.0f32; 3]; MAX_BOUND_POINTS], 7u8);
        let dims = (
            vehicle_corners(pos, [0.0, 1.0, 0.0], min, max).unwrap(),
            8u8,
        );
        let (fit, _, len) = select_ped_fit(Some(bones), Some(dims), pos);
        assert_eq!(fit, Fit::Bones);
        assert_eq!(len, 7);
        let (fit, b, len) = select_ped_fit(None, Some(dims), pos);
        assert_eq!((fit, len), (Fit::Dims, 8));
        let lo = b.iter().map(|p| p[2]).fold(f32::MAX, f32::min);
        let hi = b.iter().map(|p| p[2]).fold(f32::MIN, f32::max);
        assert!((lo - 0.0).abs() < 1e-4);
        assert!((hi - 1.85).abs() < 1e-4);
        let (fit, b, len) = select_ped_fit(None, None, pos);
        assert_eq!((fit, len), (Fit::Fallback, 8));
        assert_eq!(b, human_corners(pos));
        assert!(b.iter().all(|p| p.iter().all(|v| v.is_finite())));
        assert_eq!(fit_label(Fit::Bones), "bones");
        assert_eq!(fit_label(Fit::Dims), "dims");
        assert_eq!(fit_label(Fit::Fallback), "fallback");
        assert_eq!(fit_counts_text(2, 1, 3), "bones=2 dims=1 fallback=3");
    }

    #[test]
    fn bone_readback_validation_and_diag_rate_limit() {
        let root = [10.0f32, 20.0, 1.0];
        let good = [root[0], root[1], root[2] - 0.9];
        let raw = [
            (good[0].to_bits() as u64) | ((good[1].to_bits() as u64) << 32),
            good[2].to_bits() as u64,
        ];
        assert_eq!(bone_pos_problem(raw, good, root), None);
        assert_eq!(bone_pos_problem([0, 0], [0.0; 3], root), Some("zero_readback"));
        assert_eq!(
            bone_pos_problem(raw, [f32::NAN, 0.0, 0.0], root),
            Some("nonfinite_or_huge")
        );
        assert_eq!(
            bone_pos_problem(raw, [100.0, 0.0, 0.0], root),
            Some("far_from_root")
        );
        // Rate limiter: first line, then suppressed until the interval elapses.
        assert!(diag_due(None, 1_000, DIAG_INTERVAL_MS));
        assert!(!diag_due(Some(1_000), 1_500, DIAG_INTERVAL_MS));
        assert!(!diag_due(Some(1_000), 10_999, DIAG_INTERVAL_MS));
        assert!(diag_due(Some(1_000), 11_000, DIAG_INTERVAL_MS));
        assert!(diag_due(Some(u64::MAX), u64::MAX, DIAG_INTERVAL_MS));
    }

    #[test]
    fn projection_reason_reports_failed_step() {
        let cam = front_cam();
        assert_eq!(
            project_reason(&cam, 16.0 / 9.0, [0.0, 10.0, 0.0]),
            Ok((0.5, 0.5))
        );
        assert_eq!(
            project_reason(&cam, 16.0 / 9.0, [0.0, -10.0, 0.0]),
            Err("behind_near")
        );
        assert_eq!(
            project_reason(&cam, 16.0 / 9.0, [f32::NAN, 1.0, 0.0]),
            Err("bad_input")
        );
        assert_eq!(
            project_reason(&cam, 0.0, [0.0, 10.0, 0.0]),
            Err("bad_input")
        );
        let mut bad = cam;
        bad.fov_deg = 0.0;
        assert_eq!(
            project_reason(&bad, 16.0 / 9.0, [0.0, 10.0, 0.0]),
            Err("bad_fov")
        );
        let mut bad_pos = cam;
        bad_pos.pos[0] = f32::NAN;
        assert_eq!(
            project_reason(&bad_pos, 16.0 / 9.0, [0.0, 10.0, 0.0]),
            Err("bad_camera_pos")
        );
        // Full point-set helper names bad counts and passes constraints through.
        let pts = [[0.0f32, 10.0, 0.0], [0.0, 10.0, 1.8]];
        assert!(project_points_reason(&cam, 16.0 / 9.0, 1920.0, 1080.0, &pts, 0.0).is_ok());
        assert_eq!(
            project_points_reason(&cam, 16.0 / 9.0, 1920.0, 1080.0, &[], 0.0),
            Err("bad_point_count")
        );
        assert_eq!(
            project_points_reason(&cam, 16.0 / 9.0, 1920.0, 1080.0, &[[0.0, -1.0, 0.0]], 0.0),
            Err("behind_near")
        );
    }
}
