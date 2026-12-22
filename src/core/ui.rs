use crate::menu::*;
mod widgets;
pub(crate) mod workbench;
use windows::{
    Win32::{
        Foundation::E_FAIL,
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
        },
    },
    core::*,
};
use windows_numerics::Vector2;

pub const W: f32 = 620.;
const L: f32 = 20.;
const R: f32 = W - 24.;
pub const ROW: f32 = 49.;
pub(crate) const START_Y: f32 = 56.;
pub(crate) const FOOTER_H: f32 = 56.;
pub(crate) const ID_TITLE: usize = usize::MAX - 1;
pub(crate) const ID_BODY_CHROME: usize = usize::MAX - 2;

/// Vertical clip bounds `(top, bottom)` for the sliding page body in design pixels.
/// Keeps body transitions clear of the header (`0..START_Y`) and footer (`h - FOOTER_H..h`)
/// while preserving the 1 px divider at the bottom of the last row.
pub(crate) fn body_clip_y(menu_h: f32) -> (f32, f32) {
    (START_Y, (menu_h - FOOTER_H + 1.).max(START_Y))
}
const UPDATE_GAP: f32 = 14.;
const PREVIEW_IMG_W: f32 = crate::thumbs::THUMB_W as f32;
const PREVIEW_IMG_H: f32 = crate::thumbs::THUMB_H as f32;
const PREVIEW_BANNER_H: f32 = PREVIEW_IMG_H + 17.;
const BUILD_CARD_H: f32 = PREVIEW_IMG_H + 45.;
pub(crate) const BUILD_BANNER_H: f32 = BUILD_CARD_H + 17.;

/// Reference height of the legacy `shown`-row window at `top` (headers and
/// rows now share the same slot height). Kept for tests comparing the scalar
/// capacity calculation against an explicit window sum.
#[cfg(test)]
fn visible_height_at_top(full: &[Entry], top: usize, shown: usize) -> f32 {
    let Some(mut start) = full
        .iter()
        .position(|e| matches!(e, Entry::Row(r) if *r == top))
    else {
        return 0.;
    };
    while start > 0 && matches!(full[start - 1], Entry::Header(_)) {
        start -= 1;
    }
    let mut height = 0.;
    let mut rows = 0usize;
    for e in &full[start..] {
        if rows >= shown {
            break;
        }
        match *e {
            Entry::Header(_) => height += crate::menu::HEADER_H,
            Entry::Row(r) => {
                if r >= top && r < top + shown {
                    height += ROW;
                    rows += 1;
                }
            }
        }
    }
    height
}

/// Fixed viewport content height for the page: the largest entry window any
/// scroll position can show. Because every header and row is exactly one ROW
/// slot tall, every position can fill exactly this many entries with no gap.
fn fixed_visible_height(m: &Menu) -> f32 {
    let full = crate::menu::full_entries(m);
    fixed_visible_height_entries(&full, m.count(), crate::menu::page_rows(m))
}

/// Linear capacity pass: one row-position map, then O(1) per scroll position.
fn fixed_visible_height_entries(full: &[Entry], count: usize, shown: usize) -> f32 {
    crate::menu::window_capacity(full, count, shown) as f32 * ROW
}

pub fn height(m: &Menu) -> f32 {
    let banner = if crate::tabs::build_preview(m).is_some() {
        BUILD_BANNER_H
    } else if crate::tabs::preview_card(m).is_some() {
        PREVIEW_BANNER_H
    } else {
        0.
    };
    // Reserve the gap while scrolling so Home does not resize at row 1.
    let gap = if m.page == HOME_PAGE && m.home_banner().is_some() { UPDATE_GAP } else { 0. };
    START_Y + banner + fixed_visible_height(m) + gap + FOOTER_H
}

const WHITE: u32 = 0xf9f9f9;
const INK: u32 = 0x20202c;
/// The menu's lilac-pink accent (choice arrows, switches, slider fill).
pub(crate) const PINK: u32 = 0xfd8ab4;
const COUNTER_SLASH: &str = "  /  ";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Face {
    Title,
    Row,
    Number,
    Badge,
    /// The footer hint words (CLOSE, OPEN, BACK): its own heavier condensed face.
    Hint,
}

impl Face {
    const fn index(self) -> usize {
        match self {
            Face::Title => 0,
            Face::Row => 1,
            Face::Number => 2,
            Face::Badge => 3,
            Face::Hint => 4,
        }
    }
}

// ---------------------------------------------------------------------------
// Embedded fonts
//
// The four GTA VI faces travel inside the DLL as bytes and are turned into one private
// DirectWrite collection. Nothing is installed and no file is written. Any failure falls
// back to the installed fonts exactly as before.
// ---------------------------------------------------------------------------

static FONT_FILES: [&[u8]; 4] = [
    include_bytes!("../../fonts/GTAArtDeco-Regular.ttf"),
    include_bytes!("../../fonts/GTAArtDeco-Bold.ttf"),
    include_bytes!("../../fonts/GTAArtDeco-Condensed-Bold.ttf"),
    include_bytes!("../../fonts/GTAArtDeco-Condensed-Heavy.ttf"),
];

/// Full name of the font each face uses, in `Face::index` order, as DirectWrite reports it.
const FACE_FONTS: [&str; 5] = [
    "GTAArtDeco Condensed Bold", // Title
    "GTAArtDeco Regular",        // Row
    "GTAArtDeco Regular",        // Number
    "GTAArtDeco Bold",           // Badge
    "GTAArtDeco Condensed Heavy", // Hint
];

/// One resolved font of the embedded collection.
#[derive(Clone)]
struct Spec {
    /// Family name as UTF-16 with a NUL, ready for `CreateTextFormat`.
    family: Vec<u16>,
    weight: DWRITE_FONT_WEIGHT,
    stretch: DWRITE_FONT_STRETCH,
    style: DWRITE_FONT_STYLE,
    simulated: bool,
    full_name: &'static str,
}

#[derive(Clone)]
struct Embedded {
    collection: IDWriteFontCollection,
    faces: [Spec; 5],
    /// System font fallback attached to every format built from the embedded
    /// collection so CJK, Thai and Arabic glyphs come from installed system fonts.
    fallback: Option<IDWriteFontFallback>,
}

/// The menu's text fonts: the embedded collection, or the installed-font fallback.
#[derive(Clone)]
pub struct Fonts {
    inner: Option<Embedded>,
    formats: std::rc::Rc<std::cell::RefCell<Vec<((Face, u32, bool), IDWriteTextFormat)>>>,
    tabular: std::rc::Rc<std::cell::OnceCell<IDWriteTypography>>,
    /// Cached HUD overlay text layouts so unchanged values don't build DWrite layouts.
    hud_layouts: std::rc::Rc<
        std::cell::RefCell<Vec<((String, Face, u32, u32, bool, bool), IDWriteTextLayout)>>,
    >,
}

thread_local! {
    static CACHED_FONTS: std::cell::OnceCell<Fonts> = const { std::cell::OnceCell::new() };
}

impl Fonts {
    /// Loads the embedded font collection once on the UI thread and reuses it across menu openings.
    pub unsafe fn shared(dw: &IDWriteFactory) -> Self {
        CACHED_FONTS.with(|cell| cell.get_or_init(|| unsafe { Self::load(dw) }).clone())
    }
    /// Builds the private collection once. Never fails: on any error the installed fonts
    /// are used and one line is logged.
    pub unsafe fn load(dw: &IDWriteFactory) -> Self {
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe { build(dw) })) {
            Ok(Ok(inner)) => {
                let names = inner
                    .faces
                    .iter()
                    .map(|spec| spec.full_name)
                    .collect::<Vec<_>>()
                    .join(", ");
                crate::log(format!("fonts: embedded collection ready ({names})"));
                if inner.faces.iter().any(|spec| spec.simulated) {
                    crate::log("fonts: a face is drawn with a simulated style");
                }
                Self {
                    inner: Some(inner),
                    formats: std::rc::Rc::new(std::cell::RefCell::new(Vec::with_capacity(16))),
                    tabular: std::rc::Rc::new(std::cell::OnceCell::new()),
                    hud_layouts: std::rc::Rc::new(std::cell::RefCell::new(Vec::with_capacity(4))),
                }
            }
            Ok(Err(e)) => {
                crate::log(format!(
                    "fonts: embedded collection unavailable ({e}); using installed fonts"
                ));
                Self {
                    inner: None,
                    formats: std::rc::Rc::new(std::cell::RefCell::new(Vec::with_capacity(16))),
                    tabular: std::rc::Rc::new(std::cell::OnceCell::new()),
                    hud_layouts: std::rc::Rc::new(std::cell::RefCell::new(Vec::with_capacity(4))),
                }
            }
            Err(_) => {
                crate::log("fonts: embedded collection panicked; using installed fonts");
                Self {
                    inner: None,
                    formats: std::rc::Rc::new(std::cell::RefCell::new(Vec::with_capacity(16))),
                    tabular: std::rc::Rc::new(std::cell::OnceCell::new()),
                    hud_layouts: std::rc::Rc::new(std::cell::RefCell::new(Vec::with_capacity(4))),
                }
            }
        }
    }
    /// False when the installed-font fallback is active.
    pub fn embedded(&self) -> bool {
        self.inner.is_some()
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn first_string(strings: &IDWriteLocalizedStrings) -> Option<String> {
    if unsafe { strings.GetCount() } == 0 {
        return None;
    }
    let len = unsafe { strings.GetStringLength(0) }.ok()? as usize;
    let mut buf = vec![0u16; len + 1];
    unsafe { strings.GetString(0, &mut buf) }.ok()?;
    Some(String::from_utf16_lossy(&buf[..len]))
}

fn info(font: &IDWriteFont, id: DWRITE_INFORMATIONAL_STRING_ID) -> Option<String> {
    let mut strings: Option<IDWriteLocalizedStrings> = None;
    let mut exists = BOOL(0);
    unsafe { font.GetInformationalStrings(id, &mut strings, &mut exists) }.ok()?;
    if !exists.as_bool() {
        return None;
    }
    first_string(&strings?)
}

/// Full name of a font of the collection, falling back to family plus face name.
fn face_full_name(font: &IDWriteFont) -> Option<String> {
    if let Some(full) = info(font, DWRITE_INFORMATIONAL_STRING_FULL_NAME) {
        return Some(full);
    }
    let face = first_string(&unsafe { font.GetFaceNames() }.ok()?)?;
    let family = unsafe { font.GetFontFamily() }.ok()?;
    let family = first_string(&unsafe { family.GetFamilyNames() }.ok()?)?;
    Some(format!("{family} {face}"))
}

/// Finds the font with this full name and returns its family name (NUL-terminated UTF-16).
unsafe fn find_font(
    collection: &IDWriteFontCollection,
    full_name: &str,
) -> Option<(Vec<u16>, IDWriteFont)> {
    for i in 0..collection.GetFontFamilyCount() {
        let Ok(family) = collection.GetFontFamily(i) else {
            continue;
        };
        let Some(family_name) = first_string(&family.GetFamilyNames().ok()?) else {
            continue;
        };
        for j in 0..family.GetFontCount() {
            let Ok(font) = family.GetFont(j) else {
                continue;
            };
            if face_full_name(&font).as_deref() == Some(full_name) {
                return Some((wide(&family_name), font));
            }
        }
    }
    None
}

/// `IDWriteFactory5` in-memory loader -> font set -> private collection.
unsafe fn build(dw: &IDWriteFactory) -> Result<Embedded> {
    let f5: IDWriteFactory5 = dw.cast()?;
    let loader = f5.CreateInMemoryFontFileLoader()?;
    dw.RegisterFontFileLoader(&*loader)?;
    let builder = f5.CreateFontSetBuilder()?;
    // The bytes live in the DLL image, so the pointers stay valid for the process.
    let mut files = Vec::with_capacity(FONT_FILES.len());
    for data in FONT_FILES {
        let file = loader.CreateInMemoryFontFileReference(
            dw,
            data.as_ptr().cast(),
            data.len() as u32,
            None,
        )?;
        builder.AddFontFile(&file)?;
        files.push(file);
    }
    let set = builder.CreateFontSet()?;
    let collection = f5
        .cast::<IDWriteFactory3>()?
        .CreateFontCollectionFromFontSet(&set)?;
    let collection: IDWriteFontCollection = collection.cast()?;
    let mut faces = Vec::with_capacity(FACE_FONTS.len());
    for full_name in FACE_FONTS {
        let Some((family, font)) = find_font(&collection, full_name) else {
            return Err(Error::from(E_FAIL));
        };
        faces.push(Spec {
            family,
            weight: font.GetWeight(),
            stretch: font.GetStretch(),
            style: font.GetStyle(),
            simulated: font.GetSimulations() != DWRITE_FONT_SIMULATIONS_NONE,
            full_name,
        });
    }
    let fallback = dw
        .cast::<IDWriteFactory2>()
        .ok()
        .and_then(|f2| f2.GetSystemFontFallback().ok());
    if fallback.is_some() {
        crate::log("fonts: system fallback attached (CJK/Thai/Arabic glyphs)");
    } else {
        crate::log("fonts: system fallback unavailable; relying on DirectWrite default fallback");
    }
    Ok(Embedded {
        collection,
        faces: faces.try_into().map_err(|_| Error::from(E_FAIL))?,
        fallback,
    })
}

/// Character spacing of the installed-font substitutes; the embedded faces get none.
fn spacing(face: Face) -> Option<f32> {
    match face {
        Face::Title | Face::Hint => Some(0.65),
        Face::Row => Some(0.16),
        _ => None,
    }
}

/// The installed-font ladder, unchanged; `Hint` shares the title's substitutes.
fn fallback_face(face: Face, installed: &dyn Fn(PCWSTR) -> bool) -> (PCWSTR, DWRITE_FONT_STRETCH) {
    match face {
        Face::Title | Face::Hint if installed(w!("Bahnschrift Condensed")) => {
            (w!("Bahnschrift Condensed"), DWRITE_FONT_STRETCH_NORMAL)
        }
        Face::Title | Face::Hint if installed(w!("Bahnschrift")) => {
            (w!("Bahnschrift"), DWRITE_FONT_STRETCH_CONDENSED)
        }
        Face::Title | Face::Hint if installed(w!("Arial Narrow")) => {
            (w!("Arial Narrow"), DWRITE_FONT_STRETCH_NORMAL)
        }
        Face::Row | Face::Number if installed(w!("Geist")) => {
            (w!("Geist"), DWRITE_FONT_STRETCH_NORMAL)
        }
        _ => (w!("Segoe UI"), DWRITE_FONT_STRETCH_NORMAL),
    }
}

unsafe fn family(dw: &IDWriteFactory, face: Face) -> Result<(PCWSTR, DWRITE_FONT_STRETCH)> {
    let mut system = None;
    dw.GetSystemFontCollection(&mut system, false)?;
    let installed = |name: PCWSTR| {
        let mut exists = BOOL(0);
        let mut index = 0;
        system.as_ref().is_some_and(|fonts| {
            fonts.FindFamilyName(name, &mut index, &mut exists).is_ok() && exists.as_bool()
        })
    };
    Ok(fallback_face(face, &installed))
}

/// Text format for one face: the embedded font when available, else the installed ladder.
unsafe fn text_format(
    dw: &IDWriteFactory,
    fonts: &Fonts,
    face: Face,
    size: f32,
) -> Result<IDWriteTextFormat> {
    if let Some(embedded) = &fonts.inner {
        let spec = &embedded.faces[face.index()];
        let fmt = dw.CreateTextFormat(
            PCWSTR(spec.family.as_ptr()),
            Some(&embedded.collection),
            spec.weight,
            spec.style,
            spec.stretch,
            size,
            w!("en-US"),
        )?;
        if let Some(fallback) = &embedded.fallback
            && let Ok(fmt1) = fmt.cast::<IDWriteTextFormat1>()
        {
            fmt1.SetFontFallback(fallback)?;
        }
        return Ok(fmt);
    }
    let (name, stretch) = family(dw, face)?;
    let weight = match face {
        Face::Title | Face::Hint => DWRITE_FONT_WEIGHT_SEMI_BOLD,
        Face::Badge => DWRITE_FONT_WEIGHT_BOLD,
        Face::Row | Face::Number => DWRITE_FONT_WEIGHT_REGULAR,
    };
    dw.CreateTextFormat(
        name,
        None,
        weight,
        DWRITE_FONT_STYLE_NORMAL,
        stretch,
        size,
        w!("en-US"),
    )
}
unsafe fn cached_text_format(
    dw: &IDWriteFactory,
    fonts: &Fonts,
    face: Face,
    size: f32,
    right: bool,
) -> Result<IDWriteTextFormat> {
    let key = (face, size.to_bits(), right);
    if let Some((_, fmt)) = fonts.formats.borrow().iter().find(|(k, _)| *k == key) {
        return Ok(fmt.clone());
    }
    let fmt = text_format(dw, fonts, face, size)?;
    fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
    fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
    if face == Face::Badge {
        fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
    }
    if right {
        fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
    }
    fonts.formats.borrow_mut().push((key, fmt.clone()));
    Ok(fmt)
}
unsafe fn text_layout(
    dw: &IDWriteFactory,
    fonts: &Fonts,
    s: &str,
    face: Face,
    size: f32,
    width: f32,
    right: bool,
) -> Result<IDWriteTextLayout> {
    let fmt = cached_text_format(dw, fonts, face, size, right)?;
    let utf = s.encode_utf16().collect::<Vec<_>>();
    let layout = dw.CreateTextLayout(&utf, &fmt, width, 48.)?;
    if !fonts.embedded()
        && let Some(tracking) = spacing(face)
    {
        layout.cast::<IDWriteTextLayout1>()?.SetCharacterSpacing(
            0.,
            tracking,
            0.,
            DWRITE_TEXT_RANGE {
                startPosition: 0,
                length: utf.len() as u32,
            },
        )?;
    }
    if face == Face::Number {
        let typ = if let Some(t) = fonts.tabular.get() {
            t.clone()
        } else {
            let t = dw.CreateTypography()?;
            t.AddFontFeature(DWRITE_FONT_FEATURE {
                nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
                parameter: 1,
            })?;
            let _ = fonts.tabular.set(t.clone());
            t
        };
        layout.SetTypography(
            &typ,
            DWRITE_TEXT_RANGE {
                startPosition: 0,
                length: utf.len() as u32,
            },
        )?;
    }
    Ok(layout)
}

unsafe fn measure_text(
    dw: &IDWriteFactory,
    fonts: &Fonts,
    s: &str,
    face: Face,
    size: f32,
) -> Result<f32> {
    let layout = text_layout(dw, fonts, s, face, size, 1000., false)?;
    let mut metrics = DWRITE_TEXT_METRICS::default();
    layout.GetMetrics(&mut metrics)?;
    Ok(metrics.width)
}

unsafe fn cycle_layout(
    dw: &IDWriteFactory,
    fonts: &Fonts,
    text: &str,
    width: f32,
    right: bool,
) -> Result<IDWriteTextLayout> {
    let layout = text_layout(dw, fonts, text, Face::Row, 18.3, width, right)?;
    let trim = DWRITE_TRIMMING {
        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
        ..Default::default()
    };
    layout.SetTrimming(&trim, &dw.CreateEllipsisTrimmingSign(&layout)?)?;
    Ok(layout)
}

#[derive(Clone, PartialEq)]
pub(crate) struct BadgeSpec {
    pad: Option<crate::core::binds::Combo>,
    key: Option<u32>,
}
impl BadgeSpec {
    fn from_binding(b: &crate::core::binds::Binding) -> Option<Self> {
        (b.pad.is_some() || b.key.is_some()).then_some(Self {
            pad: b.pad,
            key: b.key,
        })
    }
}

/// Where a row's bind badge(s) go. The anchor keeps the badge left of the row's
/// right-side widget on the same centre line, so values/toggles stay centred.
#[derive(Clone, PartialEq)]
pub(crate) enum BadgeAnchor {
    RightEdge(f32),
    BeforeText {
        text: String,
        right_edge: f32,
        gap: f32,
    },
    BeforeChoice {
        text: String,
        max_width: f32,
    },
}

#[derive(Clone, PartialEq)]
pub(crate) enum Shape {
    /// Centre y, direction (+1 bottom / -1 top), half extent, faded shapes.
    Fade(f32, f32, f32, Vec<Shape>),
    Box(D2D_RECT_F, f32, u32, f32, f32),
    Gradient(D2D_RECT_F, Vector2, Vector2, Vec<D2D1_GRADIENT_STOP>),
    /// Bounds, centre, radii, colour stops.
    RadialGradient(D2D_RECT_F, Vector2, Vector2, Vec<D2D1_GRADIENT_STOP>),
    Line(Vector2, Vector2, u32, f32),
    Star(f32, f32, f32, u32, f32, u32, f32),
    /// Label, value, x, centre y, colour, alpha, extra y for the label only (two-line rows).
    Cycle(String, String, f32, f32, u32, f32, f32),
    Text(String, Face, f32, f32, f32, u32, f32, bool),
    /// Ellipsis-trimmed text inside `max_width`: text, face, x, centre y, size, max_width, colour, alpha, right-aligned.
    TrimmedText(String, Face, f32, f32, f32, f32, u32, f32, bool),
    /// Multi-colour single line: segments, face, x, centre y, size, max width, alpha.
    /// Segment widths are measured exactly; the run shrinks to fit `max width`.
    Rich(Vec<(String, u32)>, Face, f32, f32, f32, f32, f32),
    /// Image bounds, cache key, model name, translated "No image" placeholder.
    Image(D2D_RECT_F, Option<u64>, &'static str, &'static str),
    /// Cached alpha icon drawn at `opacity` without a "No image" placeholder.
    Icon(D2D_RECT_F, u64, f32),
    /// Centre, radii, colour, alpha, stroke width (0 fills, >0 outlines).
    Ellipse(f32, f32, f32, f32, u32, f32, f32),
    /// Points, closed, colour, alpha, stroke width (0 fills, >0 outlines).
    Path(Vec<Vector2>, bool, u32, f32, f32),
    /// Text centred in a box: text, centre x, centre y, size, box width, colour, alpha.
    Centered(String, f32, f32, f32, f32, u32, f32),
    /// Centred stage labels with a constrained width and ellipsis.
    StageLabel(String, Face, f32, f32, f32, f32, u32, f32),
    /// Tabular number centred on (cx, cy) by DirectWrite: text, centre x, centre y, size, box width, colour, alpha.
    CenteredNumber(String, f32, f32, f32, f32, u32, f32),
    /// Overlay marker text centred on (cx, cy) with a dark outline: text, centre x, centre y, size, colour, alpha.
    OverlayText(String, f32, f32, f32, u32, f32),
    /// Crisp HUD overlay text using embedded GTAArtDeco faces inside an explicit box:
    /// text, face, left x, centre y, size, width, colour, alpha, right-aligned, tabular digits.
    HudText(String, Face, f32, f32, f32, f32, u32, f32, bool, bool),
    /// Bind badge(s), anchor they sit to the left of, centre y, glyph style.
    Bind(BadgeSpec, BadgeAnchor, f32, crate::i18n::PadStyle),
}
/// Visual role of a scene layer for page-transition composition.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LayerRole {
    /// Dynamic full-client overlay (e.g. ESP), independent of menu transitions.
    Overlay,
    /// Static menu frame and footer (backdrop, footer hints, row counter).
    Frame,
    /// Header breadcrumb text (stays still horizontally, crossfades on page change).
    Title,
    /// Page body content (dividers, scrollbar, marker, rows, headers, banners, knobs).
    Body,
}

