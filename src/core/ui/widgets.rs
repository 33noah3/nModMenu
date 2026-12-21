//! Shared row widgets drawn by the menu scene: header, link, switch, slider,
//! action, choice/cycle, setting and "Not Available".

use super::*;
use crate::core::tab::{RowView, Widget};
use crate::i18n::{tr, Language};

pub fn header(layer: &mut Layer, text: &str, cy: f32) {
    layer.label(&text.to_uppercase(), Face::Title, L + 12., cy, 15., 0xd6cfe0, 0.62, false);
}

fn chevron(l: &mut Layer, y: f32, c: u32, a: f32) {
    let x = R - 31.;
    l.shapes
        .push(Shape::Line(pt(x, y - 6.), pt(x + 6.6, y + 0.6), c, a));
    l.shapes
        .push(Shape::Line(pt(x, y + 6.), pt(x + 6.6, y - 0.6), c, a));
}

/// The one favourite star: outline in the row colour, same stroke as the Search magnifier.
/// Used for the Home Favorites row and for the star on favourited rows everywhere.
fn star_icon(l: &mut Layer, y: f32, c: u32, a: f32) {
    let (cx, r) = (L + 20., 8.);
    let pts = (0..10)
        .map(|k| {
            let angle = -std::f32::consts::FRAC_PI_2 + k as f32 * std::f32::consts::PI / 5.;
            let rad = if k % 2 == 0 { r } else { r * 0.40 };
            pt(cx + rad * angle.cos(), y + rad * angle.sin())
        })
        .collect();
    l.path(pts, true, c, a, 1.8);
}

fn link(l: &mut Layer, label: &str, y: f32, c: u32, starred: bool) {
    let text_x = if starred {
        star_icon(l, y, c, 1.);
        L + 36.
    } else {
        L + 12.
    };
    l.label(label, Face::Row, text_x, y, 18.3, c, 1., false);
    chevron(l, y, c, 1.);
}

fn home_favorites(l: &mut Layer, label: &str, count: usize, y: f32, c: u32) {
    star_icon(l, y, c, 1.);
    l.label(label, Face::Row, L + 36., y, 18.3, c, 1., false);
    if count != 0 {
        l.label(
            &count.to_string(),
            Face::Number,
            R - 52.,
            y,
            18.3,
            c,
            0.72,
            true,
        );
    }
    chevron(l, y, c, 1.);
}

/// Align the download outline with Search and Favorites.
fn home_update(l: &mut Layer, label: &str, version: &str, y: f32, c: u32) {
    let versions = format!("{} → {version}", crate::core::update::current_version_tag());
    // Give long tags their own line within the same fixed-height Home row.
    let stacked = versions.chars().count() > 19;
    let offset = if stacked { 10. } else { 0. };
    let size = if stacked { 15.5 } else { 17.5 };
    let x = L + 20.;
    l.path(
        vec![pt(x - 8., y + 2.), pt(x - 8., y + 7.), pt(x + 8., y + 7.), pt(x + 8., y + 2.)],
        false, c, 1., 1.8,
    );
    l.shapes.push(Shape::Line(pt(x, y - 9.), pt(x, y + 2.), c, 1.));
    l.path(
        vec![pt(x - 4.5, y - 2.), pt(x, y + 2.5), pt(x + 4.5, y - 2.)],
        false, c, 1., 1.8,
    );
    l.label(label, Face::Row, L + 36., y - offset, 18.3, c, 1., false);
    l.label(&versions, Face::Row, R - 12., y + offset, size, c, 1., true);
}

fn home_search(l: &mut Layer, label: &str, y: f32, c: u32, lang: Language) {
    // Magnifier from D2D primitives: ring + handle.
    l.ellipse(L + 19., y - 1.5, 5.4, 5.4, c, 1., 1.8);
    l.shapes
        .push(Shape::Line(pt(L + 23., y + 2.5), pt(L + 28., y + 7.5), c, 1.));
    l.label(label, Face::Row, L + 36., y, 18.3, c, 1., false);
    l.label(tr(lang, "Find anything"), Face::Row, R - 52., y, 15., c, 0.5, true);
    chevron(l, y, c, 1.);
}

fn link_no_star(l: &mut Layer, label: &str, y: f32, c: u32) {
    l.label(label, Face::Row, L + 12., y, 18.3, c, 1., false);
    chevron(l, y, c, 1.);
}

fn plain(l: &mut Layer, label: &str, y: f32, c: u32, starred: bool) {
    if starred {
        star_icon(l, y, c, 1.);
    }
    let x = if starred { L + 36. } else { L + 12. };
    l.label(label, Face::Row, x, y, 18.3, c, 1., false);
}

