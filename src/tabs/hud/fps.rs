//! Game FPS sampler (hook-free via `GET_FRAME_COUNT` on the ViceHook script fiber)
//! and Direct2D overlay badge renderer in the menu's GTA VI Art Deco style.

use crate::core::ui::{Face, Layer};
use crate::menu::Menu;
use crate::tabs::hud::Position;
use std::collections::VecDeque;
use std::sync::{
    Mutex, OnceLock,
    atomic::{AtomicBool, AtomicU8, Ordering},
};
use std::time::Instant;
use windows::Win32::{Foundation::HMODULE, System::LibraryLoader::GetProcAddress};
use windows::core::s;

/// `GET_FRAME_COUNT` native hash (GTA VI build 1.0.2.1; also verified in `tabs::world::game`).
/// Returns `fwTimer::sm_frameCount`, which increments by 1 on every rendered game frame
/// regardless of ViceHook fiber tick cadence or slow-motion time scale.
pub(crate) const GET_FRAME_COUNT: u64 = 0x030EFF3E882056A7;

/// Distinct dynamic overlay layer ID (ESP uses 900).
pub(crate) const HUD_FPS_LAYER_ID: usize = 901;

/// Rolling average window (~0.5 s) for smoothing frame-to-frame jitter.
pub(crate) const WINDOW_MS: u64 = 500;
/// Minimum elapsed sample span before publishing the first reading after enable/resume.
pub(crate) const MIN_SPAN_MS: u64 = 250;
/// Display text update throttle (~3.3 Hz; within 2-4 updates/second).
pub(crate) const PUBLISH_INTERVAL_MS: u64 = 300;
/// Gap threshold (e.g. pause menu or loading screen) that resets the rolling window.
pub(crate) const GAP_RESET_MS: u64 = 1500;
/// Staleness threshold after which the overlay displays "--" while paused/loading.
pub(crate) const STALE_MS: u64 = 1500;
const MAX_SAMPLES: usize = 256;

// --- Design metrics (scaled by screen scale * MenuScale) ---------------------

const BADGE_W: f32 = 114.0;
const BADGE_H: f32 = 40.0;
const INSET_DESIGN: f32 = 36.0;
const PLATE_COLOR: u32 = 0x160e1c;
const PLATE_ALPHA: f32 = 0.62;
const BORDER_COLOR: u32 = 0xf9f9f9;
const BORDER_ALPHA: f32 = 0.18;
const VALUE_COLOR: u32 = 0xf9f9f9;
const VALUE_ALPHA: f32 = 0.96;
const LABEL_COLOR: u32 = 0xd6cfe0;
const LABEL_ALPHA: f32 = 0.76;

// --- Pure FPS sampler --------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Sample {
    at_ms: u64,
    frame: u32,
}

/// Pure, time-based game FPS averager + display throttler.
#[derive(Clone, Debug, Default)]
pub(crate) struct FpsSampler {
    samples: VecDeque<Sample>,
    last_publish_ms: Option<u64>,
    published: Option<u32>,
}

impl FpsSampler {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn reset(&mut self) {
        self.samples.clear();
        self.last_publish_ms = None;
        self.published = None;
    }

    /// Feeds one `(now_ms, frame_count)` observation from `GET_FRAME_COUNT`.
    /// Returns `Some(fps)` only when a new throttled display value should be published.
    pub(crate) fn record(&mut self, now_ms: u64, frame: u32) -> Option<u32> {
        if let Some(last) = self.samples.back().copied() {
            if now_ms < last.at_ms || now_ms.saturating_sub(last.at_ms) > GAP_RESET_MS {
                self.reset();
            } else if frame == last.frame {
                // Same engine frame sampled twice: wait for the next frame.
                return None;
            }
        }
        if self.samples.len() >= MAX_SAMPLES {
            self.samples.pop_front();
        }
        self.samples.push_back(Sample { at_ms: now_ms, frame });

        while self.samples.len() > 2
            && now_ms.saturating_sub(self.samples[1].at_ms) >= WINDOW_MS
        {
            self.samples.pop_front();
        }

        let oldest = self.samples.front().copied()?;
        let span_ms = now_ms.saturating_sub(oldest.at_ms);
        if span_ms < MIN_SPAN_MS {
            return None;
        }
        let delta_frames = frame.wrapping_sub(oldest.frame);
        let fps = ((delta_frames as f64) * 1000.0 / (span_ms as f64))
            .round()
            .clamp(0.0, 9999.0) as u32;

        let due = match self.last_publish_ms {
            None => true,
            Some(prev) => now_ms.saturating_sub(prev) >= PUBLISH_INTERVAL_MS,
        };
        if !due {
            return None;
        }
        self.last_publish_ms = Some(now_ms);
        self.published = Some(fps);
        Some(fps)
    }

