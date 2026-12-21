//! Pure layout and slot-mapping logic for the Weapon Attachments build preview panel.
//!
//! No Win32 / Direct2D / game-memory calls live here so every rule (icon mapping,
//! shared-slot deduplication, badge priority, legend truncation, and subtitle text)
//! is unit-tested offline.

use crate::core::tab::{BuildPreview, PreviewBadge, PreviewSlot};
use crate::weapons::data::{self, COMPONENTS};
#[cfg(test)]
use crate::weapons::data::GROUPS;
use crate::weapons::game::attachments::{self, View};

/// Base key in `attachments.pak` for the 9 canonical slot-category fallback icons
/// (matching `research/build_attach_icons_pak.py::ICON_KEY_BASE`).
pub const ICON_KEY_BASE: u64 = 0x0001_0000_0000_0000;

/// Maximum slot-icon badges drawn in the strip below the 240x135 weapon thumbnail.
pub const MAX_BADGES: usize = 8;

/// Maximum legend lines (rows + optional overflow summary) in the right column.
pub const MAX_LEGEND_ROWS: usize = 5;

/// Shared muzzle/suppressor mount slot hash (`853E480B`).
const MUZZLE_SLOT: u32 = 0x853E_480B;

/// Maps each `data::GROUPS` index (0..18) to one of the 9 extracted GTA VI UI icons
/// in `attachments.pak` (0..=8):
/// - 0: `mod_weapon_muzzle`    (Suppressor, Muzzle)
/// - 1: `mod_weapon_sight`     (Optic, Iron Sight)
/// - 2: `mod_weapon_magazine`  (Magazine, Magwell, Saddle)
/// - 3: `mod_weapon_grip`      (Grip)
/// - 4: `mod_weapon_accessory` (Light)
/// - 5: `mod_weapon_barrel`    (Barrel)
/// - 6: `mod_weapon_stock`     (Stock)
/// - 7: `mod_weapon_frame`     (Handguard, Receiver, Slide, Forend)
/// - 8: `veh_cosmetic`         (Trigger, Bolt, Other)
pub const fn group_icon_id(group: usize) -> u8 {
    match group {
        0 | 1 => 0,
        2 | 9 => 1,
        3 | 14 | 15 => 2,
        4 => 3,
        5 => 4,
        6 => 5,
        7 => 6,
        8 | 10 | 13 | 16 => 7,
        _ => 8,
    }
}

/// Canonical fallback key in `attachments.pak` for a group when no custom part is fitted.
pub const fn icon_fallback_key(group: usize) -> u64 {
    ICON_KEY_BASE | (group_icon_id(group) as u64)
}

/// Short 2-3 character badge glyph used when `attachments.pak` is not installed.
pub const fn group_fallback_label(group: usize) -> &'static str {
    match group {
        0 => "SUP",
        1 => "MUZ",
        2 => "OPT",
        3 => "MAG",
        4 => "GRP",
        5 => "LGT",
        6 => "BRL",
        7 => "STK",
        8 => "HGD",
        9 => "IRN",
        10 => "RCV",
        11 => "TRG",
        12 => "BLT",
        13 => "SLD",
        14 => "MWL",
        15 => "SDL",
        16 => "FRD",
        _ => "MOD",
    }
}

/// Snapshot of one customizable `(group, slot)` row on the held weapon.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotState {
    pub group: usize,
    pub slot: u32,
    pub label: String,
    pub part_hash: u32,
    pub value: String,
    /// True when a non-stock attachment is fitted in this `(group, slot)`.
    pub is_custom: bool,
    /// True when the user's cursor is currently editing this slot.
    pub focused: bool,
}

