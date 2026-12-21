//! Full-client dealer-style workbench. Layout proportions follow the GTA VI
//! weapon-store reference screens normalized to a 1600x900 design canvas:
//! compact top-left title + LB/RB tabs, left list with a white gradient active
//! row and slim scrollbar, huge centred weapon on a near-black studio with a
//! blue-grey left wash, a sharp navy/grey stats panel bottom-right, bottom-left
//! item detail + description and a bottom-right action bar.
use super::*;
use crate::{
    core::tab::{BuildPreview, BuildStage, Widget},
    i18n::{Language, tr, tr_text},
    tabs::weapons,
};

/// Shared dealer canvas. Live colour is composited over the shaded ceiling.
pub(crate) const CANVAS: u32 = 0x050608;
// Keep the same premultiplied blue-black contribution (about RGB 1,3,8)
// over the ceiling, but transmit 90% of the weapon's contrast at centre.
pub(crate) const LIVE_TINT: u32 = 0x091e55;
pub(crate) const LIVE_ALPHA: f32 = 0.10;
/// Left-edge blue-grey studio wash (reference corners are about #262638).
pub(crate) const WASH: u32 = 0x28283c;
/// Cool grey secondary text.
const STEEL: u32 = 0xb9bac6;
/// Muted grey for unavailable rows/captions.
const MUTED: u32 = 0x8a8b97;
/// Title context prefix and slash grey.
const TITLE_GREY: u32 = 0xbfc0cb;
/// Dark ink on solid white selection surfaces.
const ROW_INK: u32 = 0x0e0e12;
const ROW_INK_SUB: u32 = 0x3b3c44;
/// Reference panel colors.
const PANEL_BODY: u32 = 0x292826;
const PANEL_HEAD: u32 = 0x1c1c2b;
const PANEL_HEAD_HI: u32 = 0x2b2c47;
const PANEL_FOOT: u32 = 0x1c1c2c;
const BAR_REST: u32 = 0x777881;

pub(crate) const TAB_Y: f32 = 78.5;
const VISIBLE: usize = 8;

const STAT_LABELS: [&str; 4] = ["Damage", "Accuracy", "Handling", "Range"];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PageKind {
    /// Armory category browse (PICK).
    Browse,
    /// Armory weapon overview with the 3-card strip (MODELS).
    Summary,
    /// Modify / attachments / design / presets pages.
    Workbench,
}

fn page_kind(m: &Menu) -> PageKind {
    match m.page_name() {
        "Modify & Store" => PageKind::Browse,
        "Armory" => PageKind::Summary,
        _ => PageKind::Workbench,
    }
}

/// Three stripe colors for each finish preset in `weapons::FINISH_NAMES` order.
const FINISH_SWATCHES: [[u32; 3]; 8] = [
    [0x9a9ba1, 0x6d6e74, 0x3d3e43],
    [0x4a4d54, 0x2e3036, 0x181a1f],
    [0xd9dde3, 0x9da5ad, 0x6c747c],
    [0xd6b568, 0xa5833d, 0x6d5426],
    [0xb07a4a, 0x7c522f, 0x4c311b],
    [0x3f8a6a, 0x275f4f, 0x163b31],
    [0xa83a44, 0x76242f, 0x49151c],
    [0x374c7c, 0x243357, 0x121b31],
];

fn frame(id: usize, x: f32, y: f32, w: f32, h: f32) -> Layer {
    let mut l = Layer::new(id, x, y, w, h);
    l.role = LayerRole::Frame;
    l
}

fn text(l: &mut Layer, s: &str, x: f32, y: f32, width: f32, size: f32, c: u32, face: Face) {
    l.shapes.push(Shape::TrimmedText(s.into(), face, x, y, size, width, c, 1., false));
}

fn right(l: &mut Layer, s: &str, x: f32, y: f32, width: f32, size: f32, c: u32, face: Face) {
    l.shapes.push(Shape::TrimmedText(s.into(), face, x - width, y, size, width, c, 1., true));
}

fn center(l: &mut Layer, s: &str, x: f32, y: f32, width: f32, size: f32, c: u32, face: Face) {
    l.shapes.push(Shape::StageLabel(s.into(), face, x, y, size, width, c, 1.));
}

fn rich(l: &mut Layer, parts: Vec<(String, u32)>, x: f32, y: f32, size: f32, max_w: f32) {
    l.shapes.push(Shape::Rich(parts, Face::Title, x, y, size, max_w, 1.));
}

pub(crate) fn scale(w: f32, h: f32) -> f32 {
    (h / 900.).min(w / 1360.)
}

// The live game and the opaque artwork share one full-client vignette.
// Stage coordinates are for weapon layout only. No fill, clip or gradient
// ends at the panel gutters, even when the aspect or panel widths change.
fn backdrop(w: f32, h: f32, live: bool) -> Layer {
    let mut l = frame(0, 0., 0., w, h);
    let full = rect(0., 0., w, h);
    let (tint, alpha) = if live { (LIVE_TINT, LIVE_ALPHA) } else { (0x11131b, 1.) };
    l.shapes.push(Shape::RadialGradient(
        full, pt(w * 0.5, h * 0.465), pt(w * 0.55, h * 0.58),
        vec![
            stop(0., tint, alpha),
            stop(0.30, tint, alpha),
            stop(0.48, 0x060b16, alpha + (1. - alpha) * 0.12),
            stop(0.66, 0x050812, alpha + (1. - alpha) * 0.56),
            stop(0.86, CANVAS, alpha + (1. - alpha) * 0.96),
            stop(1., CANVAS, 1.),
        ],
    ));
    // Reference: left quarter is a muted blue-grey studio wash that fades
    // into near-black before the weapon; the right side stays almost black.
    l.shapes.push(Shape::Gradient(
        full, pt(0., 0.), pt(w * 0.58, h * 0.62),
        vec![
            stop(0., WASH, 1.),
            stop(0.18, 0x202032, 0.86),
            stop(0.38, 0x111119, 0.48),
            stop(0.55, 0x08080c, 0.16),
            stop(0.76, 0x040405, 0.),
        ],
    ));
    l.shapes.push(Shape::Gradient(
        full, pt(0., 0.), pt(w * 0.33, 0.),
        vec![
            stop(0., 0x2a2a3e, 0.72),
            stop(0.35, 0x171722, 0.40),
            stop(1., 0x050608, 0.),
        ],
    ));
    // Bottom vignette keeps the lower strips quiet and high contrast.
    l.shapes.push(Shape::Gradient(
        full, pt(0., h * 0.64), pt(0., h),
        vec![stop(0., 0x030405, 0.), stop(1., 0x020203, 0.82)],
    ));
    l.shapes.push(Shape::Gradient(
        full, pt(w, 0.), pt(w * 0.72, 0.),
        vec![stop(0., 0x020203, 0.72), stop(1., 0x050608, 0.)],
    ));
    // Keep the dark right-edge wash behind the stats panel. Starting it
    // at 55% of the viewport put a second dimmer over long attachments.
    l.shapes.push(Shape::Gradient(
        full, pt(w * 0.90, 0.), pt(w * 0.70, 0.),
        vec![stop(0., 0x030304, 0.48), stop(1., 0x050608, 0.)],
    ));
    l
}

// ---------------------------------------------------------------------------
// Title + contextual reference-style tabs
// ---------------------------------------------------------------------------

fn badge(l: &mut Layer, m: &Menu, x: f32, y: f32, key: &str) -> f32 {
    if m.using_pad {
        pad_badge(l, x, y, key, m.pad_style())
    } else {
        keycap(l, x, y, key)
    }
}

fn badge_w(m: &Menu, key: &str) -> f32 {
    if m.using_pad { pad_badge_width_for(key, m.pad_style()) } else { badge_width(key) }
}

fn design_mode(m: &Menu) -> bool {
    weapons::bench_design_mode(m)
}

fn header(m: &Menu, w: f32, h: f32, vs: f32, panel: Option<&BuildPreview>) -> Layer {
    let lang = m.language;
    let mx = (w * 0.017).clamp(22., 40.);
    let mut l = frame(20, 0., 0., w, 112. * vs);
    let tab = weapons::bench_tab(m.page);
    let page = m.page_name();

    // Single-line reference title on every screen: grey context, grey slash,
    // white action/page. DESIGN mode keeps the same title and tab geometry.
    let (left, right_text) = match tab {
        0 => {
            let l = panel.map(|p| tr_text(lang, &p.subtitle))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| tr(lang, "Armory").to_owned());
            let r = panel.map(|p| tr_text(lang, p.title))
                .unwrap_or_else(|| tr(lang, "Armory").to_owned());
            (l, r)
        }
        1 => {
            let l = panel.map(|p| tr_text(lang, p.title))
                .unwrap_or_else(|| tr(lang, "Weapons").to_owned());
            (l, tr(lang, "Modifying").to_owned())
        }
        _ => {
            let l = tr(lang, "Weapon Presets").to_owned();
            let r = if page == "Weapon Presets" {
                panel.map(|p| tr_text(lang, p.title)).unwrap_or_else(|| l.clone())
            } else {
                tr(lang, page).to_owned()
            };
            (l, r)
        }
    };
    let title_size = 29.5 * vs;
    let max_title = w * 0.62;
    let mut parts = Vec::with_capacity(3);
    parts.push((left.to_uppercase(), TITLE_GREY));
    parts.push(("  /  ".to_string(), 0xa9aab6));
    parts.push((right_text.to_uppercase(), WHITE));
    rich(&mut l, parts, mx, 36. * vs, title_size, max_title);

    // Contextual tabs mirror the reference: KOMPONENTEN / DESIGN on modify,
    // a single active tab on armory and preset screens.
    let labels: Vec<String> = match tab {
        0 => vec![tr(lang, "Armory").to_uppercase()],
        1 => vec![tr(lang, "Components").to_uppercase(), tr(lang, "Design").to_uppercase()],
        _ => vec![tr(lang, "Weapon Presets").to_uppercase()],
    };
    let active = if tab == 1 && design_mode(m) { 1 } else { 0 };
    let tab_y = TAB_Y * vs;
    let mut x = mx;
    // Only show the LB/RB (or F/K) switch badges when this page actually has
    // more than one visible tab; single-tab Armory/Presets pages stay clean.
    let show_badges = !m.typing() && labels.len() > 1;
    if show_badges {
        let key = if m.using_pad { "LB" } else { "F" };
        let bw = badge_w(m, key);
        badge(&mut l, m, x, tab_y, key);
        x += bw + 10. * vs;
    }
    let tab_h = 29. * vs;
    let slant = 5. * vs;
    for (i, s) in labels.iter().enumerate() {
        let tw = (hint_label_width(s) * (18.5 * vs / 18.3) + 28. * vs).max(56. * vs);
        let pts = vec![
            pt(x + slant, tab_y - tab_h * 0.5),
            pt(x + tw, tab_y - tab_h * 0.5),
            pt(x + tw - slant, tab_y + tab_h * 0.5),
            pt(x, tab_y + tab_h * 0.5),
        ];
        if i == active {
            l.path(pts, true, WHITE, 1., 0.);
        } else {
            l.path(pts.clone(), true, 0x34343f, 0.88, 0.);
            l.path(pts, true, 0x9c9ca9, 0.42, 1.);
        }
        center(&mut l, s, x + tw * 0.5, tab_y, tw - 12. * vs, 18.5 * vs,
            if i == active { ROW_INK } else { WHITE }, Face::Title);
        x += tw + 5. * vs;
    }
    if show_badges {
        let key = if m.using_pad { "RB" } else { "K" };
        badge(&mut l, m, x + 4. * vs, tab_y, key);
    }
    let _ = h;
    l
}

