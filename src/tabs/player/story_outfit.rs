//! Per-protagonist "story outfit" memory for Player > Look > Restore Story
//! Outfit (approach per Kerosene (MIT)).
//!
//! Normal play keeps the persistent-character outfit override
//! (`_GET_PERSCHAR_OUTFIT`, 0x8213FCAC2369AA2B) at 0; the real original look
//! lives in the character's live outfit-handle kit pairs. We therefore capture
//! an original-look baseline per story character (Jason/Lucia) as soon as a
//! valid outfit snapshot is available and before our first change:
//!   * the original PERSCHAR override id (which may be 0),
//!   * the original worn kit pairs (full 64-bit id|wear values).
//! The baseline is never overwritten once captured. It persists in
//! `[StoryOutfit]` of ModMenu.ini using the legacy `Jason`/`Lucia` hex keys
//! plus `JasonCaptured`/`LuciaCaptured` flags and `JasonLook`/`LuciaLook`
//! pair lists. A nonzero original override keeps the whole-outfit NAT_OUTFIT_APPLY
//! restore path; an original id of 0 sets PERSCHAR back to 0 and re-equips the
//! captured kit pairs on the live character outfit handle.

use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

const SECTION: &str = "StoryOutfit";
const KEYS: [&str; 2] = ["Jason", "Lucia"];
const CAPTURED_KEYS: [&str; 2] = ["JasonCaptured", "LuciaCaptured"];
const LOOK_KEYS: [&str; 2] = ["JasonLook", "LuciaLook"];
/// Full ped outfit collection (clothing + managed/body kits) captured with
/// `_COPY_PED_OUTFIT_TO_COLLECTION`; the handle's own pair list only carries
/// the managed base look, not the shop/wardrobe clothes.
const FULL_KEYS: [&str; 2] = ["JasonFullLook", "LuciaFullLook"];
/// Visible MetaPed component set (category<<32 | item) captured from the
/// ped's component list; used to prove the restored look is the real one.
const VISIBLE_KEYS: [&str; 2] = ["JasonVisibleLook", "LuciaVisibleLook"];
pub const UNAVAILABLE_NATIVES: &str = "outfit natives unavailable in this build";
pub const UNAVAILABLE_CHARACTER: &str = "no story character";
pub const UNAVAILABLE_PERSCHAR: &str = "perschar key unavailable";
pub const UNAVAILABLE_NONE: &str = "no story outfit saved yet";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Baseline {
    /// Original PERSCHAR override id; 0 means no mission override.
    pub id: u32,
    /// Original worn kit pairs, including the full 64-bit id|wear value.
    pub pairs: Vec<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RestorePlan {
    /// Nonzero mission/story override: use SET_PERSCHAR_OUTFIT + NAT_OUTFIT_APPLY.
    Override(u32),
    /// Original override was 0: set PERSCHAR back to 0 and re-equip these pairs.
    Pairs(Vec<u64>),
}

pub fn restore_plan(baseline: &Baseline) -> Option<RestorePlan> {
    if baseline.id != 0 {
        Some(RestorePlan::Override(baseline.id))
    } else if !baseline.pairs.is_empty() {
        Some(RestorePlan::Pairs(baseline.pairs.clone()))
    } else {
        None
    }
}

/// Fingerprint of an ordered raw pair list, matching `outfit_state_probe`'s
/// `kit_fp` (FNV-1a over the id|wear pairs, including their order).
pub fn pair_fp(pairs: &[u64]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &pair in pairs {
        h ^= pair;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Exact-pair difference between the live handle list and the captured
/// baseline. `missing` and `extras` compare full 64-bit id|wear values, so a
/// changed wear state counts as both missing and extra for that id.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct RestoreDiff {
    pub expected: usize,
    pub actual: usize,
    pub missing: Vec<u64>,
    pub extras: Vec<u64>,
    /// True only for the exact same ordered sequence of id|wear pairs.
    pub exact: bool,
}

pub fn pair_diff(current: &[u64], baseline: &[u64]) -> RestoreDiff {
    let mut unmatched = current.to_vec();
    let mut missing = Vec::new();
    for &pair in baseline {
        if let Some(pos) = unmatched.iter().position(|&p| p == pair) {
            unmatched.remove(pos);
        } else {
            missing.push(pair);
        }
    }
    RestoreDiff {
        expected: baseline.len(),
        actual: current.len(),
        missing,
        extras: unmatched,
        exact: current == baseline,
    }
}

/// Length of the longest leading baseline prefix already present in `current`
/// in exact order and with exact wear states. Pairs after that prefix are
/// rebuilt so the final handle list matches the baseline sequence exactly.
pub fn restore_keep_prefix(current: &[u64], baseline: &[u64]) -> usize {
    let mut keep = 0;
    for &pair in current {
        if keep < baseline.len() && pair == baseline[keep] {
            keep += 1;
        }
    }
    keep
}

/// Exact final pair list: same pairs, wear states and order as the baseline.
/// A superset that merely contains every baseline pair is not enough.
pub fn restore_pairs_exact(final_pairs: Option<&[u64]>, baseline: &[u64]) -> bool {
    !baseline.is_empty() && final_pairs == Some(baseline)
}

/// Success predicate for Restore Story Outfit id 0: exact baseline pair list,
/// stale outfit refs cleared, PERSCHAR override cleared to 0, and the live
/// push accepted by the game.
pub fn exact_restore_ok(
    final_pairs: Option<&[u64]>,
    baseline: &[u64],
    refs_after: u32,
    push_ok: bool,
    perschar_after: u32,
) -> bool {
    perschar_after == 0
        && push_ok
        && refs_after == 0
        && restore_pairs_exact(final_pairs, baseline)
}

/// Merge the handle baseline (managed/body/face kits) with the full ped
/// outfit collection pairs (clothing/accessories the game keeps outside the
/// outfit handle). The full look's state wins when the same item id appears in
/// both; new full-look items are appended in collection order.
pub fn merge_restore_pairs(handle_pairs: &[u64], full_pairs: &[u64]) -> Vec<u64> {
    let mut out = handle_pairs.to_vec();
    for &pair in full_pairs {
        let id = pair as u32;
        if id == 0 || id == u32::MAX {
            continue;
        }
        if let Some(pos) = out.iter().position(|&p| p as u32 == id) {
            out[pos] = pair;
        } else if !out.contains(&pair) {
            out.push(pair);
        }
    }
    out
}

fn sorted_copy(list: &[u64]) -> Vec<u64> {
    let mut out = list.to_vec();
    out.sort_unstable();
    out
}

/// Same visible MetaPed component set (category<<32 | item), independent of
/// component order. An empty expected set means "not captured".
pub fn visible_exact(current: &[u64], expected: &[u64]) -> bool {
    !expected.is_empty() && sorted_copy(current) == sorted_copy(expected)
}

/// Restore success predicate for the visible look: when a visible baseline
/// was captured it must match exactly; legacy baselines without one pass.
pub fn visible_restore_ok(current: &[u64], expected: &[u64]) -> bool {
    expected.is_empty() || visible_exact(current, expected)
}

pub fn visible_diff(current: &[u64], expected: &[u64]) -> RestoreDiff {
    pair_diff(&sorted_copy(current), &sorted_copy(expected))
}

pub fn visible_fp(list: &[u64]) -> u64 {
    pair_fp(&sorted_copy(list))
}

/// True when the live ped already shows the captured original look, so a
/// restore must not rebuild the handle or push a destructive compose. If the
/// visible readback is unavailable, fall back to the exact baseline handle
/// pairs (the pre-v14 condition).
pub fn restore_already_original(
    current_visible: Option<&[u64]>,
    baseline_visible: &[u64],
    current_pairs: &[u64],
    baseline_pairs: &[u64],
) -> bool {
    if let Some(cur) = current_visible.filter(|c| !c.is_empty())
        && !baseline_visible.is_empty()
    {
        return visible_exact(cur, baseline_visible);
    }
    !baseline_pairs.is_empty() && current_pairs == baseline_pairs
}

fn slot(char_hash: u32) -> Option<usize> {
    match char_hash {
        crate::player::CHAR_HASH_JASON => Some(0),
        crate::player::CHAR_HASH_LUCIA => Some(1),
        _ => None,
    }
}

fn parse_hex_u32(text: &str) -> Option<u32> {
    let trimmed = text.trim();
    let hex = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    u32::from_str_radix(hex, 16).ok()
}

fn parse_bool(text: &str) -> Option<bool> {
    match text.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

pub fn encode_pairs(pairs: &[u64]) -> String {
    pairs
        .iter()
        .map(|p| format!("0x{p:016X}"))
        .collect::<Vec<_>>()
        .join(",")
}

/// Lenient pair-list parser: accepts comma/whitespace separated hex values.
/// Any malformed entry invalidates the whole list (returns empty).
pub fn parse_pairs(text: &str) -> Vec<u64> {
    text.split(|c: char| c == ',' || c.is_whitespace())
        .filter(|part| !part.is_empty())
        .map(|part| {
            let hex = part
                .strip_prefix("0x")
                .or_else(|| part.strip_prefix("0X"))
                .unwrap_or(part);
            u64::from_str_radix(hex, 16).ok()
        })
        .collect::<Option<Vec<_>>>()
        .unwrap_or_default()
}

/// Pure per-character store; the live process guards one `Store` in `STORE`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Store {
    saved: [u32; 2],
    captured: [bool; 2],
    pairs: [Vec<u64>; 2],
    /// Full ped outfit collection pairs (clothing + managed kits).
    full: [Vec<u64>; 2],
    /// Visible MetaPed component set (category<<32 | item).
    visible: [Vec<u64>; 2],
    last_written: [u32; 2],
    /// Runtime only: the loaded baseline has been checked against a stable
    /// in-game look (never persisted).
    validated: [bool; 2],
    /// Runtime only: a menu clothing/outfit action touched this character.
    menu_changed: [bool; 2],
    dirty: bool,
}

/// Result of the gated baseline capture/refresh check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BaselineUpdate {
    /// First valid in-game baseline captured.
    Captured,
    /// A stale/loading-screen baseline was replaced by the loaded live look.
    Refreshed,
    /// Handle pairs stayed the same but the full/visible look was captured or
    /// refreshed (legacy upgrade, or game wardrobe edit before any menu change).
    FullRefreshed,
}

impl Store {
    pub const fn empty() -> Self {
        Self {
            saved: [0; 2],
            captured: [false; 2],
            pairs: [const { Vec::new() }; 2],
            full: [const { Vec::new() }; 2],
            visible: [const { Vec::new() }; 2],
            last_written: [0; 2],
            validated: [false; 2],
            menu_changed: [false; 2],
            dirty: false,
        }
    }

    /// Full original-look baseline for a story character, if captured.
    pub fn baseline(&self, char_hash: u32) -> Option<Baseline> {
        let i = slot(char_hash)?;
        self.captured[i].then(|| Baseline {
            id: self.saved[i],
            pairs: self.pairs[i].clone(),
        })
    }

    /// Legacy helper: nonzero saved override only (id 0 baselines use `baseline`).
    pub fn saved(&self, char_hash: u32) -> Option<u32> {
        let i = slot(char_hash)?;
        (self.captured[i] && self.saved[i] != 0).then_some(self.saved[i])
    }

    pub fn captured(&self, char_hash: u32) -> bool {
        slot(char_hash).is_some_and(|i| self.captured[i])
    }

    pub fn validated(&self, char_hash: u32) -> bool {
        slot(char_hash).is_some_and(|i| self.captured[i] && self.validated[i])
    }

    pub fn menu_changed(&self, char_hash: u32) -> bool {
        slot(char_hash).is_some_and(|i| self.menu_changed[i])
    }

    /// Mark that the menu changed this character's clothing/outfit this
    /// session, so a later live look must never overwrite the baseline.
    pub fn note_menu_change(&mut self, char_hash: u32) {
        if let Some(i) = slot(char_hash) {
            self.menu_changed[i] = true;
            self.validated[i] = true;
        }
    }

    /// Gated baseline capture/refresh from a stable in-game look.
    ///
    /// - Requires `ready` (in-game state and stable live look), non-empty
    ///   pairs, no active/pending custom hair, and no menu clothing change.
    /// - First eligible look captures the baseline (once per character).
    /// - A baseline loaded from INI (or captured before load) is unvalidated:
    ///   the first stable in-game look with the same PERSCHAR id validates it
    ///   (no rewrite if equal) or refreshes stale pairs to the loaded look.
    ///   Once validated the handle pairs are never overwritten in this session,
    ///   but the full/visible look is captured/refreshed while no menu change
    ///   happened yet (legacy upgrade or a game wardrobe edit before use).
    pub fn update_look(
        &mut self,
        char_hash: u32,
        live_id: u32,
        pairs: &[u64],
        full: &[u64],
        visible: &[u64],
        ready: bool,
        hair_active: bool,
        menu_changed: bool,
    ) -> Option<BaselineUpdate> {
        let i = slot(char_hash)?;
        if !ready || pairs.is_empty() || hair_active || menu_changed {
            return None;
        }
        if live_id != 0 && self.last_written[i] == live_id {
            return None;
        }
        if !self.captured[i] {
            self.saved[i] = live_id;
            self.captured[i] = true;
            self.validated[i] = true;
            self.pairs[i] = pairs.to_vec();
            self.full[i] = full.to_vec();
            self.visible[i] = visible.to_vec();
            self.dirty = true;
            return Some(BaselineUpdate::Captured);
        }
        if self.validated[i] || self.saved[i] != live_id {
            // Handle pairs stay frozen once validated; the full/visible look
            // may still be upgraded or follow a game wardrobe edit while the
            // menu has not changed anything this session.
            if self.validated[i] && self.saved[i] == live_id && !menu_changed {
                let full_diff = !full.is_empty() && sorted_copy(&self.full[i]) != sorted_copy(full);
                let visible_diff =
                    !visible.is_empty() && sorted_copy(&self.visible[i]) != sorted_copy(visible);
                if full_diff || visible_diff {
                    if full_diff {
                        self.full[i] = full.to_vec();
                    }
                    if visible_diff {
                        self.visible[i] = visible.to_vec();
                    }
                    self.dirty = true;
                    return Some(BaselineUpdate::FullRefreshed);
                }
            }
            return None;
        }
        // First stable loaded look for an unvalidated (persisted/stale)
        // baseline: same override id and same pairs means it is valid.
        if self.pairs[i] == pairs {
            let full_diff = !full.is_empty() && sorted_copy(&self.full[i]) != sorted_copy(full);
            let visible_diff =
                !visible.is_empty() && sorted_copy(&self.visible[i]) != sorted_copy(visible);
            if full_diff {
                self.full[i] = full.to_vec();
            }
            if visible_diff {
                self.visible[i] = visible.to_vec();
            }
            self.validated[i] = true;
            if full_diff || visible_diff {
                self.dirty = true;
                return Some(BaselineUpdate::FullRefreshed);
            }
            return None;
        }
        self.pairs[i] = pairs.to_vec();
        self.full[i] = full.to_vec();
        self.visible[i] = visible.to_vec();
        self.validated[i] = true;
        self.dirty = true;
        Some(BaselineUpdate::Refreshed)
    }

    pub fn look_pairs(&self, char_hash: u32) -> Option<&[u64]> {
        let i = slot(char_hash)?;
        self.captured[i].then_some(self.pairs[i].as_slice())
    }

    pub fn full_look(&self, char_hash: u32) -> Option<&[u64]> {
        let i = slot(char_hash)?;
        self.captured[i].then_some(self.full[i].as_slice())
    }

    pub fn visible_look(&self, char_hash: u32) -> Option<&[u64]> {
        let i = slot(char_hash)?;
        self.captured[i].then_some(self.visible[i].as_slice())
    }

    /// True when the stored baseline still needs a live full/visible sample
    /// (first capture, unvalidated load, or a failed previous collection read).
    pub fn needs_live_sample(&self, char_hash: u32, _live_id: u32) -> bool {
        let Some(i) = slot(char_hash) else {
            return false;
        };
        !self.captured[i]
            || !self.validated[i]
            || self.full[i].is_empty()
            || self.visible[i].is_empty()
    }

    /// Capture the original look (PERSCHAR id may be 0, plus full kit pairs).
    /// Once captured it is never overwritten. Empty pairs with id 0 and our
    /// own previous whole-outfit write are rejected.
    pub fn capture_look(&mut self, char_hash: u32, id: u32, pairs: &[u64]) -> Option<u32> {
        let i = slot(char_hash)?;
        if self.captured[i] {
            return None;
        }
        if id == 0 && pairs.is_empty() {
            return None;
        }
        if id != 0 && self.last_written[i] == id {
            return None;
        }
        self.saved[i] = id;
        self.captured[i] = true;
        self.pairs[i] = pairs.to_vec();
        self.validated[i] = true;
        self.dirty = true;
        Some(id)
    }

    /// Legacy capture path for a non-zero mission/story override before our
    /// first change. Biased to `capture_look` when full pairs are available.
    pub fn capture(&mut self, char_hash: u32, current_id: u32) -> Option<u32> {
        let i = slot(char_hash)?;
        if current_id == 0 || self.captured[i] || self.last_written[i] == current_id {
            return None;
        }
        self.saved[i] = current_id;
        self.captured[i] = true;
        self.pairs[i].clear();
        self.dirty = true;
        Some(current_id)
    }

    /// Record the id our own whole-outfit write left in the PERSCHAR slot.
    pub fn note_written(&mut self, char_hash: u32, id: u32) {
        if let Some(i) = slot(char_hash) {
            self.last_written[i] = id;
        }
    }

    /// `Ok(id)` when the current character has a baseline to restore; `id` may
    /// be 0 for the common no-mission-override case. Otherwise the reason shown
    /// while the row is Not Available.
    pub fn availability(&self, char_hash: u32, caps: bool) -> Result<u32, &'static str> {
        if !caps {
            return Err(UNAVAILABLE_NATIVES);
        }
        let i = slot(char_hash).ok_or(UNAVAILABLE_CHARACTER)?;
        if !self.captured[i] {
            return Err(UNAVAILABLE_NONE);
        }
        Ok(self.saved[i])
    }

    pub fn availability_with_perschar(
        &self,
        char_hash: u32,
        caps: bool,
        perschar: bool,
    ) -> Result<u32, &'static str> {
        if !caps {
            return Err(UNAVAILABLE_NATIVES);
        }
        let i = slot(char_hash).ok_or(UNAVAILABLE_CHARACTER)?;
        if !perschar {
            return Err(UNAVAILABLE_PERSCHAR);
        }
        if !self.captured[i] {
            return Err(UNAVAILABLE_NONE);
        }
        Ok(self.saved[i])
    }

    pub fn load_entries(&mut self, entries: &[(String, String)]) {
        self.saved = [0; 2];
        self.captured = [false; 2];
        self.pairs = [Vec::new(), Vec::new()];
        self.full = [Vec::new(), Vec::new()];
        self.visible = [Vec::new(), Vec::new()];
        self.last_written = [0; 2];
        self.validated = [false; 2];
        self.menu_changed = [false; 2];
        self.dirty = false;
        let mut ids = [0u32; 2];
        let mut flags: [Option<bool>; 2] = [None, None];
        let mut looks: [Vec<u64>; 2] = [Vec::new(), Vec::new()];
        let mut full: [Vec<u64>; 2] = [Vec::new(), Vec::new()];
        let mut visible: [Vec<u64>; 2] = [Vec::new(), Vec::new()];
        for (key, value) in entries {
            let key = key.trim();
            if let Some(idx) = KEYS.iter().position(|k| key.eq_ignore_ascii_case(k)) {
                if let Some(id) = parse_hex_u32(value) {
                    ids[idx] = id;
                }
            } else if let Some(idx) = CAPTURED_KEYS.iter().position(|k| key.eq_ignore_ascii_case(k)) {
                if let Some(flag) = parse_bool(value) {
                    flags[idx] = Some(flag);
                }
            } else if let Some(idx) = LOOK_KEYS.iter().position(|k| key.eq_ignore_ascii_case(k)) {
                looks[idx] = parse_pairs(value);
            } else if let Some(idx) = FULL_KEYS.iter().position(|k| key.eq_ignore_ascii_case(k)) {
                full[idx] = parse_pairs(value);
            } else if let Some(idx) = VISIBLE_KEYS.iter().position(|k| key.eq_ignore_ascii_case(k)) {
                visible[idx] = parse_pairs(value);
            }
        }
        for i in 0..2 {
            let has_id = ids[i] != 0;
            let has_pairs = !looks[i].is_empty();
            let present = has_id || has_pairs;
            // Legacy `Jason = 0x1234` without flags still loads; a captured
            // flag with id 0 is only valid when a pair list is present.
            let captured = flags[i].unwrap_or(has_id) && present;
            self.saved[i] = ids[i];
            self.captured[i] = captured;
            self.pairs[i] = if captured { std::mem::take(&mut looks[i]) } else { Vec::new() };
            self.full[i] = if captured { std::mem::take(&mut full[i]) } else { Vec::new() };
            self.visible[i] = if captured { std::mem::take(&mut visible[i]) } else { Vec::new() };
        }
    }

    /// Writes `[StoryOutfit]` keys into an INI snapshot when something was
    /// captured since the last save. Returns whether text was changed.
    pub fn save_into(&mut self, text: &mut String) -> bool {
        if !self.dirty {
            return false;
        }
        for idx in 0..2 {
            if self.captured[idx] {
                crate::ini::patch(
                    text,
                    SECTION,
                    KEYS[idx],
                    &format!("0x{:08X}", self.saved[idx]),
                );
                crate::ini::patch(text, SECTION, CAPTURED_KEYS[idx], "1");
                crate::ini::patch(
                    text,
                    SECTION,
                    LOOK_KEYS[idx],
                    &encode_pairs(&self.pairs[idx]),
                );
                crate::ini::patch(
                    text,
                    SECTION,
                    FULL_KEYS[idx],
                    &encode_pairs(&self.full[idx]),
                );
                crate::ini::patch(
                    text,
                    SECTION,
                    VISIBLE_KEYS[idx],
                    &encode_pairs(&self.visible[idx]),
                );
            }
        }
        self.dirty = false;
        true
    }

    pub fn dirty(&self) -> bool {
        self.dirty
    }

    /// Content hash of the persisted values; lets the save timer notice a new
    /// capture even when no row dirtied the tab's settings array.
    pub fn stamp(&self) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        let mut mix = |v: u64| {
            h ^= v;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        };
        for idx in 0..2 {
            mix(u64::from(self.captured[idx]));
            mix(self.saved[idx] as u64);
            mix(self.pairs[idx].len() as u64);
            for &pair in &self.pairs[idx] {
                mix(pair);
            }
            mix(self.full[idx].len() as u64);
            for &pair in &self.full[idx] {
                mix(pair);
            }
            mix(self.visible[idx].len() as u64);
            for &pair in &self.visible[idx] {
                mix(pair);
            }
        }
        h
    }

    pub fn clear_dirty(&mut self) {
        self.dirty = false;
    }
}