/// Collects every customizable `(group, slot)` row of `v` in `GROUPS` order,
/// matching `tabs::weapons::attachment_rows` numbering and `focused` highlighting.
///
/// `focused` is `Some((group, slot))` where `slot == 0` matches the first slot in `group`.
pub fn collect_slots(v: View, focused: Option<(usize, u32)>) -> Vec<SlotState> {
    let mut rows: Vec<(usize, u32, usize)> = Vec::new();
    for &i in v.choices() {
        let c = &COMPONENTS[i];
        let g = data::group_of(c);
        if !rows.iter().any(|&(rg, rs, _)| rg == g && rs == c.slot) {
            rows.push((g, c.slot, 0));
        }
    }
    rows.sort_by_key(|r| r.0);
    for grp in rows.chunk_by_mut(|a, b| a.0 == b.0) {
        if grp.len() > 1 {
            for (idx, row) in grp.iter_mut().enumerate() {
                row.2 = idx + 1;
            }
        }
    }

    let mut matched_focus = false;
    rows.into_iter()
        .map(|(group, slot, number)| {
            let label = data::slot_label(group, slot, number);
            let part_hash = v.fitted(group, slot);
            let stock_hash = data::stock_part(v.hash, slot);
            let is_custom = part_hash != 0 && part_hash != stock_hash;
            let value = if part_hash != 0 {
                attachments::part_name(part_hash).to_string()
            } else if stock_hash != 0 && group != 0 {
                "Stock".to_string()
            } else {
                "None".to_string()
            };
            let is_focused = match focused {
                Some((fg, fs)) if fg == group && (fs == slot || (fs == 0 && !matched_focus)) => {
                    matched_focus = true;
                    true
                }
                _ => false,
            };
            SlotState {
                group,
                slot,
                label,
                part_hash,
                value,
                is_custom,
                focused: is_focused,
            }
        })
        .collect()
}

/// True when `s` is the inactive sibling on the shared muzzle/suppressor mount
/// (`853E480B`) while the other sibling currently holds a custom attachment.
fn is_superseded_muzzle(slots: &[SlotState], s: &SlotState) -> bool {
    s.slot == MUZZLE_SLOT
        && !s.is_custom
        && !s.focused
        && slots
            .iter()
            .any(|o| o.slot == MUZZLE_SLOT && o.group != s.group && o.is_custom)
}

/// Selects up to `max` representative slot indices for the icon badge strip.
///
/// Shared physical mounts (Suppressor + Muzzle on `853E480B`) collapse to one badge,
/// focused and custom-fitted slots take priority, and the returned indices stay in
/// `GROUPS` order so the strip never shuffles as the cursor moves.
pub fn select_badge_indices(slots: &[SlotState], max: usize) -> Vec<usize> {
    if max == 0 || slots.is_empty() {
        return Vec::new();
    }
    // Collapse duplicate physical slots (e.g. Suppressor + Muzzle share 0x853E480B).
    let mut unique: Vec<usize> = Vec::with_capacity(slots.len());
    for (idx, s) in slots.iter().enumerate() {
        if let Some(prev_pos) = unique.iter().position(|&u| slots[u].slot == s.slot) {
            let prev = &slots[unique[prev_pos]];
            let replace = (s.focused && !prev.focused)
                || (s.focused == prev.focused && s.is_custom && !prev.is_custom);
            if replace {
                unique[prev_pos] = idx;
            }
        } else {
            unique.push(idx);
        }
    }
    if unique.len() <= max {
        return unique;
    }

    let mut chosen: Vec<usize> = Vec::with_capacity(max);
    // 1. Focused slot first.
    for &idx in &unique {
        if slots[idx].focused && chosen.len() < max {
            chosen.push(idx);
        }
    }
    // 2. Custom-fitted slots next.
    for &idx in &unique {
        if slots[idx].is_custom && !chosen.contains(&idx) && chosen.len() < max {
            chosen.push(idx);
        }
    }
    // 3. Fill remaining positions in natural group order.
    for &idx in &unique {
        if !chosen.contains(&idx) && chosen.len() < max {
            chosen.push(idx);
        }
    }
    chosen.sort_unstable();
    chosen
}