// ---------------------------------------------------------------------------
// Left list with gradient active row, hairline separators and pill scrollbar
// ---------------------------------------------------------------------------

fn rows(m: &Menu, l: &mut Layer, stage: Option<&BuildStage>, vs: f32) {
    let lang = m.language;
    let list_w = l.w - 8. * vs;
    let row_h = 52.5 * vs;
    let n = m.count();
    let top = m.top.min(n.saturating_sub(VISIBLE)).max(m.row.saturating_sub(VISIBLE - 1));
    let height = n.min(VISIBLE) as f32 * row_h;
    for r in top..n.min(top + VISIBLE) {
        let mut v = m.row_view(r);
        if !(weapons::presets_page(m.page) && matches!(v.widget, Widget::Action { .. })) {
            crate::i18n::translate_row_view(lang, &mut v);
        }
        let cy = row_h * ((r - top) as f32 + 0.5);
        let focus = r == m.row;
        let c = match (focus, v.available) {
            (true, true) => ROW_INK,
            (true, false) => 0x5c5d68,
            (false, true) => WHITE,
            _ => MUTED,
        };
        let row_top = cy - row_h * 0.5;
        if focus {
            l.shapes.push(Shape::Gradient(
                rect(0., row_top, list_w, row_h), pt(0., cy), pt(list_w, cy),
                vec![
                    stop(0., WHITE, 1.),
                    stop(0.52, 0xf4f4f6, 1.),
                    stop(0.76, 0xe2e2e6, 0.99),
                    stop(0.90, 0x9d9ea4, 0.97),
                    stop(1., 0x7e7f85, 0.94),
                ],
            ));
        }
        let mount = stage.and_then(|s| s.mounts.iter().find(|p| p.row == r && s.editing_parts));
        let arrows = focus && matches!(v.widget, Widget::Choice { .. });
        let sub = match &v.widget {
            Widget::Choice { text } if !text.is_empty() => Some(text.clone()),
            _ => m.active_tab().and_then(|t| t.subtitle(m, r)).map(|s| tr_text(lang, s)),
        };
        let reserve = if arrows { 54. * vs } else if mount.is_some() { 30. * vs } else { 0. };
        let available = (list_w - 30. * vs - reserve).max(40.);
        let label_size = 19.2 * vs;
        text(l, &v.label, 13. * vs, cy - if sub.is_some() { 9. * vs } else { 0. },
            available, label_size, c, Face::Title);
        if let Some(value) = sub {
            text(l, &value, 13. * vs, cy + 11.5 * vs, available, 13.6 * vs,
                if focus { ROW_INK_SUB } else { STEEL }, Face::Row);
        }
        if arrows {
            for sign in [-1., 1.] {
                let x = list_w - 26. * vs + sign * 12. * vs;
                l.path(vec![pt(x - sign * 4.5 * vs, cy - 4.5 * vs), pt(x, cy),
                            pt(x - sign * 4.5 * vs, cy + 4.5 * vs)],
                    false, if focus { ROW_INK } else { WHITE }, 0.95, 2.0 * vs);
            }
        } else if let Some(slot) = mount {
            let cx = list_w - 20. * vs;
            if slot.active {
                l.ellipse(cx, cy, 4.6 * vs, 4.6 * vs, if focus { ROW_INK } else { WHITE }, 1., 0.);
            } else {
                l.ellipse(cx, cy, 4.2 * vs, 4.2 * vs, if focus { ROW_INK_SUB } else { STEEL }, 0.65, 1.4 * vs);
            }
        }
        // Hairline separator at the bottom of every row.
        l.fill(rect(0., cy + row_h * 0.5 - 0.5, list_w, 1.), 0., WHITE, 0.16);
    }
    // Slim vertical scrollbar pill at the list's right edge.
    let sb_x = list_w + 2. * vs;
    let sb_w = 6. * vs;
    l.fill(rect(sb_x, 0., sb_w, height), sb_w * 0.5, WHITE, 0.16);
    if n > VISIBLE {
        let thumb_h = (height * VISIBLE as f32 / n as f32).max(48. * vs).min(height);
        let range = (n - VISIBLE).max(1) as f32;
        let thumb_y = (height - thumb_h) * (top as f32 / range).clamp(0., 1.);
        l.fill(rect(sb_x, thumb_y, sb_w, thumb_h), sb_w * 0.5, 0xcfd0d8, 0.82);
    }
    // Page counter below the list, left aligned.
    let counter = format!("{}   /   {}", m.row + 1, n);
    l.label(&counter, Face::Number, 1., height + 26. * vs, 21. * vs, 0xd9dae2, 1., false);
}

// ---------------------------------------------------------------------------
// Bottom-left item detail, finish palettes and description line
// ---------------------------------------------------------------------------

const ITEM_TILE: f32 = 52.;

fn item_texts(m: &Menu, p: &BuildPreview, data: &BuildStage) -> (String, String) {
    let lang = m.language;
    if weapons::bench_tab(m.page) == 0 {
        (tr_text(lang, &p.subtitle), tr(lang, p.title).to_owned())
    } else if weapons::presets_page(m.page) {
        (tr(lang, p.title).to_owned(), data.value.clone())
    } else if weapons::bench_tab(m.page) == 2 {
        (data.caption.clone(), tr_text(lang, &data.value))
    } else {
        (tr_text(lang, &data.caption), tr_text(lang, &data.value))
    }
}

const SWATCH_GAP: f32 = 6.;
const SWATCH_SIZE: f32 = 56.;
const SWATCH_PAD: f32 = 4.5;

/// Square 1:1 finish palette cards: identical width/height, one uniform gap,
/// and a size that shrinks only if the bottom-left block cannot fit all eight.
fn swatch_metrics(l_w: f32, vs: f32) -> (f32, f32, f32, f32) {
    let gap = SWATCH_GAP * vs;
    let pad = SWATCH_PAD * vs;
    let top = 60. * vs;
    let count = FINISH_SWATCHES.len() as f32;
    let avail = (l_w - 1. * vs - gap * (count - 1.)).max(count);
    let size = (SWATCH_SIZE * vs).min(avail / count).max(1.);
    (size, gap, top, pad)
}

fn selection(
    m: &Menu,
    l: &mut Layer,
    p: &BuildPreview,
    data: &BuildStage,
    vs: f32,
    w: f32,
    desc_max: f32,
) {
    let lang = m.language;
    let design = design_mode(m);
    if design {
        let selected = weapons::bench_design_selected(m);
        let finish = selected
            .map(|i| tr_text(lang, weapons::FINISH_NAMES[i]))
            .unwrap_or_else(|| tr(lang, "Not Available").to_owned());
        let active = selected;
        text(l, &tr(lang, "Finish").to_uppercase(), 1. * vs, 14. * vs, l.w, 12.5 * vs, STEEL, Face::Title);
        text(l, &finish.to_uppercase(), 1. * vs, 36. * vs, l.w, 26. * vs, WHITE, Face::Title);
        // Palette cards share the canonical dark glass / hairline card system.
        // Every finish swatch is a square (1:1) card with matching gap and border.
        let (card, gap, top, pad) = swatch_metrics(l.w, vs);
        let border = 1.1 * vs;
        for (i, colors) in FINISH_SWATCHES.iter().enumerate() {
            let x = 1. * vs + i as f32 * (card + gap);
            if x + card > l.w {
                break;
            }
            l.fill(rect(x, top, card, card), 3. * vs, 0x12161e, 0.94);
            l.shapes.push(Shape::Gradient(
                rect(x + border, top + border, card - 2. * border, card - 2. * border),
                pt(x, top), pt(x + card, top + card),
                vec![stop(0., 0x2c3544, 0.55), stop(0.55, 0x161c26, 0.25), stop(1., 0x0b0e14, 0.)],
            ));
            let stripe = (card - 2. * pad) / 3.;
            for (k, &c) in colors.iter().enumerate() {
                l.fill(rect(x + pad + stripe * k as f32, top + pad, stripe + 0.4, card - 2. * pad),
                    0., c, 1.);
            }
            if active == Some(i) {
                l.edge(rect(x + border, top + border, card - 2. * border, card - 2. * border),
                    3. * vs, WHITE, 0.97, 2.2 * vs);
                let cx = x + card - 11. * vs;
                let cy = top + card - 11. * vs;
                l.path(vec![pt(cx - 4. * vs, cy), pt(cx - 1. * vs, cy + 3.2 * vs),
                            pt(cx + 4.5 * vs, cy - 3.6 * vs)], false, WHITE, 1., 2.2 * vs);
            } else {
                l.edge(rect(x + border * 0.55, top + border * 0.55,
                        card - border * 1.1, card - border * 1.1),
                    3. * vs, WHITE, 0.16, 1.1 * vs);
            }
        }
        let desc = format!("{}: {}", tr(lang, "Finish"), finish);
        text(l, &desc, 1. * vs, 194. * vs, desc_max, 20. * vs, 0xe3e4ea, Face::Row);
        return;
    }
    let focused = data.mounts.iter().find(|slot| slot.focus);
    let (caption, value) = item_texts(m, p, data);
    let caption = caption.to_uppercase();
    let value = value.to_uppercase();
    // Glass icon chip.
    let tile = ITEM_TILE * vs;
    let ty = 68. * vs;
    l.fill(rect(0., ty, tile, tile), 5. * vs, 0x14151d, 0.92);
    l.shapes.push(Shape::Gradient(
        rect(2., ty + 2., tile - 4., tile - 4.), pt(0., ty), pt(tile, ty + tile),
        vec![stop(0., 0x32344a, 0.55), stop(1., 0x12131a, 0.)],
    ));
    l.edge(rect(0.5, ty + 0.5, tile - 1., tile - 1.), 5. * vs, WHITE, 0.20, 1.);
    if let Some(key) = focused.and_then(|s| s.icon) {
        let pad = 8. * vs;
        l.shapes.push(Shape::Icon(rect(pad, ty + pad, tile - 2. * pad, tile - 2. * pad), key, 1.));
    } else {
        l.ellipse(tile * 0.5, ty + tile * 0.5, 5. * vs, 5. * vs, STEEL, 0.8, 0.);
        l.ellipse(tile * 0.5, ty + tile * 0.5, 9. * vs, 9. * vs, STEEL, 0.35, 1.2 * vs);
    }
    let tx = tile + 14. * vs;
    let avail = (w - tx).max(80.);
    text(l, &caption, tx, 72. * vs, avail, 12.5 * vs, STEEL, Face::Title);
    text(l, &value, tx, 103. * vs, avail, 26. * vs, WHITE, Face::Title);

    let status = if focused.is_some_and(|s| s.active) { tr(lang, "Custom") } else { tr(lang, "Stock") };
    let desc = if data.editing_parts {
        format!("{} · {}", value, status.to_uppercase())
    } else if !value.is_empty() && !caption.is_empty() && value != caption {
        format!("{} · {}", caption, value)
    } else if !value.is_empty() {
        value.clone()
    } else {
        caption.clone()
    };
    let desc_w = desc_max.max(160.);
    text(l, &desc, 1. * vs, 194. * vs, desc_w, 20. * vs, 0xe3e4ea, Face::Row);
}

