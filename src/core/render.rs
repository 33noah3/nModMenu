use crate::{menu::*, ui::*};
use std::{path::Path, time::Instant};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{Common::*, *},
            Direct3D::*,
            Direct3D11::*,
            DirectComposition::*,
            DirectWrite::*,
            Dxgi::{Common::*, *},
            Imaging::*,
        },
        System::Com::*,
    },
    core::*,
};
use windows_numerics::Matrix3x2;
fn transform(s: f32, x: f32, y: f32) -> Matrix3x2 {
    Matrix3x2 {
        M11: s,
        M12: 0.,
        M21: 0.,
        M22: s,
        M31: x,
        M32: y,
    }
}
pub unsafe fn shots(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir).map_err(|_| Error::from(E_FAIL))?;
    let wic: IWICImagingFactory =
        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
    let d2: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
    let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
    let fonts = Fonts::shared(&dw);
    if !fonts.embedded() {
        eprintln!("preview: embedded fonts unavailable, using installed fonts");
    }
    let shots = crate::tabs::shots();
    for shot in &shots {
        // Render immediately after setup: tab shots share thumb overrides across shots.
        let mut keyboard = Menu::fake();
        (shot.setup)(&mut keyboard);
        // "scale-*" shots show the real overlay size; all others stay at design size.
        let s = if shot.name.starts_with("scale-") { keyboard.menu_scale.factor() } else { 1. };
        render_shot(shot.name, &keyboard, s, dir, &wic, &d2, &dw, &fonts)?;
        let mut pad = keyboard;
        pad.using_pad = true;
        render_shot(&format!("{}-pad", shot.name), &pad, s, dir, &wic, &d2, &dw, &fonts)?;
    }
    // Full-frame tab previews (mock ESP overlay etc.) at their own size.
    for frame in crate::tabs::frame_shots() {
        for (theme, dark) in [("bright", false), ("dark", true)] {
            let layers = (frame.build)(frame.width, frame.height, dark);
            render_frame_shot(
                &format!("{}-{theme}", frame.name),
                frame.width,
                frame.height,
                layers,
                dir,
                &wic,
                &d2,
                &dw,
                &fonts,
            )?;
        }
    }
    // Pad combo variants: every Controller Open combo on the first demo page.
    if let Some(first) = shots.first() {
        for (tag, combo) in [
            ("rbright", crate::pad::PadCombo::RbRight),
            ("lbrb", crate::pad::PadCombo::LbRb),
            ("lsrs", crate::pad::PadCombo::LsRs),
            ("rbleft", crate::pad::PadCombo::RbLeft),
            ("off", crate::pad::PadCombo::Off),
        ] {
            let mut m = Menu::fake();
            (first.setup)(&mut m);
            m.using_pad = true;
            m.pad_combo = combo;
            render_shot(
                &format!("pad-combo-{tag}"),
                &m,
                1.,
                dir,
                &wic,
                &d2,
                &dw,
                &fonts,
            )?;
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
unsafe fn render_shot(
    name: &str,
    m: &Menu,
    s: f32,
    dir: &Path,
    wic: &IWICImagingFactory,
    d2: &ID2D1Factory,
    dw: &IDWriteFactory,
    fonts: &Fonts,
) -> Result<()> {
    let full = crate::tabs::weapons::workbench_page(m.page);
    let (px_w, px_h) = if full {
        if name.starts_with("workbench-uw") { (2560, 1080) }
        else if name.starts_with("workbench-fhd") { (1920, 1080) }
        else if name.starts_with("workbench-wide") { (2100, 900) }
        else if name.starts_with("workbench-compact") { (1280, 960) }
        else { (1600, 900) }
    } else {
        (((W + 80.) * s).ceil() as u32, ((height(m) + 80.) * s).ceil() as u32)
    };
    let s = if full { workbench::scale(px_w as f32, px_h as f32) } else { s };
    let margin = if full { 0. } else { 40. };
    for (theme, c) in [("bright", 0.9), ("dark", 0.04)] {
        let bmp = wic.CreateBitmap(
            px_w,
            px_h,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapCacheOnLoad,
        )?;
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
        rt.Clear(Some(&D2D1_COLOR_F {
            r: c,
            g: c,
            b: c,
            a: 1.,
        }));
        let mut layers = if full {
            let demo = ["workbench-de", "workbench-en", "workbench-wide", "workbench-compact",
                "workbench-fhd", "workbench-uw", "workbench-ps", "workbench-finish",
                "workbench-paletten", "workbench-modify"]
                .iter().any(|prefix| name.starts_with(prefix));
            workbench::layout(m, "F2", px_w as f32 / s, px_h as f32 / s, demo)
        } else { scene(m, "F2") };
        layers.sort_by_key(draw_order);
        for layer in layers {
            rt.SetTransform(&transform(s, (margin + layer.x) * s, (margin + layer.y) * s));
            if let Some((top, bottom)) = layer.clip {
                rt.PushAxisAlignedClip(
                    &D2D_RECT_F {
                        left: 0.,
                        top,
                        right: W,
                        bottom,
                    },
                    D2D1_ANTIALIAS_MODE_ALIASED,
                );
            }
            layer.draw(&rt, dw, fonts)?;
            if layer.clip.is_some() {
                rt.PopAxisAlignedClip();
            }
        }
        rt.EndDraw(None, None)?;
        let stream = wic.CreateStream()?;
        stream.InitializeFromFilename(
            &HSTRING::from(dir.join(format!("{name}-{theme}.png")).as_os_str()),
            GENERIC_WRITE.0,
        )?;
        let enc = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        enc.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        let mut props = None;
        enc.CreateNewFrame(&mut frame, &mut props)?;
        let f = frame.ok_or(Error::from(E_FAIL))?;
        f.Initialize(props.as_ref())?;
        f.SetSize(px_w, px_h)?;
        let mut format = GUID_WICPixelFormat32bppBGRA;
        f.SetPixelFormat(&mut format)?;
        f.WriteSource(&bmp, std::ptr::null())?;
        f.Commit()?;
        enc.Commit()?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
unsafe fn render_frame_shot(
    name: &str,
    px_w: u32,
    px_h: u32,
    layers: Vec<Layer>,
    dir: &Path,
    wic: &IWICImagingFactory,
    d2: &ID2D1Factory,
    dw: &IDWriteFactory,
    fonts: &Fonts,
) -> Result<()> {
    let bmp = wic.CreateBitmap(
        px_w,
        px_h,
        &GUID_WICPixelFormat32bppPBGRA,
        WICBitmapCacheOnLoad,
    )?;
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
    rt.Clear(Some(&D2D1_COLOR_F {
        r: 0.,
        g: 0.,
        b: 0.,
        a: 1.,
    }));
    for layer in layers {
        rt.SetTransform(&transform(1., layer.x, layer.y));
        layer.draw(&rt, dw, fonts)?;
    }
    rt.EndDraw(None, None)?;
    let stream = wic.CreateStream()?;
    stream.InitializeFromFilename(
        &HSTRING::from(dir.join(format!("{name}.png")).as_os_str()),
        GENERIC_WRITE.0,
    )?;
    let enc = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
    enc.Initialize(&stream, WICBitmapEncoderNoCache)?;
    let mut frame = None;
    let mut props = None;
    enc.CreateNewFrame(&mut frame, &mut props)?;
    let f = frame.ok_or(Error::from(E_FAIL))?;
    f.Initialize(props.as_ref())?;
    f.SetSize(px_w, px_h)?;
    let mut format = GUID_WICPixelFormat32bppBGRA;
    f.SetPixelFormat(&mut format)?;
    f.WriteSource(&bmp, std::ptr::null())?;
    f.Commit()?;
    enc.Commit()?;
    Ok(())
}

fn draw_order(layer: &Layer) -> (u8, usize) {
    match layer.role {
        LayerRole::Overlay => (0, layer.id),
        LayerRole::Frame if layer.id == 0 => (1, 0),
        LayerRole::Title => (2, 0),
        LayerRole::Body if layer.id == ID_BODY_CHROME => (3, 0),
        LayerRole::Body => (4, layer.id),
        LayerRole::Frame => (5, layer.id),
    }
}

/// Menu-open animation and in-page marker/clip/knob glide duration.
const DURATION: f32 = 0.15;

/// Subpage transition total duration (seconds): 190 ms, ease-out cubic, no bounce/overshoot.
pub(crate) const PAGE_DURATION: f32 = 0.19;
/// Incoming page horizontal travel in design pixels (scaled by menu scale).
pub(crate) const ENTER_SLIDE: f32 = 32.0;
/// Outgoing page horizontal travel in design pixels (scaled by menu scale).
pub(crate) const EXIT_SLIDE: f32 = 16.0;
/// Outgoing page fade-out duration (short so old and new lists never overlap unreadably).
pub(crate) const EXIT_FADE_DURATION: f32 = 0.070;
/// Outgoing page horizontal slide duration.
pub(crate) const EXIT_SLIDE_DURATION: f32 = 0.095;
/// Brief delay before incoming page fades in, keeping crossover crisp.
pub(crate) const ENTER_FADE_DELAY: f32 = 0.025;
/// Incoming page fade-in duration.
pub(crate) const ENTER_FADE_DURATION: f32 = 0.135;
/// Title breadcrumb crossfade timings.
pub(crate) const TITLE_OUT_DURATION: f32 = 0.070;
pub(crate) const TITLE_IN_DELAY: f32 = 0.025;
pub(crate) const TITLE_IN_DURATION: f32 = 0.120;
const MIN_INTERRUPTED_FADE: f32 = 0.025;
const VISIBLE_EPSILON: f32 = 0.01;

/// Horizontal travel direction for a page transition.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PageDirection {
    /// New page enters from the right (+x -> 0), old page exits to the left (0 -> -x).
    Forward,
    /// New page enters from the left (-x -> 0), old page exits to the right (0 -> +x).
    Backward,
}

impl PageDirection {
    pub(crate) const fn enter_sign(self) -> f32 {
        match self {
            Self::Forward => 1.0,
            Self::Backward => -1.0,
        }
    }
    pub(crate) const fn exit_sign(self) -> f32 {
        -self.enter_sign()
    }
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Forward => "forward",
            Self::Backward => "backward",
        }
    }
}

/// Maps the navigation action (or fallback page order) to slide direction.
pub(crate) fn resolve_direction(
    nav: Option<PageNav>,
    from_page: usize,
    to_page: usize,
) -> PageDirection {
    match nav {
        Some(PageNav::Enter | PageNav::SiblingNext) => PageDirection::Forward,
        Some(PageNav::Back | PageNav::SiblingPrev) => PageDirection::Backward,
        None => {
            if to_page == HOME_PAGE || to_page < from_page {
                PageDirection::Backward
            } else {
                PageDirection::Forward
            }
        }
    }
}

/// Cubic ease-out interpolation from `from` to `to` over normalized `t` in `0..=1`.
/// Monotonic with zero bounce and zero overshoot.
pub(crate) fn ease_out_cubic(from: f32, to: f32, t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    to + (from - to) * (1.0 - t).powi(3)
}

/// Single time-based ease-out cubic animation curve with optional start delay.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Curve {
    pub from: f32,
    pub to: f32,
    pub delay: f32,
    pub duration: f32,
}