    /// Current display value at `now_ms`, or `None` if warming up or stale (paused/loading).
    pub(crate) fn display_at(&self, now_ms: u64) -> Option<u32> {
        let last = self.samples.back()?.at_ms;
        if now_ms < last || now_ms.saturating_sub(last) > STALE_MS {
            return None;
        }
        self.published
    }
}

// --- Live ViceHook native bridge ---------------------------------------------

struct NativeApi {
    init: unsafe extern "C-unwind" fn(u64),
    call: unsafe extern "C-unwind" fn() -> *const u64,
    has_frame_count: bool,
}

const SOURCE_PENDING: u8 = 0;
const SOURCE_OK: u8 = 1;
const SOURCE_UNAVAILABLE: u8 = 2;

static API: OnceLock<NativeApi> = OnceLock::new();
static SOURCE_STATE: AtomicU8 = AtomicU8::new(SOURCE_PENDING);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static EPOCH: OnceLock<Instant> = OnceLock::new();
static SAMPLER: OnceLock<Mutex<FpsSampler>> = OnceLock::new();

fn elapsed_ms() -> u64 {
    EPOCH.get_or_init(Instant::now).elapsed().as_millis() as u64
}

fn sampler() -> &'static Mutex<FpsSampler> {
    SAMPLER.get_or_init(|| Mutex::new(FpsSampler::new()))
}

pub(crate) fn set_active(on: bool) {
    let prev = ACTIVE.swap(on, Ordering::AcqRel);
    if prev != on
        && let Ok(mut s) = sampler().lock()
    {
        s.reset();
    }
}

pub(crate) fn source_name() -> &'static str {
    match SOURCE_STATE.load(Ordering::Acquire) {
        SOURCE_OK => "GET_FRAME_COUNT",
        SOURCE_UNAVAILABLE => "GET_FRAME_COUNT(unavailable)",
        _ => "GET_FRAME_COUNT(pending)",
    }
}

/// Resolves `GET_FRAME_COUNT` from ViceHook on fiber startup (no hooks, no patches).
pub(crate) fn init_fiber(vh: HMODULE) {
    if API.get().is_some() {
        return;
    }
    unsafe {
        macro_rules! export {
            ($name:literal, $ty:ty) => {
                GetProcAddress(vh, s!($name)).map(|f| std::mem::transmute::<_, $ty>(f))
            };
        }
        let (Some(init), Some(call), Some(exists)) = (
            export!("nativeInit", unsafe extern "C-unwind" fn(u64)),
            export!("nativeCall", unsafe extern "C-unwind" fn() -> *const u64),
            export!("nativeExists", unsafe extern "C-unwind" fn(u64) -> u8),
        ) else {
            SOURCE_STATE.store(SOURCE_UNAVAILABLE, Ordering::Release);
            crate::log("hud: fps source=GET_FRAME_COUNT result=unavailable reason=missing_vicehook_exports");
            return;
        };
        let has_frame_count = exists(GET_FRAME_COUNT) != 0;
        let _ = API.set(NativeApi {
            init,
            call,
            has_frame_count,
        });
        if has_frame_count {
            SOURCE_STATE.store(SOURCE_OK, Ordering::Release);
            crate::log("hud: fps source=GET_FRAME_COUNT hash=0x030EFF3E882056A7 result=ok");
        } else {
            SOURCE_STATE.store(SOURCE_UNAVAILABLE, Ordering::Release);
            crate::log("hud: fps source=GET_FRAME_COUNT hash=0x030EFF3E882056A7 result=unavailable reason=native_missing");
        }
    }
}