// ---------------------------------------------------------------------------
// Right panel: navy header, warm grey body rows / stat bars, MODS footer
// ---------------------------------------------------------------------------

fn stat_rows(data: &BuildStage, lang: Language) -> Vec<(String, String, f32)> {
    let mut out = Vec::new();
    for key in STAT_LABELS {
        let row = data.stats.iter().find(|r| r.label == key);
        let (value, frac) = match row {
            Some(r) => {
                let frac = r.meter.as_ref()
                    .map(|m| m.current as f32 / m.maximum.max(1) as f32)
                    .unwrap_or(0.5)
                    .clamp(0., 1.);
                (r.value.clone(), frac)
            }
            None => ("0.0".to_string(), 0.0),
        };
        out.push((tr(lang, key).to_uppercase(), value, frac));
    }
    out
}

fn panel_metrics(data: &BuildStage, vs: f32) -> (f32, f32, f32, f32, usize) {
    let header = 60. * vs;
    let stat_row = 51.5 * vs;
    let sum_row = 40. * vs;
    let footer = 50. * vs;
    (header, stat_row, sum_row, footer, data.stats.iter().filter(|r| STAT_LABELS.contains(&r.label.as_str())).count())
}

fn info_height(data: &BuildStage, vs: f32) -> f32 {
    let (header, stat_row, _sum_row, footer, _) = panel_metrics(data, vs);
    header + STAT_LABELS.len() as f32 * stat_row + footer
}

fn draw_footer_mods(l: &mut Layer, data: &BuildStage, w: f32, h: f32, footer_h: f32, vs: f32, lang: Language) {
    let top = h - footer_h;
    l.fill(rect(0., top, w, footer_h), 0., PANEL_FOOT, 0.98);
    text(l, &tr(lang, "Mods").to_uppercase(), 12. * vs, top + footer_h * 0.5, 70. * vs, 18.4 * vs, WHITE, Face::Title);
    let n = data.mods.len().min(8);
    if n == 0 {
        return;
    }
    let start = 82. * vs;
    let avail = (w - start - 10. * vs).max(60.);
    let step = (avail / n as f32).min(42. * vs);
    let radius = (step * 0.40).min(15.5 * vs);
    let row_start = start + (avail - step * n as f32) * 0.5;
    let cy = top + footer_h * 0.5;
    for (i, slot) in data.mods.iter().take(n).enumerate() {
        let cx = row_start + (i as f32 + 0.5) * step;
        if slot.active {
            l.ellipse(cx, cy, radius, radius, 0x0e0e1a, 1., 0.);
            l.ellipse(cx, cy, radius - 0.8 * vs, radius - 0.8 * vs, WHITE, 0.95, 1.7 * vs);
            if i == 0 {
                l.ellipse(cx, cy, radius + 2.4 * vs, radius + 2.4 * vs, WHITE, 0.55, 1.1 * vs);
            }
        } else {
            l.ellipse(cx, cy, radius, radius, 0x171724, 0.85, 0.);
            l.ellipse(cx, cy, radius - 0.7 * vs, radius - 0.7 * vs, WHITE, 0.18, 1.1 * vs);
        }
        if let Some(key) = slot.icon {
            let r = radius * 0.68;
            l.shapes.push(Shape::Icon(
                rect(cx - r, cy - r, r * 2., r * 2.), key,
                if slot.active { 1. } else { 0.36 },
            ));
        } else {
            l.ellipse(cx, cy, 2.8 * vs, 2.8 * vs, STEEL, if slot.active { 0.8 } else { 0.35 }, 0.);
        }
    }
}

fn draw_info(
    l: &mut Layer,
    p: &BuildPreview,
    data: &BuildStage,
    lang: Language,
    vs: f32,
) {
    let w = l.w;
    let h = l.h;
    let inset = 12. * vs;
    let (header_h, stat_row, _sum_row, footer_h, _) = panel_metrics(data, vs);
    // Body + header/footer bands (sharp corners like the reference panel).
    l.fill(rect(0., 0., w, h), 0., PANEL_BODY, 0.97);
    l.shapes.push(Shape::Gradient(
        rect(0., 0., w, header_h), pt(0., 0.), pt(w, header_h * 0.45),
        vec![
            stop(0., PANEL_HEAD, 0.98),
            stop(0.58, 0x202033, 0.98),
            stop(1., PANEL_HEAD_HI, 0.98),
        ],
    ));
    // subtle outer border (very faint, keeps the panel crisp on black).
    l.edge(rect(0.5, 0.5, w - 1., h - 1.), 0., WHITE, 0.07, 1.);

    // No watermark emblem beside the weapon name: the header stays clean text.
    let title = tr_text(lang, p.title).to_uppercase();
    let sub = tr_text(lang, &p.subtitle).to_uppercase();
    let title_w = (w - 2. * inset).max(80.);
    text(l, &title, inset, 18.5 * vs, title_w, 18.8 * vs, WHITE, Face::Title);
    text(l, &sub, inset, 42. * vs, title_w, 16.2 * vs, 0xd4d5df, Face::Title);

    let mut y = header_h;
    let bar_x = inset;
    let bar_w = w - 2. * inset;
    let bar_h = 5.5 * vs;
    for (label, value, frac) in stat_rows(data, lang) {
        let cy = y + 16. * vs;
        text(l, &label, bar_x, cy, bar_w - 66. * vs, 18.6 * vs, WHITE, Face::Title);
        right(l, &value, w - inset, cy, 64. * vs, 18.6 * vs, WHITE, Face::Title);
        let bar_y = y + 30.5 * vs;
        l.fill(rect(bar_x, bar_y, bar_w, bar_h), 0., BAR_REST, 0.90);
        let fill_w = (bar_w * frac).max(if frac > 0. { bar_h } else { 0. });
        if fill_w > 0. {
            l.fill(rect(bar_x, bar_y, fill_w, bar_h), 0., WHITE, 0.97);
        }
        let tx = bar_x + bar_w * frac;
        l.fill(rect(tx - 2.1 * vs, bar_y - 3.2 * vs, 4.2 * vs, bar_h + 6.4 * vs), 0., 0x17171e, 1.);
        l.fill(rect(tx - 1.0 * vs, bar_y - 2.5 * vs, 2.0 * vs, bar_h + 5.0 * vs), 0., WHITE, 1.);
        y += stat_row;
    }
    draw_footer_mods(l, data, w, h, footer_h, vs, lang);
}

// ---------------------------------------------------------------------------
// 2D fallback artwork + clean vector placeholders for the 5 art-less weapons
// ---------------------------------------------------------------------------

fn category_of(p: &BuildPreview) -> crate::weapons::data::Category {
    use crate::weapons::data::Category;
    match p.subtitle.as_str() {
        "Handguns" => Category::Handguns,
        "SMGs" => Category::Smgs,
        "Rifles" => Category::Rifles,
        "Shotguns" => Category::Shotguns,
        "Marksman" => Category::Marksman,
        "Heavy" => Category::Heavy,
        "Throwables" => Category::Throwables,
        _ => Category::Melee,
    }
}