#[derive(Clone)]
pub struct Layer {
    pub id: usize,
    pub role: LayerRole,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub(crate) shapes: Vec<Shape>,
    pub clip: Option<(f32, f32)>,
    /// Dynamic overlay layers use absolute client pixels and are redrawn in place every frame.
    pub(crate) dynamic: bool,
}
fn pt(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}
fn rect(x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}
fn color(c: u32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: (c >> 16) as f32 / 255.,
        g: ((c >> 8) & 255) as f32 / 255.,
        b: (c & 255) as f32 / 255.,
        a,
    }
}
fn stop(position: f32, c: u32, a: f32) -> D2D1_GRADIENT_STOP {
    D2D1_GRADIENT_STOP {
        position,
        color: color(c, a),
    }
}

/// Outer band of a row/knob that receives the soft scroll fade. Only this band
/// is faded toward the panel edge; the inner area stays fully opaque so row
/// text keeps its normal white colour instead of turning grey over the panel.
const FADE_BAND: f32 = 12.;
/// Opacity-mask gradient for a faded row: solid white (no tint) across the
/// content, then alpha falling from 1 to 0 over the outer `FADE_BAND` pixels.
fn fade_mask(y: f32, dir: f32, half: f32) -> (Vector2, Vector2, [D2D1_GRADIENT_STOP; 2]) {
    let band = half.min(FADE_BAND);
    let inner = y + dir * (half - band);
    let outer = y + dir * half;
    (
        pt(0., inner),
        pt(0., outer),
        [stop(0., WHITE, 1.), stop(1., WHITE, 0.)],
    )
}