impl Default for Store {
    fn default() -> Self {
        Self::empty()
    }
}

static STORE: Mutex<Store> = Mutex::new(Store::empty());
static DIRTY: AtomicBool = AtomicBool::new(false);
static LAST_UI_REASON: Mutex<&'static str> = Mutex::new("");

fn store() -> std::sync::MutexGuard<'static, Store> {
    STORE.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn baseline(char_hash: u32) -> Option<Baseline> {
    store().baseline(char_hash)
}

pub fn saved(char_hash: u32) -> Option<u32> {
    store().saved(char_hash)
}

pub fn is_captured(char_hash: u32) -> bool {
    store().captured(char_hash)
}

pub fn capture_look(char_hash: u32, id: u32, pairs: &[u64]) -> Option<u32> {
    let mut st = store();
    let captured = st.capture_look(char_hash, id, pairs);
    if captured.is_some() {
        DIRTY.store(true, Ordering::Release);
    }
    captured
}

/// Gated capture/refresh wrapper for the live capture path.
pub fn update_look(
    char_hash: u32,
    id: u32,
    pairs: &[u64],
    full: &[u64],
    visible: &[u64],
    ready: bool,
    hair_active: bool,
    menu_changed: bool,
) -> Option<BaselineUpdate> {
    let mut st = store();
    let update = st.update_look(
        char_hash,
        id,
        pairs,
        full,
        visible,
        ready,
        hair_active,
        menu_changed,
    );
    if update.is_some() {
        DIRTY.store(true, Ordering::Release);
    }
    update
}