fn weapon_silhouette(
    l: &mut Layer,
    cx: f32,
    cy: f32,
    s: f32,
    category: crate::weapons::data::Category,
    c: u32,
    a: f32,
) {
    use crate::weapons::data::Category;
    let r = |x: f32, y: f32, w: f32, h: f32| {
        rect(cx + (x - 60.) * s, cy + (y - 22.) * s, w * s, h * s)
    };
    let p = |x: f32, y: f32| pt(cx + (x - 60.) * s, cy + (y - 22.) * s);
    let fill = |l: &mut Layer, x: f32, y: f32, w: f32, h: f32| l.fill(r(x, y, w, h), 1.5, c, a);
    match category {
        Category::Handguns => {
            fill(l, 24., 11., 66., 12.);
            fill(l, 88., 14., 12., 5.);
            l.path(vec![p(34., 23.), p(64., 23.), p(56., 43.), p(30., 43.)], true, c, a, 0.);
            l.path(vec![p(46., 27.), p(58., 27.), p(56., 34.), p(46., 34.)], true, 0x0b0f14, 0.8, 0.);
        }
        Category::Smgs => {
            fill(l, 6., 15., 18., 9.);
            fill(l, 24., 12., 44., 14.);
            fill(l, 68., 16., 28., 5.);
            fill(l, 40., 26., 10., 15.);
            fill(l, 28., 26., 8., 12.);
        }
        Category::Rifles => {
            l.path(vec![p(4., 14.), p(24., 14.), p(24., 24.), p(12., 29.), p(4., 29.)], true, c, a, 0.);
            fill(l, 24., 12., 46., 14.);
            fill(l, 70., 15., 42., 5.);
            l.path(vec![p(38., 26.), p(52., 26.), p(56., 42.), p(42., 42.)], true, c, a, 0.);
            fill(l, 27., 26., 8., 12.);
            fill(l, 46., 7., 14., 4.);
        }
        Category::Shotguns => {
            l.path(vec![p(4., 14.), p(28., 14.), p(28., 24.), p(12., 29.), p(4., 29.)], true, c, a, 0.);
            fill(l, 28., 13., 30., 14.);
            fill(l, 58., 14., 56., 6.);
            fill(l, 58., 21., 30., 8.);
        }
        Category::Marksman => {
            l.path(vec![p(2., 15.), p(26., 14.), p(26., 24.), p(10., 29.), p(2., 29.)], true, c, a, 0.);
            fill(l, 26., 13., 42., 13.);
            fill(l, 68., 17., 46., 3.);
            fill(l, 44., 6., 30., 6.);
            fill(l, 40., 26., 9., 11.);
        }
        Category::Heavy => {
            fill(l, 4., 13., 12., 16.);
            fill(l, 16., 10., 84., 22.);
            fill(l, 70., 5., 20., 5.);
            fill(l, 38., 32., 12., 11.);
            fill(l, 56., 32., 8., 10.);
        }
        Category::Throwables => {
            l.ellipse(cx, cy + 4. * s, 15. * s, 17. * s, c, a, 0.);
            fill(l, 52., 0., 16., 7.);
            l.path(vec![p(60., 0.), p(72., -5.), p(80., 5.)], false, c, a, 2.2 * s);
        }
        Category::Melee => {
            fill(l, 10., 19., 70., 6.);
            fill(l, 78., 9., 18., 26.);
        }
    }
}

fn draw_art_placeholder(
    l: &mut Layer,
    cx: f32,
    cy: f32,
    max_w: f32,
    max_h: f32,
    category: crate::weapons::data::Category,
    name: &str,
    show_name: bool,
) {
    let s = (max_w / 120.).min(max_h / 44.) * 0.78;
    let lift = if show_name { max_h * 0.10 } else { 0. };
    weapon_silhouette(l, cx, cy - lift, s, category, STEEL, 0.62);
    if show_name {
        center(l, &name.to_uppercase(), cx, cy + max_h * 0.40, max_w, 21., STEEL, Face::Title);
    }
}

// Armory browse description line (localized sentences for the focused category).
fn category_description(name: &str) -> &'static str {
    match name {
        "Handguns" => "Sidearms and revolvers for close-range defense.",
        "SMGs" => "Compact automatic weapons for close quarters.",
        "Rifles" => "Automatic rifles fed from magazines.",
        "Shotguns" => "Close-range shotguns with heavy stopping power.",
        "Marksman" => "Precision rifles for long-range engagements.",
        "Heavy" => "Heavy weapons and explosive launchers.",
        "Throwables" => "Grenades and thrown explosives.",
        "Melee" => "Close-combat weapons for silent takedowns.",
        _ => "The weapon you are currently holding.",
    }
}

fn browse_description(m: &Menu, lang: Language) -> String {
    let row = m.row_view(m.row);
    if row.label == "Weapon in Hand" {
        return tr(lang, category_description("")).to_owned();
    }
    let category = weapons::bench_pick_category(m)
        .and_then(|i| crate::weapons::data::CATEGORIES.get(i))
        .map(|c| c.name)
        .unwrap_or("");
    tr(lang, category_description(category)).to_owned()
}

fn draw_check(l: &mut Layer, cx: f32, cy: f32) {
    let pts = vec![pt(cx - 4.4, cy + 0.2), pt(cx - 1.4, cy + 3.2), pt(cx + 4.6, cy - 3.2)];
    l.path(pts.clone(), false, 0x05070a, 0.85, 3.8);
    l.path(pts, false, WHITE, 1., 2.2);
}

fn draw_weapon_card(
    l: &mut Layer,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    index: usize,
    selected: bool,
    vs: f32,
) {
    let weapon = &crate::weapons::data::WEAPONS[index];
    let art = crate::weapons::thumbs::prepare_art(weapon.hash);
    // Canonical glass charcoal card with a soft top-left sheen and hairline.
    l.fill(rect(x, y + 1.5, w, h), 2., 0x000000, 0.32);
    l.fill(rect(x, y, w, h), 2., 0x12161e, 0.94);
    l.shapes.push(Shape::Gradient(
        rect(x + 1., y + 1., w - 2., h - 2.),
        pt(x, y), pt(x + w, y + h),
        vec![
            stop(0., 0x2c3544, if selected { 0.58 } else { 0.42 }),
            stop(0.55, 0x161c26, 0.22),
            stop(1., 0x0a0d13, 0.),
        ],
    ));
    if selected {
        l.edge(rect(x + 1., y + 1., w - 2., h - 2.), 2., WHITE, 0.95, 1.8);
    } else {
        l.edge(rect(x + 0.6, y + 0.6, w - 1.2, h - 1.2), 2., WHITE, 0.14, 1.);
    }
    let inner_w = w - 10.;
    let inner_h = h - 10.;
    if let Some((key, square)) = art {
        let aspect = if square { 1. } else { 2. };
        let max_w = inner_w * 1.06;
        let max_h = inner_h * 1.16;
        let dw = (max_h * aspect).min(max_w);
        let dh = dw / aspect;
        let cx = x + w * 0.5;
        let cy = y + h * 0.5;
        l.shapes.push(Shape::Icon(rect(cx - dw * 0.5, cy - dh * 0.5, dw, dh), key, 1.));
    } else {
        draw_art_placeholder(l, x + w * 0.5, y + h * 0.5, inner_w, inner_h,
            weapon.category, "", false);
        let initials: String = weapon.name.split_whitespace()
            .filter_map(|part| part.chars().next()).take(2).collect::<String>().to_uppercase();
        text(l, &initials, x + 7. * vs, y + h - 9. * vs, 34., 10.5 * vs, STEEL, Face::Title);
    }
    if selected {
        draw_check(l, x + w - 15. * vs, y + h - 14. * vs);
    }
}

fn summary_card_geom(list_w: f32, vs: f32) -> (f32, f32) {
    let gap = 7. * vs;
    let card_w = ((list_w - 2. * gap) / 3.).max(40.);
    let card_h = (card_w * 0.54).clamp(56. * vs, 82. * vs);
    (card_w, card_h)
}

fn draw_summary_cards(m: &Menu, l: &mut Layer, vs: f32) {
    let list = weapons::bench_summary_weapons(m);
    let n = list.len();
    if n == 0 {
        return;
    }
    let (card_w, card_h) = summary_card_geom(l.w, vs);
    let gap = 7. * vs;
    let visible = n.min(3);
    let selected = m.row.min(n - 1);
    let start = if n <= 3 { 0 } else { selected.saturating_sub(1).min(n - 3) };
    for k in start..start + visible {
        let x = (k - start) as f32 * (card_w + gap);
        draw_weapon_card(l, x, 0., card_w, card_h, list[k], k == selected, vs);
    }
}

fn art_bounds(key: u64, w: f32, h: f32) -> Option<(f32, f32, f32, f32)> {
    let img = crate::thumbs::cache::get_decoded(key, "")?;
    let (mut left, mut top, mut right, mut bottom) = (img.width, img.height, 0, 0);
    for (y, row) in img.pixels.chunks_exact(img.width as usize * 4).enumerate() {
        let mut pixels = row.chunks_exact(4);
        if let Some(first) = pixels.position(|p| p[3] > 16) {
            left = left.min(first as u32);
            right = right.max(row.chunks_exact(4).rposition(|p| p[3] > 16)? as u32 + 1);
            top = top.min(y as u32);
            bottom = y as u32 + 1;
        }
    }
    if bottom <= top || right <= left {
        return None;
    }
    let scale = ((w - 16.) / (right - left) as f32).min((h - 16.) / (bottom - top) as f32);
    Some((
        (w - (left + right) as f32 * scale) / 2.,
        (h - (top + bottom) as f32 * scale) / 2.,
        img.width as f32 * scale,
        img.height as f32 * scale,
    ))
}

fn artwork(l: &mut Layer, p: &BuildPreview, _lang: Language) {
    let mid = l.w * 0.5;
    let cy = l.h * 0.5;
    if let Some(key) = p.image_key
        && let Some((left, top, w, h)) = art_bounds(key, l.w, l.h)
    {
        // Soft contact shadow under the floating weapon.
        for i in 1..=10 {
            let t = i as f32 / 10.;
            l.ellipse(mid, cy + h * 0.34, w.min(l.w) * 0.34 * t, 18. * t, 0x020203, 0.055, 0.);
        }
        l.shapes.push(Shape::Icon(rect(left, top, w, h), key, 1.));
    } else {
        let cat = category_of(p);
        draw_art_placeholder(l, mid, cy, l.w * 0.55, l.h * 0.45, cat, p.title, true);
    }
}

// ---------------------------------------------------------------------------
// Bottom-right action bar
// ---------------------------------------------------------------------------