impl Curve {
    pub(crate) const fn fixed(v: f32) -> Self {
        Self {
            from: v,
            to: v,
            delay: 0.0,
            duration: 0.0,
        }
    }
    pub(crate) const fn ease_out(from: f32, to: f32, delay: f32, duration: f32) -> Self {
        Self {
            from,
            to,
            delay,
            duration,
        }
    }
    pub(crate) fn total_duration(self) -> f32 {
        if self.duration <= 0.0 || self.from == self.to {
            0.0
        } else {
            self.delay + self.duration
        }
    }
    pub(crate) fn sample(self, elapsed_secs: f32) -> f32 {
        if self.duration <= 0.0 || self.from == self.to {
            return self.to;
        }
        if elapsed_secs <= self.delay {
            return self.from;
        }
        let u = ((elapsed_secs - self.delay) / self.duration).clamp(0.0, 1.0);
        ease_out_cubic(self.from, self.to, u)
    }
}

/// Curves scheduled for a single page transition.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct PageTransitionPlan {
    pub direction: PageDirection,
    pub body_in_x: Curve,
    pub body_in_opacity: Curve,
    pub body_out: Option<(Curve, Curve)>,
    pub title_in_opacity: Curve,
    pub title_out_opacity: Option<Curve>,
}

impl PageTransitionPlan {
    pub(crate) fn total_duration(&self) -> f32 {
        let mut max_d = self
            .body_in_x
            .total_duration()
            .max(self.body_in_opacity.total_duration())
            .max(self.title_in_opacity.total_duration());
        if let Some((ox, oa)) = self.body_out {
            max_d = max_d.max(ox.total_duration()).max(oa.total_duration());
        }
        if let Some(ta) = self.title_out_opacity {
            max_d = max_d.max(ta.total_duration());
        }
        max_d
    }
}

/// Pure, time-based state machine for active page transitions (supports mid-flight interruption).
#[derive(Clone, Copy, Debug)]
pub(crate) struct PageTransitionState {
    body_in_x: Curve,
    body_in_opacity: Curve,
    title_in_opacity: Curve,
    total_duration: f32,
}

