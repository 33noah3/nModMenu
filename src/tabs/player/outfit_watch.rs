//! Watch the player's outfit state after a menu edit. Any change of the
//! watched signals (kit list, appearance entries, outfit handle, stored
//! current outfit, live figure) is logged as one before/after line with the
//! exact added/removed hats and kit diff. Ordinary whole-outfit applies arm an
//! observe-only watch so the game's own wardrobe edits (hat off, piece swaps)
//! are logged and adopted, never restored over. On a restore watch (after a
//! non-outfit menu edit), only a hat pickup (an added hat that also dropped,
//! changed or replaced worn garments) restores the user's worn set once on
//! the current outfit handle, keeping newly added hats and unknown/body
//! pairs; a cooldown prevents a loop with the game.
use super::*;

const RESTORE_COOLDOWN_MS: u64 = 3000;
const WATCH_IDLE_INTERVAL_MS: u64 = 500;
const WATCH_CONFIRM_INTERVAL_MS: u64 = 150;
const MAX_APP_ENTRIES: usize = 128;
const APP_ENTRY_SIZE: usize = 0x160;

/// Pure throttle for `outfit_watch::check`: immediate on rebase/first sample,
/// fast confirmation while a candidate change is pending, 500 ms steady-state.
pub(super) fn should_poll_watch(
    now_ms: u64,
    last_poll_ms: u64,
    rebase: bool,
    has_candidate: bool,
) -> bool {
    if rebase || last_poll_ms == 0 {
        return true;
    }
    let interval = if has_candidate {
        WATCH_CONFIRM_INTERVAL_MS
    } else {
        WATCH_IDLE_INTERVAL_MS
    };
    now_ms.saturating_sub(last_poll_ms) >= interval
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(super) struct Signals {
    state: usize,
    appearance: usize,
    object_key: u32,
    handle: u32,
    h_obj: usize,
    kits: u32,
    kit_fp: u64,
    live_fp: u64,
    current: u32,
    app_cnt: u32,
    app_fp: u64,
    app2_cnt: u32,
    app2_fp: u64,
}

struct Watch {
    ped: usize,
    ped_id: u32,
    character: u32,
    pairs: Vec<u64>,
    /// Baseline visible MetaPed components as `category<<32 | item`.
    visible: Vec<u64>,
    baseline: Signals,
    candidate: Option<Signals>,
    rebase: bool,
    observe_only: bool,
    last_poll_ms: u64,
    last_restore_ms: u64,
    restores: u32,
    scratch: Vec<u8>,
}

static WATCH: std::sync::Mutex<Option<Watch>> = std::sync::Mutex::new(None);

pub(super) fn clear() {
    *crate::core::perf::lock_timed(&WATCH) = None;
}

pub(super) unsafe fn remember(p: &OutfitPending) {
    remember_with(p, false);
}

/// Arm an observe-only watch after an ordinary whole-outfit apply: game
/// wardrobe changes (e.g. removing the outfit's hat or replacing a piece)
/// are logged with the changed hat/kit ids and adopted, never restored over.
pub(super) unsafe fn remember_observe(p: &OutfitPending) {
    remember_with(p, true);
}

unsafe fn remember_with(p: &OutfitPending, observe_only: bool) {
    let pairs = worn_pairs(p.h_obj).unwrap_or_default();
    let watch = Watch {
        ped: p.ped,
        ped_id: p.ped_id,
        character: p.char_hash,
        pairs,
        visible: read_visible_components(p.ped).unwrap_or_default(),
        baseline: Signals::default(),
        candidate: None,
        rebase: true,
        observe_only,
        last_poll_ms: 0,
        last_restore_ms: 0,
        restores: 0,
        scratch: Vec::new(),
    };
    *crate::core::perf::lock_timed(&WATCH) = Some(watch);
}

/// Re-sample the baseline after our own restore push finished.
pub(super) unsafe fn after_restore(base: usize) {
    let snap = *crate::core::perf::lock_timed(&OUTFIT_SNAP);
    let mut slot = crate::core::perf::lock_timed(&WATCH);
    let Some(w) = slot.as_mut() else { return };
    let Some((ped, ped_id)) = local_ped(base) else {
        *slot = None;
        return;
    };
    if (ped, ped_id) != (w.ped, w.ped_id) || w.character != snap.char_hash {
        *slot = None;
        return;
    }
    let cur = read_signals(base, w.ped, &snap, None, &mut w.scratch);
    w.baseline = cur;
    w.candidate = None;
    w.rebase = false;
    w.last_poll_ms = GetTickCount64();
    w.visible = read_visible_components(w.ped).unwrap_or_default();
    if cur.h_obj != 0 {
        if let Some(pairs) = worn_pairs(cur.h_obj) {
            w.pairs = pairs;
        }
    }
}

unsafe fn app_array(mgr: usize, count_off: usize, ptr_off: usize, buf: &mut Vec<u8>) -> (u32, u64) {
    let Some(cnt) = safe_read::<u32>(mgr.wrapping_add(count_off)) else { return (0, 0) };
    if cnt == 0 {
        return (0, 0);
    }
    let Some(ptr) = safe_read::<usize>(mgr.wrapping_add(ptr_off)).filter(|&p| plausible_ptr(p)) else {
        return (cnt, 0);
    };
    let n = (cnt as usize).min(MAX_APP_ENTRIES);
    let bytes = n.saturating_mul(APP_ENTRY_SIZE);
    if bytes == 0 {
        return (cnt, 0);
    }
    buf.resize(bytes, 0);
    if !safe_read_bytes(ptr, &mut buf[..bytes]) {
        return (cnt, 0);
    }
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    hash ^= cnt as u64;
    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    for &b in &buf[..bytes] {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    (cnt, hash)
}

unsafe fn read_signals(
    base: usize,
    ped: usize,
    snap: &OutfitSnapshot,
    pre: Option<PreSample>,
    scratch: &mut Vec<u8>,
) -> Signals {
    let mut s = Signals::default();
    s.current = snap.current_id;
    s.live_fp = live_component_fingerprint(base);
    if let Some(id) = safe_read::<u32>(ped.wrapping_add(OFF_ENTITY_ID)) {
        let state_addr = FN_PLAYER_STATE.load(std::sync::atomic::Ordering::Acquire);
        if state_addr != 0 {
            let state_fn: unsafe extern "C-unwind" fn(u32) -> usize = core::mem::transmute(state_addr);
            let st = state_fn(id);
            if plausible_ptr(st) {
                s.state = st;
            }
        }
        let app_addr = FN_APPEARANCE_MGR.load(std::sync::atomic::Ordering::Acquire);
        if app_addr != 0 {
            let app_fn: AppearanceMgrFn = core::mem::transmute(app_addr);
            let mgr = app_fn(id);
            if plausible_ptr(mgr) {
                (s.app_cnt, s.app_fp) = app_array(mgr, 0x334, 0x338, scratch);
                (s.app2_cnt, s.app2_fp) = app_array(mgr, 0x344, 0x348, scratch);
            }
        }
    }
    if s.state != 0 {
        if let Some(app) = safe_read::<usize>(s.state.wrapping_add(OFF_STATE_APPEARANCE))
            .filter(|&p| plausible_ptr(p))
        {
            s.appearance = app;
            s.object_key = safe_read::<u32>(app).unwrap_or(0);
        }
    }
    if let Some(sample) = pre {
        s.handle = sample.handle;
        s.h_obj = sample.h_obj;
        s.kits = sample.kits;
        s.kit_fp = sample.kit_fp;
    } else if let Some((handle, obj)) = outfit_state_handle(ped) {
        s.handle = handle;
        s.h_obj = obj;
        let probe = outfit_state_probe(obj);
        s.kits = probe.kits as u32;
        s.kit_fp = probe.kit_fp;
    }
    s
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
struct KitDiff {
    added_hat: Vec<u64>,
    hat_removed: Vec<u64>,
    missing: Vec<u64>,
    changed: Vec<(u64, u64)>,
    extra: Vec<u64>,
    kept_unknown: Vec<u64>,
}

fn diff_kits(old: &[u64], now: &[u64]) -> KitDiff {
    let mut d = KitDiff::default();
    for &pair in old {
        let id = pair as u32;
        if id == 0 {
            continue;
        }
        if kit_is_hat(id) {
            if !now.iter().any(|p| *p as u32 == id) {
                d.hat_removed.push(pair);
            }
            continue;
        }
        if now.contains(&pair) || !kit_is_garment(id) {
            continue;
        }
        if let Some(&cur) = now.iter().find(|p| **p as u32 == id) {
            d.changed.push((pair, cur));
        } else {
            d.missing.push(pair);
        }
    }
    for &pair in now {
        let id = pair as u32;
        if id == 0 || old.iter().any(|p| *p as u32 == id) {
            continue;
        }
        if kit_is_hat(id) {
            d.added_hat.push(pair);
        } else if kit_is_garment(id) {
            d.extra.push(pair);
        } else {
            d.kept_unknown.push(pair);
        }
    }
    d
}

/// External-change source tag for the one-line wardrobe watch log.
fn external_source(added_hat: bool, hat_removed: bool, kit_diff: bool) -> &'static str {
    if added_hat {
        "hat_added"
    } else if hat_removed {
        "hat_removed"
    } else if kit_diff {
        "kit_changed"
    } else {
        "signals"
    }
}

/// The game's own wardrobe edits (hat off, piece swaps) are deliberate and
/// must stick: only a hat pickup (an added hat that also dropped/changed/
/// replaced worn garments) is restored once, and only on a restore watch.
/// An observe-only watch never restores.
fn external_needs_restore(observe_only: bool, added_hat: bool, kit_diff: bool) -> bool {
    !observe_only && added_hat && kit_diff
}

/// Adopt GTA wardrobe removals into the persistent handle on observe-only
/// watches and on restore watches for deliberate edits; skip adoption only
/// when a restore watch is about to execute its one-shot hat-pickup restore.
fn watch_allows_adoption(observe_only: bool, added_hat: bool, kit_diff: bool) -> bool {
    !external_needs_restore(observe_only, added_hat, kit_diff)
}

const CAT_HATS: u32 = 0x9925_C067;
const CAT_HELMETS: u32 = 0x119F_1244;

/// Headwear (Hats / Helmets category) item ids that were visible at the watch
/// baseline and are no longer visible in the live MetaPed component list.
/// Catches non-catalog outfit hats/helmets whose item ids are not in the
/// generated clothing catalog, so they are adopted off the handle too.
fn removed_headwear_ids(before_visible: &[u64], after_visible: &[u64]) -> Vec<u32> {
    let mut out = Vec::new();
    for &packed in before_visible {
        let cat = (packed >> 32) as u32;
        if cat != CAT_HATS && cat != CAT_HELMETS {
            continue;
        }
        let item = packed as u32;
        if item == 0 || item == u32::MAX {
            continue;
        }
        let still_visible = after_visible
            .iter()
            .any(|&p| (p as u32) == item && matches!((p >> 32) as u32, CAT_HATS | CAT_HELMETS));
        if !still_visible && !out.contains(&item) {
            out.push(item);
        }
    }
    out
}

fn ids(list: &[u64]) -> String {
    let items: Vec<String> = list.iter().map(|p| format!("{:08X}", *p as u32)).collect();
    format!("[{}]", items.join(","))
}

fn changed_ids(list: &[(u64, u64)]) -> String {
    let items: Vec<String> = list
        .iter()
        .map(|(old, new)| format!("{:08X}:{:08X}->{:08X}", *old as u32, (*old >> 32) as u32, (*new >> 32) as u32))
        .collect();
    format!("[{}]", items.join(","))
}

fn signal_names(a: &Signals, b: &Signals) -> String {
    let mut names = String::new();
    let mut add = |on: bool, name: &str| {
        if on {
            if !names.is_empty() {
                names.push('+');
            }
            names.push_str(name);
        }
    };
    add(
        a.state != b.state || a.appearance != b.appearance || a.object_key != b.object_key,
        "handle",
    );
    add(a.handle != b.handle || a.h_obj != b.h_obj || a.kits != b.kits || a.kit_fp != b.kit_fp, "kits");
    add(
        a.app_cnt != b.app_cnt || a.app_fp != b.app_fp || a.app2_cnt != b.app2_cnt || a.app2_fp != b.app2_fp,
        "appearance",
    );
    add(a.current != b.current, "current");
    add(a.live_fp != b.live_fp, "live");
    if names.is_empty() {
        names.push_str("none");
    }
    names
}

/// Returns the exact kit ids to adopt by removing them from the persistent
/// outfit handle: handle-side hats/missing/changed pairs plus (when the live
/// MetaPed components changed and are readable) hats still listed on the
/// handle that are no longer present in the live MetaPed component item list
/// (GTA wardrobe appearance-layer hat-off, where handle kits stay unchanged).
/// Runs for observe-only watches and restore-watch deliberate edits.
fn adopt_removal_ids(
    allow_adopt: bool,
    diff: &KitDiff,
    now_pairs: &[u64],
    live_items: Option<&[u32]>,
    allow_component_hats: bool,
) -> Vec<u32> {
    if !allow_adopt {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut push = |id: u32| {
        if id != 0 && !out.contains(&id) {
            out.push(id);
        }
    };
    for &pair in diff.hat_removed.iter().chain(diff.missing.iter()) {
        push(pair as u32);
    }
    for &(old, _) in &diff.changed {
        push(old as u32);
    }
    if allow_component_hats {
        if let Some(items) = live_items {
            if !items.is_empty() {
                for &pair in now_pairs {
                    let id = pair as u32;
                    if kit_is_hat(id) && !items.contains(&id) {
                        push(id);
                    }
                }
            }
        }
    }
    out
}

pub(super) unsafe fn check(base: usize, snap: &OutfitSnapshot, pre: Option<PreSample>) {
    let mut slot = crate::core::perf::lock_timed(&WATCH);
    let Some(w) = slot.as_mut() else { return };
    let now_ms = GetTickCount64();
    if !should_poll_watch(now_ms, w.last_poll_ms, w.rebase, w.candidate.is_some()) {
        return;
    }
    w.last_poll_ms = now_ms;
    let t0 = std::time::Instant::now();
    let Some((ped, ped_id)) = local_ped(base) else {
        *slot = None;
        return;
    };
    if (ped, ped_id) != (w.ped, w.ped_id) || w.character != snap.char_hash {
        *slot = None;
        drop(slot);
        crate::log_tagged(
            "player",
            &format!(
                "Outfit watch reset reason=ped_or_char_changed ped=0x{ped:X} ped_id=0x{ped_id:08X} char=0x{:08X}",
                snap.char_hash
            ),
        );
        crate::core::perf::record_outfit_watch(t0.elapsed().as_micros() as u64);
        return;
    }
    let mut cur = read_signals(base, w.ped, snap, pre, &mut w.scratch);
    if w.rebase {
        // First sample after our own menu action finished pushing: adopt it.
        w.rebase = false;
        w.baseline = cur;
        w.candidate = None;
        w.visible = read_visible_components(w.ped).unwrap_or_default();
        if cur.h_obj != 0 {
            if let Some(pairs) = worn_pairs(cur.h_obj) {
                w.pairs = pairs;
            }
        }
        crate::core::perf::record_outfit_watch(t0.elapsed().as_micros() as u64);
        return;
    }
    if cur == w.baseline {
        w.candidate = None;
        if w.visible.is_empty() {
            w.visible = read_visible_components(w.ped).unwrap_or_default();
        }
        crate::core::perf::record_outfit_watch(t0.elapsed().as_micros() as u64);
        return;
    }
    // A rebuild can publish several steps on separate frames; wait for the
    // same signal set on two successive wardrobe samples.
    if w.candidate != Some(cur) {
        w.candidate = Some(cur);
        crate::core::perf::record_outfit_watch(t0.elapsed().as_micros() as u64);
        return;
    }
    w.candidate = None;
    let before = w.baseline;
    let mut now_pairs = if cur.h_obj != 0 { worn_pairs(cur.h_obj) } else { None };
    let initial_diff = match &now_pairs {
        Some(now) => diff_kits(&w.pairs, now),
        None => KitDiff::default(),
    };
    let mut adopted_ids = Vec::new();
    let initial_added_hat = !initial_diff.added_hat.is_empty();
    let initial_kit_diff = !initial_diff.missing.is_empty()
        || !initial_diff.changed.is_empty()
        || !initial_diff.extra.is_empty();
    let allow_adopt = watch_allows_adoption(w.observe_only, initial_added_hat, initial_kit_diff);
    let mut visible_now: Option<Vec<u64>> = None;
    if allow_adopt && cur.h_obj != 0 {
        let appearance_live_changed = cur.live_fp != before.live_fp
            || cur.appearance != before.appearance
            || cur.object_key != before.object_key
            || cur.app_cnt != before.app_cnt
            || cur.app_fp != before.app_fp
            || cur.app2_cnt != before.app2_cnt
            || cur.app2_fp != before.app2_fp;
        if appearance_live_changed {
            visible_now = read_visible_components(w.ped);
        }
        let live_items: Option<Vec<u32>> = visible_now
            .as_ref()
            .map(|v| v.iter().map(|&p| p as u32).collect());
        let mut ids_to_adopt = adopt_removal_ids(
            allow_adopt,
            &initial_diff,
            now_pairs.as_deref().unwrap_or(&[]),
            live_items.as_deref(),
            appearance_live_changed,
        );
        // Non-catalog outfit hats/helmets: compare the baseline visible
        // headwear set against the current visible components, then adopt any
        // disappeared headwear item that is still on the persistent handle.
        if appearance_live_changed {
            let removed_hats = removed_headwear_ids(
                &w.visible,
                visible_now.as_deref().unwrap_or(&[]),
            );
            if let Some(now) = &now_pairs {
                for id in removed_hats {
                    if now.iter().any(|p| *p as u32 == id) && !ids_to_adopt.contains(&id) {
                        ids_to_adopt.push(id);
                    }
                }
            }
        }
        if !ids_to_adopt.is_empty() {
            let obj = cur.h_obj;
            remove_kits(obj, |kid| ids_to_adopt.contains(&kid));
            if let Some(after_pairs) = worn_pairs(obj) {
                let after_ids: Vec<u32> = after_pairs.iter().map(|p| *p as u32).collect();
                for id in ids_to_adopt {
                    if !after_ids.contains(&id) {
                        adopted_ids.push(id);
                    }
                }
                now_pairs = Some(after_pairs);
            }
        }
        if !adopted_ids.is_empty() {
            cur = read_signals(base, w.ped, snap, None, &mut w.scratch);
        }
    }
    let diff = match &now_pairs {
        Some(now) => diff_kits(&w.pairs, now),
        None => KitDiff::default(),
    };
    let kit_diff = !diff.missing.is_empty() || !diff.changed.is_empty() || !diff.extra.is_empty();
    let added_hat = !diff.added_hat.is_empty();
    let hat_removed = !diff.hat_removed.is_empty();
    let source = external_source(added_hat, hat_removed, kit_diff);
    let what = signal_names(&before, &cur);
    let cooldown = w.last_restore_ms != 0
        && now_ms.saturating_sub(w.last_restore_ms) < RESTORE_COOLDOWN_MS;
    let can_resolve = cur.handle != 0 && cur.h_obj != 0 && now_pairs.is_some();
    // Deliberate game-wardrobe edits (hat off, piece edits, an external
    // default rebuild) are adopted as-is. Only a real hat pickup (added hat
    // plus dropped/changed/replaced worn garments) is restored once on a
    // restore watch; observe-only watches never restore. The generated detail
    // logs the exact hat before/after evidence.
    let needs_restore = external_needs_restore(w.observe_only, added_hat, kit_diff);
    let layers = outfit_appearance_layers_summary(w.ped);
    let adopted_log: Vec<u64> = adopted_ids.iter().map(|&x| x as u64).collect();
    let detail = format!(
        "source={source} what={what} observe_only={} kit_fp_before=0x{:016X} kit_fp_after=0x{:016X} kits={}->{} handle=0x{:04X}->0x{:04X} obj=0x{:X}->0x{:X} app_key=0x{:08X}->0x{:08X} current=0x{:08X}->0x{:08X} live_fp=0x{:016X}->0x{:016X} app_cnt={}->{} app_fp=0x{:016X}->0x{:016X} app2_cnt={}->{} app2_fp=0x{:016X}->0x{:016X} added_hat={} hat_removed={} missing={} changed={} extra={} kept_unknown={} adopted={} layers=[{layers}]",
        w.observe_only,
        before.kit_fp,
        cur.kit_fp,
        before.kits,
        cur.kits,
        before.handle,
        cur.handle,
        before.h_obj,
        cur.h_obj,
        before.object_key,
        cur.object_key,
        before.current,
        cur.current,
        before.live_fp,
        cur.live_fp,
        before.app_cnt,
        cur.app_cnt,
        before.app_fp,
        cur.app_fp,
        before.app2_cnt,
        cur.app2_cnt,
        before.app2_fp,
        cur.app2_fp,
        ids(&diff.added_hat),
        ids(&diff.hat_removed),
        ids(&diff.missing),
        changed_ids(&diff.changed),
        ids(&diff.extra),
        ids(&diff.kept_unknown),
        ids(&adopted_log),
    );
    if !needs_restore {
        w.baseline = cur;
        if let Some(v) = visible_now.take() {
            w.visible = v;
        }
        if let Some(now) = now_pairs {
            w.pairs = now;
        }
        crate::log_tagged(
            "player",
            &format!("Outfit external {detail} action=observe result=observed restores={}", w.restores),
        );
        return;
    }
    if !can_resolve {
        // The ped's appearance state no longer resolves through the outfit
        // handle; nothing to re-apply on. Log once and accept the signals.
        w.baseline = cur;
        crate::log_tagged(
            "player",
            &format!("Outfit external {detail} action=observe result=unresolved_handle restores={}", w.restores),
        );
        return;
    }
    if cooldown {
        // The game keeps re-applying its appearance: accept it instead of
        // fighting the same change in a loop.
        w.baseline = cur;
        if let Some(now) = now_pairs.clone() {
            w.pairs = now;
        }
        if let Some(v) = visible_now.take() {
            w.visible = v;
        }
        crate::log_tagged(
            "player",
            &format!(
                "Outfit external {detail} action=cooldown result=suppressed restores={} cooldown_ms={}",
                w.restores,
                now_ms.saturating_sub(w.last_restore_ms)
            ),
        );
        return;
    }
    // Restore the user's worn set once on the CURRENT outfit handle/object:
    // re-add missing pairs, put changed states back, remove extra non-hat
    // garments (e.g. a default dress), keep hats and unknown pairs.
    let Some(now) = now_pairs.clone() else { return };
    let obj = cur.h_obj;
    let mut p = OutfitPending {
        ped: w.ped,
        ped_id: w.ped_id,
        char_hash: w.character,
        h_obj: obj,
        outfit_handle: cur.handle,
        action: "external",
        class: source,
        kind: "Hats",
        kit_fp_before: before.kit_fp,
        live_before: cur.live_fp,
        applied: true,
        apply_ok: true,
        ..Default::default()
    };
    let mut restored = Vec::new();
    let mut failed = Vec::new();
    let mut re_equip = |pair: u64| {
        let kid = pair as u32;
        let want = (pair >> 32) as u32;
        let ok = equipped_kit_state(obj, kid) == Some(want)
            || (call_native(NAT_EQUIP_KIT, &[cur.handle as u64, pair]).is_some()
                && equipped_kit_state(obj, kid) == Some(want));
        if ok {
            restored.push(kid);
        } else {
            failed.push(kid);
        }
    };
    for &pair in &diff.missing {
        re_equip(pair);
    }
    for &(old_pair, _) in &diff.changed {
        re_equip(old_pair);
    }
    p.restored = restored;
    let mut removed = Vec::new();
    if !diff.extra.is_empty() {
        let extra_ids: Vec<u32> = diff.extra.iter().map(|p| *p as u32).collect();
        let before_now: Vec<u32> = worn_pairs(obj).unwrap_or_default().iter().map(|p| *p as u32).collect();
        remove_kits(obj, |kid| extra_ids.contains(&kid));
        let after_now: Vec<u32> = worn_pairs(obj).unwrap_or_default().iter().map(|p| *p as u32).collect();
        removed = before_now
            .into_iter()
            .filter(|id| extra_ids.contains(id) && !after_now.contains(id))
            .collect();
        p.conflicts = removed.clone();
    }
    p.removed = removed;
    if !failed.is_empty() {
        p.apply_ok = false;
    }
    if p.apply_ok {
        p.apply_ok = worn_pairs(obj).is_some_and(|v| {
            let d = diff_kits(&w.pairs, &v);
            d.missing.is_empty() && d.changed.is_empty() && d.extra.is_empty()
        });
    }
    p.name = format!(
        "restored={} failed={} removed={} kept_hats={} kept_unknown={}",
        ids(&p.restored.iter().map(|&x| x as u64).collect::<Vec<_>>()),
        ids(&failed.iter().map(|&x| x as u64).collect::<Vec<_>>()),
        ids(&p.removed.iter().map(|&x| x as u64).collect::<Vec<_>>()),
        ids(&diff.added_hat),
        ids(&diff.kept_unknown),
    );
    // Update the watch baseline now: the pending restore is ours, and its
    // completion rebases the signals through after_restore.
    w.baseline = cur;
    w.candidate = None;
    w.last_restore_ms = now_ms;
    w.restores = w.restores.saturating_add(1);
    w.pairs = if p.apply_ok { worn_pairs(obj).unwrap_or(now) } else { now };
    let restores = w.restores;
    drop(slot);
    let result = if p.apply_ok { "restore_once" } else { "restore_failed" };
    crate::log_tagged(
        "player",
        &format!("Outfit external {detail} action={result} result={} restores={restores} {}", if p.apply_ok { "pending" } else { "failed" }, p.name),
    );
    if p.apply_ok {
        outfit_push_live(base, &mut p);
        *crate::core::perf::lock_timed(&OUTFIT_PENDING) = Some(p);
    }
    crate::core::perf::record_outfit_watch(t0.elapsed().as_micros() as u64);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lucia_uses_recorded_pairs() {
        for (menu, equipped, state) in [
            (0x353984A0, 0x6D55C601, 0x47DD78C2),
            (0x4ED5F324, 0xEABA8BC0, 0x9ED83011),
            (0x6B707DAA, 0x7ED8F429, 0x9ED83011),
            (0x051239F9, 0x051239F9, 0x4D27F6A9),
            (0x8366571A, 0x8366571A, KIT_STATE_BASE),
            (0x391ACD0F, 0x391ACD0F, KIT_STATE_BASE),
        ] {
            let (_, id, wear) = kit_plans::plan(CHAR_HASH_LUCIA, menu);
            assert_eq!((id, wear), (equipped, state));
        }
    }

    #[test]
    fn catalog_targets_are_unique_and_stay_in_slot() {
        for (character, blocked) in [(CHAR_HASH_LUCIA, 7), (CHAR_HASH_JASON, 6)] {
            let mut ids = std::collections::BTreeMap::new();
            for kind in ClothingType::ALL.into_iter().skip(1) {
                for item in clothing_items(character, kind) {
                    let (class, id, wear) = kit_plans::plan(character, item.id);
                    assert!(class != "unsupported" || wear == 0);
                    if class != "unsupported" {
                        assert_ne!(wear, 0, "zero wear state for 0x{:08X} ({})", item.id, item.name);
                    }
                    if item.source == "catalog" {
                        assert_eq!(class, "direct", "catalog item 0x{:08X}", item.id);
                        assert_eq!(id, item.id, "catalog item must equip itself 0x{:08X}", item.id);
                        assert_ne!(wear, 0, "catalog item 0x{:08X} has no valid state", item.id);
                    }
                    assert_eq!(clothing_data::kit_category(id), Some(item.category));
                    if let Some(old) = ids.insert(id, item.id) { assert_eq!(old, item.id); }
                }
            }
            assert_eq!(ids.values().filter(|&&id| unsupported_kit(character, id)).count(), blocked);
        }
    }

    #[test]
    fn catalog_plans_use_resolved_kit_record_states() {
        // 0x01338471 (Cross Strap Bikini Top) is a recordless tag variant of
        // 0x965AF59D; it inherits the parent's Base record pack state instead
        // of the old explicit state 0 that NAT_EQUIP_KIT rejected live.
        for (character, menu, equipped, wear) in [
            (CHAR_HASH_LUCIA, 0x01338471, 0x01338471, KIT_STATE_BASE),
            (CHAR_HASH_LUCIA, 0x008EF27D, 0x008EF27D, KIT_STATE_BASE),
            (CHAR_HASH_LUCIA, 0x006FCBCA, 0x006FCBCA, 0x668EB5C3),
            (CHAR_HASH_LUCIA, 0x00EB36E5, 0x00EB36E5, 0xA03CDD16),
            (CHAR_HASH_LUCIA, 0x019AA11B, 0x019AA11B, 0xD859B1DC),
        ] {
            let (class, id, state) = kit_plans::plan(character, menu);
            assert_eq!((class, id, state), ("direct", equipped, wear), "0x{menu:08X}");
            assert!(!unsupported_kit(character, menu));
        }
        // The 8 catalog rows without any kit-definition record chain (no
        // equipable state) were removed from the generated player lists.
        for (character, kind, id) in [
            (CHAR_HASH_LUCIA, ClothingType::Glasses, 0x27723DCB),
            (CHAR_HASH_LUCIA, ClothingType::Glasses, 0x57BF7FA6),
            (CHAR_HASH_LUCIA, ClothingType::Glasses, 0xBD3CB9A0),
            (CHAR_HASH_JASON, ClothingType::Tops, 0x640D1186),
            (CHAR_HASH_JASON, ClothingType::Tops, 0x75785A08),
            (CHAR_HASH_JASON, ClothingType::Tops, 0x7A7E3E68),
            (CHAR_HASH_JASON, ClothingType::Tops, 0x7AA07ADB),
            (CHAR_HASH_JASON, ClothingType::Tops, 0xAF9C28A3),
        ] {
            assert!(clothing_items(character, kind).iter().all(|item| item.id != id));
        }
    }

    #[test]
    fn pickup_preserves_hat_and_unknown_pairs_and_ignores_replay() {
        let hat = clothing_data::LUCIA_HATS[0].id as u64;
        let old = [0x9ED83011_EABA8BC0, 0xDEADBEEF];
        let now = [hat, 0x051239F9, 0xABCD];
        let d = diff_kits(&old, &now);
        assert_eq!(d.added_hat, vec![hat]);
        assert_eq!(d.missing, vec![old[0]]);
        assert_eq!(d.extra, vec![0x051239F9]);
        assert_eq!(d.kept_unknown, vec![0xABCD]);
        assert_eq!(diff_kits(&now, &now), KitDiff::default());
        // A hat alone keeps the worn set: nothing missing/extra.
        let d1 = diff_kits(&old, &[hat, old[0]]);
        assert_eq!(d1.added_hat, vec![hat]);
        assert!(d1.missing.is_empty() && d1.extra.is_empty() && d1.changed.is_empty());
    }

    #[test]
    fn game_wardrobe_hat_removal_and_piece_edits_are_adopted_not_restored() {
        let hat = clothing_data::LUCIA_HATS[0].id as u64;
        let top = clothing_data::LUCIA_TOPS[0].id as u64;
        let other_top = clothing_data::LUCIA_TOPS
            .iter()
            .find(|i| i.id != top as u32)
            .unwrap()
            .id as u64;
        let bottom = clothing_data::LUCIA_BOTTOMS[0].id as u64;
        let old = [hat, top, bottom];

        // GTA's own wardrobe toggles the hat off: hat_removed is logged and
        // the change is adopted (never restored), even on a restore watch.
        let removed = diff_kits(&old, &[top, bottom]);
        assert_eq!(removed.hat_removed, vec![hat]);
        assert!(removed.added_hat.is_empty());
        assert!(removed.missing.is_empty() && removed.changed.is_empty() && removed.extra.is_empty());
        assert_eq!(external_source(false, !removed.hat_removed.is_empty(), false), "hat_removed");
        assert!(!external_needs_restore(false, false, false));
        assert!(!external_needs_restore(true, false, false));

        // GTA's own wardrobe swaps another outfit piece: missing + extra with
        // no added hat is a deliberate edit, so it is adopted.
        let swapped = diff_kits(&old, &[hat, other_top, bottom]);
        assert_eq!(swapped.missing, vec![top]);
        assert_eq!(swapped.extra, vec![other_top]);
        assert_eq!(external_source(false, false, true), "kit_changed");
        assert!(!external_needs_restore(false, false, true));

        // A real hat pickup (added hat plus dropped/replaced worn set) is the
        // only external change restored once, and only on a restore watch.
        let pickup = diff_kits(&[top, bottom], &[hat | (1u64 << 32), 0xBAD]);
        assert_eq!(pickup.added_hat, vec![hat | (1u64 << 32)]);
        let kit_diff = !pickup.missing.is_empty() || !pickup.changed.is_empty() || !pickup.extra.is_empty();
        assert!(kit_diff);
        assert_eq!(external_source(true, false, kit_diff), "hat_added");
        assert!(external_needs_restore(false, true, kit_diff));
        assert!(!external_needs_restore(true, true, kit_diff));
        // An added hat alone (no garment diff) is kept without a restore push.
        assert!(!external_needs_restore(false, true, false));
    }

    #[test]
    fn observe_and_restore_deliberate_wardrobe_edits_adopt_removed_hats() {
        let hat = clothing_data::LUCIA_HATS[0].id as u64;
        let top = clothing_data::LUCIA_TOPS[0].id as u64;
        let pair = [hat, top];
        // Adoption is allowed on observe-only watches and restore watches for
        // deliberate edits; the one-shot restore watch hat-pickup path skips it.
        assert!(watch_allows_adoption(true, true, true));
        assert!(watch_allows_adoption(true, false, false));
        assert!(watch_allows_adoption(false, false, true));
        assert!(watch_allows_adoption(false, false, false));
        assert!(!watch_allows_adoption(false, true, true));
        // Disallowed adoption never removes anything.
        let removed = diff_kits(&pair, &[top]);
        assert!(adopt_removal_ids(false, &removed, &[top], Some(&[top as u32]), true).is_empty());
        // Allowed handle-side hat removal adopts the exact hat id.
        assert_eq!(adopt_removal_ids(true, &removed, &[top], None, false), vec![hat as u32]);
        // Observe-only live appearance hat removal (handle kits unchanged):
        // hat is still on the handle but absent from the live MetaPed items.
        let empty = KitDiff::default();
        assert_eq!(
            adopt_removal_ids(true, &empty, &pair, Some(&[top as u32]), true),
            vec![hat as u32]
        );
        // Present on the live look, empty/unreadable component list, or a
        // non-hat garment absent from the live list are not adopted.
        assert!(adopt_removal_ids(true, &empty, &pair, Some(&[hat as u32, top as u32]), true).is_empty());
        assert!(adopt_removal_ids(true, &empty, &pair, Some(&[]), true).is_empty());
        assert!(adopt_removal_ids(true, &empty, &pair, None, true).is_empty());
        assert!(adopt_removal_ids(true, &empty, &pair, Some(&[hat as u32]), true).is_empty());
        assert!(adopt_removal_ids(true, &empty, &pair, Some(&[top as u32]), false).is_empty());
        // Missing/changed garment pairs from handle-side edits are adopted too.
        let missing = diff_kits(&pair, &[hat]);
        assert_eq!(adopt_removal_ids(true, &missing, &[hat], None, false), vec![top as u32]);
        let changed = KitDiff {
            changed: vec![(top, top | (1u64 << 32))],
            ..KitDiff::default()
        };
        assert_eq!(
            adopt_removal_ids(true, &changed, &[hat, top | (1u64 << 32)], None, false),
            vec![top as u32]
        );
    }

    #[test]
    fn removed_headwear_ids_finds_catalog_and_non_catalog_hat_removals() {
        let hat = 0xC8C1_9DB6u32;
        let helmet = 0x28C5_D58Eu32; // non-catalog Helmet id from live components
        let shorts = 0x8C73_A9E8u32;
        let packed = |cat: u32, item: u32| (u64::from(cat) << 32) | u64::from(item);
        let before = [
            packed(CAT_HATS, hat),
            packed(CAT_HELMETS, helmet),
            packed(0x9173_11A8, shorts),
        ];
        assert_eq!(
            removed_headwear_ids(&before, &[packed(0x9173_11A8, shorts)]),
            vec![hat, helmet]
        );
        // Replacing a hat with a helmet adopts only the disappeared hat; a
        // still-visible helmet is not removed.
        assert_eq!(
            removed_headwear_ids(&before, &[packed(CAT_HELMETS, helmet)]),
            vec![hat]
        );
        // Non-headwear pieces are never treated as removed headwear.
        assert!(removed_headwear_ids(&before, &before).is_empty());
    }

    #[test]
    fn pickup_appearance_change_without_handle_diff_is_observed_not_restored() {
        // Custom outfit made of single pieces (restore watch, observe_only
        // false): picking up glasses from the ground appends an appearance
        // layer and changes the live components, but the persistent handle
        // kit list is untouched. It must be logged/observed only, never
        // restored over or adopted/removed.
        let top = clothing_data::LUCIA_TOPS[0].id as u64;
        let bottom = clothing_data::LUCIA_BOTTOMS[0].id as u64;
        let pairs = [top, bottom];
        let diff = diff_kits(&pairs, &pairs);
        assert_eq!(diff, KitDiff::default());
        let added_hat = !diff.added_hat.is_empty();
        let kit_diff = !diff.missing.is_empty()
            || !diff.changed.is_empty()
            || !diff.extra.is_empty();
        assert!(!external_needs_restore(false, added_hat, kit_diff));
        assert!(watch_allows_adoption(false, added_hat, kit_diff));
        let glasses = 0xFB00_B17Eu32;
        let live_items = [top as u32, bottom as u32, glasses];
        assert!(adopt_removal_ids(
            true,
            &diff,
            &pairs,
            Some(&live_items),
            true
        )
        .is_empty());
        // Same for a ground hat pickup that only changes the appearance/live
        // components: no handle-level added hat, so no restore push and the
        // current look + picked hat stay.
        let hat = clothing_data::LUCIA_HATS[0].id as u32;
        let live_hat_items = [top as u32, bottom as u32, hat];
        assert!(adopt_removal_ids(
            true,
            &diff,
            &pairs,
            Some(&live_hat_items),
            true
        )
        .is_empty());
        // The default source classification for an unchanged kit list is
        // signals-only; appearance change is recorded in `what` without
        // being mistaken for an added/removed hat or garment edit.
        assert_eq!(external_source(false, false, false), "signals");
    }

    #[test]
    fn changed_state_is_separate_from_missing_and_extra() {
        let kit = clothing_data::LUCIA_TOPS[0].id as u64;
        let old = [kit | (0x44E21C90u64 << 32)];
        let now = [kit | (0x47DD78C2u64 << 32)];
        let d = diff_kits(&old, &now);
        assert_eq!(d.changed, vec![(old[0], now[0])]);
        assert!(d.missing.is_empty() && d.extra.is_empty());
    }

    #[test]
    fn dress_and_other_bottoms_conflict_with_top_and_bottom_slots() {
        let dress = 0xA1E59519; // Mini Dresses category in the shipped kit table
        assert_eq!(clothing_data::kit_slots(dress), clothing_data::SLOT_TOP | clothing_data::SLOT_BOTTOM);
        let hoodie = 0x353984A0;
        let jeans = 0x43BCF80B;
        let shorts = 0xDA92F3D7;
        let boot = clothing_data::LUCIA_SHOES.iter().find(|i| i.sub == "Boots").unwrap().id;
        let sneaker = clothing_data::LUCIA_SHOES.iter().find(|i| i.sub == "Sneakers").unwrap().id;
        assert!(kits_conflict(hoodie, dress));
        assert!(kits_conflict(jeans, dress));
        assert!(kits_conflict(jeans, shorts));
        assert!(kits_conflict(boot, sneaker));
        assert!(!kits_conflict(hoodie, jeans));
        assert!(!kits_conflict(hoodie, sneaker));
    }

    #[test]
    fn watch_poll_throttle_is_immediate_on_rebase_fast_on_candidate_and_throttled_idle() {
        // First sample or rebase runs immediately.
        assert!(should_poll_watch(1_000, 0, false, false));
        assert!(should_poll_watch(1_050, 1_000, true, false));
        // Steady-state idle polls every 500 ms.
        assert!(!should_poll_watch(1_100, 1_000, false, false));
        assert!(!should_poll_watch(1_499, 1_000, false, false));
        assert!(should_poll_watch(1_500, 1_000, false, false));
        // Pending candidate change confirms quickly (150 ms).
        assert!(!should_poll_watch(1_149, 1_000, false, true));
        assert!(should_poll_watch(1_150, 1_000, false, true));
        // Clock going backwards never panics or triggers early.
        assert!(!should_poll_watch(900, 1_000, false, false));
    }
}