pub fn full_look(char_hash: u32) -> Option<Vec<u64>> {
    store().full_look(char_hash).map(|s| s.to_vec())
}

pub fn visible_look(char_hash: u32) -> Option<Vec<u64>> {
    store().visible_look(char_hash).map(|s| s.to_vec())
}

pub fn needs_live_sample(char_hash: u32, live_id: u32) -> bool {
    store().needs_live_sample(char_hash, live_id)
}

pub fn validated(char_hash: u32) -> bool {
    store().validated(char_hash)
}

pub fn menu_changed(char_hash: u32) -> bool {
    store().menu_changed(char_hash)
}

pub fn note_menu_change(char_hash: u32) {
    store().note_menu_change(char_hash);
}

pub fn capture_before_change(char_hash: u32, current_id: u32) -> Option<u32> {
    let mut st = store();
    let captured = st.capture(char_hash, current_id);
    if captured.is_some() {
        DIRTY.store(true, Ordering::Release);
    }
    captured
}

pub fn note_written(char_hash: u32, id: u32) {
    store().note_written(char_hash, id);
}

pub fn availability(char_hash: u32, caps: bool) -> Result<u32, &'static str> {
    store().availability(char_hash, caps)
}

pub fn availability_with_perschar(
    char_hash: u32,
    caps: bool,
    perschar: bool,
) -> Result<u32, &'static str> {
    store().availability_with_perschar(char_hash, caps, perschar)
}