impl PageTransitionState {
    pub(crate) const fn idle() -> Self {
        Self {
            body_in_x: Curve::fixed(0.0),
            body_in_opacity: Curve::fixed(1.0),
            title_in_opacity: Curve::fixed(1.0),
            total_duration: 0.0,
        }
    }
    pub(crate) fn is_finished(&self, elapsed_secs: f32) -> bool {
        elapsed_secs >= self.total_duration
    }
    /// Starts a new page transition from the current interpolated state at `elapsed_secs`.
    pub(crate) fn start(
        &mut self,
        elapsed_secs: f32,
        scale: f32,
        direction: PageDirection,
        animate: bool,
        title_changed: bool,
    ) -> PageTransitionPlan {
        if !animate {
            *self = Self::idle();
            return PageTransitionPlan {
                direction,
                body_in_x: Curve::fixed(0.0),
                body_in_opacity: Curve::fixed(1.0),
                body_out: None,
                title_in_opacity: Curve::fixed(1.0),
                title_out_opacity: None,
            };
        }
        let prev_x = self.body_in_x.sample(elapsed_secs);
        let prev_opacity = self.body_in_opacity.sample(elapsed_secs);
        let prev_title_opacity = self.title_in_opacity.sample(elapsed_secs);

        let body_out = if prev_opacity > VISIBLE_EPSILON {
            let exit_target_x = prev_x + direction.exit_sign() * EXIT_SLIDE * scale;
            let out_fade_dur = (EXIT_FADE_DURATION * prev_opacity).max(MIN_INTERRUPTED_FADE);
            Some((
                Curve::ease_out(prev_x, exit_target_x, 0.0, EXIT_SLIDE_DURATION),
                Curve::ease_out(prev_opacity, 0.0, 0.0, out_fade_dur),
            ))
        } else {
            None
        };

        let body_in_x = Curve::ease_out(
            direction.enter_sign() * ENTER_SLIDE * scale,
            0.0,
            0.0,
            PAGE_DURATION,
        );
        let in_delay = if body_out.is_some() {
            (ENTER_FADE_DELAY * prev_opacity).min(ENTER_FADE_DELAY)
        } else {
            0.0
        };
        let body_in_opacity = Curve::ease_out(0.0, 1.0, in_delay, ENTER_FADE_DURATION);

        let (title_in_opacity, title_out_opacity) = if title_changed {
            let out = (prev_title_opacity > VISIBLE_EPSILON).then(|| {
                let dur = (TITLE_OUT_DURATION * prev_title_opacity).max(MIN_INTERRUPTED_FADE);
                Curve::ease_out(prev_title_opacity, 0.0, 0.0, dur)
            });
            let t_delay = if out.is_some() {
                (TITLE_IN_DELAY * prev_title_opacity).min(TITLE_IN_DELAY)
            } else {
                0.0
            };
            (Curve::ease_out(0.0, 1.0, t_delay, TITLE_IN_DURATION), out)
        } else {
            (Curve::fixed(1.0), None)
        };

        let plan = PageTransitionPlan {
            direction,
            body_in_x,
            body_in_opacity,
            body_out,
            title_in_opacity,
            title_out_opacity,
        };
        self.body_in_x = plan.body_in_x;
        self.body_in_opacity = plan.body_in_opacity;
        self.title_in_opacity = plan.title_in_opacity;
        self.total_duration = plan.total_duration();
        plan
    }
}

unsafe fn build_curve_animation(
    dev: &IDCompositionDesktopDevice,
    c: Curve,
) -> Result<Option<IDCompositionAnimation>> {
    if c.duration <= 0.0 || c.from == c.to {
        return Ok(None);
    }
    let a = dev.CreateAnimation()?;
    if c.delay > 0.0 {
        a.AddCubic(0.0, c.from, 0.0, 0.0, 0.0)?;
    }
    let d = (c.to - c.from) / c.duration;
    a.AddCubic(
        c.delay as f64,
        c.from,
        3.0 * d,
        -3.0 * d / c.duration,
        d / c.duration / c.duration,
    )?;
    a.End((c.delay + c.duration) as f64, c.to)?;
    Ok(Some(a))
}

unsafe fn apply_offset_x(
    dev: &IDCompositionDesktopDevice,
    visual: &IDCompositionVisual2,
    curve: Curve,
) -> Result<()> {
    if let Some(a) = build_curve_animation(dev, curve)? {
        visual.SetOffsetX(&a)
    } else {
        visual.SetOffsetX2(curve.to)
    }
}

unsafe fn apply_opacity(
    dev: &IDCompositionDesktopDevice,
    visual: &IDCompositionVisual2,
    curve: Curve,
) -> Result<()> {
    if let Some(a) = build_curve_animation(dev, curve)? {
        let effect = dev.CreateEffectGroup()?;
        effect.SetOpacity(&a)?;
        visual.SetEffect(&effect)
    } else if (curve.to - 1.0).abs() < 1e-4 {
        visual.SetEffect(None)
    } else {
        let effect = dev.CreateEffectGroup()?;
        effect.SetOpacity2(curve.to)?;
        visual.SetEffect(&effect)
    }
}

struct Motion {
    start: f32,
    end: f32,
    time: Instant,
}
impl Motion {
    fn fixed(v: f32) -> Self {
        Self {
            start: v,
            end: v,
            time: Instant::now(),
        }
    }
    unsafe fn change(
        &mut self,
        dev: &IDCompositionDesktopDevice,
        now: Instant,
        v: f32,
        animate: bool,
    ) -> Result<Option<IDCompositionAnimation>> {
        let t = (now.saturating_duration_since(self.time).as_secs_f32() / DURATION).min(1.);
        let from = ease_out_cubic(self.start, self.end, t);
        *self = Self::fixed(v);
        self.time = now;
        if !animate || from == v {
            return Ok(None);
        }
        self.start = from;
        build_curve_animation(dev, Curve::ease_out(from, v, 0.0, DURATION))
    }
}
struct Node {
    visual: IDCompositionVisual2,
    surface: Option<IDCompositionSurface>,
    layer: Layer,
    x: Motion,
    y: Motion,
    top: Motion,
    bottom: Motion,
}
pub struct Renderer {
    gpu: ID3D11Device,
    dev: IDCompositionDesktopDevice,
    _target: IDCompositionTarget,
    root: IDCompositionVisual2,
    /// Menu container under `root`: only it gets the menu-open slide/fade, so HUD overlays
    /// (FPS, speedometer) sitting directly under `root` never animate with the menu.
    menu: IDCompositionVisual2,
    title_clip: IDCompositionVisual2,
    title_out: IDCompositionVisual2,
    title_in: IDCompositionVisual2,
    body_clip: IDCompositionVisual2,
    body_out: IDCompositionVisual2,
    body_in: IDCompositionVisual2,
    dw: IDWriteFactory,
    fonts: Fonts,
    overlay_nodes: Vec<Node>,
    frame_nodes: Vec<Node>,
    title_node: Option<Node>,
    outgoing_title_node: Option<Node>,
    body_nodes: Vec<Node>,
    outgoing_body_nodes: Vec<Node>,
    page: usize,
    scale: f32,
    origin_x: f32,
    origin_y: f32,
    last_body_clip: Option<(f32, f32, f32)>,
    last_title_clip_scale: f32,
    /// Menu-open animation state (applied to `root` only on initial open).
    opacity: Motion,
    slide: Motion,
    /// Dedicated page-body & title transition state (subpage enter/back).
    page_anim: PageTransitionState,
    page_anim_started: Instant,
    page_anim_active: bool,
}
/// Result of an incremental in-place overlay update while the menu is open.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OverlayUpdate {
    /// Every overlay layer matched the cached surface; nothing redrawn or committed.
    Unchanged,
    /// One or more dynamic overlay surfaces were redrawn in place and committed.
    Updated,
    /// Overlay count, IDs, positions, or sizes changed; caller must trigger a full `paint`.
    NeedsFullPaint,
}