impl Layer {
    fn new(id: usize, x: f32, y: f32, w: f32, h: f32) -> Self {
        Self {
            id,
            role: LayerRole::Body,
            x,
            y,
            w,
            h,
            shapes: vec![],
            clip: None,
            dynamic: false,
        }
    }
    /// Full-client dynamic overlay layer built by a tab's `overlay_layer` hook.
    pub(crate) fn overlay(id: usize, w: f32, h: f32) -> Self {
        let mut layer = Self::new(id, 0., 0., w, h);
        layer.role = LayerRole::Overlay;
        layer.dynamic = true;
        layer
    }
    /// Positioned dynamic overlay layer in absolute client pixels (e.g. HUD widgets).
    pub(crate) fn overlay_at(id: usize, x: f32, y: f32, w: f32, h: f32) -> Self {
        let mut layer = Self::new(id, x, y, w, h);
        layer.role = LayerRole::Overlay;
        layer.dynamic = true;
        layer
    }
    pub(crate) fn same_overlay(&self, other: &Self) -> bool {
        self.id == other.id
            && self.dynamic == other.dynamic
            && self.x == other.x
            && self.y == other.y
            && self.w == other.w
            && self.h == other.h
            && self.shapes == other.shapes
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn hud_text(
        &mut self,
        s: &str,
        face: Face,
        x: f32,
        cy: f32,
        size: f32,
        width: f32,
        c: u32,
        a: f32,
        right: bool,
        tabular: bool,
    ) {
        self.shapes.push(Shape::HudText(
            s.to_owned(),
            face,
            x,
            cy,
            size,
            width,
            c,
            a,
            right,
            tabular,
        ));
    }
    pub(crate) fn overlay_fill(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, c: u32, a: f32) {
        self.fill(rect(x, y, w, h), r, c, a);
    }
    pub(crate) fn overlay_frame(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        r: f32,
        c: u32,
        a: f32,
        width: f32,
    ) {
        self.edge(rect(x, y, w, h), r, c, a, width);
    }
    pub(crate) fn overlay_text(&mut self, s: &str, cx: f32, cy: f32, size: f32, c: u32, a: f32) {
        self.shapes
            .push(Shape::OverlayText(s.to_owned(), cx, cy, size, c, a));
    }
    pub fn same_content(&self, other: &Self) -> bool {
        !self.dynamic
            && !other.dynamic
            && self.w == other.w
            && self.h == other.h
            && self.shapes == other.shapes
    }
    fn fill(&mut self, box_: D2D_RECT_F, r: f32, c: u32, a: f32) {
        self.shapes.push(Shape::Box(box_, r, c, a, 0.))
    }
    fn edge(&mut self, box_: D2D_RECT_F, r: f32, c: u32, a: f32, width: f32) {
        self.shapes.push(Shape::Box(box_, r, c, a, width))
    }
    fn star(&mut self, cx: f32, cy: f32, r: f32, c: u32, a: f32, sc: u32, sa: f32) {
        self.shapes.push(Shape::Star(cx, cy, r, c, a, sc, sa))
    }
    fn ellipse(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, c: u32, a: f32, stroke: f32) {
        self.shapes.push(Shape::Ellipse(cx, cy, rx, ry, c, a, stroke))
    }
    fn path(&mut self, pts: Vec<Vector2>, closed: bool, c: u32, a: f32, stroke: f32) {
        self.shapes.push(Shape::Path(pts, closed, c, a, stroke))
    }
    fn centered(&mut self, s: &str, cx: f32, y: f32, size: f32, box_w: f32, c: u32, a: f32) {
        self.shapes.push(Shape::Centered(s.to_owned(), cx, y, size, box_w, c, a))
    }
    fn label(
        &mut self,
        s: &str,
        face: Face,
        x: f32,
        y: f32,
        size: f32,
        c: u32,
        a: f32,
        right: bool,
    ) {
        self.shapes
            .push(Shape::Text(s.to_owned(), face, x, y, size, c, a, right));
    }
    // Fade after composing each row so overlapping fills and strokes share the same opacity.
    fn fade_from(&mut self, first: usize, y: f32, direction: f32, half: f32) {
        let parts = self.shapes.split_off(first);
        self.shapes.push(Shape::Fade(y, direction, half, parts));
    }
    pub unsafe fn draw(
        &self,
        rt: &ID2D1RenderTarget,
        dw: &IDWriteFactory,
        fonts: &Fonts,
    ) -> Result<()> {
        rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        self.draw_shapes(rt, dw, fonts, &self.shapes)
    }
    unsafe fn draw_shapes(
        &self,
        rt: &ID2D1RenderTarget,
        dw: &IDWriteFactory,
        fonts: &Fonts,
        shapes: &[Shape],
    ) -> Result<()> {
        let brush = |c, a| rt.CreateSolidColorBrush(&color(c, a), None);
        for shape in shapes {
            match shape {
                Shape::Fade(y, dir, half, parts) => {
                    let (start, end, mask_stops) = fade_mask(*y, *dir, *half);
                    let stops = rt.CreateGradientStopCollection(
                        &mask_stops,
                        D2D1_GAMMA_2_2,
                        D2D1_EXTEND_MODE_CLAMP,
                    )?;
                    let mask = rt.CreateLinearGradientBrush(
                        &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                            startPoint: start,
                            endPoint: end,
                        },
                        None,
                        &stops,
                    )?;
                    let layer = rt.CreateLayer(None)?;
                    let mut params = D2D1_LAYER_PARAMETERS {
                        contentBounds: rect(0., y - half, W, half * 2.),
                        opacity: 1.,
                        opacityBrush: std::mem::ManuallyDrop::new(Some(mask.cast()?)),
                        ..Default::default()
                    };
                    rt.PushLayer(&params, &layer);
                    std::mem::ManuallyDrop::drop(&mut params.opacityBrush);
                    let result = self.draw_shapes(rt, dw, fonts, parts);
                    rt.PopLayer();
                    result?;
                }
                &Shape::Box(rect, r, c, a, stroke) => {
                    let b = brush(c, a)?;
                    let rr = D2D1_ROUNDED_RECT {
                        rect,
                        radiusX: r,
                        radiusY: r,
                    };
                    if stroke > 0. {
                        rt.DrawRoundedRectangle(&rr, &b, stroke, None)
                    } else if r == 0. {
                        rt.FillRectangle(&rect, &b)
                    } else {
                        rt.FillRoundedRectangle(&rr, &b)
                    }
                }
                Shape::Gradient(bounds, p, q, stops) => {
                    let stops = rt.CreateGradientStopCollection(
                        stops,
                        D2D1_GAMMA_2_2,
                        D2D1_EXTEND_MODE_CLAMP,
                    )?;
                    let b = rt.CreateLinearGradientBrush(
                        &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                            startPoint: *p,
                            endPoint: *q,
                        },
                        None,
                        &stops,
                    )?;
                    rt.FillRectangle(bounds, &b);
                }
                Shape::RadialGradient(bounds, center, radii, stops) => {
                    let stops = rt.CreateGradientStopCollection(
                        stops,
                        D2D1_GAMMA_2_2,
                        D2D1_EXTEND_MODE_CLAMP,
                    )?;
                    let brush = rt.CreateRadialGradientBrush(
                        &D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                            center: *center,
                            gradientOriginOffset: Vector2::default(),
                            radiusX: radii.X,
                            radiusY: radii.Y,
                        },
                        None,
                        &stops,
                    )?;
                    rt.FillRectangle(bounds, &brush);
                }
                &Shape::Line(p, q, c, a) => rt.DrawLine(p, q, &brush(c, a)?, 1.9, None),
                &Shape::Star(cx, cy, r, c, a, sc, sa) => {
                    let factory = rt.GetFactory()?;
                    let geo = factory.CreatePathGeometry()?;
                    let sink = geo.Open()?;
                    let inner = r * 0.40;
                    let mut pts = [Vector2::default(); 10];
                    for (k, slot) in pts.iter_mut().enumerate() {
                        let angle = -std::f32::consts::FRAC_PI_2
                            + (k as f32) * (std::f32::consts::PI / 5.);
                        let rad = if k % 2 == 0 { r } else { inner };
                        *slot = pt(cx + rad * angle.cos(), cy + rad * angle.sin());
                    }
                    sink.BeginFigure(pts[0], D2D1_FIGURE_BEGIN_FILLED);
                    sink.AddLines(&pts[1..]);
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    sink.Close()?;
                    rt.FillGeometry(&geo, &brush(c, a)?, None);
                    if sa > 0. {
                        rt.DrawGeometry(&geo, &brush(sc, sa)?, 1.15, None);
                    }
                }
                Shape::Cycle(label, value, x, y, c, a, label_dy) => {
                    let right = R - 24.;
                    // Limit the value to leave space even for a starred label.
                    let max_width = (right - x) * 0.55;
                    let value = cycle_layout(dw, fonts, value, max_width, true)?;
                    let mut metrics = DWRITE_TEXT_METRICS::default();
                    value.GetMetrics(&mut metrics)?;
                    let pos = widgets::cycle_positions(right, metrics.width.min(max_width));
                    let label = cycle_layout(dw, fonts, label, pos.label_end - x, false)?;
                    let ink = brush(*c, *a)?;
                    let options = D2D1_DRAW_TEXT_OPTIONS_NO_SNAP | D2D1_DRAW_TEXT_OPTIONS_CLIP;
                    rt.DrawTextLayout(pt(*x, y - 24. + label_dy), &label, &ink, options);
                    rt.DrawTextLayout(pt(pos.value_end - max_width, y - 24.), &value, &ink, options);
                    self.draw_shapes(rt, dw, fonts, &widgets::arrows(pos, *y, *c, *a))?;
                }
                Shape::Text(s, face, x, y, size, c, a, right) => {
                    let width = if *face == Face::Badge {
                        badge_width(s)
                    } else if *right {
                        *x
                    } else {
                        W - *x
                    };
                    let layout = text_layout(dw, fonts, s, *face, *size, width, *right)?;
                    if *face == Face::Title && s.starts_with("MODS / ") {
                        layout.SetDrawingEffect(
                            &brush(WHITE, 0.6)?,
                            DWRITE_TEXT_RANGE {
                                startPosition: 0,
                                length: 6,
                            },
                        )?;
                    }
                    // Position counter: grey slash, equal gaps on both sides as in the game.
                    if let Some(i) = s.find(COUNTER_SLASH) {
                        layout.SetDrawingEffect(
                            &brush(*c, 0.51 * *a)?,
                            DWRITE_TEXT_RANGE {
                                startPosition: i as u32 + 2,
                                length: 1,
                            },
                        )?;
                        layout.cast::<IDWriteTextLayout1>()?.SetCharacterSpacing(
                            0.36,
                            0.36,
                            0.,
                            DWRITE_TEXT_RANGE {
                                startPosition: i as u32,
                                length: COUNTER_SLASH.len() as u32,
                            },
                        )?;
                    }
                    // Outline the footer hint words; the counter has none in the game.
                    if matches!(face, Face::Title | Face::Hint)
                        && matches!(self.id, 0 | 20)
                        && *y > self.h - 48.
                    {
                        let outline = brush(0x000000, 0.92)?;
                        for (dx, dy) in [
                            (1., 0.),
                            (-1., 0.),
                            (0., 1.),
                            (0., -1.),
                            (0.7, 0.7),
                            (-0.7, 0.7),
                            (0.7, -0.7),
                            (-0.7, -0.7),
                        ] {
                            rt.DrawTextLayout(
                                pt(if *right { dx } else { x + dx }, y - 24. + dy),
                                &layout,
                                &outline,
                                D2D1_DRAW_TEXT_OPTIONS_NO_SNAP,
                            );
                        }
                    }
                    rt.DrawTextLayout(
                        pt(if *right { 0. } else { *x }, y - 24.),
                        &layout,
                        &brush(*c, *a)?,
                        D2D1_DRAW_TEXT_OPTIONS_NO_SNAP,
                    );
                }
                &Shape::Ellipse(cx, cy, rx, ry, c, a, stroke) => {
                    let b = brush(c, a)?;
                    let ellipse = D2D1_ELLIPSE {
                        point: pt(cx, cy),
                        radiusX: rx,
                        radiusY: ry,
                    };
                    if stroke > 0. {
                        rt.DrawEllipse(&ellipse, &b, stroke, None)
                    } else {
                        rt.FillEllipse(&ellipse, &b)
                    }
                }
                Shape::Path(pts, closed, c, a, stroke) => {
                    let Some((first, rest)) = pts.split_first() else {
                        continue;
                    };
                    let factory = rt.GetFactory()?;
                    let geo = factory.CreatePathGeometry()?;
                    let sink = geo.Open()?;
                    let b = brush(*c, *a)?;
                    if *stroke > 0. {
                        sink.BeginFigure(*first, D2D1_FIGURE_BEGIN_HOLLOW);
                        sink.AddLines(rest);
                        sink.EndFigure(if *closed {
                            D2D1_FIGURE_END_CLOSED
                        } else {
                            D2D1_FIGURE_END_OPEN
                        });
                        sink.Close()?;
                        let style = factory.CreateStrokeStyle(
                            &D2D1_STROKE_STYLE_PROPERTIES {
                                startCap: D2D1_CAP_STYLE_ROUND,
                                endCap: D2D1_CAP_STYLE_ROUND,
                                lineJoin: D2D1_LINE_JOIN_ROUND,
                                ..Default::default()
                            },
                            None,
                        )?;
                        rt.DrawGeometry(&geo, &b, *stroke, &style);
                    } else {
                        sink.BeginFigure(*first, D2D1_FIGURE_BEGIN_FILLED);
                        sink.AddLines(rest);
                        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        sink.Close()?;
                        rt.FillGeometry(&geo, &b, None);
                    }
                }
                Shape::StageLabel(s, face, cx, cy, size, width, c, a) => {
                    let measured = measure_text(dw, fonts, s, *face, *size)?;
                    let size = (size * (width / measured.max(1.)).clamp(0.7, 1.)).floor();
                    let layout = text_layout(dw, fonts, s, *face, size, *width, false)?;
                    layout.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                    if measured > *width {
                        let trim = DWRITE_TRIMMING {
                            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                            ..Default::default()
                        };
                        layout.SetTrimming(&trim, &dw.CreateEllipsisTrimmingSign(&layout)?)?;
                    }
                    rt.DrawTextLayout(pt(cx - width / 2., cy - 24.), &layout, &brush(*c,*a)?,
                        D2D1_DRAW_TEXT_OPTIONS_NO_SNAP | D2D1_DRAW_TEXT_OPTIONS_CLIP);
                }
                Shape::CenteredNumber(s, cx, cy, size, box_w, c, a) => {
                    let layout = text_layout(dw, fonts, s, Face::Number, *size, *box_w, false)?;
                    layout.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                    rt.DrawTextLayout(
                        pt(cx - *box_w / 2., cy - 24.),
                        &layout,
                        &brush(*c, *a)?,
                        D2D1_DRAW_TEXT_OPTIONS_NO_SNAP,
                    );
                }
                Shape::Centered(s, cx, y, size, box_w, c, a) => {
                    let layout = text_layout(dw, fonts, s, Face::Badge, *size, *box_w, false)?;
                    rt.DrawTextLayout(
                        pt(cx - *box_w / 2., y - 24.),
                        &layout,
                        &brush(*c, *a)?,
                        D2D1_DRAW_TEXT_OPTIONS_NO_SNAP,
                    );
                }
                Shape::OverlayText(s, cx, cy, size, c, a) => {
                    let layout = text_layout(dw, fonts, s, Face::Row, *size, 900., false)?;
                    let mut metrics = DWRITE_TEXT_METRICS::default();
                    layout.GetMetrics(&mut metrics)?;
                    let x = *cx - metrics.width / 2.;
                    let y = *cy - 24.;
                    let shadow = brush(0x000000, 0.86)?;
                    for (dx, dy) in [
                        (1., 0.),
                        (-1., 0.),
                        (0., 1.),
                        (0., -1.),
                        (1., 1.),
                        (-1., -1.),
                        (1., -1.),
                        (-1., 1.),
                    ] {
                        rt.DrawTextLayout(
                            pt(x + dx, y + dy),
                            &layout,
                            &shadow,
                            D2D1_DRAW_TEXT_OPTIONS_NO_SNAP,
                        );
                    }
                    rt.DrawTextLayout(
                        pt(x, y),
                        &layout,
                        &brush(*c, *a)?,
                        D2D1_DRAW_TEXT_OPTIONS_NO_SNAP,
                    );
                }
                Shape::HudText(s, face, x, cy, size, width, c, a, right, tabular) => {
                    let box_h = (*size * 1.8).max(24.);
                    let key = (
                        s.clone(),
                        *face,
                        size.to_bits(),
                        width.to_bits(),
                        *right,
                        *tabular,
                    );
                    let cached = fonts
                        .hud_layouts
                        .borrow()
                        .iter()
                        .find(|(k, _)| *k == key)
                        .map(|(_, layout)| layout.clone());
                    let layout = if let Some(layout) = cached {
                        layout
                    } else {
                        let fmt = cached_text_format(dw, fonts, *face, *size, *right)?;
                        let utf = s.encode_utf16().collect::<Vec<_>>();
                        let layout = dw.CreateTextLayout(&utf, &fmt, *width, box_h)?;
                        if !fonts.embedded()
                            && let Some(tracking) = spacing(*face)
                        {
                            layout.cast::<IDWriteTextLayout1>()?.SetCharacterSpacing(
                                0.,
                                tracking,
                                0.,
                                DWRITE_TEXT_RANGE {
                                    startPosition: 0,
                                    length: utf.len() as u32,
                                },
                            )?;
                        }
                        if *tabular {
                            let typ = if let Some(t) = fonts.tabular.get() {
                                t.clone()
                            } else {
                                let t = dw.CreateTypography()?;
                                t.AddFontFeature(DWRITE_FONT_FEATURE {
                                    nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
                                    parameter: 1,
                                })?;
                                let _ = fonts.tabular.set(t.clone());
                                t
                            };
                            layout.SetTypography(
                                &typ,
                                DWRITE_TEXT_RANGE {
                                    startPosition: 0,
                                    length: utf.len() as u32,
                                },
                            )?;
                        }
                        let mut cache = fonts.hud_layouts.borrow_mut();
                        if cache.len() >= 32 {
                            cache.remove(0);
                        }
                        cache.push((key, layout.clone()));
                        layout
                    };
                    rt.DrawTextLayout(
                        pt(*x, *cy - box_h / 2.),
                        &layout,
                        &brush(*c, *a)?,
                        D2D1_DRAW_TEXT_OPTIONS_NO_SNAP,
                    );
                }
                Shape::Bind(spec, anchor, y, pad_style) => {
                    let right = match anchor {
                        BadgeAnchor::RightEdge(right) => *right,
                        BadgeAnchor::BeforeText {
                            text,
                            right_edge,
                            gap,
                        } => *right_edge - measure_text(dw, fonts, text, Face::Row, 18.3)? - *gap,
                        BadgeAnchor::BeforeChoice { text, max_width } => {
                            let width =
                                measure_text(dw, fonts, text, Face::Row, 18.3)?.min(*max_width);
                            widgets::cycle_positions(R - 24., width).left_tip - 12.
                        }
                    };
                    let pad_label = spec.pad.map(|c| c.label());
                    let key_label = spec.key.map(crate::core::binds::label);
                    let pad_w = pad_label
                        .as_ref()
                        .map_or(0., |s| pad_badge_width_for(s, *pad_style));
                    let key_w = key_label.as_ref().map_or(0., |s| badge_width(s));
                    let gap = if pad_w > 0. && key_w > 0. { 8. } else { 0. };
                    let mut x = right - (pad_w + key_w + gap);
                    let mut badge = Layer::new(0, 0., 0., W, self.h);
                    if let Some(label) = &pad_label {
                        x += pad_badge(&mut badge, x, *y, label, *pad_style) + gap;
                    }
                    if let Some(label) = &key_label {
                        keycap(&mut badge, x, *y, label);
                    }
                    self.draw_shapes(rt, dw, fonts, &badge.shapes)?;
                }
                Shape::Rich(parts, face, x, y, size, max_width, alpha) => {
                    let mut adv = Vec::with_capacity(parts.len());
                    let mut total = 0.;
                    for (part, _) in parts {
                        let w = measure_text(dw, fonts, part, *face, *size)?;
                        let trailing = part.len() - part.trim_end_matches(' ').len();
                        let a = w + trailing as f32 * *size * 0.22;
                        adv.push(a);
                        total += a;
                    }
                    let scale = if total > *max_width && total > 0. {
                        (*max_width / total).max(0.1)
                    } else {
                        1.
                    };
                    let scaled = *size * scale;
                    let mut px = *x;
                    for (i, (part, colour)) in parts.iter().enumerate() {
                        let advance = if scale != 1. {
                            let w = measure_text(dw, fonts, part, *face, scaled)?;
                            let trailing = part.len() - part.trim_end_matches(' ').len();
                            w + trailing as f32 * scaled * 0.22
                        } else {
                            adv[i]
                        };
                        let width = (*max_width - (px - *x)).max(1.);
                        let layout = text_layout(dw, fonts, part, *face, scaled, width, false)?;
                        rt.DrawTextLayout(
                            pt(px, *y - 24.),
                            &layout,
                            &brush(*colour, *alpha)?,
                            D2D1_DRAW_TEXT_OPTIONS_NO_SNAP | D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        );
                        px += advance;
                    }
                }
                Shape::TrimmedText(s, face, x, y, size, max_width, c, a, right) => {
                    let layout = text_layout(dw, fonts, s, *face, *size, *max_width, *right)?;
                    let trim = DWRITE_TRIMMING {
                        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                        ..Default::default()
                    };
                    layout.SetTrimming(&trim, &dw.CreateEllipsisTrimmingSign(&layout)?)?;
                    rt.DrawTextLayout(
                        pt(*x, *y - 24.),
                        &layout,
                        &brush(*c, *a)?,
                        D2D1_DRAW_TEXT_OPTIONS_NO_SNAP | D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    );
                }
                &Shape::Icon(bounds, key, opacity) => {
                    if let Some(img) = crate::thumbs::cache::get_decoded(key, "") {
                        let props = D2D1_BITMAP_PROPERTIES {
                            pixelFormat: D2D1_PIXEL_FORMAT {
                                format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
                                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                            },
                            dpiX: 96.,
                            dpiY: 96.,
                        };
                        let size = D2D_SIZE_U {
                            width: img.width,
                            height: img.height,
                        };
                        if let Ok(bmp) = rt.CreateBitmap(
                            size,
                            Some(img.pixels.as_ptr().cast()),
                            img.width * 4,
                            &props,
                        ) {
                            rt.DrawBitmap(
                                &bmp,
                                Some(&bounds),
                                opacity,
                                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                                None,
                            );
                        }
                    }
                }
                Shape::Image(bounds, key, model_name, placeholder_text) => {
                    if let Some(img) = key.and_then(|k| crate::thumbs::cache::get_decoded(k, model_name)) {
                        let props = D2D1_BITMAP_PROPERTIES {
                            pixelFormat: D2D1_PIXEL_FORMAT {
                                format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
                                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                            },
                            dpiX: 96.,
                            dpiY: 96.,
                        };
                        let size = D2D_SIZE_U {
                            width: img.width,
                            height: img.height,
                        };
                        if let Ok(bmp) = rt.CreateBitmap(
                            size,
                            Some(img.pixels.as_ptr().cast()),
                            img.width * 4,
                            &props,
                        ) {
                            rt.DrawBitmap(
                                &bmp,
                                Some(bounds),
                                1.0,
                                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                                None,
                            );
                            continue;
                        }
                    }
                    let placeholder = Shape::Centered(
                        (*placeholder_text).into(),
                        (bounds.left + bounds.right) / 2.,
                        (bounds.top + bounds.bottom) / 2.,
                        18.,
                        bounds.right - bounds.left,
                        WHITE,
                        0.65,
                    );
                    self.draw_shapes(rt, dw, fonts, &[placeholder])?;
                }
            }
        }
        Ok(())
    }
}

fn badge_width(key: &str) -> f32 {
    match key {
        "Backspace" => 84.,
        "Insert" | "Delete" | "RB+R" | "RB+L" | "LB+RB" | "LS+RS" => 54.,
        "Enter" => 48.,
        _ if key.len() >= 5 => 54.,
        _ if key.len() >= 3 => 40.,
        _ => 28.,
    }
}
/// Draws a key cap with its left edge at `x`, vertically centred on `y`; returns its width.
fn keycap(l: &mut Layer, x: f32, y: f32, key: &str) -> f32 {
    let width = badge_width(key);
    let bounds = rect(x, y - 10., width, 20.);
    l.fill(bounds, 4., WHITE, 1.);
    l.edge(bounds, 4., 0x000000, 1., 1.5);
    l.label(key, Face::Badge, x, y - 1., 14., INK, 1., false);
    width
}