fn empty_hint(l: &mut Layer, label: &str, y: f32, c: u32) {
    l.label(label, Face::Row, L + 12., y, 18.3, c, 0.55, false);
}

fn not_available(l: &mut Layer, label: &str, y: f32, c: u32, starred: bool, a: f32, lang: Language) {
    let text_x = if starred {
        star_icon(l, y, c, a);
        L + 36.
    } else {
        L + 12.
    };
    l.label(label, Face::Row, text_x, y, 18.3, c, a, false);
    l.label(tr(lang, "Not Available"), Face::Row, R - 24., y, 18.3, c, a, true);
}

fn action(l: &mut Layer, label: &str, verb: &str, y: f32, c: u32, starred: bool) {
    let a = 1.;
    let text_x = if starred {
        star_icon(l, y, c, a);
        L + 36.
    } else {
        L + 12.
    };
    l.label(label, Face::Row, text_x, y, 18.3, c, a, false);
    l.label(verb, Face::Row, R - 24., y, 18.3, c, a * 0.72, true);
}

const ARM: f32 = 5.;
const GAP: f32 = 9.;

pub(super) struct CyclePositions {
    pub label_end: f32,
    pub value_end: f32,
    pub(super) left_tip: f32,
    right_tip: f32,
}

pub(super) fn cycle_positions(right_tip: f32, width: f32) -> CyclePositions {
    let value_end = right_tip - ARM - GAP;
    let left_tip = value_end - width - GAP - ARM;
    CyclePositions { label_end: left_tip - 12., value_end, left_tip, right_tip }
}

pub(super) fn arrows(pos: CyclePositions, y: f32, c: u32, a: f32) -> [Shape; 4] {
    let arm = |tip: f32, dx: f32, dy: f32| {
        Shape::Line(pt(tip + dx, y + dy), pt(tip, y - dy.signum() * 0.6), c, a)
    };
    [
        arm(pos.left_tip, ARM, -ARM),
        arm(pos.left_tip, ARM, ARM),
        arm(pos.right_tip, -ARM, -ARM),
        arm(pos.right_tip, -ARM, ARM),
    ]
}

fn choice(l: &mut Layer, label: &str, text: &str, y: f32, c: u32, starred: bool, a: f32) {
    let text_x = if starred {
        star_icon(l, y, c, a);
        L + 36.
    } else {
        L + 12.
    };
    l.shapes.push(Shape::Cycle(label.into(), text.into(), text_x, y, c, a, 0.));
}

#[test]
fn choice_gaps_follow_measured_width() {
    for width in [24.5, 85., 280.] {
        let p = cycle_positions(R - 24., width);
        assert_eq!(p.value_end - width - (p.left_tip + ARM), GAP);
        assert_eq!(p.right_tip - ARM - p.value_end, GAP);
        assert!(p.label_end < p.left_tip && p.label_end > L + 36.);
    }
}

#[allow(clippy::too_many_arguments)]
fn switch(
    l: &mut Layer,
    label: &str,
    on: bool,
    y: f32,
    c: u32,
    starred: bool,
    selected_layer: bool,
    fade: bool,
    dir: f32,
    index: usize,
    knobs: &mut Vec<Layer>,
    lang: Language,
) {
    let a = 1.;
    let text_x = if starred {
        star_icon(l, y, c, a);
        L + 36.
    } else {
        L + 12.
    };
    l.label(label, Face::Row, text_x, y, 18.3, c, a, false);
    l.label(
        tr(lang, if on { "On" } else { "Off" }),
        Face::Row,
        R - 88.,
        y,
        18.3,
        c,
        a,
        true,
    );
    let track = rect(R - 68., y - 10.5, 44., 21.);
    l.fill(
        track,
        10.5,
        if on {
            PINK
        } else if selected_layer {
            INK
        } else {
            0x907694
        },
        a * if on || !selected_layer { 1. } else { 0.28 },
    );
    l.edge(
        track,
        10.5,
        if on { INK } else { c },
        a * if on { 1. } else { 0.54 },
        1.15,
    );
    if !selected_layer {
        let mut knob = Layer::new(8 + index, R - if on { 44. } else { 66. }, y - 9., 18., 18.);
        knob.fill(rect(1.5, 1.5, 15., 15.), 7.5, WHITE, a);
        knob.edge(rect(1.5, 1.5, 15., 15.), 7.5, INK, a, 1.);
        if fade {
            knob.fade_from(0, 9., dir, 9.);
        }
        knobs.push(knob);
    }
}