impl Renderer {
    pub unsafe fn new(hwnd: HWND) -> Result<Self> {
        let mut gpu = None;
        let mut create = |driver| {
            D3D11CreateDevice(
                None,
                driver,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut gpu),
                None,
                None,
            )
        };
        if create(D3D_DRIVER_TYPE_HARDWARE).is_err() {
            create(D3D_DRIVER_TYPE_WARP)?
        }
        let gpu = gpu.ok_or(Error::from(E_FAIL))?;
        let dxgi: IDXGIDevice = gpu.cast()?;
        let d2 = D2D1CreateDevice(&dxgi, None)?;
        let dev: IDCompositionDesktopDevice = DCompositionCreateDevice2(&d2)?;
        let target = dev.CreateTargetForHwnd(hwnd, true)?;
        let root = dev.CreateVisual()?;
        let title_clip = dev.CreateVisual()?;
        let title_out = dev.CreateVisual()?;
        let title_in = dev.CreateVisual()?;
        title_clip.AddVisual(&title_out, false, None)?;
        title_clip.AddVisual(&title_in, false, None)?;
        let body_clip = dev.CreateVisual()?;
        let body_out = dev.CreateVisual()?;
        let body_in = dev.CreateVisual()?;
        body_clip.AddVisual(&body_out, false, None)?;
        body_clip.AddVisual(&body_in, false, None)?;
        let menu = dev.CreateVisual()?;
        target.SetRoot(&root)?;
        let dw = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let fonts = Fonts::shared(&dw);
        Ok(Self {
            gpu,
            dev,
            _target: target,
            root,
            menu,
            title_clip,
            title_out,
            title_in,
            body_clip,
            body_out,
            body_in,
            dw,
            fonts,
            overlay_nodes: vec![],
            frame_nodes: vec![],
            title_node: None,
            outgoing_title_node: None,
            body_nodes: vec![],
            outgoing_body_nodes: vec![],
            page: usize::MAX,
            scale: 0.,
            origin_x: 0.,
            origin_y: 0.,
            last_body_clip: None,
            last_title_clip_scale: 0.,
            opacity: Motion::fixed(1.),
            slide: Motion::fixed(0.),
            page_anim: PageTransitionState::idle(),
            page_anim_started: Instant::now(),
            page_anim_active: false,
        })
    }
    pub unsafe fn check(&self) -> Result<()> {
        self.gpu.GetDeviceRemovedReason()
    }
    /// Releases finished outgoing transition snapshots and clears temporary
    /// EffectGroups once the page transition has completed. No-op while active or idle.
    pub unsafe fn cleanup_expired(&mut self) -> Result<()> {
        if !self.page_anim_active {
            return Ok(());
        }
        let elapsed = self.page_anim_started.elapsed().as_secs_f32();
        if !self.page_anim.is_finished(elapsed) {
            return Ok(());
        }
        self.clear_page_transition()?;
        self.dev.Commit()
    }
    unsafe fn clear_page_transition(&mut self) -> Result<()> {
        self.body_out.RemoveAllVisuals()?;
        self.outgoing_body_nodes.clear();
        self.body_out.SetOffsetX2(0.)?;
        self.body_out.SetEffect(None)?;
        self.body_in.SetOffsetX2(0.)?;
        self.body_in.SetEffect(None)?;
        self.title_out.RemoveAllVisuals()?;
        self.outgoing_title_node = None;
        self.title_out.SetEffect(None)?;
        self.title_in.SetEffect(None)?;
        self.page_anim = PageTransitionState::idle();
        self.page_anim_active = false;
        Ok(())
    }
    pub unsafe fn paint(
        &mut self,
        m: &Menu,
        key: &str,
        s: f32,
        ox: f32,
        oy: f32,
        animate: bool,
        overlays: Vec<Layer>,
        client: (f32, f32),
    ) -> Result<()> {
        let full = crate::tabs::weapons::workbench_page(m.page);
        let animate = animate && !full && !crate::tabs::weapons::workbench_page(self.page);
        let (s, ox, oy) = if full {
            (workbench::scale(client.0, client.1), 0., 0.)
        } else { (s,ox,oy) };
        // Sample every interrupted animation at the same instant, including the text clips.
        let now = Instant::now();
        let is_open = self.page == usize::MAX;
        let page_changed = !is_open && self.page != m.page;
        let resize = self.scale != s;
        if is_open && animate {
            // Preserve the existing menu-open animation on the whole menu root.
            self.slide = Motion::fixed(-16. * s);
            self.opacity = Motion::fixed(0.35);
            if let Some(a) = self.slide.change(&self.dev, now, 0., true)? {
                self.menu.SetOffsetX(&a)?;
            }
            let effect = self.dev.CreateEffectGroup()?;
            if let Some(a) = self.opacity.change(&self.dev, now, 1., true)? {
                effect.SetOpacity(&a)?;
            }
            self.menu.SetEffect(&effect)?;
        }

        let menu_layers = if full {
            workbench::scene(m,key,client.0/s,client.1/s)
        } else { scene(m, key) };
        let menu_h = menu_layers
            .iter()
            .find(|l| l.id == 0)
            .map(|l| l.h)
            .unwrap_or_else(|| height(m));

        let mut overlay_layers = overlays;
        let mut frame_layers = Vec::with_capacity(2);
        let mut title_layer = None;
        let mut body_layers = Vec::with_capacity(menu_layers.len());
        for layer in menu_layers {
            match layer.role {
                LayerRole::Overlay => overlay_layers.push(layer),
                LayerRole::Frame => frame_layers.push(layer),
                LayerRole::Title => title_layer = Some(layer),
                LayerRole::Body => body_layers.push(layer),
            }
        }
        // Keep body chrome (dividers + scrollbar) behind the selection marker and rows.
        body_layers.sort_by_key(|l| if l.id == ID_BODY_CHROME { 0u8 } else { 1u8 });

        if page_changed {
            let elapsed = now
                .saturating_duration_since(self.page_anim_started)
                .as_secs_f32();
            let nav = m.last_nav.0;
            let direction = resolve_direction(nav, self.page, m.page);
            let interrupted = self.page_anim_active && !self.page_anim.is_finished(elapsed);
            let title_changed = match (&self.title_node, &title_layer) {
                (Some(old), Some(new)) => !old.layer.same_content(new),
                _ => true,
            };
            let run_anim = animate && !resize;
            if m.live {
                crate::log(format!(
                    "ui: page_anim from={} to={} nav={} dir={} animate={} interrupted={}",
                    crate::menu::page_name(self.page),
                    m.page_name(),
                    nav.map_or("fallback", PageNav::label),
                    direction.label(),
                    run_anim,
                    interrupted,
                ));
            }
            let plan = self
                .page_anim
                .start(elapsed, s, direction, run_anim, title_changed);

            // Promote current body visuals into the outgoing snapshot container.
            self.body_out.RemoveAllVisuals()?;
            self.outgoing_body_nodes.clear();
            self.body_in.RemoveAllVisuals()?;
            let prev_body = std::mem::take(&mut self.body_nodes);
            if let Some((out_x, out_op)) = plan.body_out {
                for node in &prev_body {
                    self.body_out.AddVisual(&node.visual, false, None)?;
                }
                self.outgoing_body_nodes = prev_body;
                apply_offset_x(&self.dev, &self.body_out, out_x)?;
                apply_opacity(&self.dev, &self.body_out, out_op)?;
            } else {
                self.body_out.SetOffsetX2(0.)?;
                self.body_out.SetEffect(None)?;
            }
            apply_offset_x(&self.dev, &self.body_in, plan.body_in_x)?;
            apply_opacity(&self.dev, &self.body_in, plan.body_in_opacity)?;

            // Crossfade the header breadcrumb in place when the title changed.
            self.title_out.RemoveAllVisuals()?;
            self.outgoing_title_node = None;
            if title_changed {
                self.title_in.RemoveAllVisuals()?;
                let prev_title = self.title_node.take();
                if let (Some(out_op), Some(node)) = (plan.title_out_opacity, prev_title) {
                    self.title_out.AddVisual(&node.visual, false, None)?;
                    self.outgoing_title_node = Some(node);
                    apply_opacity(&self.dev, &self.title_out, out_op)?;
                } else {
                    self.title_out.SetEffect(None)?;
                }
                apply_opacity(&self.dev, &self.title_in, plan.title_in_opacity)?;
            } else {
                self.title_out.SetEffect(None)?;
                self.title_in.SetEffect(None)?;
            }

            self.page_anim_started = now;
            self.page_anim_active = run_anim;
        } else if resize {
            if self.page_anim_active
                || !self.outgoing_body_nodes.is_empty()
                || self.outgoing_title_node.is_some()
            {
                self.clear_page_transition()?;
            }
        } else if self.page_anim_active {
            let elapsed = now
                .saturating_duration_since(self.page_anim_started)
                .as_secs_f32();
            if self.page_anim.is_finished(elapsed) {
                self.clear_page_transition()?;
            }
        }

        // Keep header and body clip containers aligned with the menu frame.
        self.title_clip.SetOffsetX2(ox)?;
        self.title_clip.SetOffsetY2(oy)?;
        if self.last_title_clip_scale != s {
            let clip = self.dev.CreateRectangleClip()?;
            clip.SetLeft2(0.)?;
            clip.SetTop2(0.)?;
            clip.SetRight2(W * s)?;
            clip.SetBottom2(START_Y * s)?;
            self.title_clip.SetClip(&clip)?;
            self.last_title_clip_scale = s;
        }
        self.body_clip.SetOffsetX2(ox)?;
        self.body_clip.SetOffsetY2(oy)?;
        let (clip_top, clip_bottom) = body_clip_y(menu_h);
        let body_clip_key = (clip_top * s, clip_bottom * s, W * s);
        if self.last_body_clip != Some(body_clip_key) {
            let clip = self.dev.CreateRectangleClip()?;
            clip.SetLeft2(0.)?;
            clip.SetTop2(body_clip_key.0)?;
            clip.SetRight2(body_clip_key.2)?;
            clip.SetBottom2(body_clip_key.1)?;
            self.body_clip.SetClip(&clip)?;
            self.last_body_clip = Some(body_clip_key);
        }

        let prev_overlay = std::mem::take(&mut self.overlay_nodes);
        let overlay_nodes = self.build_nodes(
            prev_overlay,
            overlay_layers,
            s,
            0.,
            0.,
            animate,
            page_changed,
            resize,
            now,
        )?;
        let prev_frame = std::mem::take(&mut self.frame_nodes);
        let frame_nodes = self.build_nodes(
            prev_frame,
            frame_layers,
            s,
            ox,
            oy,
            animate,
            page_changed,
            resize,
            now,
        )?;
        let prev_title = self.title_node.take().into_iter().collect();
        let title_nodes = self.build_nodes(
            prev_title,
            title_layer.into_iter().collect(),
            s,
            0.,
            0.,
            animate,
            page_changed,
            resize,
            now,
        )?;
        let prev_body = std::mem::take(&mut self.body_nodes);
        let body_nodes = self.build_nodes(
            prev_body,
            body_layers,
            s,
            0.,
            0.,
            animate,
            page_changed,
            resize,
            now,
        )?;

        self.title_in.RemoveAllVisuals()?;
        for node in &title_nodes {
            self.title_in.AddVisual(&node.visual, false, None)?;
        }
        self.body_in.RemoveAllVisuals()?;
        for node in &body_nodes {
            self.body_in.AddVisual(&node.visual, false, None)?;
        }

        // Absolute-pixel HUD overlays stay under `root`; menu-owned overlays ride with the menu.
        self.root.RemoveAllVisuals()?;
        self.menu.RemoveAllVisuals()?;
        for node in &overlay_nodes {
            let parent = if node.layer.dynamic { &self.root } else { &self.menu };
            parent.AddVisual(&node.visual, false, None)?;
        }
        for node in frame_nodes.iter().filter(|n| n.layer.id == 0) {
            self.menu.AddVisual(&node.visual, false, None)?;
        }
        self.menu.AddVisual(&self.title_clip, false, None)?;
        self.menu.AddVisual(&self.body_clip, false, None)?;
        for node in frame_nodes.iter().filter(|n| n.layer.id != 0) {
            self.menu.AddVisual(&node.visual, false, None)?;
        }
        self.root.AddVisual(&self.menu, false, None)?;

        self.overlay_nodes = overlay_nodes;
        self.frame_nodes = frame_nodes;
        self.title_node = title_nodes.into_iter().next();
        self.body_nodes = body_nodes;
        self.page = m.page;
        self.scale = s;
        self.origin_x = ox;
        self.origin_y = oy;
        self.dev.Commit()
    }
    /// Menu-closed overlay frame: only dynamic absolute-pixel layers, no menu
    /// scene is built and no menu state is cached. Returns `Ok(true)` only when
    /// at least one surface changed and was committed.
    pub unsafe fn paint_overlay(&mut self, layers: Vec<Layer>) -> Result<bool> {
        if self.scale == 1.0
            && layers.len() == self.overlay_nodes.len()
            && layers
                .iter()
                .zip(&self.overlay_nodes)
                .all(|(l, n)| n.layer.same_overlay(l))
        {
            return Ok(false);
        }
        let now = Instant::now();
        let resize = self.scale != 1.0;
        let prev_overlay = std::mem::take(&mut self.overlay_nodes);
        let overlay_nodes = self.build_nodes(
            prev_overlay,
            layers,
            1.,
            0.,
            0.,
            false,
            false,
            resize,
            now,
        )?;
        self.root.RemoveAllVisuals()?;
        self.menu.RemoveAllVisuals()?;
        for node in &overlay_nodes {
            self.root.AddVisual(&node.visual, false, None)?;
        }
        self.overlay_nodes = overlay_nodes;
        self.scale = 1.;
        self.origin_x = 0.;
        self.origin_y = 0.;
        self.dev.Commit()?;
        Ok(true)
    }
    /// Redraws changed dynamic overlay surfaces in place while the menu scene
    /// is unchanged, skipping unchanged layers (e.g. a steady FPS counter).
    pub unsafe fn update_overlays(&mut self, layers: &[Layer]) -> Result<OverlayUpdate> {
        if layers.len() != self.overlay_nodes.len() {
            return Ok(OverlayUpdate::NeedsFullPaint);
        }
        for (layer, node) in layers.iter().zip(&self.overlay_nodes) {
            if !layer.dynamic
                || !node.layer.dynamic
                || node.layer.id != layer.id
                || node.layer.w != layer.w
                || node.layer.h != layer.h
                || node.layer.x != layer.x
                || node.layer.y != layer.y
                || node.surface.is_none()
            {
                return Ok(OverlayUpdate::NeedsFullPaint);
            }
        }
        let Renderer {
            overlay_nodes,
            dw,
            fonts,
            dev,
            ..
        } = self;
        let mut any_changed = false;
        for (layer, node) in layers.iter().zip(overlay_nodes.iter_mut()) {
            if node.layer.same_overlay(layer) {
                continue;
            }
            let surf = node.surface.as_ref().unwrap();
            let mut off = POINT::default();
            let dc: ID2D1DeviceContext = surf.BeginDraw(None, &mut off)?;
            dc.SetDpi(96., 96.);
            dc.SetTransform(&transform(1., off.x as f32, off.y as f32));
            dc.Clear(None);
            let result = layer.draw(&dc, dw, fonts);
            surf.EndDraw()?;
            result?;
            node.visual.SetContent(surf)?;
            node.layer = layer.clone();
            any_changed = true;
        }
        if any_changed {
            dev.Commit()?;
            Ok(OverlayUpdate::Updated)
        } else {
            Ok(OverlayUpdate::Unchanged)
        }
    }
    #[allow(clippy::too_many_arguments)]
    unsafe fn build_nodes(
        &self,
        mut previous: Vec<Node>,
        layers: Vec<Layer>,
        s: f32,
        ox: f32,
        oy: f32,
        animate: bool,
        page: bool,
        resize: bool,
        now: Instant,
    ) -> Result<Vec<Node>> {
        let mut nodes: Vec<Node> = Vec::with_capacity(layers.len());
        for layer in layers {
            let dynamic = layer.dynamic;
            let (x, y) = if dynamic {
                (layer.x, layer.y)
            } else {
                (ox + layer.x * s, oy + layer.y * s)
            };
            let existing = previous.iter().position(|n| n.layer.id == layer.id);
            let mut node = if let Some(i) = existing {
                previous.swap_remove(i)
            } else {
                let visual = self.dev.CreateVisual()?;
                visual.SetOffsetX2(x)?;
                visual.SetOffsetY2(y)?;
                Node {
                    visual,
                    surface: None,
                    layer: layer.clone(),
                    top: Motion::fixed(0.),
                    bottom: Motion::fixed(0.),
                    x: Motion::fixed(x),
                    y: Motion::fixed(y),
                }
            };
            let v = &node.visual;
            if dynamic {
                let reuse = existing.is_some()
                    && node.surface.is_some()
                    && node.layer.w == layer.w
                    && node.layer.h == layer.h;
                if reuse && node.layer.shapes == layer.shapes {
                    // Content unchanged: keep existing surface without redrawing.
                } else if reuse {
                    let surf = node.surface.as_ref().unwrap();
                    let mut off = POINT::default();
                    let dc: ID2D1DeviceContext = surf.BeginDraw(None, &mut off)?;
                    dc.SetDpi(96., 96.);
                    dc.SetTransform(&transform(1., off.x as f32, off.y as f32));
                    dc.Clear(None);
                    let result = layer.draw(&dc, &self.dw, &self.fonts);
                    surf.EndDraw()?;
                    result?;
                    v.SetContent(surf)?;
                } else {
                    let surf = self.dev.CreateSurface(
                        layer.w.ceil() as u32,
                        layer.h.ceil() as u32,
                        DXGI_FORMAT_B8G8R8A8_UNORM,
                        DXGI_ALPHA_MODE_PREMULTIPLIED,
                    )?;
                    let mut off = POINT::default();
                    let dc: ID2D1DeviceContext = surf.BeginDraw(None, &mut off)?;
                    dc.SetDpi(96., 96.);
                    dc.SetTransform(&transform(1., off.x as f32, off.y as f32));
                    dc.Clear(None);
                    let result = layer.draw(&dc, &self.dw, &self.fonts);
                    surf.EndDraw()?;
                    result?;
                    v.SetContent(&surf)?;
                    node.surface = Some(surf);
                }
            } else if resize || existing.is_none() || !node.layer.same_content(&layer) {
                // Layers with identical content (e.g. light id=2 and below id=4) share one surface.
                let shared = nodes
                    .iter()
                    .find(|n| !n.layer.dynamic && n.layer.same_content(&layer))
                    .and_then(|n| n.surface.clone());
                let surface = if let Some(surf) = shared {
                    surf
                } else {
                    let surf = self.dev.CreateSurface(
                        (layer.w * s).ceil() as u32,
                        (layer.h * s).ceil() as u32,
                        DXGI_FORMAT_B8G8R8A8_UNORM,
                        DXGI_ALPHA_MODE_PREMULTIPLIED,
                    )?;
                    let mut off = POINT::default();
                    let dc: ID2D1DeviceContext = surf.BeginDraw(None, &mut off)?;
                    dc.SetDpi(96., 96.);
                    dc.SetTransform(&transform(s, off.x as f32, off.y as f32));
                    dc.Clear(None);
                    let result = layer.draw(&dc, &self.dw, &self.fonts);
                    surf.EndDraw()?;
                    result?;
                    surf
                };
                v.SetContent(&surface)?;
                node.surface = Some(surface);
            }
            if node.x.end != x {
                if let Some(a) = node
                    .x
                    .change(&self.dev, now, x, animate && !resize && !page && !dynamic)?
                {
                    v.SetOffsetX(&a)?
                } else {
                    v.SetOffsetX2(x)?
                }
            }
            if node.y.end != y {
                if let Some(a) = node.y.change(
                    &self.dev,
                    now,
                    y,
                    animate && !resize && !page && layer.id == 1 && !dynamic,
                )? {
                    v.SetOffsetY(&a)?
                } else {
                    v.SetOffsetY2(y)?
                }
            }
            if let Some((top, bottom)) = layer.clip
                && !dynamic
                && (existing.is_none()
                    || resize
                    || node.top.end != top * s
                    || node.bottom.end != bottom * s)
            {
                let clip = self.dev.CreateRectangleClip()?;
                clip.SetLeft2(0.)?;
                clip.SetRight2(W * s)?;
                let glide = animate && !page && !resize && existing.is_some();
                if let Some(a) = node.top.change(&self.dev, now, top * s, glide)? {
                    clip.SetTop(&a)?
                } else {
                    clip.SetTop2(top * s)?
                }
                if let Some(a) = node.bottom.change(&self.dev, now, bottom * s, glide)? {
                    clip.SetBottom(&a)?
                } else {
                    clip.SetBottom2(bottom * s)?
                }
                v.SetClip(&clip)?;
            }
            node.layer = layer;
            nodes.push(node);
        }
        Ok(nodes)
    }
}