const PAD_CIRCLE_W: f32 = 20.;
const PAD_BUMPER_W: f32 = 30.;
const PAD_STICK_W: f32 = 21.;
const PAD_DPAD_W: f32 = 20.;
const PAD_PLUS_W: f32 = 12.;
const PAD_TRIGGER_W: f32 = 22.;
const PAD_ROTATE_W: f32 = 32.;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PadGlyphKind {
    Circle,
    Cross,
    PsCircle,
    Square,
    Triangle,
    View,
    Menu,
    BumperLeft,
    BumperRight,
    TriggerLeft,
    TriggerRight,
    MoveLeft,
    MoveRight,
    RotateLeft,
    RotateRight,
    Dpad,
    DpadUp,
    DpadDown,
    StickLeft,
    StickRight,
    DpadLeft,
    DpadRight,
    Keycap,
}

#[cfg(test)]
pub(crate) fn pad_glyph_kind(key: &str) -> PadGlyphKind {
    pad_glyph_kind_for(key, crate::i18n::PadStyle::Xbox)
}

pub(crate) fn pad_glyph_kind_for(key: &str, style: crate::i18n::PadStyle) -> PadGlyphKind {
    use crate::i18n::PadStyle::{PlayStation, Xbox};
    match key {
        "A" | "B" | "X" | "Y" => match style {
            Xbox => PadGlyphKind::Circle,
            PlayStation => match key {
                "A" => PadGlyphKind::Cross,
                "B" => PadGlyphKind::PsCircle,
                "X" => PadGlyphKind::Square,
                _ => PadGlyphKind::Triangle,
            },
        },
        "LB" => PadGlyphKind::BumperLeft,
        "RB" => PadGlyphKind::BumperRight,
        "LT" => PadGlyphKind::TriggerLeft,
        "RT" => PadGlyphKind::TriggerRight,
        // Combo labels use LS/RS for thumb clicks. Bare L/R denote analog motion.
        "LS" | "L3" => PadGlyphKind::StickLeft,
        "RS" | "R3" => PadGlyphKind::StickRight,
        "L" => PadGlyphKind::MoveLeft,
        "R" => PadGlyphKind::MoveRight,
        "RotateL" => PadGlyphKind::RotateLeft,
        "RotateR" => PadGlyphKind::RotateRight,
        "Dpad" | "D-pad" => PadGlyphKind::Dpad,
        "Up" => PadGlyphKind::DpadUp,
        "Down" => PadGlyphKind::DpadDown,
        "Left" => PadGlyphKind::DpadLeft,
        "Right" => PadGlyphKind::DpadRight,
        "View" | "Select" | "Share" => PadGlyphKind::View,
        "Menu" | "Start" | "Options" => PadGlyphKind::Menu,
        _ => PadGlyphKind::Keycap,
    }
}

/// Controller key caption in the selected layout.
pub(crate) fn pad_label(key: &str, style: crate::i18n::PadStyle) -> &str {
    use crate::i18n::PadStyle::{PlayStation, Xbox};
    match style {
        Xbox => match key {
            "Select" | "Share" => "View",
            "Start" | "Options" => "Menu",
            "L3" => "LS",
            "R3" => "RS",
            _ => key,
        },
        PlayStation => match key {
            "LB" => "L1",
            "LT" => "L2",
            "RB" => "R1",
            "RT" => "R2",
            "LS" => "L3",
            "RS" => "R3",
            "View" | "Select" | "Share" => "Share",
            "Menu" | "Start" | "Options" => "Options",
            _ => key,
        },
    }
}

pub(crate) fn pad_badge_parts(key: &str) -> Vec<&str> {
    key.split('+')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect()
}

fn single_glyph_width_for(key: &str, style: crate::i18n::PadStyle) -> f32 {
    match pad_glyph_kind_for(key, style) {
        PadGlyphKind::Circle
        | PadGlyphKind::Cross
        | PadGlyphKind::PsCircle
        | PadGlyphKind::Square
        | PadGlyphKind::MoveLeft
        | PadGlyphKind::MoveRight
        | PadGlyphKind::View
        | PadGlyphKind::Menu
        | PadGlyphKind::Triangle => PAD_CIRCLE_W,
        PadGlyphKind::BumperLeft | PadGlyphKind::BumperRight => PAD_BUMPER_W,
        PadGlyphKind::StickLeft | PadGlyphKind::StickRight => PAD_STICK_W,
        PadGlyphKind::TriggerLeft | PadGlyphKind::TriggerRight => PAD_TRIGGER_W,
        PadGlyphKind::RotateLeft | PadGlyphKind::RotateRight => PAD_ROTATE_W,
        PadGlyphKind::Dpad
        | PadGlyphKind::DpadUp
        | PadGlyphKind::DpadDown
        | PadGlyphKind::DpadLeft
        | PadGlyphKind::DpadRight => PAD_DPAD_W,
        PadGlyphKind::Keycap => badge_width(key),
    }
}

/// Width of a pad badge, including the small "+" between combo glyphs.
#[cfg(test)]
pub(crate) fn pad_badge_width(key: &str) -> f32 {
    pad_badge_width_for(key, crate::i18n::PadStyle::Xbox)
}

pub(crate) fn pad_badge_width_for(key: &str, style: crate::i18n::PadStyle) -> f32 {
    let parts = pad_badge_parts(key);
    if parts.is_empty() {
        return 0.;
    }
    let glyphs: f32 = parts.iter().map(|p| single_glyph_width_for(p, style)).sum();
    glyphs + PAD_PLUS_W * (parts.len() - 1) as f32
}

fn round_polygon(points: &[(f32, f32)], radius: f32, steps: usize) -> Vec<Vector2> {
    let n = points.len();
    let mut out = Vec::with_capacity(n * (steps + 1));
    for i in 0..n {
        let prev = points[(i + n - 1) % n];
        let cur = points[i];
        let next = points[(i + 1) % n];
        let dist =
            |a: (f32, f32), b: (f32, f32)| ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt();
        let l0 = dist(prev, cur).max(1e-4);
        let l1 = dist(next, cur).max(1e-4);
        let d0 = radius.min(l0 * 0.5);
        let d1 = radius.min(l1 * 0.5);
        let a = (
            cur.0 + (prev.0 - cur.0) * d0 / l0,
            cur.1 + (prev.1 - cur.1) * d0 / l0,
        );
        let b = (
            cur.0 + (next.0 - cur.0) * d1 / l1,
            cur.1 + (next.1 - cur.1) * d1 / l1,
        );
        for k in 0..=steps {
            let t = k as f32 / steps as f32;
            let u = 1. - t;
            out.push(pt(
                u * u * a.0 + 2. * u * t * cur.0 + t * t * b.0,
                u * u * a.1 + 2. * u * t * cur.1 + t * t * b.1,
            ));
        }
    }
    out
}

fn pad_plus(l: &mut Layer, cx: f32, cy: f32) {
    let r = 3.4;
    for (c, w) in [(0x000000, 3.9), (WHITE, 2.2)] {
        l.path(vec![pt(cx - r, cy), pt(cx + r, cy)], false, c, 1., w);
        l.path(vec![pt(cx, cy - r), pt(cx, cy + r)], false, c, 1., w);
    }
}

fn ps_face_shape(l: &mut Layer, cx: f32, y: f32, kind: PadGlyphKind) {
    pad_disc(l, cx, y);
    match kind {
        PadGlyphKind::Cross => {
            let r = 4.1;
            l.path(
                vec![pt(cx - r, y - r), pt(cx + r, y + r)],
                false,
                0,
                1.,
                2.1,
            );
            l.path(
                vec![pt(cx - r, y + r), pt(cx + r, y - r)],
                false,
                0,
                1.,
                2.1,
            );
        }
        PadGlyphKind::PsCircle => {
            l.ellipse(cx, y, 4.2, 4.2, 0, 1., 1.9);
        }
        PadGlyphKind::Square => {
            let r = 4.2;
            let pts = vec![
                pt(cx - r, y - r),
                pt(cx + r, y - r),
                pt(cx + r, y + r),
                pt(cx - r, y + r),
            ];
            l.path(pts, true, 0, 1., 1.9);
        }
        PadGlyphKind::Triangle => {
            let pts = vec![
                pt(cx, y - 4.8),
                pt(cx + 5.0, y + 3.7),
                pt(cx - 5.0, y + 3.7),
            ];
            l.path(pts, true, 0, 1., 2.0);
        }
        _ => {}
    }
}

const PAD_EDGE: f32 = 1.35;
const PAD_GREY: u32 = 0x878787;

fn pad_outline(l: &mut Layer, points: Vec<Vector2>) {
    l.path(points.clone(), true, WHITE, 1., 0.);
    l.path(points, true, 0, 1., PAD_EDGE);
}

fn pad_disc(l: &mut Layer, cx: f32, y: f32) {
    let r = (PAD_CIRCLE_W - PAD_EDGE) / 2.;
    l.ellipse(cx, y, r, r, WHITE, 1., 0.);
    l.ellipse(cx, y, r, r, 0, 1., PAD_EDGE);
}

fn pad_dpad(l: &mut Layer, cx: f32, y: f32, kind: PadGlyphKind) {
    use PadGlyphKind::*;
    let a = 3.2;
    let r = 9.3;
    let points = [
        (-a, -r),
        (a, -r),
        (a, -a),
        (r, -a),
        (r, a),
        (a, a),
        (a, r),
        (-a, r),
        (-a, a),
        (-r, a),
        (-r, -a),
        (-a, -a),
    ]
    .map(|(x, dy)| (cx + x, y + dy));
    let cross = round_polygon(&points, 1.15, 3);
    l.path(cross.clone(), true, PAD_GREY, 1., 0.);
    // Paint to the centre seam, then stroke the whole perimeter just once.
    let arm = match kind {
        DpadUp => Some(rect(cx - a, y - r, 2. * a, r - a)),
        DpadDown => Some(rect(cx - a, y + a, 2. * a, r - a)),
        DpadLeft => Some(rect(cx - r, y - a, r - a, 2. * a)),
        DpadRight => Some(rect(cx + a, y - a, r - a, 2. * a)),
        _ => None,
    };
    if let Some(bounds) = arm {
        l.fill(bounds, 0.6, WHITE, 1.);
    }
    l.path(cross, true, 0, 1., PAD_EDGE);
}

fn pad_system(l: &mut Layer, cx: f32, y: f32, menu: bool, ps: bool) {
    pad_disc(l, cx, y);
    if ps && !menu {
        // DualSense Create rays.
        for dx in [-1., 0., 1.] {
            l.path(
                vec![
                    pt(cx + dx * 2.6, y + 2.),
                    pt(cx + dx * 5.4, y - 4. + dx.abs() * 2.),
                ],
                false,
                0,
                1.,
                1.9,
            );
        }
    } else if menu {
        let half = if ps { 4.3 } else { 5.4 };
        for dy in [-3.3, 0., 3.3] {
            l.fill(rect(cx - half, y + dy - 0.8, half * 2., 1.6), 0.45, 0, 1.);
        }
    } else {
        for d in [-1.6, 1.6] {
            let square = rect(cx + d - 4.3, y + d - 3.5, 8.6, 7.);
            l.fill(square, 1., WHITE, 1.);
            l.edge(square, 1., 0, 1., 1.45);
        }
    }
}

fn pad_shoulder(l: &mut Layer, cx: f32, y: f32, kind: PadGlyphKind, label: &str) {
    use PadGlyphKind::*;
    let trigger = matches!(kind, TriggerLeft | TriggerRight);
    let sign = if matches!(kind, TriggerRight | BumperRight) {
        -1.
    } else {
        1.
    };
    // Mirrored shoulders with a raised inner lip and a deeper trigger bowl.
    let contour: &[(f32, f32)] = if trigger {
        &[
            (-10., -10.),
            (10., -10.),
            (10., 2.),
            (8., 7.),
            (3., 10.),
            (-10., 10.),
            (-9., 1.),
        ]
    } else {
        &[
            (-14., 8.),
            (-13., -4.),
            (-6., -7.),
            (8., -8.),
            (11., -8.),
            (14., -2.),
            (13., 8.),
        ]
    };
    let points: Vec<_> = contour
        .iter()
        .map(|&(x, dy)| (cx + sign * x, y + dy))
        .collect();
    pad_outline(l, round_polygon(&points, 2.8, 5));
    let size = if trigger { 12. } else { 13. };
    l.centered(
        label,
        cx + sign * 0.4,
        y + if trigger { -0.6 } else { 0.4 },
        size,
        30.,
        0,
        1.,
    );
}

fn pad_stick(l: &mut Layer, cx: f32, y: f32, kind: PadGlyphKind, ps: bool) {
    use PadGlyphKind::*;
    let left = matches!(kind, StickLeft | RotateLeft);
    let rotate = matches!(kind, RotateLeft | RotateRight);
    if rotate {
        let arc: Vec<_> = (0..=32)
            .map(|i| {
                let angle = -1.15 + i as f32 * 0.17;
                pt(cx + 14. * angle.cos(), y + 14. * angle.sin())
            })
            .collect();
        l.path(arc.clone(), false, 0, 1., 3.6);
        l.path(arc, false, WHITE, 1., 1.5);
        pad_outline(
            l,
            vec![
                pt(cx - 9., y - 9.),
                pt(cx - 6., y - 15.),
                pt(cx - 1., y - 13.),
            ],
        );
    }
    let stem = if ps { 7.9 } else { 6.1 };
    let cap = [
        (-9.8, -5.5),
        (9.8, -5.5),
        (9.8, -0.6),
        (stem, -0.6),
        (stem, 9.3),
        (-stem, 9.3),
        (-stem, -0.6),
        (-9.8, -0.6),
    ]
    .map(|(x, dy)| (cx + x, y + dy));
    pad_outline(l, round_polygon(&cap, 2., 5));
    if !rotate {
        pad_outline(
            l,
            round_polygon(
                &[(cx - 3.7, y - 10.6), (cx + 3.7, y - 10.6), (cx, y - 5.8)],
                0.85,
                3,
            ),
        );
    }
    let label = match (left, ps) {
        (true, true) => "L3",
        (false, true) => "R3",
        (true, false) => "L",
        (false, false) => "R",
    };
    l.centered(label, cx, y + 1.7, if ps { 10. } else { 11.6 }, 22., 0, 1.);
}

fn pad_glyph_single(l: &mut Layer, x: f32, y: f32, key: &str, style: crate::i18n::PadStyle) -> f32 {
    use PadGlyphKind::*;
    let kind = pad_glyph_kind_for(key, style);
    let w = single_glyph_width_for(key, style);
    let cx = x + w / 2.;
    let ps = style == crate::i18n::PadStyle::PlayStation;
    match kind {
        Circle | MoveLeft | MoveRight => {
            pad_disc(l, cx, y);
            l.centered(key, cx, y - 0.3, 14., w, 0, 1.);
        }
        Cross | PsCircle | Square | Triangle => ps_face_shape(l, cx, y, kind),
        Menu | View => pad_system(l, cx, y, kind == Menu, ps),
        BumperLeft | BumperRight | TriggerLeft | TriggerRight => {
            pad_shoulder(l, cx, y, kind, pad_label(key, style))
        }
        StickLeft | StickRight | RotateLeft | RotateRight => pad_stick(l, cx, y, kind, ps),
        Dpad | DpadLeft | DpadRight | DpadUp | DpadDown => pad_dpad(l, cx, y, kind),
        Keycap => return keycap(l, x, y, key),
    }
    w
}

/// Draws pad glyph(s) with the left edge at `x`, vertically centred on `y`; returns its width.
fn pad_badge(
    l: &mut Layer,
    x: f32,
    y: f32,
    key: &str,
    style: crate::i18n::PadStyle,
) -> f32 {
    let parts = pad_badge_parts(key);
    let mut cx = x;
    for (i, part) in parts.iter().enumerate() {
        if i > 0 {
            pad_plus(l, cx + PAD_PLUS_W / 2., y);
            cx += PAD_PLUS_W;
        }
        cx += pad_glyph_single(l, cx, y, part, style);
    }
    cx - x
}

/// Approximate width of a hint face label for spacing footer badges. The
/// condensed Latin estimate is the previous shortcut; CJK glyphs are roughly
/// twice as wide and Thai combining marks take no advance.
fn hint_label_width(label: &str) -> f32 {
    label
        .chars()
        .map(|c| match u32::from(c) {
            0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E | 0x0300..=0x036F => 0.,
            0x1100..=0x11FF
            | 0x2E80..=0x9FFF
            | 0xAC00..=0xD7AF
            | 0xF900..=0xFAFF
            | 0xFF00..=0xFFEF => 18.3,
            _ => 9.5,
        })
        .sum()
}