/// Called on the ViceHook script fiber. Cheaply no-ops when the FPS overlay is off.
pub(crate) fn tick() {
    if !ACTIVE.load(Ordering::Acquire) {
        return;
    }
    let Some(api) = API.get() else {
        return;
    };
    if !api.has_frame_count {
        return;
    }
    let frame = unsafe {
        (api.init)(GET_FRAME_COUNT);
        let p = (api.call)();
        if p.is_null() {
            return;
        }
        (*p) as u32
    };
    let now_ms = elapsed_ms();
    if let Ok(mut s) = sampler().lock() {
        let _ = s.record(now_ms, frame);
    }
}

/// Reads the current integer game FPS for the UI thread. Uses the sampler's
/// own freshness check so a paused/loading game shows "--" instead of the
/// last value while the fiber keeps ticking.
pub(crate) fn current_fps() -> Option<u32> {
    let now_ms = elapsed_ms();
    let s = sampler().lock().ok()?;
    s.display_at(now_ms)
}

// --- Overlay layout & Direct2D layer builder ---------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BadgeRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub scale: f32,
}

/// Computes the badge rectangle in absolute client pixels, matching menu DPI/MenuScale
/// scaling and staying cleanly inset from the screen corner (and above the open menu).
pub(crate) fn badge_rect(
    client_w: f32,
    client_h: f32,
    menu_scale: crate::menu::MenuScale,
    position: Position,
) -> BadgeRect {
    let base = (client_h / 1080.0).min(client_w / 600.0).max(0.2);
    let scale = (base * menu_scale.factor()).max(0.2);
    let w = (BADGE_W * scale).round().max(48.0);
    let h = (BADGE_H * scale).round().max(18.0);
    let inset = (INSET_DESIGN * scale).round();
    let x = match position {
        Position::TopLeft => inset.min((client_w - w).max(0.0)),
        Position::TopRight => (client_w - inset - w).max(0.0),
    };
    let y = inset.min((client_h - h).max(0.0));
    BadgeRect { x, y, w, h, scale }
}

/// Builds the compact GTA VI Art Deco FPS overlay layer for a given reading.
pub(crate) fn build_layer_with_value(
    client_w: f32,
    client_h: f32,
    menu_scale: crate::menu::MenuScale,
    position: Position,
    fps: Option<u32>,
) -> Layer {
    let r = badge_rect(client_w, client_h, menu_scale, position);
    let s = r.scale;
    let mut layer = Layer::overlay_at(HUD_FPS_LAYER_ID, r.x, r.y, r.w, r.h);
    let radius = (4.0 * s).clamp(2.0, 6.0);
    layer.overlay_fill(0.0, 0.0, r.w, r.h, radius, PLATE_COLOR, PLATE_ALPHA);
    layer.overlay_frame(
        0.5,
        0.5,
        (r.w - 1.0).max(1.0),
        (r.h - 1.0).max(1.0),
        radius,
        BORDER_COLOR,
        BORDER_ALPHA,
        1.0,
    );
    let value_text = match fps {
        Some(v) => v.to_string(),
        None => "--".to_string(),
    };
    let cy = r.h * 0.5;
    layer.hud_text(
        &value_text,
        Face::Badge,
        10.0 * s,
        cy - 0.5 * s,
        24.0 * s,
        56.0 * s,
        VALUE_COLOR,
        VALUE_ALPHA,
        true,
        true,
    );
    layer.hud_text(
        "FPS",
        Face::Title,
        73.0 * s,
        cy + 2.0 * s,
        14.5 * s,
        34.0 * s,
        LABEL_COLOR,
        LABEL_ALPHA,
        false,
        false,
    );
    layer
}

/// Builds the live FPS overlay layer when enabled on `Menu`.
pub(crate) fn build_layer(m: &Menu, client_w: f32, client_h: f32) -> Option<Layer> {
    if !m.tabs.hud.fps_enabled {
        return None;
    }
    let reading = if m.live { current_fps() } else { Some(60) };
    Some(build_layer_with_value(
        client_w,
        client_h,
        m.menu_scale,
        m.tabs.hud.position,
        reading,
    ))
}