#[cfg(test)]
mod page_anim_tests {
    use super::*;
    use crate::keys::{BACK, ENTER, ESC, LEFT, RIGHT};

    #[test]
    fn direction_follows_nav_action_even_when_page_ids_invert() {
        // Entering Search from a higher-ID tab still slides forward.
        assert_eq!(
            resolve_direction(Some(PageNav::Enter), crate::tabs::TELEPORT_BASE, crate::tabs::SEARCH_BASE),
            PageDirection::Forward
        );
        // Returning from Search to a higher-ID tab still slides backward.
        assert_eq!(
            resolve_direction(Some(PageNav::Back), crate::tabs::SEARCH_BASE, crate::tabs::TELEPORT_BASE),
            PageDirection::Backward
        );
        // Sibling category rotations follow left/right order.
        assert_eq!(
            resolve_direction(Some(PageNav::SiblingNext), 10, 5),
            PageDirection::Forward
        );
        assert_eq!(
            resolve_direction(Some(PageNav::SiblingPrev), 5, 10),
            PageDirection::Backward
        );
        // Fallback when no nav cue is recorded.
        assert_eq!(resolve_direction(None, 0, 5), PageDirection::Forward);
        assert_eq!(resolve_direction(None, 5, 0), PageDirection::Backward);
        assert_eq!(resolve_direction(None, 9, 4), PageDirection::Backward);
    }