/// Refreshes the row availability and logs one line whenever the reason
/// changes while the menu is live. Returns whether Restore can run.
pub fn ui_ready(char_hash: u32, caps: bool, perschar: bool, live: bool) -> bool {
    let reason = match store().availability_with_perschar(char_hash, caps, perschar) {
        Ok(_) => "",
        Err(reason) => reason,
    };
    let mut last = LAST_UI_REASON.lock().unwrap_or_else(|e| e.into_inner());
    if *last != reason {
        *last = reason;
        if live
            && !reason.is_empty()
            && (char_hash != 0 || reason == UNAVAILABLE_NATIVES)
        {
            crate::log_tagged(
                "player",
                &format!("Look Restore Story Outfit unavailable reason={reason}"),
            );
        }
    }
    reason.is_empty()
}

pub fn dirty() -> bool {
    DIRTY.load(Ordering::Acquire)
}

pub fn stamp() -> u64 {
    store().stamp()
}

pub fn clear_dirty() {
    DIRTY.store(false, Ordering::Release);
    store().clear_dirty();
}

pub fn save(text: &mut String) {
    let mut st = store();
    if st.save_into(text) {
        DIRTY.store(false, Ordering::Release);
    }
}

pub fn load(path: &Path) {
    let entries = match crate::ini::section_values(path, SECTION) {
        Ok(entries) => entries,
        Err(e) => {
            crate::log(format!("ModMenu.ini [{SECTION}]: {e}"));
            Vec::new()
        }
    };
    store().load_entries(&entries);
    DIRTY.store(false, Ordering::Release);
    *LAST_UI_REASON.lock().unwrap_or_else(|e| e.into_inner()) = "";
}