// Reserve room for the widest row number on the page so moving the cursor
// doesn't shift the keycaps. Scale localized hints together when space is tight.
fn footer_badges(layer: &mut Layer, hints: &[(&str, &str)], count: usize, y: f32,
    pad: bool, style: crate::i18n::PadStyle) {
    let width = |key| if pad { pad_badge_width_for(key, style) } else { badge_width(key) };
    let counter = 36. + 24. * count.to_string().len() as f32;
    let fixed: f32 = hints.iter().map(|&(key, _)| width(key) + 6.).sum();
    let words: f32 = hints.iter().map(|&(_, label)| hint_label_width(label)).sum();
    let remaining = R - L - counter - fixed;
    let gap = ((remaining - words) / hints.len().max(1) as f32).clamp(12., 20.);
    let scale = ((remaining - gap * hints.len() as f32) / words.max(1.)).clamp(0., 1.);
    let size = (18.3 * scale * 10.).floor() / 10.;
    let mut right = R;
    for &(key, label) in hints {
        right -= width(key);
        if pad {
            pad_badge(layer, right, y, key, style);
        } else {
            keycap(layer, right, y, key);
        }
        right -= 6.;
        layer.label(label, Face::Hint, right, y, size, WHITE, 1., true);
        right -= hint_label_width(label) * scale + gap;
    }
}

/// Anchor for a row's bind badge so it sits on the row centre line just left of
/// the right-side value / toggle / verb / arrows. The RowView was already
/// translated for display, so only widget-generated labels need translating.
fn badge_anchor(
    view: &crate::core::tab::RowView,
    starred: bool,
    lang: crate::i18n::Language,
) -> BadgeAnchor {
    let text_x = if starred { L + 36. } else { L + 12. };
    let choice_max = (R - 24. - text_x) * 0.55;
    match &view.widget {
        crate::core::tab::Widget::Action { verb } if view.available => BadgeAnchor::BeforeText {
            text: (*verb).into(),
            right_edge: R - 24.,
            gap: 14.,
        },
        crate::core::tab::Widget::Switch { on } if view.available => BadgeAnchor::BeforeText {
            text: crate::i18n::tr(lang, if *on { "On" } else { "Off" }).into(),
            right_edge: R - 88.,
            gap: 14.,
        },
        crate::core::tab::Widget::Slider { .. } if view.available =>
            BadgeAnchor::RightEdge(widgets::SLIDER_LEFT - 14.),
        crate::core::tab::Widget::Choice { text } if view.available => BadgeAnchor::BeforeChoice {
            text: text.clone(),
            max_width: choice_max,
        },
        crate::core::tab::Widget::Choice { .. } => BadgeAnchor::BeforeChoice {
            text: crate::i18n::tr(lang, "Not Available").into(),
            max_width: choice_max,
        },
        _ if !view.available => BadgeAnchor::BeforeText {
            text: crate::i18n::tr(lang, "Not Available").into(),
            right_edge: R - 24.,
            gap: 14.,
        },
        _ => BadgeAnchor::RightEdge(R - 24.),
    }
}

// Translate first so the existing localized sentences still match. Only the
// action suffix can contain button names. A conflict path is user content.
fn ps_capture_prompt(prompt: &str) -> String {
    let start = prompt.rfind(". ").map_or(0, |i| i + 2);
    let actions = prompt[start..]
        .replace("LB/RB/LT/RT", "L1/R1/L2/R2")
        .replace("A =", "× =")
        .replace("B =", "○ =");
    format!("{}{actions}", &prompt[..start])
}

#[test]
fn ps_capture_preserves_translations_and_conflict_paths() {
    assert_eq!(ps_capture_prompt("Kombination drücken… (B = Abbrechen)"),
               "Kombination drücken… (○ = Abbrechen)");
    assert_eq!(ps_capture_prompt("Hold LB/RB/LT/RT + button"), "Hold L1/R1/L2/R2 + button");
    assert_eq!(ps_capture_prompt("Slot B = 2. A = Replace, B = Cancel"),
               "Slot B = 2. × = Replace, ○ = Cancel");
}

fn capture_row(
    l: &mut Layer,
    _capture: &crate::core::binds::Capture,
    prompt: &str,
    label: &str,
    y: f32,
    c: u32,
) {
    if let Some((head, tail)) = prompt.rsplit_once(". ") {
        l.label(head, Face::Row, L + 12., y - 10., 16., c, 1., false);
        l.label(tail, Face::Row, L + 12., y + 10., 16., c, 1., false);
    } else {
        l.label(label, Face::Row, L + 12., y - 10., 14., c, 0.76, false);
        l.label(prompt, Face::Row, L + 12., y + 9., 18.3, c, 1., false);
    }
}

fn display_breadcrumb(m: &Menu, lang: crate::i18n::Language) -> String {
    let mut names = Vec::new();
    let mut page = m.page;
    while page != HOME_PAGE && names.len() < 8 {
        names.push(
            crate::i18n::tr(lang, page_name(page))
                .to_uppercase(),
        );
        page = m.parent_of(page).0;
    }
    names.push(crate::i18n::tr(lang, "Mods").to_uppercase());
    names.reverse();
    names.join(" / ")
}