    #[test]
    fn menu_press_records_semantic_nav_and_preserves_equality() {
        let mut m = Menu::fake();
        crate::tabs::init_menu(&mut m);
        let baseline = m.clone();

        // Enter Player from Home -> Forward.
        let player_row = m.home_index("Player");
        m.row = player_row;
        assert!(!m.press(ENTER));
        assert_eq!(m.page, crate::tabs::player::PLAYER_PAGE);
        assert_eq!(m.last_nav.0, Some(PageNav::Enter));
        assert_eq!(
            resolve_direction(m.last_nav.0, HOME_PAGE, m.page),
            PageDirection::Forward
        );

        // Enter Health subpage -> Forward.
        m.row = 0;
        let from_player = m.page;
        assert!(!m.press(ENTER));
        assert_ne!(m.page, from_player);
        assert_eq!(m.last_nav.0, Some(PageNav::Enter));

        // Back to Player -> Backward, restored cursor row 0.
        assert!(!m.press(BACK));
        assert_eq!(m.page, crate::tabs::player::PLAYER_PAGE);
        assert_eq!(m.row, 0);
        assert_eq!(m.last_nav.0, Some(PageNav::Back));

        // Back to Home -> Backward, restored Player row, and NavCue never breaks Menu equality.
        assert!(!m.press(BACK));
        assert_eq!(m.page, HOME_PAGE);
        assert_eq!(m.row, player_row);
        assert_eq!(m.last_nav.0, Some(PageNav::Back));
        let mut expected = baseline;
        expected.row = player_row;
        assert!(m == expected);

        // Teleport -> Locations -> Search Locations: target ID < origin ID, still Enter (Forward).
        m.row = m.home_index("Teleport");
        m.press(ENTER);
        m.row = 0; // Locations
        m.press(ENTER);
        let loc_page = m.page;
        m.row = 0; // Search Locations
        m.press(ENTER);
        assert!(m.page < loc_page);
        assert_eq!(m.last_nav.0, Some(PageNav::Enter));
        assert_eq!(
            resolve_direction(m.last_nav.0, loc_page, m.page),
            PageDirection::Forward
        );

        // Esc in Search calls Back -> target ID > origin ID, still Back (Backward).
        let search_page = m.page;
        assert!(m.type_key(ESC));
        assert_eq!(m.page, loc_page);
        assert_eq!(m.last_nav.0, Some(PageNav::Back));
        assert_eq!(
            resolve_direction(m.last_nav.0, search_page, m.page),
            PageDirection::Backward
        );

        // Right opens the editor. Back returns to the model, Left rotates categories.
        m.page = crate::tabs::weapons::CATEGORY_BASE;
        m.row = 0;
        let cat0 = m.page;
        m.press(RIGHT);
        assert_ne!(m.page, cat0);
        assert_eq!(m.last_nav.0, Some(PageNav::SiblingNext));
        assert_eq!(
            resolve_direction(m.last_nav.0, cat0, m.page),
            PageDirection::Forward
        );
        assert!(crate::tabs::weapons::workbench_page(m.page));
        m.press(BACK);
        assert_eq!(m.page, cat0);
        let cat1 = m.page;
        m.press(LEFT);
        assert_eq!(m.page, cat0 + 7);
        assert_eq!(m.last_nav.0, Some(PageNav::SiblingPrev));
        assert_eq!(
            resolve_direction(m.last_nav.0, cat1, m.page),
            PageDirection::Backward
        );

        // prepare_open clears stale nav cue.
        m.prepare_open();
        assert_eq!(m.last_nav.0, None);
    }