/// Builds the right-hand slot legend (up to `max` total lines including optional overflow).
///
/// Guarantees:
/// - The currently edited (`focused`) slot is always visible.
/// - All custom-fitted attachments (plus non-standard `Finish`, if any) are shown when
///   they fit within `max`; otherwise `max - 1` rows + a `"+N more fitted"` summary line
///   are returned so the panel never overflows vertically.
/// - When fewer than `max` slots are fitted/focused, remaining rows show other available
///   slots in muted style so the loadout overview stays balanced.
pub fn select_legend(
    slots: &[SlotState],
    finish_label: Option<&str>,
    max: usize,
) -> (Vec<PreviewSlot>, Option<String>) {
    if max == 0 {
        return (Vec::new(), None);
    }

    // Priority candidates: focused slot + custom-fitted slots.
    let mut priority: Vec<(usize, PreviewSlot)> = Vec::new();
    for (idx, s) in slots.iter().enumerate() {
        if s.focused || s.is_custom {
            priority.push((
                idx,
                PreviewSlot {
                    slot: s.label.clone(),
                    value: s.value.clone(),
                    fitted: s.is_custom,
                    focused: s.focused,
                },
            ));
        }
    }

    if priority.len() <= max {
        // Show non-standard Finish in the legend when space permits (it is also in the header).
        let mut combined = priority;
        if let Some(fin) = finish_label
            && combined.len() < max
        {
            combined.push((
                usize::MAX,
                PreviewSlot {
                    slot: "Finish".to_string(),
                    value: fin.to_string(),
                    fitted: true,
                    focused: false,
                },
            ));
        }
        // Fill remaining rows with non-fitted slots (skipping superseded muzzle sibling).
        for (idx, s) in slots.iter().enumerate() {
            if combined.len() >= max {
                break;
            }
            if !s.focused && !s.is_custom && !is_superseded_muzzle(slots, s) {
                combined.push((
                    idx,
                    PreviewSlot {
                        slot: s.label.clone(),
                        value: s.value.clone(),
                        fitted: false,
                        focused: false,
                    },
                ));
            }
        }
        combined.sort_by_key(|(idx, _)| *idx);
        return (combined.into_iter().map(|(_, p)| p).collect(), None);
    }

    // More priority items than `max`: reserve the last line for `"+N more fitted"`.
    let cap = max.saturating_sub(1);
    let mut kept_indices: Vec<usize> = Vec::with_capacity(cap);
    if let Some(fpos) = priority.iter().position(|(_, p)| p.focused) {
        if fpos < cap {
            kept_indices.extend(0..cap);
        } else {
            kept_indices.extend(0..cap.saturating_sub(1));
            kept_indices.push(fpos);
        }
    } else {
        kept_indices.extend(0..cap);
    }
    kept_indices.sort_unstable();

    let shown: Vec<PreviewSlot> = kept_indices
        .iter()
        .map(|&i| priority[i].1.clone())
        .collect();
    let hidden_fitted = priority
        .iter()
        .enumerate()
        .filter(|(i, (_, p))| p.fitted && !kept_indices.contains(i))
        .count();
    let hidden_total = priority.len().saturating_sub(shown.len());
    let overflow = if hidden_fitted > 0 {
        Some(format!("+{hidden_fitted} more fitted"))
    } else if hidden_total > 0 {
        Some(format!("+{hidden_total} more"))
    } else {
        None
    };
    (shown, overflow)
}

/// Formats the header subtitle: category, custom-fitted count, and optional Finish.
pub fn format_subtitle(category: &str, custom_count: usize, finish_label: Option<&str>) -> String {
    let mut parts = vec![category.to_string()];
    if custom_count == 0 {
        if finish_label.is_none() {
            parts.push("Stock".to_string());
        }
    } else {
        parts.push(format!("{custom_count} Fitted"));
    }
    if let Some(fin) = finish_label {
        parts.push(fin.to_string());
    }
    parts.join("  ·  ")
}