#[cfg(test)]
mod tests {
    use super::*;

    const J: u32 = crate::player::CHAR_HASH_JASON;
    const L: u32 = crate::player::CHAR_HASH_LUCIA;
    const HAIR: u64 = 0x44E21C90_6324C736;
    const TOP: u64 = 0x12340000_00EAF759;
    const BOTTOM: u64 = 0x56780000_0129C96C;

    #[test]
    fn capture_is_once_per_character_and_ignores_zero_and_own_writes() {
        let mut st = Store::empty();
        assert_eq!(st.capture(L, 0), None);
        st.note_written(L, 0x1111_2222);
        assert_eq!(st.capture(L, 0x1111_2222), None);
        assert_eq!(st.saved(L), None);
        // A game-held mission override that we did not write is captured once.
        assert_eq!(st.capture(L, 0xCAFE_BABE), Some(0xCAFE_BABE));
        assert_eq!(st.saved(L), Some(0xCAFE_BABE));
        assert!(st.dirty());
        assert_eq!(st.capture(L, 0xDEAD_BEEF), None);
        assert_eq!(st.saved(L), Some(0xCAFE_BABE));
        // Jason has his own slot and unknown characters are ignored.
        assert_eq!(st.capture(J, 0x0BAD_F00D), Some(0x0BAD_F00D));
        assert_eq!(st.saved(J), Some(0x0BAD_F00D));
        assert_eq!(st.saved(0x1234_5678), None);
        assert_eq!(st.capture(0x1234_5678, 0xAAAA_BBBB), None);
    }

    #[test]
    fn capture_original_zero_id_with_pairs_and_no_overwrite() {
        let mut st = Store::empty();
        // id 0 + full pairs is a valid baseline (normal gameplay case).
        assert_eq!(st.capture_look(J, 0, &[HAIR, TOP, BOTTOM]), Some(0));
        assert!(st.captured(J));
        assert_eq!(st.saved(J), None, "legacy nonzero helper stays none for 0");
        assert_eq!(
            st.baseline(J),
            Some(Baseline {
                id: 0,
                pairs: vec![HAIR, TOP, BOTTOM]
            })
        );
        assert_eq!(st.availability(J, true), Ok(0));
        // Later changes/own writes never overwrite the captured original.
        st.note_written(J, 0x2222_3333);
        assert_eq!(st.capture_look(J, 0, &[0x9999]), None);
        assert_eq!(st.capture(J, 0x4444_5555), None);
        assert_eq!(
            st.baseline(J),
            Some(Baseline {
                id: 0,
                pairs: vec![HAIR, TOP, BOTTOM]
            })
        );
        // Nonzero original id + pairs and per-character independence.
        assert_eq!(st.capture_look(L, 0xCAFE_BABE, &[HAIR, 0x55]), Some(0xCAFE_BABE));
        assert_eq!(
            st.baseline(L),
            Some(Baseline {
                id: 0xCAFE_BABE,
                pairs: vec![HAIR, 0x55]
            })
        );
        assert_eq!(st.baseline(J).unwrap().id, 0);
        // Invalid empty 0-id baseline is rejected; our own written id is skipped.
        let mut empty = Store::empty();
        assert_eq!(empty.capture_look(J, 0, &[]), None);
        empty.note_written(J, 0x7777_8888);
        assert_eq!(empty.capture_look(J, 0x7777_8888, &[TOP]), None);
        assert!(!empty.captured(J));
    }

    #[test]
    fn availability_reports_caps_character_perschar_and_missing_story_outfit() {
        let mut st = Store::empty();
        assert_eq!(st.availability(L, false), Err(UNAVAILABLE_NATIVES));
        assert_eq!(st.availability(0, true), Err(UNAVAILABLE_CHARACTER));
        assert_eq!(st.availability(L, true), Err(UNAVAILABLE_NONE));
        assert_eq!(
            st.availability_with_perschar(L, true, false),
            Err(UNAVAILABLE_PERSCHAR)
        );
        st.capture(L, 0x1234_ABCD);
        assert_eq!(st.availability(L, true), Ok(0x1234_ABCD));
        assert_eq!(st.availability_with_perschar(L, true, true), Ok(0x1234_ABCD));
        assert_eq!(st.availability(J, true), Err(UNAVAILABLE_NONE));
        assert_eq!(st.availability(L, false), Err(UNAVAILABLE_NATIVES));
        // id 0 baseline is available once captured.
        let mut zero = Store::empty();
        zero.capture_look(J, 0, &[HAIR, TOP]);
        assert_eq!(zero.availability(J, true), Ok(0));
        assert_eq!(zero.availability_with_perschar(J, true, true), Ok(0));
        assert_eq!(zero.availability_with_perschar(J, true, false), Err(UNAVAILABLE_PERSCHAR));
        // A legacy nonzero id alone is restorable through the override path.
        let mut legacy = Store::empty();
        legacy.load_entries(&[("Jason".to_string(), "0x1234ABCD".to_string())]);
        assert_eq!(legacy.availability(J, true), Ok(0x1234_ABCD));
        assert_eq!(legacy.baseline(J).unwrap().pairs, Vec::<u64>::new());
    }

    #[test]
    fn restore_plan_picks_override_or_pairs() {
        assert_eq!(
            restore_plan(&Baseline { id: 0x1234_ABCD, pairs: vec![HAIR] }),
            Some(RestorePlan::Override(0x1234_ABCD))
        );
        assert_eq!(
            restore_plan(&Baseline { id: 0, pairs: vec![HAIR, TOP] }),
            Some(RestorePlan::Pairs(vec![HAIR, TOP]))
        );
        assert_eq!(restore_plan(&Baseline { id: 0, pairs: Vec::new() }), None);
    }

    #[test]
    fn pair_encoding_roundtrips_full_64_bit_values() {
        let pairs = vec![HAIR, TOP, BOTTOM, 0xFFFF_FFFF_FFFF_FFFF];
        let text = encode_pairs(&pairs);
        assert!(text.starts_with("0x44E21C906324C736,"), "{text}");
        assert_eq!(parse_pairs(&text), pairs);
        assert_eq!(parse_pairs(" 0x1 , 0x0000000000000002 "), vec![1, 2]);
        assert_eq!(parse_pairs("0x1,not-hex"), Vec::<u64>::new());
        assert_eq!(parse_pairs(""), Vec::<u64>::new());
    }