pub(super) const SLIDER_LEFT: f32 = R - 232.;

#[allow(clippy::too_many_arguments)]
fn slider(
    l: &mut Layer,
    label: &str,
    fraction: f32,
    text: &str,
    show_handle: bool,
    y: f32,
    c: u32,
    starred: bool,
) {
    let a = 1.;
    let text_x = if starred {
        star_icon(l, y, c, a);
        L + 36.
    } else {
        L + 12.
    };
    l.label(label, Face::Row, text_x, y, 18.3, c, a, false);
    let x = SLIDER_LEFT;
    let w = 129.;
    let fill = (w * fraction).round();
    let bar_y = y.round();
    l.fill(rect(x - 1., bar_y - 5., w + 2., 10.), 0., INK, a);
    l.fill(rect(x, bar_y - 4., w, 8.), 0., 0x907694, a);
    if fill > 0. {
        l.fill(rect(x, bar_y - 4., fill, 8.), 0., PINK, a);
    }
    if show_handle {
        l.fill(rect(x + fill - 2., y - 7.5, 4., 15.), 0., 0x000000, a);
        l.fill(rect(x + fill - 1., y - 6.5, 2., 13.), 0., PINK, a);
    }
    l.label(text, Face::Number, R - 24., y, 18.3, c, a, true);
}

/// Draw one visible row on a light/dark layer. `selected_layer` is true for
/// the dark (highlight-clipped) layer; `view.available == false` renders the
/// dimmed label + "Not Available".
#[allow(clippy::too_many_arguments)]
pub fn row(
    l: &mut Layer,
    view: &RowView,
    starred: bool,
    selected_layer: bool,
    c: u32,
    y: f32,
    fade: bool,
    dir: f32,
    index: usize,
    knobs: &mut Vec<Layer>,
    lang: Language,
) {
    let label = view.label.as_str();
    match &view.widget {
        Widget::HomeFavorites { count } => home_favorites(l, label, *count, y, c),
        Widget::HomeUpdate { version } => home_update(l, label, version, y, c),
        Widget::HomeSearch => home_search(l, label, y, c, lang),
        Widget::LinkNoStar => link_no_star(l, label, y, c),
        Widget::Plain => plain(l, label, y, c, starred),
        Widget::EmptyHint => empty_hint(l, label, y, c),
        Widget::Link => link(l, label, y, c, starred),
        Widget::Setting { text, capturing: true } if view.available => {
            // Key capture temporarily consumes directional input.
            let x = if starred {
                star_icon(l, y, c, 1.);
                L + 36.
            } else {
                L + 12.
            };
            l.label(label, Face::Row, x, y, 18.3, c, 1., false);
            let ink = if selected_layer { INK } else { PINK };
            l.label(text, Face::Row, R - 24., y, 18.3, ink, 1., true);
        }
        // Status rows: plain value, no cycle arrows, so they don't look changeable.
        Widget::Choice { text } if view.read_only && view.available => {
            let x = if starred {
                star_icon(l, y, c, 1.);
                L + 36.
            } else {
                L + 12.
            };
            l.label(label, Face::Row, x, y, 18.3, c, 1., false);
            l.label(text, Face::Row, R - 24., y, 18.3, c, 0.7, true);
        }
        Widget::Choice { text } | Widget::Setting { text, .. } => {
            let (value, alpha) = if view.available {
                (text.as_str(), 1.)
            } else {
                (tr(lang, "Not Available"), 0.42)
            };
            choice(l, label, value, y, c, starred, alpha)
        }
        _ if !view.available => {
            let a = 0.42;
            not_available(l, label, y, c, starred, a, lang)
        }
        Widget::Switch { on } => switch(
            l,
            label,
            *on,
            y,
            c,
            starred,
            selected_layer,
            fade,
            dir,
            index,
            knobs,
            lang,
        ),
        Widget::Slider {
            fraction,
            text,
            show_handle,
        } => slider(l, label, *fraction, text, *show_handle, y, c, starred),
        Widget::Action { verb } => action(l, label, verb, y, c, starred),
    }
}

#[test]
fn read_only_choice_has_no_cycle_arrows() {
    let view = RowView::new("Active Protagonist", Widget::Choice { text: "Lucia".into() }, true);
    for (v, cycle) in [(view.clone().read_only(), false), (view, true)] {
        let mut l = Layer::new(0, 0., 0., 100., 100.);
        row(&mut l, &v, false, false, 0xffffff, 0., false, 0., 0, &mut Vec::new(), Language::En);
        assert_eq!(l.shapes.iter().any(|s| matches!(s, Shape::Cycle(..))), cycle);
    }
}