    #[test]
    fn cubic_ease_out_is_monotonic_with_no_bounce_or_overshoot() {
        assert_eq!(ease_out_cubic(0.0, 1.0, -0.5), 0.0);
        assert_eq!(ease_out_cubic(0.0, 1.0, 0.0), 0.0);
        assert!((ease_out_cubic(0.0, 1.0, 0.5) - 0.875).abs() < 1e-6);
        assert_eq!(ease_out_cubic(0.0, 1.0, 1.0), 1.0);
        assert_eq!(ease_out_cubic(0.0, 1.0, 1.5), 1.0);

        // Increasing curve (0 -> 1)
        let mut prev = 0.0;
        for i in 0..=1000 {
            let v = ease_out_cubic(0.0, 1.0, i as f32 / 1000.0);
            assert!(v >= prev && v <= 1.0, "overshoot or bounce at step {i}: {v} < {prev}");
            prev = v;
        }
        // Decreasing curve (+32 -> 0)
        let mut prev = 32.0;
        for i in 0..=1000 {
            let v = ease_out_cubic(32.0, 0.0, i as f32 / 1000.0);
            assert!(v <= prev && v >= 0.0, "overshoot or bounce at step {i}: {v} > {prev}");
            prev = v;
        }
    }

    #[test]
    fn enter_and_back_are_exact_mirrors_time_based_and_readable() {
        assert!((0.16..=0.22).contains(&PAGE_DURATION));
        assert!((24.0..=40.0).contains(&ENTER_SLIDE));

        for scale in [1.0f32, 0.7] {
            let mut s_fwd = PageTransitionState::idle();
            let mut s_bwd = PageTransitionState::idle();
            let fwd = s_fwd.start(0.0, scale, PageDirection::Forward, true, true);
            let bwd = s_bwd.start(0.0, scale, PageDirection::Backward, true, true);

            assert!((fwd.total_duration() - PAGE_DURATION).abs() < 1e-6);
            assert!((bwd.total_duration() - PAGE_DURATION).abs() < 1e-6);
            assert!((fwd.body_in_x.from - ENTER_SLIDE * scale).abs() < 1e-5);
            assert!((bwd.body_in_x.from + ENTER_SLIDE * scale).abs() < 1e-5);
            assert_eq!(fwd.body_in_x.to, 0.0);
            assert_eq!(bwd.body_in_x.to, 0.0);

            let (fwd_ox, fwd_oa) = fwd.body_out.expect("forward outgoing");
            let (bwd_ox, bwd_oa) = bwd.body_out.expect("backward outgoing");
            assert!((fwd_ox.to + EXIT_SLIDE * scale).abs() < 1e-5);
            assert!((bwd_ox.to - EXIT_SLIDE * scale).abs() < 1e-5);

            // Mirror symmetry & non-overlapping readability across every ms.
            for ms in 0..=200 {
                let t = ms as f32 / 1000.0;
                assert!((fwd.body_in_x.sample(t) + bwd.body_in_x.sample(t)).abs() < 1e-4);
                assert!((fwd_ox.sample(t) + bwd_ox.sample(t)).abs() < 1e-4);
                assert!((fwd.body_in_opacity.sample(t) - bwd.body_in_opacity.sample(t)).abs() < 1e-5);
                assert!((fwd_oa.sample(t) - bwd_oa.sample(t)).abs() < 1e-5);
                let overlap = fwd_oa.sample(t).min(fwd.body_in_opacity.sample(t));
                assert!(overlap < 0.16, "lists overlap too strongly at {ms}ms: {overlap}");
            }
            assert_eq!(fwd_oa.sample(EXIT_FADE_DURATION), 0.0);
            assert_eq!(fwd.body_in_x.sample(PAGE_DURATION), 0.0);
            assert_eq!(fwd.body_in_opacity.sample(PAGE_DURATION), 1.0);
            assert!(s_fwd.is_finished(PAGE_DURATION));

            // Time-based (30 fps vs 120 fps): identical values at every shared timestamp.
            for step30 in 0..=6 {
                let t30 = step30 as f32 / 30.0;
                let t120 = (step30 * 4) as f32 / 120.0;
                assert!((fwd.body_in_x.sample(t30) - fwd.body_in_x.sample(t120)).abs() < 1e-5);
                assert!((fwd.body_in_opacity.sample(t30) - fwd.body_in_opacity.sample(t120)).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn rapid_interruption_keeps_position_and_opacity_continuity() {
        // 1. Mid-flight Enter -> Enter: outgoing starts from exact current interpolated state.
        let mut state = PageTransitionState::idle();
        let first = state.start(0.0, 1.0, PageDirection::Forward, true, true);
        let t_mid = 0.060;
        let expected_x = first.body_in_x.sample(t_mid);
        let expected_op = first.body_in_opacity.sample(t_mid);
        let expected_title_op = first.title_in_opacity.sample(t_mid);
        assert!(expected_x > 0.0 && expected_x < ENTER_SLIDE);
        assert!(expected_op > 0.2 && expected_op < 1.0);
        assert!(!state.is_finished(t_mid));

        let second = state.start(t_mid, 1.0, PageDirection::Forward, true, true);
        let (out_x, out_op) = second.body_out.expect("mid-flight outgoing body");
        assert!((out_x.sample(0.0) - expected_x).abs() < 1e-6);
        assert!((out_op.sample(0.0) - expected_op).abs() < 1e-6);
        assert!(out_x.to < out_x.from, "forward interruption continues leftward");
        assert_eq!(out_op.to, 0.0);
        let title_out = second.title_out_opacity.expect("mid-flight outgoing title");
        assert!((title_out.sample(0.0) - expected_title_op).abs() < 1e-6);
        assert_eq!(title_out.to, 0.0);

        // 2. Mid-flight Enter -> Back: outgoing starts from exact current state and leaves right.
        let mut rev_state = PageTransitionState::idle();
        let enter_plan = rev_state.start(0.0, 1.0, PageDirection::Forward, true, true);
        let ex = enter_plan.body_in_x.sample(t_mid);
        let eo = enter_plan.body_in_opacity.sample(t_mid);
        let back_plan = rev_state.start(t_mid, 1.0, PageDirection::Backward, true, true);
        let (bx, bo) = back_plan.body_out.expect("reversed outgoing body");
        assert!((bx.sample(0.0) - ex).abs() < 1e-6);
        assert!((bo.sample(0.0) - eo).abs() < 1e-6);
        assert!(bx.to > bx.from, "back interruption leaves rightward");
        assert_eq!(back_plan.body_in_x.from, -ENTER_SLIDE);

        // 3. Ultra-rapid double-tap before incoming is visible: no ghost, immediate fade-in.
        let mut fast = PageTransitionState::idle();
        fast.start(0.0, 1.0, PageDirection::Forward, true, true);
        let rapid = fast.start(0.005, 1.0, PageDirection::Forward, true, true);
        assert!(rapid.body_out.is_none());
        assert_eq!(rapid.body_in_opacity.delay, 0.0);

        // 4. Animations disabled: instant snap, no outgoing ghost.
        let mut off = PageTransitionState::idle();
        let snap = off.start(0.0, 1.0, PageDirection::Forward, false, true);
        assert_eq!(snap.body_in_x, Curve::fixed(0.0));
        assert_eq!(snap.body_in_opacity, Curve::fixed(1.0));
        assert!(snap.body_out.is_none());
        assert!(snap.title_out_opacity.is_none());
        assert!(off.is_finished(0.0));
    }

    #[test]
    fn scene_separates_frame_title_and_body_layers_with_valid_clip() {
        for page in [
            HOME_PAGE,
            crate::tabs::settings::SETTINGS_PAGE,
            crate::tabs::weapons::LAST_WEAPONS_PAGE,
        ] {
            let mut m = Menu::fake();
            crate::tabs::init_menu(&mut m);
            m.page = page;
            m.row = 0;
            let layers = scene(&m, "F8");
            assert_eq!(layers[0].role, LayerRole::Frame);
            assert_eq!(layers[1].role, LayerRole::Body);
            assert_eq!(layers[2].role, LayerRole::Body);
            assert_eq!(layers[3].role, LayerRole::Body);
            assert_eq!(layers[4].role, LayerRole::Body);
            assert_eq!(layers[5].role, LayerRole::Frame);
            let title = layers
                .iter()
                .find(|l| l.role == LayerRole::Title)
                .expect("title layer");
            assert_eq!(title.id, ID_TITLE);
            assert_eq!(title.y, 0.0);
            assert_eq!(title.h, START_Y);
            let (clip_top, clip_bottom) = body_clip_y(height(&m));
            assert_eq!(clip_top, START_Y);
            assert!(clip_bottom > clip_top);
            assert!(clip_bottom < height(&m) - 52.0);
        }
    }
}