    #[test]
    fn persistence_roundtrip_writes_hashes_flags_and_pairs_and_parses_ini() {
        let mut st = Store::empty();
        let mut ini = String::from("[Player]\nSize = 100\n");
        assert!(!st.save_into(&mut ini));
        st.capture_look(L, 0, &[HAIR, TOP, BOTTOM]);
        st.capture_look(J, 0xA1B2_C3D4, &[HAIR]);
        assert!(st.save_into(&mut ini));
        assert!(ini.contains("[StoryOutfit]"));
        assert!(ini.contains("Jason = 0xA1B2C3D4"), "{ini}");
        assert!(ini.contains("Lucia = 0x00000000"), "{ini}");
        assert!(ini.contains("JasonCaptured = 1"), "{ini}");
        assert!(ini.contains("LuciaCaptured = 1"), "{ini}");
        assert!(ini.contains("JasonLook = 0x44E21C906324C736"), "{ini}");
        assert!(ini.contains("LuciaLook = 0x44E21C906324C736,0x1234000000EAF759,0x567800000129C96C"), "{ini}");
        assert!(!st.dirty());
        let mut loaded = Store::empty();
        let entries = vec![
            ("jason".to_string(), "0xA1B2C3D4".to_string()),
            ("LUCIA".to_string(), "05F0E514".to_string()),
            ("Other".to_string(), "0xDEADBEEF".to_string()),
        ];
        loaded.load_entries(&entries);
        assert_eq!(loaded.saved(J), Some(0xA1B2_C3D4));
        assert_eq!(loaded.saved(L), Some(0x05F0_E514));
        assert!(!loaded.dirty());
        // Roundtrip the new format including captured id 0 + pairs.
        let entries: Vec<(String, String)> = vec![
            ("Jason".into(), "0x00000000".into()),
            ("JasonCaptured".into(), "1".into()),
            ("JasonLook".into(), "0x44E21C906324C736,0x1234000000EAF759".into()),
            ("Lucia".into(), "0xCAFEBABE".into()),
            ("LuciaCaptured".into(), "1".into()),
            ("LuciaLook".into(), "0x1,0x2".into()),
        ];
        loaded.load_entries(&entries);
        assert_eq!(
            loaded.baseline(J),
            Some(Baseline { id: 0, pairs: vec![HAIR, TOP] })
        );
        assert_eq!(
            loaded.baseline(L),
            Some(Baseline { id: 0xCAFE_BABE, pairs: vec![1, 2] })
        );
        // Legacy zero/malformed entries mean no saved outfit for that character.
        loaded.load_entries(&[
            ("Jason".to_string(), "0".to_string()),
            ("Lucia".to_string(), "not-hex".to_string()),
        ]);
        assert_eq!(loaded.saved(J), None);
        assert_eq!(loaded.saved(L), None);
        assert!(!loaded.captured(J) && !loaded.captured(L));
        // Captured flag without id/pairs is rejected; malformed pair list is empty.
        loaded.load_entries(&[
            ("Jason".into(), "0".into()),
            ("JasonCaptured".into(), "1".into()),
        ]);
        assert!(!loaded.captured(J));
        loaded.load_entries(&[
            ("Jason".into(), "0".into()),
            ("JasonCaptured".into(), "1".into()),
            ("JasonLook".into(), "not-hex".into()),
        ]);
        assert!(!loaded.captured(J));
        // Old nonzero legacy id + captured flag still loads id path.
        loaded.load_entries(&[
            ("Lucia".into(), "0xCAFEBABE".into()),
            ("LuciaCaptured".into(), "1".into()),
        ]);
        assert_eq!(loaded.baseline(L), Some(Baseline { id: 0xCAFE_BABE, pairs: Vec::new() }));
    }

    #[test]
    fn stamp_changes_for_captures_and_pairs() {
        let mut st = Store::empty();
        let a = st.stamp();
        st.capture_look(J, 0, &[HAIR, TOP]);
        let b = st.stamp();
        assert_ne!(a, b);
        st.capture_look(L, 0x1234, &[BOTTOM]);
        assert_ne!(b, st.stamp());
    }

    #[test]
    fn pair_diff_reports_supersets_extras_missing_wear_and_order() {
        let baseline = vec![HAIR, TOP, BOTTOM];
        let exact = pair_diff(&baseline, &baseline);
        assert_eq!(exact.expected, 3);
        assert_eq!(exact.actual, 3);
        assert!(exact.missing.is_empty() && exact.extras.is_empty() && exact.exact);

        // The old all_ok bug: every baseline pair is present plus 13 extras.
        let extras: Vec<u64> = (0..13).map(|i| 0x7000_0000u64 + i).collect();
        let mut superset = baseline.clone();
        superset.extend(extras.iter().copied());
        let diff = pair_diff(&superset, &baseline);
        assert_eq!(diff.expected, 3);
        assert_eq!(diff.actual, 16);
        assert!(diff.missing.is_empty(), "all baseline pairs are present");
        assert_eq!(diff.extras, extras);
        assert!(!diff.exact, "a superset is not an exact restore");

        let missing = vec![HAIR, TOP, 0x7000_0000u64];
        let diff = pair_diff(&missing, &baseline);
        assert_eq!(diff.missing, vec![BOTTOM]);
        assert_eq!(diff.extras, vec![0x7000_0000u64]);
        assert!(!diff.exact);

        // Same kit id with a different wear state is missing + extra.
        let changed = vec![HAIR, TOP, BOTTOM ^ (0x1111_0000u64 << 32)];
        let diff = pair_diff(&changed, &baseline);
        assert_eq!(diff.missing, vec![BOTTOM]);
        assert_eq!(diff.extras, vec![BOTTOM ^ (0x1111_0000u64 << 32)]);
        assert!(!diff.exact);

        // Same multiset in a different order is not exact.
        let reordered = vec![TOP, HAIR, BOTTOM];
        let diff = pair_diff(&reordered, &baseline);
        assert!(diff.missing.is_empty() && diff.extras.is_empty());
        assert!(!diff.exact);
    }

    #[test]
    fn restore_keep_prefix_preserves_matching_leading_baseline_pairs() {
        let baseline = vec![HAIR, TOP, BOTTOM];
        assert_eq!(restore_keep_prefix(&baseline, &baseline), 3);
        assert_eq!(restore_keep_prefix(&[HAIR, TOP, BOTTOM, 0x99], &baseline), 3);
        assert_eq!(restore_keep_prefix(&[0x99, HAIR, 0x98, TOP, BOTTOM], &baseline), 3);
        assert_eq!(restore_keep_prefix(&[HAIR, TOP, 0x99], &baseline), 2);
        // A changed wear state breaks the prefix at that pair.
        let changed_top = TOP ^ (0x1111_0000u64 << 32);
        assert_eq!(restore_keep_prefix(&[HAIR, changed_top, BOTTOM], &baseline), 1);
        // Longest leading prefix matched as an ordered subsequence: HAIR is
        // present later, so it stays while TOP/BOTTOM are rebuilt behind it.
        assert_eq!(restore_keep_prefix(&[TOP, HAIR, BOTTOM], &baseline), 1);
        assert_eq!(restore_keep_prefix(&[TOP, BOTTOM], &baseline), 0);
        assert_eq!(restore_keep_prefix(&baseline, &[]), 0);
    }