fn mouse(l: &mut Layer, x: f32, y: f32, key: &str) {
    l.edge(rect(x + 1., y - 13., 18., 26.), 8., WHITE, 1., 1.6);
    l.fill(rect(x + 2., y - 2., 16., 1.), 0., WHITE, 0.8);
    l.fill(rect(x + 9.5, y - 12., 1., 10.), 0., WHITE, 0.85);
    match key {
        "Wheel" => l.fill(rect(x + 8., y - 10., 4., 7.), 2., WHITE, 1.),
        _ => {
            let x = if key == "LMB" { x + 3. } else { x + 11. };
            l.fill(rect(x, y - 10., 6., 7.), 2., WHITE, 1.);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_prompt_group(
    l: &mut Layer,
    m: &Menu,
    prompts: &[(&str, &str)],
    labels: &[String],
    size0: f32,
    fit: f32,
    colour: u32,
    glyph_gap: f32,
    cluster_gap: f32,
    edge: &mut f32,
    y: f32,
    pad: bool,
    style: crate::i18n::PadStyle,
) {
    let width = |button: &str| {
        if pad { pad_badge_width_for(button, style) }
        else if matches!(button, "LMB" | "RMB" | "Wheel") { 20. }
        else { badge_width(button) }
    };
    for ((button, _), label) in prompts.iter().zip(labels.iter()) {
        let bw = width(button);
        *edge -= bw;
        if matches!(*button, "LMB" | "RMB" | "Wheel") {
            mouse(l, *edge, y, button);
        } else {
            badge(l, m, *edge, y, button);
        }
        *edge -= glyph_gap;
        let tw = hint_label_width(label) * (size0 / 18.3) * fit;
        right(l, label, *edge, y, tw, size0 * fit, colour, Face::Hint);
        *edge -= tw + cluster_gap;
    }
}

fn footer(
    m: &Menu,
    l: &mut Layer,
    key: &str,
    camera: bool,
    vs: f32,
    mx: f32,
    mr: f32,
    kind: PageKind,
) -> f32 {
    // Horizontal scale follows the canvas width so the seven keyboard/mouse
    // prompts stay readable on 4:3 narrow screens without reaching the
    // bottom-left description.
    let fs = vs.min((l.w / 1600. * 1.08).max(0.72)).clamp(0.7, 1.25);
    let view = m.row_view(m.row);
    let pad = m.using_pad;
    let back_label = match kind {
        PageKind::Browse => "Exit",
        _ => "BACK",
    };
    let mut primary: Vec<(&str, &str)> =
        vec![(if pad { "B" } else if m.typing() { "Esc" } else { "Backspace" }, back_label)];
    if view.available {
        let action = match kind {
            PageKind::Browse => "Select",
            PageKind::Summary => "Modify",
            PageKind::Workbench => match view.widget {
                Widget::Action { verb } => verb,
                Widget::Choice { .. } => "Modify",
                _ => "OPEN",
            },
        };
        primary.push((if pad { "A" } else { "Enter" }, action));
        if kind == PageKind::Workbench && weapons::presets_page(m.page) {
            primary.push(("Right", "Manage"));
        }
    }
    if !m.typing() && (!pad || m.pad_combo != crate::pad::PadCombo::Off) {
        primary.push((if pad { m.pad_combo.badge() } else { key }, "CLOSE"));
    }
    let mut camera_prompts: Vec<(&str, &str)> = Vec::new();
    if camera && kind == PageKind::Workbench && !m.typing() {
        if pad {
            camera_prompts.extend([("R3", "Reset"), ("RotateR", "Rotate")]);
        } else {
            camera_prompts.extend([("R", "Reset"), ("Wheel", "Zoom"), ("RMB", "Pan"), ("LMB", "Rotate")]);
        }
    }
    let labels = |list: &[(&str, &str)]| -> Vec<String> {
        list.iter().map(|(_, label)| tr(m.language, label).to_uppercase()).collect()
    };
    let primary_labels = labels(&primary);
    let camera_labels = labels(&camera_prompts);
    let width = |button: &str| {
        if pad { pad_badge_width_for(button, m.pad_style()) }
        else if matches!(button, "LMB" | "RMB" | "Wheel") { 20. }
        else { badge_width(button) }
    };
    let size_p = 21. * fs;
    let size_c = 14.5 * fs;
    let gp = 8. * fs;
    let gc = 6. * fs;
    let cluster_p = 26. * fs;
    let cluster_c = 12. * fs;
    let group_gap = 18. * fs;
    let fixed_p: f32 = primary.iter().map(|(b, _)| width(b) + gp + cluster_p).sum();
    let fixed_c: f32 = if camera_prompts.is_empty() { 0. } else {
        group_gap + camera_prompts.iter().map(|(b, _)| width(b) + gc + cluster_c).sum::<f32>()
    };
    let desired_p: f32 = primary_labels.iter()
        .map(|s| hint_label_width(s) * (size_p / 18.3)).sum();
    let desired_c: f32 = camera_labels.iter()
        .map(|s| hint_label_width(s) * (size_c / 18.3)).sum();
    let avail = (l.w - mx - mr - fixed_p - fixed_c).max(60.);
    let fit = (avail / (desired_p + desired_c).max(1.)).clamp(0.55, 1.);
    let y = 14. * vs;
    let mut edge = l.w - mr;
    draw_prompt_group(l, m, &primary, &primary_labels, size_p, fit, WHITE,
        gp, cluster_p, &mut edge, y, pad, m.pad_style());
    if !camera_prompts.is_empty() {
        edge -= group_gap;
        draw_prompt_group(l, m, &camera_prompts, &camera_labels, size_c, fit, 0xc6c7d1,
            gc, cluster_c, &mut edge, y, pad, m.pad_style());
    }
    if let Some(message) = weapons::bench_message(m) {
        let room = (edge - mx).max(0.);
        text(l, tr(m.language, message), mx, y, room, 17. * vs, 0xd7d9e4, Face::Row);
    }
    edge
}

// ---------------------------------------------------------------------------
// Scene assembly
// ---------------------------------------------------------------------------

pub(crate) fn scene(m: &Menu, key: &str, w: f32, h: f32) -> Vec<Layer> {
    layout(m, key, w, h, false)
}

// Screenshot samples can exercise live footer controls against the deterministic
// fallback image without setting READY_WEAPON or invoking a game native.
pub(crate) fn layout(m: &Menu, key: &str, w: f32, h: f32, demo_controls: bool) -> Vec<Layer> {
    let vs = (h / 900.).clamp(0.85, 1.5);
    let mx = (w * 0.017).clamp(22., 40.);
    let mr_foot = mx + 7. * vs;
    let list_w = (w * 0.254).clamp(300., 460.);
    let list_top = 131. * vs;
    let row_h = 52.5 * vs;
    let panel_w = (w * 0.2175).clamp(280., 400.);
    let panel_x = w - mx - panel_w;
    let panel_bottom = h - 73. * vs;
    let actions_y = h - 50. * vs;
    let stage_top = 106. * vs;
    let stage_bottom = (panel_bottom - 63. * vs).max(stage_top + 200.);
    // One shared canonical stage rect for every Weapons page: Armory browse,
    // weapon summary, Modify, Design and Presets all frame the weapon with the
    // same scale and safe area between the left column and the right panel.
    let stage_x = mx + list_w + 14. * vs;
    let stage_w = (panel_x - 14. * vs - stage_x).max(200.);
    let stage_h = (stage_bottom - stage_top).max(200.);

    let panel = crate::tabs::build_preview(m);
    let data = panel.as_ref().and_then(|p| p.stage.as_ref());
    let live = weapons::preview3d_stage(m);
    let kind = page_kind(m);
    let item_y = h - 250. * vs;
    let item_w = (panel_x - mx - 22. * vs).max(200.);

    let mut stage = frame(21, stage_x, stage_top, stage_w, stage_h);
    let mut actions = frame(25, 0., actions_y, w, 50. * vs);
    let mut list = if kind == PageKind::Summary {
        let (_, card_h) = summary_card_geom(list_w, vs);
        frame(22, mx, item_y + 64. * vs, list_w, card_h)
    } else {
        frame(22, mx, list_top, list_w + 8. * vs, VISIBLE as f32 * row_h + 46. * vs)
    };
    let mut item = frame(23, mx, item_y, item_w, 250. * vs);

    match kind {
        PageKind::Summary => draw_summary_cards(m, &mut list, vs),
        _ => rows(m, &mut list, data, vs),
    }
    let footer_left = footer(
        m, &mut actions, key, live || (demo_controls && data.is_some()), vs, mx, mr_foot, kind,
    );
    let desc_max = (footer_left - mx - 16. * vs).max(140.);

    // Bottom-left block: category description on Browse, weapon name + card
    // counter on Summary, focused item detail (or design swatches) elsewhere.
    match kind {
        PageKind::Browse => {
            let desc = browse_description(m, m.language);
            text(&mut item, &desc, 1. * vs, 194. * vs, desc_max, 20. * vs, 0xe3e4ea, Face::Row);
        }
        PageKind::Summary => {
            if let Some(p) = &panel {
                let n = weapons::bench_summary_weapons(m).len();
                let selected = m.row.min(n.saturating_sub(1));
                let caption = tr_text(m.language, &p.subtitle).to_uppercase();
                text(&mut item, &caption, 1. * vs, 12. * vs, list_w, 12.5 * vs, STEEL, Face::Title);
                let name = tr_text(m.language, p.title).to_uppercase();
                text(&mut item, &name, 1. * vs, 38. * vs, list_w * 0.72, 26. * vs, WHITE, Face::Title);
                if n > 0 {
                    let counter = format!("{}   /   {}", selected + 1, n);
                    right(&mut item, &counter, list_w, 38. * vs, list_w * 0.32, 17. * vs, 0xdfe3ea, Face::Number);
                }
                let desc = tr(m.language, category_description(&p.subtitle));
                text(&mut item, &desc, 1. * vs, 194. * vs, desc_max, 20. * vs, 0xe3e4ea, Face::Row);
            } else {
                let hint = tr(m.language, "No weapons confirmed").to_uppercase();
                text(&mut item, &hint, 1. * vs, 50. * vs, item_w, 22. * vs, STEEL, Face::Title);
            }
        }
        PageKind::Workbench => {
            if let (Some(p), Some(d)) = (&panel, data) {
                selection(m, &mut item, p, d, vs, item_w, desc_max);
            } else {
                let label = tr_text(m.language, &m.row_view(m.row).label);
                text(&mut item, &label.to_uppercase(), 1. * vs, 90. * vs, item_w, 24. * vs, STEEL, Face::Row);
            }
        }
    }

    let mut card = None;
    if let (Some(p), Some(d)) = (&panel, data) {
        if !live {
            artwork(&mut stage, p, m.language);
        }
        if kind != PageKind::Browse {
            let height = info_height(d, vs);
            let mut info = frame(24, panel_x, panel_bottom - height, panel_w, height);
            draw_info(&mut info, p, d, m.language, vs);
            card = Some(info);
        }
    } else if kind == PageKind::Workbench || kind == PageKind::Browse {
        let label = tr_text(m.language, &m.row_view(m.row).label);
        let (cx, cy, width) = (stage.w * 0.5, stage.h * 0.5, stage.w - 60.);
        center(&mut stage, &label, cx, cy, width, 23., STEEL, Face::Row);
    }

    let mut layers = vec![
        backdrop(w, h, live),
        header(m, w, h, vs, panel.as_ref()),
        stage,
        list,
        item,
    ];
    layers.extend(card);
    layers.push(actions);
    layers
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shot_menu(name: &str) -> Menu {
        let mut m = Menu::fake();
        let shots = crate::tabs::shots();
        (shots.iter().find(|s| s.name == name).unwrap().setup)(&mut m);
        m
    }

    fn layer<'a>(layers: &'a [Layer], id: usize) -> Option<&'a Layer> {
        layers.iter().find(|l| l.id == id)
    }

    fn words(l: &Layer) -> Vec<String> {
        l.shapes.iter().filter_map(|s| match s {
            Shape::TrimmedText(t, ..) => Some(t.clone()),
            _ => None,
        }).collect()
    }

    #[test]
    fn studio_actions_are_localized_below_the_viewport() {
        let mut m = shot_menu("workbench-de");
        for pad in [false, true] {
            m.using_pad = pad;
            for (w, h) in [(1360., 1020.), (1600., 900.), (2100., 900.)] {
                let layers = layout(&m, "F2", w, h, true);
                let layer = |id| layers.iter().find(|l| l.id == id).unwrap();
                let (stage, info, actions) = (layer(21), layer(24), layer(25));
                assert!(stage.x + stage.w < info.x && stage.y + stage.h < actions.y);
                let list = layer(22);
                let mid = (list.x + list.w - 8. + info.x) * 0.5;
                assert!((stage.x + stage.w * 0.5 - mid).abs() < 8.1);
                assert!(info.y + info.h < actions.y && actions.y + actions.h == h);
                let w_ = words(&actions);
                assert!(w_.iter().any(|w| w.contains("DREHEN")), "{w_:?}");
                assert!(w_.iter().any(|w| w == &tr(Language::De, "Reset").to_uppercase()));
                assert_eq!(w_.iter().any(|w| w.contains("ZOOMEN")), !pad);
                if pad {
                    let glyph_labels: Vec<_> = actions.shapes.iter().filter_map(|s| match s {
                        Shape::Centered(t, ..) => Some(t.as_str()),
                        _ => None,
                    }).collect();
                    let expected = if m.pad_style() == crate::i18n::PadStyle::PlayStation { "R3" } else { "R" };
                    assert!(glyph_labels.contains(&expected), "{glyph_labels:?}");
                    assert!(!glyph_labels.iter().any(|&g| matches!(g, "L" | "L3")), "{glyph_labels:?}");
                }
                assert!(!stage.shapes.iter().any(|s| matches!(s,
                    Shape::TrimmedText(..) | Shape::StageLabel(..) | Shape::Text(..) | Shape::Rich(..))));
                let fallback = scene(&m, "F2", w, h);
                assert!(!fallback.last().unwrap().shapes.iter().any(|s|
                    matches!(s, Shape::TrimmedText(text, ..) if text == "DREHEN")));
            }
        }
    }

    #[test]
    fn every_page_shares_the_canonical_stage_and_panel_system() {
        let names = [
            "workbench-de", "workbench-en", "workbench-modify-de", "workbench-finish-de",
            "workbench-paletten-de", "workbench-fhd-de", "workbench-uw-de",
            "workbench-compact-de", "workbench-armory-de", "workbench-armory-en",
            "workbench-models-de", "workbench-models-en", "workbench-models-fallback-de",
            "workbench-models-melee-de", "workbench-presets-de",
        ];
        for name in names {
            let m = shot_menu(name);
            let kind = page_kind(&m);
            for (w, h) in [(1360., 1020.), (1600., 900.), (2100., 900.), (2560. / 1.2, 900.)] {
                let layers = scene(&m, "F2", w, h);
                let base = scene(&shot_menu("workbench-de"), "F2", w, h);
                let stage = layer(&layers, 21).unwrap();
                let base_stage = layer(&base, 21).unwrap();
                assert!((stage.x - base_stage.x).abs() < 0.01
                    && (stage.y - base_stage.y).abs() < 0.01
                    && (stage.w - base_stage.w).abs() < 0.01
                    && (stage.h - base_stage.h).abs() < 0.01,
                    "{name} at {w}x{h}: stage differs from Modify stage");
                for l in &layers {
                    assert!(l.x >= -0.01 && l.y >= -0.01
                        && l.x + l.w <= w + 0.01 && l.y + l.h <= h + 0.01,
                        "{name} at {w}x{h}: layer {} out of bounds", l.id);
                }
                let list = layer(&layers, 22).unwrap();
                let actions = layer(&layers, 25).unwrap();
                assert!(actions.y + actions.h <= h + 0.01);
                match kind {
                    PageKind::Browse => {
                        assert!(list.x + list.w <= stage.x + 0.01, "{name}: list overlaps stage");
                        assert!(layer(&layers, 24).is_none(), "{name}: browse should have no panel");
                    }
                    PageKind::Summary => {
                        assert!(list.x + list.w <= stage.x + 0.01, "{name}: cards overlap stage");
                        let info = layer(&layers, 24).unwrap();
                        assert!(stage.x + stage.w <= info.x + 0.01, "{name}: info overlaps stage");
                        assert!(info.y > 120. && info.y + info.h <= actions.y + 0.01);
                    }
                    PageKind::Workbench => {
                        assert!(list.x + list.w <= stage.x + 0.01, "{name}: list overlaps stage");
                        let info = layer(&layers, 24).unwrap();
                        assert!(stage.x + stage.w <= info.x + 0.01, "{name}: info overlaps stage");
                        assert!(info.y > 120. && info.y + info.h <= actions.y + 0.01);
                    }
                }
            }
        }
    }

    #[test]
    fn title_tracks_context_and_reference_stats_are_shown() {
        let m = shot_menu("workbench-de");
        let layers = scene(&m, "F2", 1600., 900.);
        let header = layer(&layers, 20).unwrap();
        let rich: String = header.shapes.iter().filter_map(|s| match s {
            Shape::Rich(parts, ..) => Some(parts.iter().map(|(t, _)| t.as_str()).collect::<String>()),
            _ => None,
        }).collect();
        assert!(rich.contains("DUKE 556") && rich.contains("MODIFIZIEREN"), "{rich}");
        let info = layer(&layers, 24).unwrap();
        let texts = words(info);
        for want in ["SCHADEN", "TREFFGENAUIGKEIT", "HANDLING", "REICHWEITE"] {
            assert!(texts.iter().any(|t| t == want), "missing {want}: {texts:?}");
        }
        for value in ["5.0", "6.7", "5.2", "6.1"] {
            assert!(texts.iter().any(|t| t == value), "missing {value}: {texts:?}");
        }
        assert!(!info.shapes.iter().any(|s| matches!(
            s, Shape::StageLabel(t, ..) if t == "D" || t == "A" || t == "G"
        )), "brand watermark emblem should be removed");
    }

    #[test]
    fn armory_browse_uses_canonical_header_list_and_select_exit_actions() {
        let mut m = shot_menu("workbench-armory-de");
        m.language = Language::De;
        let layers = scene(&m, "F2", 1600., 900.);
        assert_eq!(page_kind(&m), PageKind::Browse);
        assert!(layer(&layers, 24).is_none());
        let list = layer(&layers, 22).unwrap();
        let rows = words(list);
        assert!(rows.iter().any(|w| w == "Pistolen"), "{rows:?}");
        assert!(rows.iter().any(|w| w == "Gewehre"), "{rows:?}");
        let item = layer(&layers, 23).unwrap();
        let desc = words(item);
        assert!(desc.iter().any(|d| d == "Automatische Gewehre mit Magazinen."), "{desc:?}");
        let header = layer(&layers, 20).unwrap();
        assert!(header.shapes.iter().any(|s| matches!(s, Shape::StageLabel(t, ..) if t == "WAFFENKAMMER")));
        for pad in [false, true] {
            let mut m = shot_menu("workbench-armory-de");
            m.language = Language::De;
            m.using_pad = pad;
            let layers = scene(&m, "F2", 1600., 900.);
            let actions = layer(&layers, 25).unwrap();
            let labels = words(actions);
            assert!(labels.iter().any(|l| l == "AUSWÄHLEN"), "{labels:?}");
            assert!(labels.iter().any(|l| l == "VERLASSEN"), "{labels:?}");
            assert!(!labels.iter().any(|l| l == "DREHEN"), "{labels:?}");
        }
    }

    #[test]
    fn models_summary_shows_three_cards_counter_stats_and_mods() {
        let mut m = shot_menu("workbench-models-de");
        m.language = Language::De;
        let layers = scene(&m, "F2", 1600., 900.);
        assert_eq!(page_kind(&m), PageKind::Summary);
        let cards = layer(&layers, 22).unwrap();
        let icons = cards.shapes.iter().filter(|s| matches!(s, Shape::Icon(..))).count();
        let paths = cards.shapes.iter().filter(|s| matches!(s, Shape::Path(..))).count();
        assert!(icons + paths >= 3, "cards have no artwork or placeholder");
        assert!(!cards.shapes.iter().any(|s| matches!(
            s, Shape::TrimmedText(t, ..) if t.eq_ignore_ascii_case("No image")
        )));
        let card_boxes = cards.shapes.iter().filter(|s| matches!(s, Shape::Box(..))).count();
        assert!(card_boxes >= 6, "expected 3 glass card backgrounds + borders");
        let item = layer(&layers, 23).unwrap();
        let item_words = words(item);
        assert!(item_words.iter().any(|t| t == "DUKE 556"), "{item_words:?}");
        assert!(item_words.iter().any(|t| t.contains('/')), "{item_words:?}");
        let info = layer(&layers, 24).unwrap();
        let info_words = words(info);
        for want in ["SCHADEN", "TREFFGENAUIGKEIT", "HANDLING", "REICHWEITE", "MODS"] {
            assert!(info_words.iter().any(|t| t == want), "missing {want}: {info_words:?}");
        }
        assert!(info_words.iter().any(|t| t == "5.0"), "{info_words:?}");
        let actions = layer(&layers, 25).unwrap();
        let labels = words(actions);
        assert!(labels.iter().any(|l| l == "ÄNDERN"), "{labels:?}");
        assert!(labels.iter().any(|l| l == "ZURÜCK"), "{labels:?}");
    }

    #[test]
    fn design_palettes_share_modify_layout_tabs_list_and_panel() {
        let m = shot_menu("workbench-paletten-de");
        let layers = scene(&m, "F2", 1600., 900.);
        assert!(design_mode(&m));
        let header = layer(&layers, 20).unwrap();
        let rich: String = header.shapes.iter().filter_map(|s| match s {
            Shape::Rich(parts, ..) => Some(parts.iter().map(|(t, _)| t.as_str()).collect::<String>()),
            _ => None,
        }).collect();
        assert!(rich.contains("DUKE 556") && rich.contains("MODIFIZIEREN"), "{rich}");
        let tabs: Vec<_> = header.shapes.iter().filter_map(|s| match s {
            Shape::StageLabel(t, ..) => Some(t.as_str()),
            _ => None,
        }).collect();
        assert!(tabs.contains(&"KOMPONENTEN") && tabs.contains(&"DESIGN"), "{tabs:?}");
        let list = layer(&layers, 22).unwrap();
        let list_words = words(list);
        assert_eq!(m.count(), weapons::FINISH_NAMES.len());
        for name in weapons::FINISH_NAMES {
            let localized = tr(Language::De, name);
            assert!(
                list_words.iter().any(|t| t == localized),
                "Design list missing finish {localized}: {list_words:?}"
            );
        }
        assert!(
            !list_words.iter().any(|t| matches!(t.as_str(), "Anbauteile" | "Attachments")),
            "Design list must not show Components/Attachments labels: {list_words:?}"
        );
        let item = layer(&layers, 23).unwrap();
        let boxes = item.shapes.iter().filter(|s| matches!(s, Shape::Box(..))).count();
        assert!(boxes > 16, "expected finish swatch cards, got {boxes}");
        let item_words = words(item);
        assert!(item_words.iter().any(|t| t == "GOLD"), "{item_words:?}");
        assert!(item_words.iter().any(|t| t == "Finish: Gold"), "{item_words:?}");
        let info = layer(&layers, 24).unwrap();
        let info_words = words(info);
        assert!(info_words.iter().any(|t| t == "SCHADEN"), "{info_words:?}");
        let base = scene(&shot_menu("workbench-de"), "F2", 1600., 900.);
        assert_eq!(layer(&layers, 21).unwrap().w, layer(&base, 21).unwrap().w);
        assert_eq!(layer(&layers, 21).unwrap().x, layer(&base, 21).unwrap().x);
    }

    fn tab_strip(m: &Menu) -> Vec<(String, u32)> {
        let layers = scene(m, "F2", 1600., 900.);
        let header = layer(&layers, 20).unwrap();
        header
            .shapes
            .iter()
            .filter_map(|s| match s {
                Shape::StageLabel(t, _, _, y, _, _, c, _)
                    if (*y - TAB_Y).abs() < 2. =>
                {
                    Some((t.clone(), *c))
                }
                _ => None,
            })
            .collect()
    }

    fn finish_swatch_count(m: &Menu) -> usize {
        let layers = scene(m, "F2", 1600., 900.);
        let item = layer(&layers, 23).unwrap();
        item.shapes
            .iter()
            .filter(|sh| matches!(sh, Shape::Box(r, _, 0x12161e, _, stroke)
                if *stroke <= 0. && ((r.right - r.left) - (r.bottom - r.top)).abs() < 0.01))
            .count()
    }

    #[test]
    fn modify_lb_rb_and_fk_toggle_design_highlight_and_palette_in_place() {
        use crate::keys::{BIND, FAV, TAB_NEXT, TAB_PREV};
        let mut m = shot_menu("workbench-modify-de");
        let page = m.page;
        assert!(!design_mode(&m));
        assert_eq!(finish_swatch_count(&m), 0);
        let tabs = tab_strip(&m);
        assert!(tabs.iter().any(|(t, c)| t == "KOMPONENTEN" && *c == ROW_INK), "{tabs:?}");
        assert!(tabs.iter().any(|(t, c)| t == "DESIGN" && *c == WHITE), "{tabs:?}");

        // Next/right bumper enters Design: tab highlight, finish list + palette, same page.
        assert!(!m.press(TAB_NEXT));
        assert_eq!(m.page, page);
        assert!(design_mode(&m));
        assert_eq!(m.count(), weapons::FINISH_NAMES.len());
        assert_eq!(m.row_view(m.row).label, "Gold");
        assert!(matches!(m.row_view(m.row).widget, Widget::Choice { .. }));
        assert!((0..m.count()).all(|r| m.row_view(r).label != "Attachments"));
        assert_eq!(finish_swatch_count(&m), 8);
        let tabs = tab_strip(&m);
        assert!(tabs.iter().any(|(t, c)| t == "KOMPONENTEN" && *c == WHITE), "{tabs:?}");
        assert!(tabs.iter().any(|(t, c)| t == "DESIGN" && *c == ROW_INK), "{tabs:?}");

        // Previous/left bumper returns to Components and restores its remembered row.
        assert!(!m.press(TAB_PREV));
        assert_eq!(m.page, page);
        assert!(!design_mode(&m));
        assert_eq!(finish_swatch_count(&m), 0);
        assert_eq!(m.row_view(m.row).label, "Attachments");
        assert!((0..m.count()).all(|r| m.row_view(r).label != "Finish"));
        let tabs = tab_strip(&m);
        assert!(tabs.iter().any(|(t, c)| t == "KOMPONENTEN" && *c == ROW_INK), "{tabs:?}");
        assert!(tabs.iter().any(|(t, c)| t == "DESIGN" && *c == WHITE), "{tabs:?}");

        // Keyboard K/F match the bumper toggle and stay on Modify.
        assert!(!m.press(BIND));
        assert_eq!(m.page, page);
        assert!(design_mode(&m));
        assert_eq!(finish_swatch_count(&m), 8);
        assert!(!m.press(FAV));
        assert_eq!(m.page, page);
        assert!(!design_mode(&m));
        assert_eq!(finish_swatch_count(&m), 0);

        // Components row is remembered across a Design visit.
        m.row = 2;
        let remembered = m.row_view(m.row).label.clone();
        assert!(!m.press(TAB_NEXT));
        assert!(design_mode(&m));
        assert_eq!(m.row, 3);
        // Up/Down in Design walks the finishes live.
        assert!(!m.press(crate::keys::DOWN));
        assert_eq!(m.row, 4);
        assert_eq!(m.row_view(m.row).label, "Bronze");
        assert!(!m.press(crate::keys::UP));
        assert_eq!(m.row, 3);
        assert!(!m.press(TAB_PREV));
        assert_eq!(m.page, page);
        assert!(!design_mode(&m));
        assert_eq!(m.row, 2);
        assert_eq!(m.row_view(m.row).label, remembered);
    }

    #[test]
    fn parts_design_page_shows_finishes_without_attachments_or_mounts() {
        let m = shot_menu("workbench-parts-design-de");
        assert!(design_mode(&m));
        assert_eq!(weapons::bench_tab(m.page), 1);
        let layers = scene(&m, "F2", 1600., 900.);
        let list = layer(&layers, 22).unwrap();
        let list_words = words(list);
        for name in weapons::FINISH_NAMES {
            let localized = tr(Language::De, name);
            assert!(
                list_words.iter().any(|t| t == localized),
                "PARTS Design list missing finish {localized}: {list_words:?}"
            );
        }
        assert!(
            !list_words.iter().any(|t| matches!(
                t.as_str(),
                "Anbauteile" | "Attachments" | "Suppressor" | "Mündung" | "Zielfernrohr"
            )),
            "PARTS Design list leaked attachment labels: {list_words:?}"
        );
        let panel = crate::tabs::build_preview(&m).unwrap();
        let stage = panel.stage.unwrap();
        assert!(!stage.editing_parts);
        assert!(stage.mounts.is_empty(), "Design must not expose attachment mounts");
        assert_eq!(stage.caption, "Finish");
        assert_eq!(stage.value, "Gold");
        let item = layer(&layers, 23).unwrap();
        let item_words = words(item);
        assert!(item_words.iter().any(|t| t == "GOLD"), "{item_words:?}");
        assert!(item_words.iter().any(|t| t == "Finish: Gold"), "{item_words:?}");
        assert_eq!(finish_swatch_count(&m), 8);
    }

    #[test]
    fn single_tab_workbench_pages_hide_switch_badges() {
        use crate::i18n::ButtonIcons;
        for name in [
            "workbench-armory-de",
            "workbench-armory-en",
            "workbench-models-de",
            "workbench-presets-de",
        ] {
            let mut m = shot_menu(name);
            let expected = if weapons::bench_tab(m.page) == 0 {
                tr(m.language, "Armory").to_uppercase()
            } else {
                tr(m.language, "Weapon Presets").to_uppercase()
            };
            for (pad, icons) in [
                (false, ButtonIcons::Auto),
                (true, ButtonIcons::Xbox),
                (true, ButtonIcons::PlayStation),
            ] {
                m.using_pad = pad;
                m.button_icons = icons;
                let layers = scene(&m, "F2", 1600., 900.);
                let header = layer(&layers, 20).unwrap();
                let labels: Vec<String> = header
                    .shapes
                    .iter()
                    .filter_map(|s| match s {
                        Shape::Centered(t, _, y, ..) if (*y - TAB_Y).abs() < 2. => Some(t.clone()),
                        Shape::Text(t, _, _, y, ..) if (*y - TAB_Y).abs() < 2. => Some(t.clone()),
                        Shape::StageLabel(t, _, _, y, ..) if (*y - TAB_Y).abs() < 2. => Some(t.clone()),
                        _ => None,
                    })
                    .collect();
                assert!(labels.iter().any(|t| t == &expected), "{name} pad={pad}: {labels:?}");
                assert!(
                    !labels.iter().any(|t| matches!(
                        t.as_str(),
                        "LB" | "RB" | "L1" | "R1" | "F" | "K"
                    )),
                    "{name} pad={pad} must not show switch badges: {labels:?}"
                );
            }
        }
    }

    #[test]
    fn finish_swatches_are_square_across_design_pages_and_resolutions() {
        for name in ["workbench-finish-de", "workbench-paletten-de", "workbench-paletten-en"] {
            for (pw, ph) in [
                (1280., 960.),
                (1600., 900.),
                (1920., 1080.),
                (2560., 1080.),
            ] {
                let m = shot_menu(name);
                let s = scale(pw, ph);
                let (w, h) = (pw / s, ph / s);
                let vs = (h / 900.).clamp(0.85, 1.5);
                let layers = scene(&m, "F2", w, h);
                let item = layer(&layers, 23).unwrap();
                let (_, expected_gap, _, _) = swatch_metrics(item.w, vs);
                let cards: Vec<_> = item.shapes.iter().filter_map(|sh| match sh {
                    Shape::Box(r, _, 0x12161e, _, stroke) if *stroke <= 0. => Some(*r),
                    _ => None,
                }).collect();
                assert_eq!(cards.len(), 8, "{name} at {pw}x{ph}: expected 8 finish swatches");
                let first = cards[0];
                let size = first.right - first.left;
                assert!(size > 20., "{name} at {pw}x{ph}: swatch collapsed");
                let mut edges = Vec::new();
                for (i, r) in cards.iter().enumerate() {
                    let cw = r.right - r.left;
                    let ch = r.bottom - r.top;
                    assert!((cw - ch).abs() < 0.01, "{name} at {pw}x{ph}: swatch {i} is {cw}x{ch}, not square");
                    assert!((cw - size).abs() < 0.01, "{name} at {pw}x{ph}: swatch {i} has unequal size {cw}");
                    assert!((r.top - first.top).abs() < 0.01, "{name} at {pw}x{ph}: swatch row misaligned");
                    assert!(r.left >= -0.01 && r.right <= item.w + 0.01,
                        "{name} at {pw}x{ph}: swatch {i} clipped horizontally");
                    assert!(r.top >= 0. && r.bottom <= 250. * vs + 0.01,
                        "{name} at {pw}x{ph}: swatch {i} clipped vertically");
                    assert!(r.bottom < 194. * vs,
                        "{name} at {pw}x{ph}: swatch {i} overlaps the description line");
                    if i > 0 {
                        let gap = r.left - cards[i - 1].right;
                        assert!((gap - expected_gap).abs() < 0.01,
                            "{name} at {pw}x{ph}: gap {gap} != {expected_gap}");
                    }
                }
                for sh in &item.shapes {
                    if let Shape::Box(r, _, WHITE, _, stroke) = sh
                        && *stroke > 0.
                    {
                        edges.push(*r);
                    }
                }
                assert_eq!(edges.len(), 8, "{name} at {pw}x{ph}: expected 8 swatch borders");
                for (edge, card) in edges.iter().zip(&cards) {
                    let ew = edge.right - edge.left;
                    let eh = edge.bottom - edge.top;
                    assert!((ew - eh).abs() < 0.01,
                        "{name} at {pw}x{ph}: selection border {ew}x{eh} is not square");
                    assert!(edge.left >= card.left - 0.01 && edge.right <= card.right + 0.01
                        && edge.top >= card.top - 0.01 && edge.bottom <= card.bottom + 0.01,
                        "{name} at {pw}x{ph}: border escapes its swatch card");
                }
            }
        }
    }

    #[test]
    fn all_95_weapons_render_cards_without_blanks() {
        use crate::tabs::weapons::bench;
        let mut m = Menu::fake();
        let mut total = 0usize;
        for cat in 0..crate::weapons::data::CATEGORIES.len() {
            let list = weapons::bench_category_weapons(&m, cat);
            weapons::bench_set_category(&mut m, cat);
            m.page = weapons::bench_page_global(bench::MODELS);
            for pos in 0..list.len() {
                m.row = pos;
                let layers = scene(&m, "F2", 1600., 900.);
                let cards = layer(&layers, 22).unwrap();
                assert!(!cards.shapes.iter().any(|s| matches!(
                    s, Shape::TrimmedText(t, ..) if t.eq_ignore_ascii_case("No image")
                )));
                let placeholders = cards.shapes.iter().filter(|s| matches!(s, Shape::Path(..))).count();
                let art = cards.shapes.iter().filter(|s| matches!(s, Shape::Icon(..))).count();
                assert!(art + placeholders >= 3, "missing card art/placeholder for {pos}");
                let boxes = cards.shapes.iter().filter(|s| matches!(s, Shape::Box(..))).count();
                assert!(boxes >= 6, "missing card backgrounds for {pos}");
                total += 1;
            }
        }
        assert_eq!(total, 95, "all weapons must be reachable as cards");
    }

    #[test]
    fn missing_art_weapons_get_a_clean_placeholder_on_the_stage() {
        use crate::tabs::weapons::bench;
        let mut m = Menu::fake();
        let cat = crate::weapons::data::CATEGORIES
            .iter().position(|c| c.id == crate::weapons::data::Category::Handguns).unwrap();
        weapons::bench_set_category(&mut m, cat);
        m.page = weapons::bench_page_global(bench::MODELS);
        let list = weapons::bench_category_weapons(&m, cat);
        m.row = list.iter().position(|&i| crate::weapons::data::WEAPONS[i].hash == 0x7F0243FE).unwrap();
        let layers = scene(&m, "F2", 1600., 900.);
        let stage = layer(&layers, 21).unwrap();
        let stage_texts: Vec<_> = stage.shapes.iter().filter_map(|s| match s {
            Shape::TrimmedText(t, ..) | Shape::StageLabel(t, ..) => Some(t.clone()),
            _ => None,
        }).collect();
        assert!(!stage_texts.iter().any(|t| t.contains("No image")), "{stage_texts:?}");
        assert!(stage.shapes.iter().any(|s| matches!(s, Shape::Path(..))), "placeholder silhouette expected");
    }

    #[test]
    fn studio_vignette_renders_without_edges_over_a_warm_surface() -> Result<()> {
        use windows::Win32::{
            Graphics::{Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM, Imaging::*},
            System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER},
        };
        let dw = factory();
        unsafe {
            let fonts = Fonts::shared(&dw);
            let wic: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let d2: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let (w, h) = (1600, 900);
            let bmp = wic.CreateBitmap(w, h, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
            let rt = d2.CreateWicBitmapRenderTarget(&bmp, &D2D1_RENDER_TARGET_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.,
                dpiY: 96.,
                ..Default::default()
            })?;
            let stride = w * 4;
            let mut pixels = vec![0u8; (stride * h) as usize];
            // On a transparent surface, alpha measures the actual dimming
            // from ALL stacked gradients, including the long-gun endpoints.
            rt.BeginDraw();
            rt.Clear(None);
            backdrop(w as f32, h as f32, true).draw(&rt, &dw, &fonts)?;
            rt.EndDraw(None, None)?;
            bmp.CopyPixels(std::ptr::null(), stride, &mut pixels)?;
            let alpha = |x: usize| pixels[(420 * w as usize + x) * 4 + 3];
            assert!(alpha(800) <= 28, "receiver dimmed: {}", alpha(800));
            assert!(alpha(1160) <= 72, "muzzle dimmed: {}", alpha(1160));
            assert!(alpha(480) <= 90, "stock dimmed: {}", alpha(480));
            assert!(alpha(0) >= 245 && alpha(1599) >= 245);
            for live in [true, false] {
                rt.BeginDraw();
                rt.Clear(Some(&color(0x201c18, 1.)));
                backdrop(w as f32, h as f32, live).draw(&rt, &dw, &fonts)?;
                rt.EndDraw(None, None)?;
                bmp.CopyPixels(std::ptr::null(), stride, &mut pixels)?;
                let center = ((h / 2 * w + w / 2) * 4) as usize;
                assert!(pixels[center] >= pixels[center + 2], "centre should be cool");
                for offset in [4, stride as usize] {
                    let step = pixels.iter().zip(&pixels[offset..]).enumerate()
                        .filter(|(i, _)| offset != 4 || (i + 4) % stride as usize >= 4)
                        .map(|(_, (a, b))| a.abs_diff(*b)).max().unwrap();
                    assert!(step <= 5, "backdrop step={step} live={live} offset={offset}");
                }
            }
        }
        Ok(())
    }

    #[test]
    fn live_and_fallback_share_a_continuous_full_client_backdrop() {
        for aspect in [0.5, 4. / 3., 16. / 9., 21. / 9., 32. / 9., 8.] {
            let (w, h) = (900. * aspect, 900.);
            let live = backdrop(w, h, true);
            let fallback = backdrop(w, h, false);
            assert!(live.shapes[1..] == fallback.shapes[1..]);
            for (layer, is_live) in [(&live, true), (&fallback, false)] {
                assert!(layer.clip.is_none());
                for shape in &layer.shapes {
                    match shape {
                        Shape::Gradient(r, ..) | Shape::RadialGradient(r, ..) => {
                            assert_eq!(*r, rect(0., 0., w, h));
                        }
                        _ => panic!("unexpected partial backdrop"),
                    }
                }
                let Shape::RadialGradient(_, center, radii, stops) = &layer.shapes[0] else {
                    panic!("missing page-wide vignette");
                };
                assert_eq!(center.X, w * 0.5);
                assert!(radii.X > w * 0.5 && radii.Y > h * 0.5);
                assert!(stops.windows(2).all(|p| p[0].position < p[1].position
                    && p[0].color.a <= p[1].color.a));
                assert_eq!(stops.last().unwrap().color, color(CANVAS, 1.));
                if is_live {
                    assert!(stops[0].color.a < 0.4 && stops[0].color.b > stops[0].color.r);
                } else {
                    assert!(stops.iter().all(|p| p.color.a == 1.));
                }
            }
        }
    }
}