pub fn scene(m: &Menu, key: &str) -> Vec<Layer> {
    use crate::i18n::{tr, tr_path};
    let lang = m.language;
    let pad_style = m.pad_style();
    let build = crate::tabs::build_preview(m);
    let preview = if build.is_some() {
        None
    } else {
        crate::tabs::preview_card(m)
    };
    let banner_h = if build.is_some() {
        BUILD_BANNER_H
    } else if preview.is_some() {
        PREVIEW_BANNER_H
    } else {
        0.
    };
    let h = height(m);
    let home = m.page == HOME_PAGE;
    let def = page_def(m.page);
    let top = START_Y;
    let list_top = START_Y + banner_h;
    let mut y_cursor = list_top;
    let mut focus = list_top;
    let mut row_positions: Vec<(usize, f32)> = Vec::new();
    let mut header_positions: Vec<(&'static str, f32)> = Vec::new();
    let window = crate::menu::visible_window(m);
    for &entry in &window.entries {
        match entry {
            crate::menu::Entry::Header(text) => {
                // Sits low in the gap like BROWSE, so it belongs to the rows below it.
                header_positions.push((tr(lang, text), y_cursor + crate::menu::HEADER_H - 13.));
                y_cursor += crate::menu::HEADER_H;
            }
            crate::menu::Entry::Row(r) => {
                if r == m.row {
                    focus = y_cursor;
                }
                row_positions.push((r, y_cursor + ROW / 2.0));
                y_cursor += ROW;
                if home && m.home_banner_is_row(r) {
                    y_cursor += UPDATE_GAP;
                }
            }
        }
    }
    let top_edge_row = window.entries.first().and_then(|e| match *e {
        crate::menu::Entry::Row(r) if r > 0 => Some(r),
        _ => None,
    });
    let bottom_edge_row = window.entries.last().and_then(|e| match *e {
        crate::menu::Entry::Row(r) if r + 1 < m.count() => Some(r),
        _ => None,
    });
    let mut bg = Layer::new(0, 0., 0., W, h);
    bg.role = LayerRole::Frame;
    bg.shapes.push(Shape::Gradient(
        rect(0., 0., W, h),
        pt(0., h),
        pt(W, 0.),
        vec![
            stop(0., 0x432b4f, 0.94),
            stop(0.52, 0x673f6c, 0.94),
            stop(0.82, 0x784676, 0.94),
            stop(1., 0x905086, 0.94),
        ],
    ));
    let heading = display_breadcrumb(m, lang);
    let mut title = Layer::new(ID_TITLE, 0., 0., W, START_Y);
    title.role = LayerRole::Title;
    title.label(&heading, Face::Title, L, top - 25., 26.4, WHITE, 1., false);
    let mut body_chrome = Layer::new(ID_BODY_CHROME, 0., 0., W, h);
    let count = m.count();
    let y = h - 28.;
    // Own tiny layer so row-to-row cursor moves don't redraw the full-panel background & footer.
    let mut counter = Layer::new(7, 0., h - 52., 220., 48.);
    counter.role = LayerRole::Frame;
    counter.label(
        &format!("{}{COUNTER_SLASH}{}", m.row + 1, count),
        Face::Number,
        L,
        24.,
        18.3,
        0xe6e6e6,
        1.,
        false,
    );
    let pad = m.using_pad;
    if m.binds.capture.is_none() {
        let mut hints = Vec::with_capacity(4);
        if pad {
            if m.pad_combo != crate::pad::PadCombo::Off {
                hints.push((m.pad_combo.badge(), tr(lang, "CLOSE")));
            }
        } else if !m.typing() || !crate::keys::is_text_key(m.toggle_key) {
            hints.push((key, tr(lang, "CLOSE")));
        }
        if home || def.is_some_and(|d| d.open_footer) {
            hints.push((if pad { "A" } else { "Enter" }, tr(lang, "OPEN")));
        } else {
            let back = if pad { "B" } else if m.typing() { "Esc" } else { "Backspace" };
            hints.push((back, tr(lang, "BACK")));
        }
        if let Some(target) = m.focused_fav_target() {
            let fav = if m.is_favorited(target) { "UNFAV" } else { "FAV" };
            hints.push((if pad { "Y" } else { "F" }, tr(lang, fav)));
            if m.bind_target().is_some() {
                hints.push((if pad { "X" } else { "K" }, tr(lang, "SET KEYBIND")));
            }
        } else if m.managing() && m.bind_target().is_some() {
            hints.push((if pad { "X" } else { "Delete" }, tr(lang, "REMOVE")));
            hints.push((if pad { "A" } else { "Enter" }, tr(lang, "REBIND")));
        }
        footer_badges(&mut bg, &hints, count, y, pad, pad_style);
    }
    if window.total > window.capacity && window.capacity > 0 {
        let body_h = window.capacity as f32 * ROW;
        let unit = body_h / window.total as f32;
        body_chrome.fill(
            rect(
                R + 6.,
                list_top + unit * window.start as f32,
                6.,
                unit * window.capacity as f32,
            ),
            3.,
            WHITE,
            0.28,
        );
    }
    let mut marker = Layer::new(1, L, focus, R - L, ROW);
    marker.shapes.push(Shape::Gradient(
        rect(0., 0., R - L, ROW),
        pt(322., 0.),
        pt(435., 141.),
        vec![stop(0., WHITE, 1.), stop(1., WHITE, 0.305)],
    ));
    marker.edge(rect(0.5, 0.5, R - L - 1., ROW - 1.), 0., WHITE, 0.48, 1.);
    let mut light = Layer::new(2, 0., 0., W, h);
    let mut dark = Layer::new(3, 0., 0., W, h);
    let mut knobs = vec![];
    let managing = m.managing();
    let active_tab = if managing { None } else { m.active_tab() };
    for &(row, row_y) in &row_positions {
        let y = row_y;
        let edge = top_edge_row == Some(row) || bottom_edge_row == Some(row);
        let fade = edge && row != m.row;
        let dir = if top_edge_row == Some(row) { -1. } else { 1. };
        let first = light.shapes.len();
        let mut view = m.row_view(row);
        crate::i18n::translate_row_view(lang, &mut view);
        let index = m.index(row);
        let fav_target = m.fav_target_at(row);
        let starred = fav_target.is_some_and(|t| m.is_favorited(t));
        let binding = if managing {
            row.checked_sub(crate::core::binds::FIXED_ROWS)
                .and_then(|r| m.binds.rows.get(r))
        } else {
            fav_target.and_then(|t| m.binds.get(t))
        };
        let subtitle = active_tab
            .and_then(|tab| tab.subtitle(m, row))
            .map(|s| tr_path(lang, s));
        // Keep the BROWSE header divider gap under Favorites (shifted by the
        // update banner when present).
        let favorites_row = 1 + usize::from(home && m.home_banner().is_some());
        if home && m.home_banner_is_row(row) {
            let bounds = rect(L, y - ROW / 2., R - L, ROW);
            body_chrome.shapes.push(Shape::Gradient(
                bounds, pt(L, y), pt(R, y),
                vec![stop(0., WHITE, 0.11), stop(1., WHITE, 0.05)],
            ));
        } else if !(home && row == favorites_row)
            && (row + 1 == count || bottom_edge_row != Some(row))
        {
            body_chrome.shapes.push(Shape::Gradient(
                rect(L, y + ROW / 2. - 0.5, R - L, 1.),
                pt(L, 0.),
                pt(R, 0.),
                vec![
                    stop(0., WHITE, 0.28),
                    stop(0.54, WHITE, 0.20),
                    stop(1., WHITE, 0.),
                ],
            ));
        }
        for (l, selected, c) in [(&mut light, false, 0xe6e6e6), (&mut dark, true, INK)] {
            if row == m.row
                && let Some(capture) = &m.binds.capture
            {
                let raw_prompt = capture.prompt();
                let prompt = tr(lang, &raw_prompt);
                let ps_prompt;
                let prompt = if capture.pad && pad_style == crate::i18n::PadStyle::PlayStation {
                    ps_prompt = ps_capture_prompt(prompt);
                    &ps_prompt
                } else {
                    prompt
                };
                capture_row(l, capture, prompt, &view.label, y, c);
                continue;
            }
            if managing {
                if let Some(b) = binding {
                    let (parent, name) = b.path.rsplit_once(" / ").unwrap_or(("", &b.path));
                    let parent = tr_path(lang, parent);
                    let name = tr(lang, name);
                    if !parent.is_empty() {
                        l.label(&parent, Face::Row, L + 12., y - 10., 13.5, c, 0.76, false);
                    }
                    if !name.is_empty() {
                        let name_y = if parent.is_empty() { y } else { y + 9. };
                        l.label(name, Face::Row, L + 12., name_y, 18.3, c, 1., false);
                    }
                    if let Some(spec) = BadgeSpec::from_binding(b) {
                        l.shapes.push(Shape::Bind(
                            spec,
                            BadgeAnchor::RightEdge(R - 24.),
                            y,
                            pad_style,
                        ));
                    }
                } else {
                    widgets::row(
                        l,
                        &view,
                        starred,
                        selected,
                        c,
                        y,
                        fade,
                        dir,
                        index,
                        &mut knobs,
                        lang,
                    );
                }
                continue;
            }
            let start = l.shapes.len();
            if let Some(path) = &subtitle {
                l.label(path, Face::Row, L + 12., y - 10., 13.5, c, 0.76, false);
            }
            widgets::row(
                l,
                &view,
                starred,
                selected,
                c,
                y,
                fade,
                dir,
                index,
                &mut knobs,
                lang,
            );
            // Two-line rows: only the left label/star drop below the path; values stay centred.
            if subtitle.is_some() {
                let skip = start + 1;
                for sh in &mut l.shapes[skip..] {
                    match sh {
                        Shape::Text(.., ty, _, _, _, false) | Shape::Star(_, ty, ..) | Shape::Cycle(.., ty) => *ty += 8.,
                        Shape::Path(pts, ..) => pts.iter_mut().for_each(|p| p.Y += 8.),
                        _ => {}
                    }
                }
            }
            if let Some(spec) = binding.and_then(BadgeSpec::from_binding) {
                l.shapes.push(Shape::Bind(
                    spec,
                    badge_anchor(&view, starred, lang),
                    y,
                    pad_style,
                ));
            }
        }
        if fade {
            light.fade_from(first, y, dir, ROW / 2.);
        }
    }
    let mut below = light.clone();
    below.id = 4;
    light.clip = Some((0., focus));
    dark.clip = Some((focus, focus + ROW));
    below.clip = Some((focus + ROW, h));
    let mut layers = vec![bg, marker, light, dark, below, counter, title];
    if !body_chrome.shapes.is_empty() {
        layers.push(body_chrome);
    }
    if !header_positions.is_empty() {
        let mut headers = Layer::new(5, 0., 0., W, h);
        for (text, cy) in header_positions {
            widgets::header(&mut headers, text, cy);
        }
        layers.push(headers);
    }
    if let Some(panel) = build {
        let mut banner = Layer::new(6, 0., START_Y, W, BUILD_BANNER_H);
        let card_box = rect(L, 0., R - L, BUILD_CARD_H);
        banner.fill(card_box, 0., 0x160e1c, 0.42);
        let img_box = rect(L, 0., PREVIEW_IMG_W, PREVIEW_IMG_H);
        banner.shapes.push(Shape::Image(
            img_box,
            panel.image_key,
            panel.model_name,
            tr(lang, "No image"),
        ));
        banner.edge(
            rect(L + 0.5, 0.5, PREVIEW_IMG_W - 1., PREVIEW_IMG_H - 1.),
            0.,
            WHITE,
            0.30,
            1.,
        );
        // Bottom slot-icon strip below the thumbnail (mirrors GTA VI's mod_group strip).
        let strip_count = panel.badges.len().min(8);
        if strip_count > 0 {
            let badge_sz = 24.0f32;
            let gap = 4.0f32;
            let strip_w = strip_count as f32 * badge_sz + (strip_count - 1) as f32 * gap;
            let start_x = L + (PREVIEW_IMG_W - strip_w) / 2.0;
            let badge_y = PREVIEW_IMG_H + (BUILD_CARD_H - PREVIEW_IMG_H - badge_sz) / 2.0;
            for (idx, b) in panel.badges.iter().take(strip_count).enumerate() {
                let bx = start_x + idx as f32 * (badge_sz + gap);
                let box_ = rect(bx, badge_y, badge_sz, badge_sz);
                let (fill_c, fill_a, edge_c, edge_a, edge_w) = match (b.focused, b.active) {
                    (true, true) => (PINK, 0.26, PINK, 1.0, 1.6),
                    (true, false) => (WHITE, 0.10, PINK, 1.0, 1.6),
                    (false, true) => (WHITE, 0.18, WHITE, 0.62, 1.0),
                    (false, false) => (0x160e1c, 0.42, WHITE, 0.16, 1.0),
                };
                banner.fill(box_, 3., fill_c, fill_a);
                banner.edge(
                    rect(bx + 0.5, badge_y + 0.5, badge_sz - 1., badge_sz - 1.),
                    3.,
                    edge_c,
                    edge_a,
                    edge_w,
                );
                if let Some(icon_key) = b.icon_key {
                    let opacity = if b.active || b.focused { 1.0 } else { 0.34 };
                    banner.shapes.push(Shape::Icon(
                        rect(bx + 3., badge_y + 3., badge_sz - 6., badge_sz - 6.),
                        icon_key,
                        opacity,
                    ));
                } else {
                    let col = if b.focused { PINK } else { WHITE };
                    let alpha = if b.active || b.focused { 0.95 } else { 0.40 };
                    banner.centered(b.fallback, bx + badge_sz / 2., badge_y + badge_sz / 2., 9.5, badge_sz, col, alpha);
                }
            }
        }
        // Subtle vertical divider between left image/icons column and right slot legend.
        banner.fill(rect(L + PREVIEW_IMG_W, PREVIEW_IMG_H, 1., BUILD_CARD_H - PREVIEW_IMG_H), 0., WHITE, 0.22);
        banner.edge(
            rect(L + 0.5, 0.5, R - L - 1., BUILD_CARD_H - 1.),
            0.,
            WHITE,
            0.22,
            1.,
        );
        // Right column: category + fitted count, weapon title, divider, and slot legend rows.
        let text_x = L + PREVIEW_IMG_W + 16.;
        let content_w = R - 12. - text_x;
        let panel_title = tr(lang, panel.title);
        let title_size = if panel_title.chars().count() > 20 { 22.0 } else { 25.0 };
        banner.shapes.push(Shape::TrimmedText(
            panel_title.to_string(),
            Face::Title,
            text_x,
            26.,
            title_size,
            content_w,
            WHITE,
            1.,
            false,
        ));
        banner.fill(rect(text_x, 44., content_w, 1.), 0., WHITE, 0.18);
        let slot_label_w = 100.;
        let val_x = text_x + 106.;
        let val_w = content_w - 106.;
        for (idx, s) in panel.slots.iter().take(5).enumerate() {
            let row_y = 62. + idx as f32 * 26.;
            if s.focused {
                banner.fill(rect(text_x - 6., row_y - 12., content_w + 10., 24.), 2., WHITE, 0.10);
                banner.fill(rect(text_x - 6., row_y - 12., 3., 24.), 0., PINK, 1.0);
            }
            let (sc, sa) = if s.focused {
                (PINK, 1.0)
            } else if s.fitted {
                (0xd6cfe0, 0.85)
            } else {
                (0xd6cfe0, 0.58)
            };
            banner.shapes.push(Shape::TrimmedText(
                crate::i18n::tr_text(lang, &s.slot),
                Face::Row,
                text_x + 2.,
                row_y,
                15.5,
                slot_label_w,
                sc,
                sa,
                false,
            ));
            let (vc, va) = if s.fitted {
                (WHITE, 1.0)
            } else if s.focused {
                (0xd6cfe0, 0.85)
            } else {
                (0xd6cfe0, 0.50)
            };
            banner.shapes.push(Shape::TrimmedText(
                crate::i18n::tr_text(lang, &s.value),
                Face::Row,
                val_x,
                row_y,
                16.0,
                val_w,
                vc,
                va,
                true,
            ));
        }
        if let Some(over) = &panel.overflow {
            let over_y = 62. + panel.slots.len().min(4) as f32 * 26.;
            banner.shapes.push(Shape::TrimmedText(
                crate::i18n::tr_text(lang, over),
                Face::Row,
                text_x + 2.,
                over_y,
                15.0,
                content_w - 2.,
                0xd6cfe0,
                0.72,
                false,
            ));
        }
        banner.shapes.push(Shape::Gradient(
            rect(L, BUILD_BANNER_H - 6., R - L, 1.),
            pt(L, 0.),
            pt(R, 0.),
            vec![
                stop(0., WHITE, 0.28),
                stop(0.54, WHITE, 0.20),
                stop(1., WHITE, 0.),
            ],
        ));
        layers.push(banner);
    } else if let Some(card) = preview {
        let mut banner = Layer::new(6, 0., START_Y, W, PREVIEW_BANNER_H);
        let card_box = rect(L, 0., R - L, PREVIEW_IMG_H);
        banner.fill(card_box, 0., 0x160e1c, 0.42);
        let img_box = rect(L, 0., PREVIEW_IMG_W, PREVIEW_IMG_H);
        banner.shapes.push(Shape::Image(
            img_box,
            card.image_key,
            card.model_name,
            tr(lang, "No image"),
        ));
        banner.edge(
            rect(L + 0.5, 0.5, PREVIEW_IMG_W - 1., PREVIEW_IMG_H - 1.),
            0.,
            WHITE,
            0.30,
            1.,
        );
        banner.edge(
            rect(L + 0.5, 0.5, R - L - 1., PREVIEW_IMG_H - 1.),
            0.,
            WHITE,
            0.22,
            1.,
        );
        // Two groups: what it is (category + name) at the top, what Enter does at the bottom.
        let text_x = L + PREVIEW_IMG_W + 20.;
        let subtitle = tr(lang, card.subtitle).to_uppercase();
        banner.label(
            &subtitle,
            Face::Row,
            text_x,
            30.,
            13.5,
            0xd6cfe0,
            0.68,
            false,
        );
        let card_title = tr(lang, card.title);
        let title_size = if card_title.chars().count() > 22 { 20.5 } else { 24.0 };
        banner.label(card_title, Face::Title, text_x, 60., title_size, WHITE, 1., false);
        let key = if m.using_pad { "A" } else { "Enter" };
        let key_w = if m.using_pad {
            pad_badge(&mut banner, text_x, 108., key, pad_style)
        } else {
            keycap(&mut banner, text_x, 108., key)
        };
        banner.label(
            tr(lang, card.action),
            Face::Hint,
            text_x + key_w + 8.,
            109.,
            18.3,
            WHITE,
            1.,
            false,
        );
        banner.shapes.push(Shape::Gradient(
            rect(L, PREVIEW_BANNER_H - 6., R - L, 1.),
            pt(L, 0.),
            pt(R, 0.),
            vec![
                stop(0., WHITE, 0.28),
                stop(0.54, WHITE, 0.20),
                stop(1., WHITE, 0.),
            ],
        ));
        layers.push(banner);
    }
    layers.extend(knobs);
    layers
}
#[test]
fn bind_badges_keep_right_side_values_centred() {
    use crate::menu::Fav;
    // Switch row with pad+key bind: value/toggle and badge share the row centre line,
    // and the left label is not pushed down.
    let mut m = Menu::fake();
    m.page = crate::tabs::player::HEALTH_PAGE;
    m.row = 0;
    m.load_binds(vec![(
        Fav::Row(crate::tabs::player::PLAYER_INVINCIBLE).encode().unwrap(),
        "pad:LB+X;key:G".into(),
    )]);
    let layers = scene(&m, "F8");
    let y0 = START_Y + ROW / 2.;
    let light = &layers[2];
    let badge_y = light
        .shapes
        .iter()
        .find_map(|s| match s {
            Shape::Bind(spec, BadgeAnchor::BeforeText { text, right_edge, .. }, y, _) => {
                assert_eq!(text, "Off");
                assert!((*right_edge - (R - 88.)).abs() < 0.01);
                assert!(spec.pad.is_some() && spec.key.is_some());
                Some(*y)
            }
            _ => None,
        })
        .expect("switch bind badge");
    assert!((badge_y - y0).abs() < 0.01);
    for want in ["Invincible", "Off"] {
        let y = light
            .shapes
            .iter()
            .find_map(|s| match s {
                Shape::Text(t, Face::Row, _, y, ..) if t == want => Some(*y),
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing {want}"));
        assert!((y - y0).abs() < 0.01, "{want} y={y} row={y0}");
    }

    // Action row: verb "Apply" stays centred with the badge.
    m = Menu::fake();
    m.page = crate::tabs::player::HEALTH_PAGE;
    m.top = 2;
    m.row = 8;
    m.load_binds(vec![(
        Fav::Row(crate::tabs::player::PLAYER_RESTORE_VITALS).encode().unwrap(),
        "pad:LB+X;key:G".into(),
    )]);
    let layers = scene(&m, "F8");
    let light = &layers[2];
    let badge_y = light
        .shapes
        .iter()
        .find_map(|s| match s {
            Shape::Bind(_, BadgeAnchor::BeforeText { text, right_edge, .. }, y, _) => {
                assert_eq!(text, "Apply");
                assert!((*right_edge - (R - 24.)).abs() < 0.01);
                Some(*y)
            }
            _ => None,
        })
        .expect("action bind badge");
    let verb_y = light
        .shapes
        .iter()
        .find_map(|s| match s {
            Shape::Text(t, Face::Row, _, y, _, _, _, true) if t == "Apply" => Some(*y),
            _ => None,
        })
        .expect("Apply verb");
    assert_eq!(badge_y, verb_y);

    // Choice row: value + arrows stay centred and the badge anchors before the choice.
    m = Menu::fake();
    m.page = crate::tabs::player::CASH_PAGE;
    m.row = 0;
    m.load_binds(vec![(
        Fav::Row(crate::tabs::player::CASH_AMOUNT)
            .encode()
            .unwrap(),
        "pad:LB+X;key:G".into(),
    )]);
    let layers = scene(&m, "F8");
    let light = &layers[2];
    let y2 = START_Y + ROW * 0.5;
    let badge_y = light
        .shapes
        .iter()
        .find_map(|s| match s {
            Shape::Bind(_, BadgeAnchor::BeforeChoice { text, .. }, y, _) => {
                assert_eq!(text, "$5,000");
                Some(*y)
            }
            _ => None,
        })
        .expect("choice bind badge");
    let cycle_y = light
        .shapes
        .iter()
        .find_map(|s| match s {
            Shape::Cycle(label, value, _, y, ..) if label == "Cash Amount" => {
                assert_eq!(value, "$5,000");
                Some(*y)
            }
            _ => None,
        })
        .expect("choice cycle");
    assert_eq!(badge_y, cycle_y);
    assert_eq!(cycle_y, y2);

    // Two-line Search hit: subtitle + label on the left, value/badge stay on the centre line.
    m = Menu::fake();
    m.page = crate::tabs::SEARCH_BASE;
    for c in b"REPAIR" {
        m.type_key(*c as u32);
    }
    m.row = 1;
    let token = m.focused_fav_target().unwrap().encode().unwrap();
    m.load_binds(vec![(token, "pad:LB+X;key:G".into())]);
    let layers = scene(&m, "F8");
    let light = &layers[2];
    let hit_y = START_Y + ROW * 1.5;
    let badge_y = light
        .shapes
        .iter()
        .find_map(|s| match s {
            Shape::Bind(_, BadgeAnchor::BeforeText { text, .. }, y, _) => {
                assert_eq!(text, "Apply");
                Some(*y)
            }
            _ => None,
        })
        .expect("hit bind badge");
    let verb_y = light
        .shapes
        .iter()
        .find_map(|s| match s {
            Shape::Text(t, Face::Row, _, y, _, _, _, true) if t == "Apply" => Some(*y),
            _ => None,
        })
        .expect("hit verb");
    assert_eq!(badge_y, hit_y);
    assert_eq!(verb_y, hit_y);
    let sub_y = light
        .shapes
        .iter()
        .find_map(|s| match s {
            Shape::Text(t, Face::Row, _, y, ..) if t == "Vehicles / Current Vehicle" => Some(*y),
            _ => None,
        })
        .expect("hit subtitle");
    assert!((sub_y - (hit_y - 10.)).abs() < 0.01);
}

#[test]
fn home_update_banner_shows_label_left_and_version_right() {
    let mut m = Menu::fake();
    m.set_update_notice(Some("v1.2.2".into()));
    m.row = 0;
    let layers = scene(&m, "F8");
    let light = &layers[2];
    let label = light.shapes.iter().find_map(|s| match s {
        Shape::Text(t, Face::Row, x, _, _, _, _, false) if t == "New update available" => Some(*x),
        _ => None,
    });
    let version = light.shapes.iter().find_map(|s| match s {
        Shape::Text(t, Face::Row, x, _, _, _, _, true) if t == "v1.2.1 → v1.2.2" => Some(*x),
        _ => None,
    });
    let lx = label.expect("banner label");
    let vx = version.expect("banner version");
    assert!(lx < W / 2., "label x={lx}");
    assert_eq!(vx, R - 12.);
    assert!(!light.shapes.iter().any(|s| matches!(s,
        Shape::Line(a, _, ..) if a.X > W / 2. && a.Y < START_Y + ROW
    )));
    assert!(light.shapes.iter().any(|s| matches!(s,
        Shape::Text(t, _, _, y, ..) if t == "Search" && *y == START_Y + ROW * 1.5 + UPDATE_GAP
    )));
    // No favourite star on the non-favoritable banner row.
    assert!(!light.shapes.iter().any(|s| matches!(s, Shape::Star(..))));

    for (tag, stacked) in [
        ("2.0.0", false),
        ("v12.34.56", false),
        ("v1234567890.1234567890.12-beta.1", true),
    ] {
        assert!(m.set_update_notice(Some(tag.into())));
        let layers = scene(&m, "F8");
        let shapes = &layers[2].shapes;
        let expected = format!("{} → {tag}", crate::core::update::current_version_tag());
        let label_y = shapes.iter().find_map(|s| match s {
            Shape::Text(t, _, _, y, ..) if t == "New update available" => Some(*y),
            _ => None,
        }).unwrap();
        assert!(shapes.iter().any(|s| matches!(s,
            Shape::Text(t, Face::Row, x, y, _, _, _, true)
                if t == &expected && *x == vx && (*y > label_y) == stacked
        )));
    }

    for lang in crate::i18n::Language::ALL {
        m.language = lang;
        let label = crate::i18n::tr(lang, crate::core::update::UPDATE_LABEL);
        let layers = scene(&m, "F8");
        assert!(layers[2].shapes.iter().any(|s| matches!(s,
            Shape::Text(t, Face::Row, _, _, _, _, _, false) if t == label
        )), "{}", lang.code());
    }

    // Without an update the Home scene has no banner row/version.
    let mut plain = Menu::fake();
    plain.row = 0;
    assert!(!plain.set_update_notice(Some("v1.2.1".into())));
    assert!(!plain.set_update_notice(Some("v0.9.9".into())));
    let layers = scene(&plain, "F8");
    assert!(!layers[2].shapes.iter().any(|s| matches!(s,
        Shape::Text(t, ..) if t == "New update available" || t.contains("→"))));
}

#[test]
fn heading_shows_full_path() {
    let mut m = Menu::fake();
    crate::tabs::init_menu(&mut m);
    assert_eq!(m.breadcrumb(), "MODS");
    m.page = crate::tabs::VEHICLES_BASE + 1;
    assert_eq!(m.breadcrumb(), "MODS / VEHICLES / SUPER");
    m.page = crate::tabs::VEHICLES_BASE;
    assert_eq!(m.breadcrumb(), "MODS / VEHICLES");
}
#[test]
fn german_footer_leaves_counter_space() {
    let mut m = Menu::fake();
    m.language = crate::i18n::Language::De;
    m.page = crate::tabs::player::OUTFITS_PAGE;
    m.row = 1;
    for _ in 0..2 {
        let layers = scene(&m, "Insert");
        let (x, size, label) = layers[0].shapes.iter().find_map(|s| match s {
            Shape::Text(label, Face::Hint, x, _, size, ..) if label == "TASTE BELEGEN" =>
                Some((*x, *size, label)),
            _ => None,
        }).unwrap();
        assert!(x - hint_label_width(label) * size / 18.3 >= L + 84.);
        m.press(crate::keys::FAV);
    }
}

#[test]
fn footer_matches_page() {
    let mut pages = vec![HOME_PAGE, crate::tabs::FAV_PAGE];
    for (ti, tab) in crate::tabs::TABS.iter().enumerate() {
        for local in 0..tab.pages().len() {
            pages.push(crate::tabs::global_page(ti, local));
        }
    }
    for page in pages {
        let mut m = Menu::fake();
        m.page = page;
        m.row = 0;
        let layers = scene(&m, "F8");
        let labels = layers[0]
            .shapes
            .iter()
            .filter_map(|s| match s {
                Shape::Text(s, Face::Hint | Face::Badge, _, y, ..) if *y > height(&m) - 48. => {
                    Some(s.as_str())
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        let open = page == HOME_PAGE
            || crate::menu::page_def(page).is_some_and(|d| d.open_footer);
        let mut expected = vec!["F8", "CLOSE"];
        if open {
            expected.extend(["Enter", "OPEN"]);
        } else {
            expected.extend([if m.typing() {"Esc"} else {"Backspace"}, "BACK"]);
        }
        if m.fav_target_at(0).is_some() {
            expected.extend(["F", "FAV"]);
            if m.bind_target().is_some(){expected.extend(["K","SET KEYBIND"]);}
        }
        assert_eq!(labels, expected, "page {page}");
    }
    // Favorited item shows UNFAV hint.
    let mut m = Menu::fake();
    m.page = crate::tabs::player::PLAYER_PAGE;
    m.row = 0;
    m.press(crate::keys::FAV);
    let layers = scene(&m, "F8");
    let labels = layers[0]
        .shapes
        .iter()
        .filter_map(|s| match s {
            Shape::Text(s, Face::Hint | Face::Badge, _, y, ..) if *y > height(&m) - 48. => {
                Some(s.as_str())
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(labels, vec!["F8", "CLOSE", "Enter", "OPEN", "F", "UNFAV"]);
}

#[test]
fn pad_tokens_measure_what_they_draw() {
    use crate::i18n::PadStyle::{PlayStation, Xbox};
    use PadGlyphKind::*;
    for style in [Xbox, PlayStation] {
        for (token, kind, width) in [
            ("LB", BumperLeft, 30.), ("RB", BumperRight, 30.),
            ("LT", TriggerLeft, 22.), ("RT", TriggerRight, 22.),
            ("L", MoveLeft, 20.), ("R", MoveRight, 20.),
            ("LS", StickLeft, 21.), ("RS", StickRight, 21.),
            ("L3", StickLeft, 21.), ("R3", StickRight, 21.),
            ("RotateL", RotateLeft, 32.), ("RotateR", RotateRight, 32.),
            ("Dpad", Dpad, 20.), ("D-pad", Dpad, 20.),
            ("Up", DpadUp, 20.), ("Down", DpadDown, 20.),
            ("Left", DpadLeft, 20.), ("Right", DpadRight, 20.),
            ("View", View, 20.), ("Select", View, 20.), ("Share", View, 20.),
            ("Menu", Menu, 20.), ("Start", Menu, 20.), ("Options", Menu, 20.),
        ] {
            assert_eq!(pad_glyph_kind_for(token, style), kind, "{token}");
            assert_eq!(pad_badge_width_for(token, style), width, "{token}");
            let mut layer = Layer::new(0, 0., 0., 160., 40.);
            assert_eq!(pad_badge(&mut layer, 3., 20., token, style), width);
            assert!(!layer.shapes.is_empty());
        }
        for (key, width) in [
            ("A+B+X+Y", 116.), (" LB + RB + Up ", 104.), ("LT+LS", 55.),
            ("RT+Down", 54.), ("View+Menu", 52.), ("RB+Left", 62.),
            ("LS+RS", 54.), ("RB+Right", 62.), (" + ", 0.),
        ] {
            let mut layer = Layer::new(0, 0., 0., 160., 40.);
            assert_eq!(pad_badge_width_for(key, style), width);
            assert_eq!(pad_badge(&mut layer, 3., 20., key, style), width);
        }
        assert_eq!(pad_glyph_kind_for("F2", style), Keycap);
        assert_eq!(pad_badge_width_for("F2", style), badge_width("F2"));
    }
    for (key, xbox, ps) in [
        ("Select", "View", "Share"), ("Start", "Menu", "Options"),
        ("L3", "LS", "L3"), ("R3", "RS", "R3"),
    ] {
        assert_eq!(pad_label(key, Xbox), xbox);
        assert_eq!(pad_label(key, PlayStation), ps);
    }
}

#[test]
fn dpad_highlights_only_the_requested_arm() {
    for (key, dx, dy) in [("Left", -1., 0.), ("Right", 1., 0.), ("Up", 0., -1.),
                          ("Down", 0., 1.), ("Dpad", 0., 0.)] {
        let mut layer = Layer::new(0, 0., 0., 20., 20.);
        pad_dpad(&mut layer, 10., 10., pad_glyph_kind(key));
        assert!(matches!(layer.shapes[0], Shape::Path(_, true, PAD_GREY, _, 0.)));
        if key == "Dpad" {
            assert_eq!(layer.shapes.len(), 2);
        } else {
            assert_eq!(layer.shapes.len(), 3);
            let Shape::Box(bounds, _, WHITE, _, 0.) = layer.shapes[1] else { panic!("{key}") };
            assert!(((bounds.left + bounds.right) / 2. - 10. - dx * 6.25).abs() < 0.01);
            assert!(((bounds.top + bounds.bottom) / 2. - 10. - dy * 6.25).abs() < 0.01);
        }
    }
}

#[test]
fn pad_glyphs_replace_keycaps_only_with_pad() {
    // Circle face buttons, bumpers, sticks and d-pad directions.
    assert_eq!(pad_glyph_kind("A"), PadGlyphKind::Circle);
    assert_eq!(pad_glyph_kind("B"), PadGlyphKind::Circle);
    assert_eq!(pad_glyph_kind("X"), PadGlyphKind::Circle);
    assert_eq!(pad_glyph_kind("Y"), PadGlyphKind::Circle);
    assert_eq!(pad_glyph_kind("LB"), PadGlyphKind::BumperLeft);
    assert_eq!(pad_glyph_kind("LT"), PadGlyphKind::TriggerLeft);
    assert_eq!(pad_glyph_kind("RB"), PadGlyphKind::BumperRight);
    assert_eq!(pad_glyph_kind("RT"), PadGlyphKind::TriggerRight);
    assert_eq!(pad_glyph_kind("LS"), PadGlyphKind::StickLeft);
    assert_eq!(pad_glyph_kind("RS"), PadGlyphKind::StickRight);
    assert_eq!(pad_glyph_kind("Left"), PadGlyphKind::DpadLeft);
    assert_eq!(pad_glyph_kind("Right"), PadGlyphKind::DpadRight);
    assert_eq!(pad_glyph_kind("L"), PadGlyphKind::MoveLeft);
    assert_eq!(pad_glyph_kind("R"), PadGlyphKind::MoveRight);
    // Keyboard keys stay key caps.
    for key in ["Enter", "Backspace", "F", "F2", "Insert", "Delete"] {
        assert_eq!(pad_glyph_kind(key), PadGlyphKind::Keycap, "{key}");
    }
    // Combos split into two glyphs around the plus.
    assert_eq!(pad_badge_parts("RB+Right"), vec!["RB", "Right"]);
    assert_eq!(pad_badge_parts("LB+RB"), vec!["LB", "RB"]);
    assert_eq!(pad_badge_parts("LS+RS"), vec!["LS", "RS"]);
    assert_eq!(pad_badge_parts("RB+Left"), vec!["RB", "Left"]);
    assert_eq!(pad_badge_parts("A"), vec!["A"]);
    // Widths derive from the glyphs (plus a 12 px divider between combo glyphs).
    assert_eq!(pad_badge_width("A"), 20.);
    assert_eq!(pad_badge_width("LB"), 30.);
    assert_eq!(pad_badge_width("LS"), 21.);
    assert_eq!(pad_badge_width("Right"), 20.);
    assert_eq!(pad_badge_width("LB+RB"), 30. + 12. + 30.);
    assert_eq!(pad_badge_width("LS+RS"), 21. + 12. + 21.);
    assert_eq!(pad_badge_width("RB+Right"), 30. + 12. + 20.);
    // Keyboard widths are untouched.
    assert_eq!(badge_width("Enter"), 48.);
    assert_eq!(badge_width("Backspace"), 84.);
    assert_eq!(badge_width("F"), 28.);
}

#[test]
fn pad_footer_draws_glyphs_and_keeps_keyboard_caps() {
    let mut m = Menu::fake();
    crate::tabs::init_menu(&mut m);
    m.page = crate::tabs::player::FOOT_PAGE;
    m.row = 0;
    m.pad_combo = crate::pad::PadCombo::RbRight;
    m.using_pad = true;
    let layers = scene(&m, "F8");
    // Footer glyphs: RB bumper + plus + Right d-pad arm, circle B (back) and Y (fav).
    let footer = &layers[0].shapes;
    assert!(footer.iter().any(|s| matches!(s, Shape::Centered(t, ..) if t == "B")));
    assert!(footer.iter().any(|s| matches!(s, Shape::Centered(t, ..) if t == "Y")));
    assert!(footer.iter().any(|s| matches!(s, Shape::Centered(t, ..) if t == "RB")));
    assert!(footer.iter().any(|s| matches!(s, Shape::Path(..))));
    assert!(footer.iter().any(|s| matches!(s, Shape::Ellipse(..))));
    assert!(!footer.iter().any(|s| matches!(s, Shape::Text(_, Face::Badge, ..))));
    // Keyboard mode still uses key caps with badge text.
    m.using_pad = false;
    let layers = scene(&m, "F8");
    let keys = layers[0]
        .shapes
        .iter()
        .filter_map(|s| match s {
            Shape::Text(t, Face::Badge, ..) => Some(t.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(keys.contains(&"F8"));
    assert!(keys.contains(&"Backspace"));
    assert!(keys.contains(&"F"));
    assert!(!layers[0]
        .shapes
        .iter()
        .any(|s| matches!(s, Shape::Centered(..))));
}

#[test]
fn playstation_glyphs_map_face_buttons_and_controller_labels() {
    use crate::i18n::PadStyle::{PlayStation, Xbox};
    assert_eq!(pad_glyph_kind_for("A", PlayStation), PadGlyphKind::Cross);
    assert_eq!(pad_glyph_kind_for("B", PlayStation), PadGlyphKind::PsCircle);
    assert_eq!(pad_glyph_kind_for("X", PlayStation), PadGlyphKind::Square);
    assert_eq!(pad_glyph_kind_for("Y", PlayStation), PadGlyphKind::Triangle);
    assert_eq!(pad_glyph_kind_for("A", Xbox), PadGlyphKind::Circle);
    assert_eq!(pad_label("LB", PlayStation), "L1");
    assert_eq!(pad_label("LT", PlayStation), "L2");
    assert_eq!(pad_label("RB", PlayStation), "R1");
    assert_eq!(pad_label("RT", PlayStation), "R2");
    assert_eq!(pad_label("LS", PlayStation), "L3");
    assert_eq!(pad_label("RS", PlayStation), "R3");
    assert_eq!(pad_label("View", PlayStation), "Share");
    assert_eq!(pad_label("Menu", PlayStation), "Options");
    assert_eq!(pad_label("LB", Xbox), "LB");
    assert_eq!(pad_label("View", Xbox), "View");
    assert_eq!(pad_glyph_kind_for("View", PlayStation), PadGlyphKind::View);
    assert_eq!(pad_glyph_kind_for("Menu", PlayStation), PadGlyphKind::Menu);
    // Face and shoulder glyphs keep their layout width across both layouts.
    for key in ["A", "B", "X", "Y", "LB", "RB", "LT", "RT", "LS", "RS"] {
        assert_eq!(
            pad_badge_width_for(key, PlayStation),
            pad_badge_width_for(key, Xbox),
            "{key}"
        );
    }
    assert_eq!(
        pad_badge_width_for("RB+Right", PlayStation),
        pad_badge_width_for("RB+Right", Xbox)
    );
}

#[test]
fn playstation_footer_draws_shapes_not_xbox_letters() {
    let mut m = Menu::fake();
    crate::tabs::init_menu(&mut m);
    m.page = crate::tabs::player::HEALTH_PAGE;
    m.row = 0;
    m.pad_combo = crate::pad::PadCombo::RbRight;
    m.using_pad = true;
    m.button_icons = crate::i18n::ButtonIcons::PlayStation;
    let layers = scene(&m, "F8");
    let footer = &layers[0].shapes;
    for xbox_letter in ["A", "B", "X", "Y"] {
        assert!(
            !footer
                .iter()
                .any(|s| matches!(s, Shape::Centered(t, ..) if t == xbox_letter)),
            "Xbox face letter {xbox_letter} leaked into PlayStation footer"
        );
    }
    // Cross, circle, square and triangle are primitives; shoulder uses R1 caption.
    assert!(footer.iter().any(|s| matches!(s, Shape::Path(..))));
    assert!(footer.iter().any(|s| matches!(s, Shape::Ellipse(..))));
    assert!(footer.iter().any(|s| matches!(s, Shape::Centered(t, ..) if t == "R1")));
    // Keyboard mode stays key caps even when the glyph setting is PlayStation.
    m.using_pad = false;
    let layers = scene(&m, "F8");
    let keys = layers[0]
        .shapes
        .iter()
        .filter_map(|s| match s {
            Shape::Text(t, Face::Badge, ..) => Some(t.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(keys.contains(&"F8"));
    assert!(keys.contains(&"Backspace"));
}

#[test]
fn scene_translates_only_at_the_ui_boundary() {
    use crate::i18n::Language;
    for (lang, row_label, value) in [
        (Language::De, "Sprache", "Deutsch"),
        (Language::Ja, "言語", "日本語"),
        (Language::Ar, "اللغة", "العربية"),
        (Language::Th, "ภาษา", "ไทย"),
    ] {
        let heading = format!(
            "{} / {}",
            crate::i18n::tr(lang, "Mods").to_uppercase(),
            crate::i18n::tr(lang, "Settings").to_uppercase()
        );
        let mut m = Menu::fake();
        crate::tabs::init_menu(&mut m);
        m.page = crate::tabs::settings::SETTINGS_PAGE;
        m.row = 1;
        m.language = lang;
        // Source data and favourites stay English; only the scene is translated.
        assert_eq!(m.row_view(1).label, "Language");
        assert_eq!(m.row_view(0).label, "Menu Scale");
        let layers = scene(&m, "F8");
        let title_layer = layers
            .iter()
            .find(|l| l.role == LayerRole::Title)
            .expect("title layer");
        assert!(
            title_layer
                .shapes
                .iter()
                .any(|s| matches!(s, Shape::Text(t, Face::Title, ..) if t.as_str() == heading.as_str())),
            "{lang:?}: heading missing"
        );
        assert!(
            layers
                .iter()
                .flat_map(|l| l.shapes.iter())
                .any(|s| matches!(s, Shape::Cycle(label, val, ..)
                    if label == row_label && val == value)),
            "{lang:?}: translated language row missing"
        );
    }
}

#[test]
fn edge_fades_include_knobs_but_never_the_selected_row() {
    let mut m = Menu::fake();
    m.page = crate::tabs::player::HEALTH_PAGE;
    m.top = 0;
    m.row = 0;
    // Health (top window) ends with Keep Vitals Full, a switch whose knob
    // must fade at the bottom edge while it is not the selected row.
    let keep_vitals_row = 7;
    m.tabs.player.values[crate::tabs::player::KEEP_VITALS] = Some(1.);
    let knob_id = 8 + crate::tabs::player::KEEP_VITALS;
    let layers = scene(&m, "F2");
    let knob = layers.iter().find(|l| l.id == knob_id).unwrap();
    assert!(matches!(knob.shapes.as_slice(), [Shape::Fade(_, 1., _, _)]));
    let light = &layers[2];
    assert!(
        light
            .shapes
            .iter()
            .any(|s| matches!(s, Shape::Fade(_, 1., _, _)))
    );
    m.row = keep_vitals_row; // Keep Vitals Full selected at the bottom edge
    let layers = scene(&m, "F2");
    let knob = layers.iter().find(|l| l.id == knob_id).unwrap();
    assert!(!knob.shapes.iter().any(|s| matches!(s, Shape::Fade(..))));
    assert!(
        !layers[3]
            .shapes
            .iter()
            .any(|s| matches!(s, Shape::Fade(..)))
    );
}

#[test]
fn panel_height_is_fixed_while_scrolling() {
    let mut m = Menu::fake();
    crate::tabs::init_menu(&mut m);
    let count = m.count();
    let shown = crate::menu::page_rows(&m);
    assert!(count > shown, "home page should scroll for this test");
    let mut heights = Vec::new();
    for top in 0..count {
        m.top = top;
        heights.push(height(&m));
    }
    let fixed = heights[0];
    for (top, h) in heights.iter().enumerate() {
        assert!(
            (h - fixed).abs() < 0.001,
            "panel height changed at top={top}: {h} vs {fixed}"
        );
    }
    m.top = 0;
    let h_top = scene(&m, "F8")[0].h;
    m.top = count - 1;
    let h_bottom = scene(&m, "F8")[0].h;
    assert_eq!(h_top, h_bottom, "scene frame height must match at top and bottom");
}

#[test]
fn short_pages_keep_their_content_height() {
    let mut m = Menu::fake();
    crate::tabs::init_menu(&mut m);
    let shown = crate::menu::page_rows(&m);
    let full = crate::menu::full_entries(&m);
    let max = (0..m.count())
        .map(|top| visible_height_at_top(&full, top, shown))
        .fold(0., f32::max);
    assert_eq!(fixed_visible_height(&m), max);
    // A synthetic page that fits without scrolling keeps its full content height.
    let short = vec![
        Entry::Header("A"),
        Entry::Row(0),
        Entry::Row(1),
        Entry::Header("B"),
        Entry::Row(2),
    ];
    assert_eq!(
        visible_height_at_top(&short, 0, shown),
        2. * crate::menu::HEADER_H + 3. * ROW
    );
    // Find a real page that fits in the viewport and verify it is unchanged.
    let mut pages = vec![HOME_PAGE, crate::tabs::FAV_PAGE];
    for (ti, tab) in crate::tabs::TABS.iter().enumerate() {
        for local in 0..tab.pages().len() {
            pages.push(crate::tabs::global_page(ti, local));
        }
    }
    let mut found = false;
    for page in pages {
        m.page = page;
        let shown = crate::menu::page_rows(&m);
        let count = m.count();
        if count > 0 && count <= shown {
            let full = crate::menu::full_entries(&m);
            assert_eq!(
                fixed_visible_height(&m),
                visible_height_at_top(&full, 0, shown),
                "short page {page} changed height"
            );
            found = true;
        }
    }
    assert!(found, "expected at least one non-scrolling page");
}

#[test]
fn header_free_long_page_height_is_linear_and_constant() {
    let entries: Vec<Entry> = (0..500).map(Entry::Row).collect();
    let h = fixed_visible_height_entries(&entries, 500, 8);
    assert_eq!(h, 8. * ROW);
    assert_eq!(h, visible_height_at_top(&entries, 0, 8));
    assert_eq!(h, visible_height_at_top(&entries, 492, 8));
    // Mixed headers: the linear path must match the reference window sum.
    let mut mixed = Vec::new();
    for r in 0..300 {
        if r % 7 == 0 {
            mixed.push(Entry::Header("Section"));
        }
        mixed.push(Entry::Row(r));
    }
    let expected = (0..300)
        .map(|top| visible_height_at_top(&mixed, top, 8))
        .fold(0., f32::max);
    assert_eq!(fixed_visible_height_entries(&mixed, 300, 8), expected);
}

#[test]
fn spawn_vehicle_last_rows_fill_fixed_panel_without_gap() {
    use crate::keys::DOWN;
    use crate::menu::{visible_window, Entry as E, page_rows, HEADER_H};
    let mut m = Menu::fake();
    crate::tabs::init_menu(&mut m);
    m.page = crate::tabs::vehicles::SPAWN_PAGE;
    m.row = 0;
    m.top = 0;
    let count = m.count();
    let shown = page_rows(&m);
    assert_eq!(count, 17);
    assert_eq!(HEADER_H, ROW);
    let panel = height(&m);
    let body = fixed_visible_height(&m);
    let mut saw_last = false;
    for _ in 0..count {
        m.clamp_cursor();
        let win = visible_window(&m);
        let used: f32 = win
            .entries
            .iter()
            .map(|e| match e {
                E::Header(_) => HEADER_H,
                E::Row(_) => ROW,
            })
            .sum();
        assert_eq!(used, body, "blank gap at row {} top {}", m.row, m.top);
        assert_eq!(win.entries.len(), win.capacity);
        assert_eq!(height(&m), panel);
        let rows: Vec<usize> = win
            .entries
            .iter()
            .filter_map(|e| match e {
                E::Row(r) => Some(*r),
                _ => None,
            })
            .collect();
        assert!(rows.contains(&m.row), "selected row {} hidden", m.row);
        assert!(rows.windows(2).all(|w| w[1] == w[0] + 1));
        let layers = scene(&m, "F8");
        let marker = layers.iter().find(|l| l.id == 1).expect("marker layer");
        assert!(
            marker.y >= START_Y && marker.y + ROW <= panel - FOOTER_H + 0.001,
            "selected row outside body at row {} top {}",
            m.row,
            m.top
        );
        if m.row == count - 1 {
            saw_last = true;
            assert_eq!(m.top, count - shown);
            assert_eq!(*rows.last().unwrap(), count - 1);
            // The last row sits flush above the footer: no empty band.
            let last_bottom = START_Y + used;
            assert!((panel - FOOTER_H - last_bottom).abs() < 0.001);
        }
        m.press(DOWN);
    }
    assert!(saw_last, "never reached the last Spawn Vehicle row");
}

#[test]
fn every_page_scroll_window_fills_fixed_panel() {
    use crate::menu::{full_entries, page_rows, visible_window, Entry as E};
    let mut m = Menu::fake();
    crate::tabs::init_menu(&mut m);
    let mut pages = vec![HOME_PAGE, crate::tabs::FAV_PAGE];
    for (ti, tab) in crate::tabs::TABS.iter().enumerate() {
        for local in 0..tab.pages().len() {
            pages.push(crate::tabs::global_page(ti, local));
        }
    }
    let mut scrolling = 0usize;
    let mut with_headers = 0usize;
    for page in pages {
        m.page = page;
        m.row = 0;
        m.top = 0;
        m.clamp_cursor();
        let count = m.count();
        if count == 0 {
            continue;
        }
        let shown = page_rows(&m);
        let fixed = height(&m);
        let body = fixed_visible_height(&m);
        let has_header = full_entries(&m)
            .iter()
            .any(|e| matches!(e, E::Header(_)));
        if count > shown {
            scrolling += 1;
            if has_header {
                with_headers += 1;
            }
        }
        for top in 0..=count.saturating_sub(shown) {
            m.top = top;
            let win = visible_window(&m);
            let used: f32 = win
                .entries
                .iter()
                .map(|e| match e {
                    E::Header(_) => crate::menu::HEADER_H,
                    E::Row(_) => ROW,
                })
                .sum();
            assert_eq!(
                used, body,
                "page {page} top {top}: content {used} does not fill body {body}"
            );
            assert_eq!(win.entries.len(), win.capacity, "page {page} top {top}");
            assert_eq!(height(&m), fixed, "page {page} top {top}: panel height jumped");
            let rows: Vec<usize> = win
                .entries
                .iter()
                .filter_map(|e| match e {
                    E::Row(r) => Some(*r),
                    _ => None,
                })
                .collect();
            assert!(
                rows.windows(2).all(|w| w[1] == w[0] + 1),
                "page {page} top {top}"
            );
            let wanted_end = (top + shown - 1).min(count - 1);
            assert!(
                rows.first().is_some_and(|&r| r <= top)
                    && rows.last().is_some_and(|&r| r >= wanted_end),
                "page {page} top {top}: rows {rows:?} miss requested window"
            );
        }
        // A stale/invalid top at the end still fills the panel and shows the last row.
        m.row = count - 1;
        m.top = count - 1;
        let win = visible_window(&m);
        let used: f32 = win
            .entries
            .iter()
            .map(|e| match e {
                E::Header(_) => crate::menu::HEADER_H,
                E::Row(_) => ROW,
            })
            .sum();
        assert_eq!(used, body, "page {page}: stale end top left a gap");
        assert!(win.entries.iter().any(|e| matches!(e, E::Row(r) if *r == count - 1)));
    }
    assert!(scrolling > 0, "expected scrolling pages");
    assert!(with_headers > 0, "expected scrolling pages with headers");
}

#[test]
fn cursor_clamp_keeps_full_window_at_bottom() {
    use crate::menu::{page_rows, visible_window};
    let mut m = Menu::fake();
    crate::tabs::init_menu(&mut m);
    m.page = crate::tabs::vehicles::SPAWN_PAGE;
    let count = m.count();
    let shown = page_rows(&m);
    m.row = count - 1;
    m.top = 999;
    m.clamp_cursor();
    assert_eq!(m.top, count - shown, "top scrolled past the last full window");
    let win = visible_window(&m);
    assert_eq!(win.entries.len(), win.capacity);
    assert_eq!(win.start + win.capacity, win.total, "bottom window must reach last entry");
}

#[test]
fn edge_fade_keeps_text_white_and_only_fades_the_outer_band() {
    let y = 100.;
    let half = ROW / 2.;
    let white = (
        (WHITE >> 16) as f32 / 255.,
        ((WHITE >> 8) & 255) as f32 / 255.,
        (WHITE & 255) as f32 / 255.,
    );
    for dir in [1., -1.] {
        let (start, end, stops) = fade_mask(y, dir, half);
        for s in &stops {
            assert!((s.color.r - white.0).abs() < 1e-6);
            assert!((s.color.g - white.1).abs() < 1e-6);
            assert!((s.color.b - white.2).abs() < 1e-6);
        }
        // Inner part of the row is fully opaque; only the outer edge fades out.
        assert_eq!(stops[0].color.a, 1.0);
        assert_eq!(stops[1].color.a, 0.0);
        let inner = (start.Y - y) * dir;
        assert!(inner >= 10., "row text must stay in the opaque area, inner={inner}");
        assert!(inner < half);
        assert!(((end.Y - y) * dir - half).abs() < 1e-4);
    }
    // A switch knob fades over the whole outer half from its centre to its edge.
    let (start, end, _) = fade_mask(9., 1., 9.);
    assert_eq!(start.Y, 9.);
    assert_eq!(end.Y, 18.);
}

#[cfg(test)]
fn factory() -> IDWriteFactory {
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(
            None,
            windows::Win32::System::Com::COINIT_MULTITHREADED,
        );
        DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).unwrap()
    }
}

#[test]
fn embedded_fonts_resolve_each_face() {
    let dw = factory();
    let fonts = unsafe { Fonts::load(&dw) };
    assert!(fonts.embedded(), "the embedded font collection did not load");
    let inner = fonts.inner.as_ref().unwrap();
    for (face, want) in [
        (Face::Title, "GTAArtDeco Condensed Bold"),
        (Face::Row, "GTAArtDeco Regular"),
        (Face::Number, "GTAArtDeco Regular"),
        (Face::Badge, "GTAArtDeco Bold"),
        (Face::Hint, "GTAArtDeco Condensed Heavy"),
    ] {
        let spec = &inner.faces[face.index()];
        assert_eq!(spec.full_name, want);
        assert_eq!(spec.style, DWRITE_FONT_STYLE_NORMAL, "{want}");
        assert!(!spec.simulated, "{want} is drawn with a simulated style");
        // The collection really accepts this family, weight and stretch.
        assert!(unsafe { text_format(&dw, &fonts, face, 18.3) }.is_ok(), "{want}");
    }
    // Two faces share the regular file, the other three have their own.
    assert_eq!(inner.faces[Face::Row.index()].family, inner.faces[Face::Number.index()].family);
    assert_eq!(inner.faces[Face::Row.index()].weight, DWRITE_FONT_WEIGHT_REGULAR);
    assert_eq!(inner.faces[Face::Badge.index()].weight, DWRITE_FONT_WEIGHT_BOLD);
    assert_eq!(inner.faces[Face::Title.index()].stretch, DWRITE_FONT_STRETCH_CONDENSED);
    assert_eq!(inner.faces[Face::Hint.index()].stretch, DWRITE_FONT_STRETCH_CONDENSED);
}

#[test]
fn mission_status_texts_fit_their_row_in_every_language() {
    use crate::i18n::{Language, tr, tr_text};
    let dw = factory();
    let fonts = unsafe { Fonts::load(&dw) };
    let width = |s: &str| unsafe { measure_text(&dw, &fonts, s, Face::Row, 18.3) }.unwrap();
    let mut texts = crate::tabs::world::missions::longest_status_texts();
    texts.push("Ready in 30 s");
    let mut worst = (0f32, String::new());
    let mut over = Vec::new();
    for lang in Language::ALL {
        // The value is right-aligned at R - 24; the row label sits at L + 12. Keep a gap between them.
        let label = width(tr(lang, "Status"));
        let room = (R - 24.) - (L + 12.) - label - 8.;
        for t in &texts {
            let text = tr_text(lang, t);
            let w = width(&text);
            if w > worst.0 {
                worst = (w, format!("{} {text}", lang.code()));
            }
            if w > room {
                over.push(format!("{} {t:?} is {w:.0} wide, room {room:.0}: {text}", lang.code()));
            }
        }
    }
    println!("widest mission status: {:.0} ({})", worst.0, worst.1);
    assert!(over.is_empty(), "{}", over.join("\n"));
}

#[test]
fn regular_has_the_needed_glyphs() {
    let dw = factory();
    let inner = unsafe { build(&dw) }.unwrap();
    let (_, font) = unsafe { find_font(&inner.collection, "GTAArtDeco Regular") }.unwrap();
    for ch in [
        '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', '×', '°', '%', '/', '.', '-',
    ] {
        let has = unsafe { font.HasCharacter(ch as u32) }.unwrap().as_bool();
        assert!(has, "GTAArtDeco Regular misses {ch}");
    }
}

#[test]
fn fallback_selection_is_unchanged() {
    let names = |present: &'static [&'static str]| {
        move |n: PCWSTR| {
            let s = unsafe { n.to_string() }.unwrap_or_default();
            present.contains(&s.as_str())
        }
    };
    let pick = |face, present: &'static [&'static str]| {
        let (name, stretch) = fallback_face(face, &names(present));
        (unsafe { name.to_string() }.unwrap_or_default(), stretch)
    };
    // Title and Hint share the title ladder of before; Row and Number share Geist.
    for face in [Face::Title, Face::Hint] {
        assert_eq!(
            pick(face, &["Bahnschrift Condensed", "Bahnschrift"]),
            ("Bahnschrift Condensed".to_string(), DWRITE_FONT_STRETCH_NORMAL)
        );
        assert_eq!(
            pick(face, &["Bahnschrift"]),
            ("Bahnschrift".to_string(), DWRITE_FONT_STRETCH_CONDENSED)
        );
        assert_eq!(
            pick(face, &["Arial Narrow"]),
            ("Arial Narrow".to_string(), DWRITE_FONT_STRETCH_NORMAL)
        );
        assert_eq!(
            pick(face, &[]),
            ("Segoe UI".to_string(), DWRITE_FONT_STRETCH_NORMAL)
        );
    }
    for face in [Face::Row, Face::Number] {
        assert_eq!(
            pick(face, &["Geist"]),
            ("Geist".to_string(), DWRITE_FONT_STRETCH_NORMAL)
        );
        assert_eq!(
            pick(face, &[]),
            ("Segoe UI".to_string(), DWRITE_FONT_STRETCH_NORMAL)
        );
    }
    assert_eq!(
        pick(Face::Badge, &["Geist"]),
        ("Segoe UI".to_string(), DWRITE_FONT_STRETCH_NORMAL)
    );
    // With this machine's real collection the pick is one of the known substitutes.
    let dw = factory();
    for face in [Face::Title, Face::Hint, Face::Row, Face::Number, Face::Badge] {
        let (name, _) = unsafe { family(&dw, face) }.unwrap();
        let name = unsafe { name.to_string() }.unwrap_or_default();
        let allowed: &[&str] = match face {
            Face::Title | Face::Hint => {
                &["Bahnschrift Condensed", "Bahnschrift", "Arial Narrow", "Segoe UI"]
            }
            _ => &["Geist", "Segoe UI"],
        };
        assert!(allowed.contains(&name.as_str()), "{face:?} -> {name}");
    }
}
#[test]
fn two_line_choice_row_moves_only_its_label() {
    // Pad search input: hint line on top, "Choose a letter" below it, picker value centred.
    let mut m = Menu::fake();
    m.using_pad = true;
    m.page = crate::tabs::SEARCH_BASE;
    m.row = 0;
    let layers = scene(&m, "F8");
    let (cy, dy) = layers[2]
        .shapes
        .iter()
        .find_map(|s| match s {
            Shape::Cycle(label, _, _, y, _, _, dy) if label == "Choose a letter" => Some((*y, *dy)),
            _ => None,
        })
        .expect("picker cycle");
    assert_eq!(dy, 8.);
    let hint_y = layers[2]
        .shapes
        .iter()
        .find_map(|s| match s {
            Shape::Text(t, _, _, y, ..) if t.starts_with("Left / Right") => Some(*y),
            _ => None,
        })
        .expect("hint line");
    assert_eq!(hint_y, cy - 10.);
}