    #[test]
    fn restore_pairs_exact_requires_exact_list_not_superset_or_reorder() {
        let baseline = vec![HAIR, TOP, BOTTOM];
        assert!(restore_pairs_exact(Some(&baseline), &baseline));
        assert!(!restore_pairs_exact(None, &baseline));
        assert!(!restore_pairs_exact(Some(&baseline), &[]));
        assert!(!restore_pairs_exact(Some(&[]), &baseline));
        let with_extra = vec![HAIR, TOP, BOTTOM, 0x99];
        assert!(!restore_pairs_exact(Some(&with_extra), &baseline));
        let missing = vec![HAIR, TOP];
        assert!(!restore_pairs_exact(Some(&missing), &baseline));
        let reordered = vec![HAIR, BOTTOM, TOP];
        assert!(!restore_pairs_exact(Some(&reordered), &baseline));
        let changed_wear = vec![HAIR, TOP ^ (0x1111_0000u64 << 32), BOTTOM];
        assert!(!restore_pairs_exact(Some(&changed_wear), &baseline));
    }

    #[test]
    fn exact_restore_ok_requires_exact_pairs_clear_refs_live_push_and_perschar_zero() {
        let baseline = vec![HAIR, TOP, BOTTOM];
        assert!(exact_restore_ok(Some(&baseline), &baseline, 0, true, 0));
        // The v12 bug: superset passed the old all_ok; now it must fail.
        let superset = vec![HAIR, TOP, BOTTOM, 0x99];
        assert!(!exact_restore_ok(Some(&superset), &baseline, 0, true, 0));
        // Missing, reordered, changed wear, unreadable list, stale refs, a
        // rejected push, or a persistent nonzero PERSCHAR override all fail.
        assert!(!exact_restore_ok(Some(&baseline[..2]), &baseline, 0, true, 0));
        let reordered = vec![HAIR, BOTTOM, TOP];
        assert!(!exact_restore_ok(Some(&reordered), &baseline, 0, true, 0));
        let changed_wear = vec![HAIR, TOP ^ (0x1111_0000u64 << 32), BOTTOM];
        assert!(!exact_restore_ok(Some(&changed_wear), &baseline, 0, true, 0));
        assert!(!exact_restore_ok(None, &baseline, 0, true, 0));
        assert!(!exact_restore_ok(Some(&baseline), &baseline, 1, true, 0));
        assert!(!exact_restore_ok(Some(&baseline), &baseline, 0, false, 0));
        assert!(!exact_restore_ok(Some(&baseline), &baseline, 0, true, 0xA3EE_DA33));
        assert!(!exact_restore_ok(Some(&[]), &[], 0, true, 0));
    }

    #[test]
    fn gated_capture_requires_ready_and_refreshes_stale_loaded_baseline() {
        let stale = vec![HAIR, TOP, BOTTOM];
        let live = vec![HAIR, BOTTOM, 0x77];
        let mut st = Store::empty();
        // Not gameplay-ready, active/pending hair, or menu-changed: no capture.
        assert_eq!(st.update_look(J, 0, &stale, &[], &[], false, false, false), None);
        assert_eq!(st.update_look(J, 0, &stale, &[], &[], true, true, false), None);
        assert_eq!(st.update_look(J, 0, &stale, &[], &[], true, false, true), None);
        assert_eq!(st.update_look(J, 0, &[], &[], &[], true, false, false), None);
        assert!(!st.captured(J));
        // First stable in-game look captures and validates the baseline.
        assert_eq!(
            st.update_look(J, 0, &stale, &[], &[], true, false, false),
            Some(BaselineUpdate::Captured)
        );
        assert!(st.captured(J) && st.validated(J));
        assert_eq!(st.look_pairs(J), Some(stale.as_slice()));
        // Validated in this session: a later live change is never overwritten.
        assert_eq!(st.update_look(J, 0, &live, &[], &[], true, false, false), None);
        assert_eq!(st.look_pairs(J), Some(stale.as_slice()));

        // Persisted stale baseline (loaded from INI): unvalidated at load.
        let mut loaded = Store::empty();
        loaded.load_entries(&[
            ("Jason".into(), "0x00000000".into()),
            ("JasonCaptured".into(), "1".into()),
            ("JasonLook".into(), encode_pairs(&stale)),
        ]);
        assert!(loaded.captured(J) && !loaded.validated(J));
        // Same PERSCHAR id + stable loaded look differing from stale pairs
        // refreshes exactly once and marks persistence dirty.
        assert_eq!(
            loaded.update_look(J, 0, &live, &[], &[], true, false, false),
            Some(BaselineUpdate::Refreshed)
        );
        assert!(loaded.validated(J) && loaded.dirty());
        assert_eq!(loaded.look_pairs(J), Some(live.as_slice()));
        assert_eq!(loaded.update_look(J, 0, &stale, &[], &[], true, false, false), None);
        assert_eq!(loaded.look_pairs(J), Some(live.as_slice()));
        // Menu change blocks refresh and keeps the stored baseline untouched.
        let mut blocked = Store::empty();
        blocked.load_entries(&[
            ("Jason".into(), "0x00000000".into()),
            ("JasonCaptured".into(), "1".into()),
            ("JasonLook".into(), encode_pairs(&stale)),
        ]);
        blocked.note_menu_change(J);
        assert_eq!(
            blocked.update_look(J, 0, &live, &[], &[], true, false, blocked.menu_changed(J)),
            None
        );
        assert_eq!(blocked.look_pairs(J), Some(stale.as_slice()));
        // A differing PERSCHAR id is not overwritten by the live look.
        let mut id_mismatch = Store::empty();
        id_mismatch.load_entries(&[
            ("Jason".into(), "0x00000000".into()),
            ("JasonCaptured".into(), "1".into()),
            ("JasonLook".into(), encode_pairs(&stale)),
        ]);
        assert_eq!(
            id_mismatch.update_look(J, 0x1234, &live, &[], &[], true, false, false),
            None
        );
        assert_eq!(id_mismatch.look_pairs(J), Some(stale.as_slice()));
        assert!(!id_mismatch.validated(J));
        // Equal loaded look validates without marking dirty.
        let mut same = Store::empty();
        same.load_entries(&[
            ("Jason".into(), "0x00000000".into()),
            ("JasonCaptured".into(), "1".into()),
            ("JasonLook".into(), encode_pairs(&stale)),
        ]);
        assert_eq!(same.update_look(J, 0, &stale, &[], &[], true, false, false), None);
        assert!(same.validated(J) && !same.dirty());
    }

    #[test]
    fn merge_restore_pairs_keeps_handle_baseline_and_adds_full_clothing() {
        let pants = 0x44E2_1C90_7F78_BCDDu64;
        let shoes = 0x44E2_1C90_F218_0BBEu64;
        let hair_alt = 0x1111_2222_6324_C736u64;
        let full = vec![hair_alt, pants, shoes, 0, 0x44E2_1C90_7F78_BCDD];
        let merged = merge_restore_pairs(&[HAIR, TOP, BOTTOM], &full);
        // Existing item id takes the full look's state; new items append once.
        assert_eq!(
            merged,
            vec![hair_alt, TOP, BOTTOM, pants, shoes]
        );
        assert_eq!(merge_restore_pairs(&[HAIR], &[]), vec![HAIR]);
        assert_eq!(merge_restore_pairs(&[], &full), vec![hair_alt, pants, shoes]);
    }