/// Builds a complete [`BuildPreview`] for the given weapon view, focused slot,
/// active Finish label (when non-standard), and image/icon resolver callbacks.
pub fn compose(
    weapon: &data::Weapon,
    category: &'static str,
    v: View,
    focused: Option<(usize, u32)>,
    finish_label: Option<&str>,
    image_key: Option<u64>,
    mut resolve_icon: impl FnMut(u32, u64) -> Option<u64>,
) -> (BuildPreview, usize) {
    let slots = collect_slots(v, focused);
    let custom_count = slots.iter().filter(|s| s.is_custom).count();
    let badge_indices = select_badge_indices(&slots, MAX_BADGES);
    let badges = badge_indices
        .into_iter()
        .map(|idx| {
            let s = &slots[idx];
            // Both mounts share the same packaged icon. Use distinct text badges.
            let (icon_key, fallback) = match s.slot {
                data::FOREGRIP => (None, "FG"),
                data::PISTOL_GRIP => (None, "PG"),
                _ => (resolve_icon(s.part_hash, icon_fallback_key(s.group)), group_fallback_label(s.group)),
            };
            PreviewBadge {
                icon_key,
                fallback,
                active: s.is_custom,
                focused: s.focused,
            }
        })
        .collect();
    let (legend, overflow) = select_legend(&slots, finish_label, MAX_LEGEND_ROWS);
    let subtitle = format_subtitle(category, custom_count, finish_label);
    (
        BuildPreview {
            stage: None,
            image_key,
            model_name: weapon.key,
            title: weapon.name,
            subtitle,
            badges,
            slots: legend,
            overflow,
        },
        custom_count,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::thumbs::{pak::PakIndex, wic};
    use std::path::Path;

    #[test]
    fn every_group_maps_to_valid_icon_and_fallback_label() {
        for g in 0..GROUPS.len() {
            let id = group_icon_id(g);
            assert!(id <= 8, "group {g} ({}) mapped to out-of-range icon {id}", GROUPS[g]);
            let lbl = group_fallback_label(g);
            assert!((2..=3).contains(&lbl.len()), "group {g} fallback label {lbl:?}");
            assert_eq!(icon_fallback_key(g), ICON_KEY_BASE | id as u64);
        }
    }

    #[test]
    fn muzzle_and_suppressor_collapse_to_one_badge_with_focus_and_fitted_priority() {
        // Duke 556 has both Suppressor and Muzzle rows sharing slot 0x853E480B.
        let duke = 0x298D_4E30u32;
        let supp_pos = View { hash: duke, bits: 0 }
            .choices()
            .iter()
            .position(|&i| data::group_of(&COMPONENTS[i]) == 0)
            .expect("Duke 556 has suppressor");
        let v = View { hash: duke, bits: 1u64 << supp_pos };

        // Focusing Muzzle (group 1) still keeps one muzzle badge and marks it focused.
        let slots = collect_slots(v, Some((1, MUZZLE_SLOT)));
        assert!(slots.iter().any(|s| s.group == 0 && s.slot == MUZZLE_SLOT && s.is_custom));
        assert!(slots.iter().any(|s| s.group == 1 && s.slot == MUZZLE_SLOT && s.focused));
        let badges = select_badge_indices(&slots, MAX_BADGES);
        let muzzle_badges: Vec<_> = badges
            .iter()
            .filter(|&&i| slots[i].slot == MUZZLE_SLOT)
            .collect();
        assert_eq!(muzzle_badges.len(), 1);
        assert!(slots[*muzzle_badges[0]].focused);

        // Focusing Optic instead picks the fitted Suppressor for the shared muzzle badge.
        let slots2 = collect_slots(v, Some((2, 0xCF09_765A)));
        let badges2 = select_badge_indices(&slots2, MAX_BADGES);
        let mb2 = *badges2
            .iter()
            .find(|&&i| slots2[i].slot == MUZZLE_SLOT)
            .expect("muzzle badge present");
        assert!(slots2[mb2].is_custom);
        assert_eq!(slots2[mb2].group, 0);
    }

    #[test]
    fn badge_selection_bounds_to_max_preserves_order_and_always_includes_focus() {
        // Duke 556 has 14 distinct slots (> MAX_BADGES = 8).
        let duke = 0x298D_4E30u32;
        let v = View { hash: duke, bits: 0 };
        let slots = collect_slots(v, Some((11, 0x178C_6B56))); // Trigger (late in GROUPS)
        let badges = select_badge_indices(&slots, MAX_BADGES);
        assert_eq!(badges.len(), MAX_BADGES);
        assert!(badges.windows(2).all(|w| w[0] < w[1]), "badges must stay in GROUPS order");
        assert!(
            badges.iter().any(|&i| slots[i].focused && slots[i].group == 11),
            "focused late slot must be included in badge strip"
        );
    }

    #[test]
    fn legend_overflow_keeps_focused_slot_and_reports_hidden_fitted_count() {
        let duke = 0x298D_4E30u32;
        // Fit one custom part per distinct slot on Duke 556 to trigger > 5 fitted slots.
        let choices = View { hash: duke, bits: 0 }.choices();
        let mut bits = 0u64;
        let mut seen_slots = std::collections::HashSet::new();
        for (p, &idx) in choices.iter().enumerate() {
            let c = &COMPONENTS[idx];
            if c.hash != data::stock_part(duke, c.slot) && seen_slots.insert(c.slot) {
                bits |= 1u64 << p;
            }
        }
        let v = View { hash: duke, bits };
        // Focus the very last slot (Trigger or Other).
        let base_slots = collect_slots(v, None);
        let last = base_slots.last().unwrap();
        let slots = collect_slots(v, Some((last.group, last.slot)));
        let custom_total = slots.iter().filter(|s| s.is_custom).count();
        assert!(custom_total > MAX_LEGEND_ROWS);

        let (legend, overflow) = select_legend(&slots, Some("Gold"), MAX_LEGEND_ROWS);
        assert_eq!(legend.len(), MAX_LEGEND_ROWS - 1);
        assert!(legend.iter().any(|r| r.focused), "focused slot must remain visible on overflow");
        let over = overflow.expect("overflow label expected");
        // Finish is already shown in the header subtitle, so overflow matches custom_total exactly.
        let expected_hidden = custom_total - (MAX_LEGEND_ROWS - 1);
        assert_eq!(over, format!("+{expected_hidden} more fitted"));
    }

    #[test]
    fn legend_fills_stock_weapon_with_available_slots_without_overflow() {
        let klose = 0x5875_B5DCu32;
        let v = View { hash: klose, bits: 0 };
        let slots = collect_slots(v, Some((0, MUZZLE_SLOT)));
        let (legend, overflow) = select_legend(&slots, None, MAX_LEGEND_ROWS);
        assert!(overflow.is_none());
        assert_eq!(legend.len(), slots.len().min(MAX_LEGEND_ROWS));
        assert!(legend[0].focused);
        assert_eq!(legend[0].slot, "Suppressor");
        assert_eq!(legend[0].value, "None");
        assert!(!legend[0].fitted);
    }

    #[test]
    fn subtitle_formats_stock_fitted_and_finish_combinations() {
        assert_eq!(format_subtitle("Handguns", 0, None), "Handguns  ·  Stock");
        assert_eq!(format_subtitle("Handguns", 2, None), "Handguns  ·  2 Fitted");
        assert_eq!(format_subtitle("Rifles", 4, Some("Gold")), "Rifles  ·  4 Fitted  ·  Gold");
        assert_eq!(format_subtitle("Handguns", 0, Some("Silver")), "Handguns  ·  Silver");
    }

    #[test]
    fn attachments_pak_resolves_every_component_and_decodes_all_icons() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("attachments.pak");
        let idx = PakIndex::open(&path).expect("attachments.pak must open cleanly");
        assert_eq!(idx.len(), COMPONENTS.len() + 9);
        let mut unique_offsets = std::collections::HashSet::new();
        for c in COMPONENTS {
            let entry = idx
                .entry(c.hash as u64)
                .unwrap_or_else(|| panic!("missing component 0x{:08X} in attachments.pak", c.hash));
            unique_offsets.insert((entry.offset, c.hash as u64));
        }
        let mut seen_off = std::collections::HashSet::new();
        for g in 0..GROUPS.len() {
            let key = icon_fallback_key(g);
            let entry = idx
                .entry(key)
                .unwrap_or_else(|| panic!("missing fallback key 0x{key:016X} for group {g}"));
            if seen_off.insert(entry.offset) {
                let blob = idx.read_blob(key).unwrap().unwrap();
                let dec = wic::decode_pbgra(&blob).expect("icon PNG must decode via WIC");
                assert_eq!((dec.width, dec.height), (64, 64));
            }
        }
        assert_eq!(seen_off.len(), 9, "expected 9 unique deduplicated icon PNGs");
    }
}