    #[test]
    fn visible_exact_and_already_original_use_component_sets_not_order() {
        let a = (0x9173_11A8u64 << 32) | 0x683E_9B0Au64; // shorts
        let b = (0x1D4C_528Au64 << 32) | 0x7F78_BCDDu64; // pants
        let c = (0x864B_03AEu64 << 32) | 0x78A8_F1D5u64; // hair
        let expected = vec![a, b, c];
        let reordered = vec![c, a, b];
        assert!(visible_exact(&reordered, &expected));
        assert!(!visible_exact(&[a, c], &expected));
        assert!(!visible_exact(&[a, b, c, 0x44E2_1C90_F218_0BBE], &expected));
        assert!(!visible_exact(&expected, &[]));
        assert!(visible_restore_ok(&expected, &[]));
        assert!(visible_restore_ok(&reordered, &expected));
        assert!(!visible_restore_ok(&[a, c], &expected));
        let diff = visible_diff(&[a, c], &expected);
        assert_eq!(diff.missing, vec![b]);
        assert!(diff.extras.is_empty());
        assert_eq!(visible_fp(&expected), visible_fp(&reordered));

        // Already at baseline: visible set match wins even if the handle has
        // extra clothing pairs; otherwise fall back to exact handle pairs.
        assert!(restore_already_original(Some(&reordered), &expected, &[0x99], &[HAIR]));
        assert!(!restore_already_original(Some(&[a, c]), &expected, &[HAIR], &[HAIR]));
        assert!(restore_already_original(None, &expected, &[HAIR], &[HAIR]));
        assert!(!restore_already_original(None, &expected, &[HAIR, 0x99], &[HAIR]));
        assert!(!restore_already_original(Some(&[]), &[], &[], &[]));
    }

    #[test]
    fn full_and_visible_look_persist_roundtrip_and_refresh_for_legacy_baseline() {
        let full = vec![0x44E2_1C90_7F78_BCDDu64, 0x44E2_1C90_F218_0BBEu64];
        let visible = vec![(0x1D4C_528Au64 << 32) | 0x7F78_BCDDu64];
        let mut st = Store::empty();
        let mut ini = String::new();
        st.capture_look(J, 0, &[HAIR, TOP]);
        assert!(st.save_into(&mut ini));
        assert!(ini.contains("JasonFullLook"), "{ini}");
        assert!(ini.contains("JasonVisibleLook"), "{ini}");
        let mut loaded = Store::empty();
        loaded.load_entries(&[
            ("Jason".into(), "0x00000000".into()),
            ("JasonCaptured".into(), "1".into()),
            ("JasonLook".into(), encode_pairs(&[HAIR, TOP])),
            ("JasonFullLook".into(), encode_pairs(&full)),
            ("JasonVisibleLook".into(), encode_pairs(&visible)),
        ]);
        assert_eq!(loaded.full_look(J), Some(full.as_slice()));
        assert_eq!(loaded.visible_look(J), Some(visible.as_slice()));
        // Loaded baselines start unvalidated; one stable look with the same
        // pairs/full/visible validates without rewriting anything.
        assert!(loaded.needs_live_sample(J, 0));
        assert_eq!(
            loaded.update_look(J, 0, &[HAIR, TOP], &full, &visible, true, false, false),
            None
        );
        assert!(loaded.validated(J) && !loaded.dirty());
        assert!(!loaded.needs_live_sample(J, 0));

        // Legacy INI (pairs only): first stable look with equal pairs fills
        // the full/visible look and marks dirty without touching pairs.
        let mut legacy = Store::empty();
        legacy.load_entries(&[
            ("Jason".into(), "0x00000000".into()),
            ("JasonCaptured".into(), "1".into()),
            ("JasonLook".into(), encode_pairs(&[HAIR, TOP])),
        ]);
        assert!(legacy.needs_live_sample(J, 0));
        assert_eq!(
            legacy.update_look(J, 0, &[HAIR, TOP], &full, &visible, true, false, false),
            Some(BaselineUpdate::FullRefreshed)
        );
        assert!(legacy.validated(J) && legacy.dirty());
        assert_eq!(legacy.look_pairs(J), Some([HAIR, TOP].as_slice()));
        assert_eq!(legacy.full_look(J), Some(full.as_slice()));
        assert_eq!(legacy.visible_look(J), Some(visible.as_slice()));
        assert!(!legacy.needs_live_sample(J, 0));
        // Same sets in a different order do not churn the stored look.
        let mut reordered_full = full.clone();
        reordered_full.reverse();
        legacy.clear_dirty();
        assert_eq!(
            legacy.update_look(J, 0, &[HAIR, TOP], &reordered_full, &visible, true, false, false),
            None
        );
        assert!(!legacy.dirty());
        // A game wardrobe change before any menu change refreshes the
        // full/visible look while keeping validated handle pairs frozen.
        let new_full = vec![0x44E2_1C90_7F78_BCDDu64];
        let new_visible = vec![(0x1D4C_528Au64 << 32) | 0x7F78_BCDDu64, 0xABCD];
        assert_eq!(
            legacy.update_look(J, 0, &[HAIR, TOP, 0x99], &new_full, &new_visible, true, false, false),
            Some(BaselineUpdate::FullRefreshed)
        );
        assert_eq!(legacy.look_pairs(J), Some([HAIR, TOP].as_slice()));
        assert_eq!(legacy.full_look(J), Some(new_full.as_slice()));
        assert_eq!(legacy.visible_look(J), Some(new_visible.as_slice()));
        // Menu change blocks further full/visible refresh.
        legacy.note_menu_change(J);
        assert_eq!(
            legacy.update_look(J, 0, &[HAIR, TOP], &full, &visible, true, false, legacy.menu_changed(J)),
            None
        );
        assert_eq!(legacy.full_look(J), Some(new_full.as_slice()));
        assert_eq!(legacy.visible_look(J), Some(new_visible.as_slice()));
    }

    #[test]
    fn pair_fingerprint_matches_probe_order_and_wear_state() {
        // Empty list uses the FNV offset basis, same as outfit_state_probe.
        assert_eq!(pair_fp(&[]), 0xcbf2_9ce4_8422_2325);
        let pairs = vec![HAIR, TOP, BOTTOM];
        let mut expected = 0xcbf2_9ce4_8422_2325u64;
        for pair in &pairs {
            expected ^= *pair;
            expected = expected.wrapping_mul(0x0000_0100_0000_01b3);
        }
        assert_eq!(pair_fp(&pairs), expected);
        let mut reordered = pairs.clone();
        reordered.swap(0, 1);
        assert_ne!(pair_fp(&pairs), pair_fp(&reordered));
        let changed_wear = vec![HAIR, TOP ^ (1u64 << 32), BOTTOM];
        assert_ne!(pair_fp(&pairs), pair_fp(&changed_wear));
        // Adding an extra pair also changes the fingerprint.
        let mut with_extra = pairs.clone();
        with_extra.push(0x99);
        assert_ne!(pair_fp(&pairs), pair_fp(&with_extra));
    }
}
