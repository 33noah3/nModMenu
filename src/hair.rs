use super::*;
use std::path::Path;
use std::sync::Mutex;
#[path = "hair_hook.rs"]
mod hook;
pub(crate) struct Style {
    #[allow(dead_code)]
    pub group: usize,
    pub name: &'static str,
    pub id: u32,
    drawable: u64,
}
include!("hair_catalog.rs");
pub fn styles(character: u32) -> &'static [Style] {
    match character {
        CHAR_HASH_JASON => JASON,
        CHAR_HASH_LUCIA => LUCIA,
        _ => &[],
    }
}
enum Command {
    Apply(u32, &'static Style),
    Restore,
}
static COMMAND: Mutex<Option<Command>> = Mutex::new(None);
static APPLYING: AtomicBool = AtomicBool::new(false);
static PENDING: AtomicBool = AtomicBool::new(false);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static BLOCKED: AtomicU32 = AtomicU32::new(0);
const CAT_HAIR: u32 = 0x864b03ae;
static STATE: Mutex<State> = Mutex::new(State {
    hook: None,
    originals: Originals::empty(),
    pending: None,
    load_generation: 0,
    loading_seen: false,
    confirmed_generation: [0, 0],
    capture_candidate: None,
});
static ORIGINAL_DIRTY: AtomicBool = AtomicBool::new(false);
const HAIR_KEYS: [&str; 2] = ["JasonHair", "LuciaHair"];
const OUTFIT_SECTION: &str = "StoryOutfit";
const CAPTURE_STABLE_TICKS: u16 = 3;

fn hair_slot(character: u32) -> Option<usize> {
    match character {
        CHAR_HASH_JASON => Some(0),
        CHAR_HASH_LUCIA => Some(1),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Original {
    captured: bool,
    ped_id: u32,
    pairs: Vec<u64>,
}

/// Per-character original hair baselines (Jason/Lucia), kept across
/// protagonist switches and ped respawns. Never overwritten once captured.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Originals {
    slots: [Option<Original>; 2],
}

impl Originals {
    const fn empty() -> Self {
        Self { slots: [None, None] }
    }

    fn get(&self, character: u32) -> Option<&Original> {
        hair_slot(character).and_then(|i| self.slots[i].as_ref())
    }

    fn capture(&mut self, character: u32, ped_id: u32, pairs: &[u64]) -> bool {
        let Some(i) = hair_slot(character) else { return false };
        if pairs.is_empty() {
            return false;
        }
        if self.slots[i].as_ref().is_some_and(|o| o.captured) {
            return false;
        }
        self.slots[i] = Some(Original {
            captured: true,
            ped_id,
            pairs: pairs.to_vec(),
        });
        true
    }

    /// Replace a persisted baseline with the live hair observed after a fresh
    /// game load. A loading-screen default or our own synthetic style must
    /// never reach here; callers gate on capture eligibility first.
    fn refresh(&mut self, character: u32, ped_id: u32, pairs: &[u64]) -> bool {
        let Some(i) = hair_slot(character) else { return false };
        if pairs.is_empty() {
            return false;
        }
        self.slots[i] = Some(Original {
            captured: true,
            ped_id,
            pairs: pairs.to_vec(),
        });
        true
    }

    /// Keep the stored pairs, but track the current ped association safely.
    fn update_ped(&mut self, character: u32, ped_id: u32) {
        if let Some(i) = hair_slot(character)
            && let Some(o) = self.slots[i].as_mut()
        {
            o.ped_id = ped_id;
        }
    }

    fn restore_pairs(&self, character: u32) -> Option<&[u64]> {
        self.get(character)
            .filter(|o| o.captured && !o.pairs.is_empty())
            .map(|o| o.pairs.as_slice())
    }

    fn available(&self, character: u32) -> bool {
        self.restore_pairs(character).is_some()
    }

    fn load_entries(&mut self, entries: &[(String, String)]) {
        self.slots = [None, None];
        for (key, value) in entries {
            let Some(idx) = HAIR_KEYS
                .iter()
                .position(|k| key.trim().eq_ignore_ascii_case(k))
            else {
                continue;
            };
            let pairs = parse_hair_pairs(value);
            if !pairs.is_empty() {
                self.slots[idx] = Some(Original {
                    captured: true,
                    ped_id: 0,
                    pairs,
                });
            }
        }
    }

    fn patch_into(&self, text: &mut String) {
        for (idx, key) in HAIR_KEYS.iter().enumerate() {
            if let Some(o) = self.slots[idx].as_ref().filter(|o| o.captured && !o.pairs.is_empty()) {
                crate::ini::patch(text, OUTFIT_SECTION, key, &encode_hair_pairs(&o.pairs));
            }
        }
    }

    fn stamp(&self) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        let mut mix = |v: u64| {
            h ^= v;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        };
        for i in 0..2 {
            match self.slots[i].as_ref().filter(|o| o.captured) {
                Some(o) => {
                    mix(1);
                    mix(o.pairs.len() as u64);
                    for &p in &o.pairs {
                        mix(p);
                    }
                }
                None => mix(0),
            }
        }
        h
    }
}

fn encode_hair_pairs(pairs: &[u64]) -> String {
    pairs
        .iter()
        .map(|p| format!("0x{p:016X}"))
        .collect::<Vec<_>>()
        .join(",")
}

fn parse_hair_pairs(text: &str) -> Vec<u64> {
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

/// Capture eligibility for an observed live hair list. Reject our cloned NPC
/// hair catalog ids (including a style that happens to be selected right now)
/// so a synthetic style is never persisted as the original baseline.
fn pair_is_synthetic(pair: u64) -> bool {
    let id = pair as u32;
    JASON.iter().chain(LUCIA).any(|s| s.id == id)
}

fn capture_eligible(character: u32, pairs: &[u64], selected: u64) -> bool {
    if hair_slot(character).is_none() || pairs.is_empty() {
        return false;
    }
    if selected != 0
        && pairs
            .iter()
            .any(|&p| p == selected || p as u32 == selected as u32)
    {
        return false;
    }
    !pairs.iter().any(|&p| pair_is_synthetic(p))
}

fn advance_load_generation(
    current: u64,
    saw_loading: &mut bool,
    loading: bool,
    ingame: bool,
) -> u64 {
    if loading {
        *saw_loading = true;
        return current;
    }
    if !ingame {
        return current;
    }
    if *saw_loading || current == 0 {
        *saw_loading = false;
        return current.wrapping_add(1).max(1);
    }
    current
}

/// Capture the live original hair pairs for the current story character as
/// soon as valid pairs are readable (before any menu hair/outfit change).
unsafe fn live_hair_pairs(base: usize, ped: usize) -> Option<Vec<u64>> {
    if let Some(live) = rendered(base, ped) {
        let hair = live.worn().hair;
        if !hair.is_empty() {
            return Some(hair);
        }
    }
    let (_, obj) = outfit_state_handle(ped)?;
    let worn = Worn::read_with(obj, base, ped)?;
    (!worn.hair.is_empty()).then_some(worn.hair)
}

/// Capture/refresh the live original hair pairs for the current story
/// character once the game is in-game with a stable real character look.
/// Loading/frontend/transient default peds and synthetic styles are ignored.
unsafe fn capture_current(base: usize) {
    let ingame = crate::sound::is_ingame();
    let loading = crate::sound::is_loading();
    let ped = local_ped(base);
    let character = player_char_hash();
    let idx = character.and_then(hair_slot);
    {
        let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
        st.observe_load(loading, ingame);
        if let (Some((_, ped_id)), Some(idx)) = (ped, idx)
            && let Some(o) = st.originals.slots[idx].as_mut()
        {
            o.ped_id = ped_id;
        }
        if !ingame || loading || busy() || active() {
            st.capture_candidate = None;
            return;
        }
        let (Some((_, ped_id)), Some(_), Some(idx)) = (ped, character, idx) else {
            st.capture_candidate = None;
            return;
        };
        if st.confirmed_generation[idx] == st.load_generation
            && st.originals.slots[idx]
                .as_ref()
                .is_some_and(|o| o.captured && !o.pairs.is_empty())
        {
            if let Some(o) = st.originals.slots[idx].as_mut() {
                o.ped_id = ped_id;
            }
            return;
        }
    }
    let (Some((ped, ped_id)), Some(character), Some(idx)) = (ped, character, idx) else {
        return;
    };
    let Some(pairs) = live_hair_pairs(base, ped) else {
        STATE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .capture_candidate = None;
        return;
    };
    if !capture_eligible(character, &pairs, selected()) {
        STATE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .capture_candidate = None;
        return;
    }
    let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if st.confirmed_generation[idx] == st.load_generation
        && st.originals.slots[idx]
            .as_ref()
            .is_some_and(|o| o.captured && !o.pairs.is_empty())
    {
        return;
    }
    let ready = match st.capture_candidate.as_mut() {
        Some(c) if c.character == character && c.pairs == pairs => {
            c.ticks = c.ticks.saturating_add(1);
            c.ticks >= CAPTURE_STABLE_TICKS
        }
        _ => {
            st.capture_candidate = Some(CaptureCandidate {
                character,
                pairs: pairs.clone(),
                ticks: 1,
            });
            false
        }
    };
    if !ready {
        return;
    }
    st.capture_candidate = None;
    if st.originals.restore_pairs(character) == Some(pairs.as_slice()) {
        if let Some(o) = st.originals.slots[idx].as_mut() {
            o.ped_id = ped_id;
        }
        st.confirmed_generation[idx] = st.load_generation;
        return;
    }
    let refreshed = st.originals.slots[idx].is_some();
    let updated = if refreshed {
        st.originals.refresh(character, ped_id, &pairs)
    } else {
        st.originals.capture(character, ped_id, &pairs)
    };
    if updated {
        st.confirmed_generation[idx] = st.load_generation;
        ORIGINAL_DIRTY.store(true, Ordering::Release);
        log(format!(
            "hair original captured char={} ped=0x{ped_id:08X} pairs={} refreshed={refreshed} load={}",
            outfit_char_name(character),
            pairs.len(),
            st.load_generation
        ));
    }
}

fn restore_available(originals: &Originals, character: u32, busy: bool, queued: bool) -> bool {
    !busy && !queued && originals.available(character)
}

/// Restore Original Hair is available when a captured baseline exists for the
/// current character and no hair operation is in flight.
pub fn can_restore(character: u32) -> bool {
    let queued = COMMAND
        .try_lock()
        .map_or(true, |queued| queued.is_some());
    let originals = STATE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .originals
        .clone();
    restore_available(&originals, character, busy(), queued)
}

pub fn dirty() -> bool {
    ORIGINAL_DIRTY.load(Ordering::Acquire)
}

pub fn stamp() -> u64 {
    STATE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .originals
        .stamp()
}

pub fn clear_dirty() {
    ORIGINAL_DIRTY.store(false, Ordering::Release);
}

pub fn save(text: &mut String) {
    if !ORIGINAL_DIRTY.load(Ordering::Acquire) {
        return;
    }
    let st = STATE.lock().unwrap_or_else(|e| e.into_inner());
    st.originals.patch_into(text);
    drop(st);
    ORIGINAL_DIRTY.store(false, Ordering::Release);
}

pub fn load(path: &Path) {
    let entries = match crate::ini::section_values(path, OUTFIT_SECTION) {
        Ok(entries) => entries,
        Err(e) => {
            crate::log(format!("ModMenu.ini [{OUTFIT_SECTION}]: {e}"));
            Vec::new()
        }
    };
    let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
    st.originals.load_entries(&entries);
    st.confirmed_generation = [0, 0];
    st.capture_candidate = None;
    drop(st);
    ORIGINAL_DIRTY.store(false, Ordering::Release);
}
struct Pending {
    dest: LoadedOutfit,
    desired: Vec<u64>,
    live: Live,
    source: Worn,
    expected: Worn,
    ped_id: u32,
    restore: bool,
    ticks: u16,
    readback: Option<Worn>,
}
#[derive(Clone, Debug)]
struct CaptureCandidate {
    character: u32,
    pairs: Vec<u64>,
    ticks: u16,
}
struct State {
    hook: Option<hook::Hook>,
    originals: Originals,
    pending: Option<Pending>,
    load_generation: u64,
    loading_seen: bool,
    confirmed_generation: [u64; 2],
    capture_candidate: Option<CaptureCandidate>,
}
pub fn active() -> bool {
    ACTIVE.load(Ordering::Acquire)
}
pub(super) fn busy() -> bool {
    APPLYING.load(Ordering::Acquire) || PENDING.load(Ordering::Acquire)
}
pub fn available(id: u32) -> bool {
    let blocked = BLOCKED.load(Ordering::Acquire);
    blocked != u32::MAX && blocked != id
}
pub fn request(character: u32, index: usize) {
    if let Some(s) = styles(character).get(index) {
        let mut cmd = COMMAND.lock().unwrap();
        if cmd.is_none() {
            *cmd = Some(Command::Apply(character, s))
        } else {
            report(
                character,
                s,
                "refused:busy",
                "none",
                false,
                &Audit::default(),
            )
        }
    }
}
pub fn restore() {
    let mut cmd = COMMAND.lock().unwrap();
    // Queue even when no custom NPC style is active: outfit changes can alter
    // the hair pairs, and a captured original baseline can still be restored.
    *cmd = Some(Command::Restore);
}
fn report(character: u32, s: &Style, status: &str, readback: &str, ok: bool, audit: &Audit) {
    log(format!(
        "hair apply char={} name=\"{}\" id=0x{:08X} hook={} readback={} match={ok} drawable=0x{:016X} {}",
        outfit_char_name(character),
        s.name,
        s.id,
        status,
        readback,
        s.drawable,
        audit.summary()
    ))
}
fn is_hair_cat(id: u32, cat: Option<u32>) -> bool {
    cat == Some(CAT_HAIR)
        || matches!(id, 0xb54c9127 | 0x359a836e)
        || clothing_data::kit_slots(id) & clothing_data::SLOT_HAIR != 0
        || clothing_data::kit_category(id) == Some(CAT_HAIR)
        || JASON.iter().chain(LUCIA).any(|s| s.id == id)
}
fn is_hair(id: u32) -> bool {
    is_hair_cat(id, None)
}
fn same_pairs(a: &[u64], b: &[u64]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut sa = a.to_vec();
    let mut sb = b.to_vec();
    sa.sort_unstable();
    sb.sort_unstable();
    sa == sb
}
#[derive(Clone, Debug)]
struct Worn {
    clothes: Vec<u64>,
    hair: Vec<u64>,
    refs: Vec<[u32; 3]>,
    cats: std::collections::BTreeMap<u32, u32>,
}

impl PartialEq for Worn {
    fn eq(&self, other: &Self) -> bool {
        self.clothes == other.clothes && self.hair == other.hair && self.refs == other.refs
    }
}
impl Eq for Worn {}

fn split_rows(rows: Vec<(u64, u32)>, refs: Vec<[u32; 3]>) -> Worn {
    let mut clothes = Vec::new();
    let mut hair = Vec::new();
    let mut cats = std::collections::BTreeMap::new();
    for (pair, cat) in rows {
        let id = pair as u32;
        let known_cat = (cat != 0).then_some(cat);
        if let Some(c) = known_cat {
            cats.insert(id, c);
        }
        if is_hair_cat(id, known_cat) {
            hair.push(pair);
        } else {
            clothes.push(pair);
        }
    }
    Worn {
        clothes,
        hair,
        refs,
        cats,
    }
}

#[cfg(test)]
fn split(pairs: Vec<u64>, refs: Vec<[u32; 3]>) -> Worn {
    split_rows(pairs.into_iter().map(|p| (p, 0)).collect(), refs)
}

impl Worn {
    unsafe fn read_with(obj: usize, base: usize, ped: usize) -> Option<Self> {
        if !plausible_ptr(obj) {
            return None;
        }
        let count = safe_read::<u32>(obj + 0x4c)? as usize;
        if count > 255 {
            return None;
        }
        let pairs = if count == 0 {
            Vec::new()
        } else {
            worn_pairs(obj)?
        };
        let n = safe_read::<u32>(obj + 0x6c)? as usize;
        if n > 255 {
            return None;
        }
        let mut refs = Vec::new();
        if n != 0 {
            let ptr = safe_read::<usize>(obj + 0x70).filter(|&p| plausible_ptr(p))?;
            for i in 0..n {
                refs.push(safe_read(ptr.checked_add(i * 12)?)?);
            }
        }
        let rows = pairs
            .into_iter()
            .map(|p| {
                let id = p as u32;
                let cat = clothing_data::kit_category(id)
                    .or_else(|| crate::clothing::metadata::kit_category(base, ped, id))
                    .unwrap_or(0);
                (p, cat)
            })
            .collect();
        Some(split_rows(rows, refs))
    }

    /// Strict order-preserving check before compose (we never reorder pairs).
    fn keeps_exact(&self, before: &Self) -> bool {
        self.clothes == before.clothes && self.refs == before.refs
    }

    /// Exact multiset check after compose: 0x2774AB0 moves priority categories
    /// to the front of dest+0x50, but every non-hair (id, wear) pair, duplicate
    /// count and outfit ref must remain identical.
    fn keeps(&self, before: &Self) -> bool {
        same_pairs(&self.clothes, &before.clothes) && self.refs == before.refs
    }

    fn counts(&self) -> String {
        let mut counts = std::collections::BTreeMap::new();
        for &pair in &self.clothes {
            let id = pair as u32;
            let cat = self
                .cats
                .get(&id)
                .copied()
                .filter(|&c| c != 0)
                .or_else(|| clothing_data::kit_category(id));
            let name = cat.map_or_else(
                || "unknown".into(),
                |c| format!("{}-{c:08X}", crate::clothing::config::name(c)),
            );
            *counts.entry(name).or_insert(0) += 1;
        }
        format!(
            "[{}]",
            counts
                .into_iter()
                .map(|(k, n)| format!("{k}={n}"))
                .collect::<Vec<_>>()
                .join(",")
        )
    }
}

// The per-ped CPU kit table is upstream of ClothingHider draw masking.
// 0x2774620 advances to the resolver (+0x78). 0x50382E0 stores 24-byte entries
// at resolver +0x114/+0x118: +0 id, +4 own wear state, +8 resolved state
// (mutated by 0x2790C00 for hats/trousers and ClothingHider::unstub), +0xc
// category hash. Read +4 (falling back to +8 if 0) and +0xc.
#[derive(PartialEq, Eq)]
struct Live {
    ids: Vec<u32>,
    hair_ids: Vec<u32>,
    resolved: Vec<(u64, u32)>,
}

unsafe fn rendered(base: usize, ped: usize) -> Option<Live> {
    let snap = crate::clothing::metadata::scan(base, ped)?;
    let hair_ids = snap
        .items
        .iter()
        .filter(|i| is_hair_cat(i.asset, (i.category != 0).then_some(i.category)))
        .map(|i| i.asset)
        .collect::<Vec<_>>();
    let ids = snap
        .items
        .iter()
        .filter(|i| {
            kit_is_garment(i.asset)
                || crate::clothing::config::SWITCHES
                    .iter()
                    .any(|&(_, cat, _)| cat == i.category)
                || is_hair_cat(i.asset, (i.category != 0).then_some(i.category))
        })
        .map(|i| i.asset)
        .collect::<Vec<_>>();
    let resolved = resolved_rows(snap.outfit)?;
    if !ids
        .iter()
        .any(|id| resolved.iter().any(|&(pair, _)| pair as u32 == *id))
    {
        return None;
    }
    Some(Live {
        ids,
        hair_ids,
        resolved,
    })
}

unsafe fn resolved_rows(resolver: usize) -> Option<Vec<(u64, u32)>> {
    if !plausible_ptr(resolver) {
        return None;
    }
    let n = safe_read::<u32>(resolver + 0x114)? as usize;
    if !(1..=255).contains(&n) {
        return None;
    }
    let ptr = safe_read::<usize>(resolver + 0x118).filter(|&p| plausible_ptr(p))?;
    let mut raw = vec![0u8; n * 24];
    if !safe_read_bytes(ptr, &mut raw)
        || safe_read::<usize>(resolver + 0x118)? != ptr
        || safe_read::<u32>(resolver + 0x114)? as usize != n
    {
        return None;
    }
    Some(
        raw.chunks_exact(24)
            .map(|row| {
                let id = u32::from_le_bytes(row[..4].try_into().unwrap());
                let own_wear = u32::from_le_bytes(row[4..8].try_into().unwrap());
                let resolved_wear = u32::from_le_bytes(row[8..12].try_into().unwrap());
                let cat = u32::from_le_bytes(row[12..16].try_into().unwrap());
                let wear = if own_wear != 0 {
                    own_wear
                } else {
                    resolved_wear
                };
                (id as u64 | ((wear as u64) << 32), cat)
            })
            .collect(),
    )
}

unsafe fn destination(api: &OutfitLoad, obj: usize) -> Option<Worn> {
    let mut key = safe_read::<[u32; 3]>(obj)?;
    let entry = (api.resolved?)(&mut key);
    if !plausible_ptr(entry) {
        return None;
    }
    Some(split_rows(resolved_rows(entry + 0x78)?, Vec::new()))
}

impl Live {
    fn is_hair_id(&self, id: u32) -> bool {
        self.hair_ids.contains(&id)
            || self
                .resolved
                .iter()
                .any(|&(p, c)| p as u32 == id && c == CAT_HAIR)
            || is_hair(id)
    }

    fn worn(&self) -> Worn {
        split_rows(self.resolved.clone(), Vec::new())
    }

    fn clothing(&self, source: &Worn) -> Option<Worn> {
        let mut next = source.clone();
        // A rendered garment without a resolved wear value cannot be
        // reconstructed safely. Never infer wear from the category.
        for &id in &self.ids {
            if self.is_hair_id(id) {
                continue;
            }
            let mut rows = self
                .resolved
                .iter()
                .copied()
                .filter(|&(p, _)| p as u32 == id)
                .map(|(p, _)| p);
            let first = rows.next()?;
            if rows.any(|p| p != first) {
                return None;
            }
        }
        let worn = self.worn();
        if worn.clothes.is_empty() {
            return None;
        }
        if same_pairs(&worn.clothes, &source.clothes) {
            return Some(next);
        }
        // Use the entire resolved list, including covered and unknown
        // pieces, in its original order. Do not mix in stale story pairs.
        next.clothes = worn.clothes;
        next.cats = worn.cats;
        Some(next)
    }
}
#[derive(Default)]
struct Audit {
    before: Option<Worn>,
    after: Option<Worn>,
    rebuilt: bool,
    reason: &'static str,
}

impl Audit {
    fn summary(&self) -> String {
        let counts = |v: &Option<Worn>| v.as_ref().map_or_else(|| "unknown".into(), Worn::counts);
        format!(
            "kits_before={} kits_after={} clothes_kept={} rebuilt={} reason={}",
            counts(&self.before),
            counts(&self.after),
            self.reason == "ok",
            self.rebuilt,
            if self.reason.is_empty() {
                "unavailable"
            } else {
                self.reason
            }
        )
    }
}

unsafe fn resolve_obj(handle: u32) -> Option<usize> {
    let addr = FN_HANDLE_OBJ.load(Ordering::Acquire);
    if addr == 0 {
        return None;
    }
    let resolve: unsafe extern "C-unwind" fn(u32) -> usize = std::mem::transmute(addr);
    Some(resolve(handle)).filter(|&obj| plausible_ptr(obj))
}

// Edit only a disposable, independently owned source. Compose replays every
// pair via 0x1D8E120 and can silently omit one, so check both sides of it.
unsafe fn overlay(
    temp: LoadedOutfit,
    source: usize,
    base: usize,
    ped: usize,
    desired: &[u64],
    audit: &mut Audit,
) -> Option<LoadedOutfit> {
    audit.reason = "copy";
    let copy = resolve_obj(temp.0)?;
    let copy_ptr = safe_read::<usize>(copy + 0x50)?;
    let src_ptr = safe_read::<usize>(source + 0x50)?;
    if copy == source || (copy_ptr != 0 && copy_ptr == src_ptr) {
        return None;
    }
    audit.after = Worn::read_with(copy, base, ped);
    let copy_before = audit.after.clone()?;
    let before = audit.before.as_ref()?;
    if audit.rebuilt {
        audit.reason = "live-rebuild";
        if copy_before.refs != before.refs {
            return None;
        }
        take_kits(copy, |_| true)?;
        for &pair in before.clothes.iter().chain(desired) {
            call_native(NAT_EQUIP_KIT, &[temp.0 as u64, pair])?;
        }
    } else {
        if !copy_before.keeps(before) || !same_pairs(&copy_before.hair, &before.hair) {
            return None;
        }
        if same_pairs(&copy_before.hair, desired) {
            audit.reason = "ok";
            return Some(temp);
        }
        audit.reason = "equip";
        take_kits(copy, |id| {
            let cat = clothing_data::kit_category(id)
                .or_else(|| crate::clothing::metadata::kit_category(base, ped, id));
            is_hair_cat(id, cat)
        })?;
        for &pair in desired {
            outfit_apply_native(
                temp.0,
                ClothingType::Hair,
                pair as u32,
                0,
                (pair >> 32) as u32,
            )?;
        }
    }
    audit.after = Worn::read_with(copy, base, ped);
    let expected_copy = if audit.rebuilt { before } else { &copy_before };
    if !audit
        .after
        .as_ref()
        .is_some_and(|v| v.keeps_exact(expected_copy) && v.keeps(before) && v.hair == desired)
    {
        return None;
    }
    audit.reason = "compose";
    let dest = LoadedOutfit(outfit_copy_start(temp.0, copy)?);
    let result = resolve_obj(dest.0)?;
    audit.after = Worn::read_with(result, base, ped);
    if !audit
        .after
        .as_ref()
        .is_some_and(|v| v.keeps(before) && same_pairs(&v.hair, desired))
    {
        return None;
    }
    audit.reason = "ok";
    Some(dest)
}

unsafe fn stage(
    base: usize,
    ped: usize,
    character: u32,
    style: Option<(&Style, u32)>,
    original: &mut Original,
    audit: &mut Audit,
) -> Option<Pending> {
    if style.is_none() && (!original.captured || original.pairs.is_empty()) {
        audit.reason = "no-original";
        return None;
    }
    audit.reason = "source";
    let (handle, obj) = outfit_state_handle(ped)?;
    audit.before = Worn::read_with(obj, base, ped);
    let source = audit.before.clone()?;
    audit.reason = "live-read";
    let live = rendered(base, ped)?;
    audit.reason = "live-kit-missing";
    let expected = live.clothing(&source)?;
    audit.rebuilt = expected != source;
    audit.before = Some(expected.clone());
    let desired = match style {
        Some((s, wear)) => vec![s.id as u64 | ((wear as u64) << 32)],
        None => original.pairs.clone(),
    };
    audit.reason = "allocate";
    let temp = LoadedOutfit(outfit_copy_start(handle, obj)?);
    let dest = overlay(temp, obj, base, ped, &desired, audit)?;
    if style.is_some() && !original.captured && crate::sound::is_ingame() {
        let pairs = if !live.worn().hair.is_empty() {
            live.worn().hair
        } else {
            source.hair.clone()
        };
        if capture_eligible(character, &pairs, selected()) {
            original.pairs = pairs;
            original.captured = true;
            ORIGINAL_DIRTY.store(true, Ordering::Release);
        }
    }
    Some(Pending {
        dest,
        ped_id: original.ped_id,
        restore: style.is_none(),
        ticks: 0,
        readback: None,
        live,
        source,
        expected,
        desired,
    })
}

#[derive(Default)]
struct Selection(std::sync::atomic::AtomicU64);
impl Selection {
    fn for_clothing(&self) -> u64 {
        self.0.load(Ordering::Acquire)
    }
    fn accepts(&self, pair: u64, hair: &[u64]) -> bool {
        self.for_clothing() == pair && (pair == 0 || hair == [pair])
    }
    fn commit(&self, pair: u64) {
        self.0.store(pair, Ordering::Release)
    }
}

static SELECTED: Selection = Selection(std::sync::atomic::AtomicU64::new(0));
pub(super) fn selected() -> u64 {
    SELECTED.for_clothing()
}

pub(super) unsafe fn with_selected(
    handle: LoadedOutfit,
    source: usize,
    base: usize,
    ped: usize,
    pair: u64,
) -> Option<LoadedOutfit> {
    if pair == 0 {
        return Some(handle);
    }
    let mut audit = Audit {
        before: Worn::read_with(resolve_obj(handle.0)?, base, ped),
        ..Default::default()
    };
    overlay(handle, source, base, ped, &[pair], &mut audit)
}

pub(super) unsafe fn matches_selection(obj: usize, base: usize, ped: usize, pair: u64) -> bool {
    pair == selected()
        && (pair == 0
            || (Worn::read_with(obj, base, ped).is_some_and(|v| SELECTED.accepts(pair, &v.hair))
                && OUTFIT_LOAD
                    .get()
                    .and_then(|api| destination(api, obj))
                    .is_some_and(|v| SELECTED.accepts(pair, &v.hair))))
}

impl Pending {
    unsafe fn poll(&mut self, base: usize, ped: usize) -> u8 {
        let Some(api) = OUTFIT_LOAD.get() else {
            return 2;
        };
        let Some(obj) = resolve_obj(self.dest.0) else {
            return 2;
        };
        if !outfit_push_ready(outfit_state_flags(obj)) || (api.ready)(self.dest.0) == 0 {
            return 0;
        }
        let Some((_, source)) = outfit_state_handle(ped) else {
            return 2;
        };
        let Some(now) = Worn::read_with(source, base, ped) else {
            return 2;
        };
        if now != self.source
            || rendered(base, ped).as_ref() != Some(&self.live)
            || !Worn::read_with(obj, base, ped)
                .is_some_and(|v| v.keeps(&self.expected) && same_pairs(&v.hair, &self.desired))
        {
            return 3;
        }
        self.readback = destination(api, obj);
        let Some(final_state) = self.readback.as_ref() else {
            return 4;
        };
        let worn = self.live.worn();
        if !final_state.keeps(&worn) || !same_pairs(&final_state.hair, &self.desired) {
            return 5;
        }
        outfit_live_push_poll(ped, self.dest.0)
    }
}
impl State {
    fn observe_load(&mut self, loading: bool, ingame: bool) {
        let next = advance_load_generation(
            self.load_generation,
            &mut self.loading_seen,
            loading,
            ingame,
        );
        if next != self.load_generation {
            self.load_generation = next;
            self.capture_candidate = None;
        } else if loading || !ingame {
            self.capture_candidate = None;
        }
    }
    unsafe fn cancel(&mut self) {
        self.pending = None;
        PENDING.store(false, Ordering::Release);
    }
    unsafe fn clear(&mut self) {
        SELECTED.commit(0);
        self.capture_candidate = None;
        // Keep per-character original hair baselines across restores, resets
        // and ped/protagonist changes; only the active hook/style is cleared.
        if let Some(h) = self.hook.as_mut() {
            h.remove()
        }
        ACTIVE.store(
            self.hook.as_ref().is_some_and(|h| h.installed),
            Ordering::Release,
        );
    }
    unsafe fn apply(
        &mut self,
        base: usize,
        me: [u64; 2],
        character: u32,
        s: &Style,
    ) -> Result<(), &'static str> {
        if !CAP_OUTFITS.load(Ordering::Acquire)
            || refresh_outfit_snapshot(me, base).char_hash != character
        {
            return Err("character");
        }
        let (ped, ped_id) = local_ped(base).ok_or("ped")?;
        let idx = hair_slot(character).ok_or("character")?;
        let (status, wear) = hook::prepare(&mut self.hook, base, character, s)?;
        if self.originals.slots[idx].is_none() {
            self.originals.slots[idx] = Some(Original {
                captured: false,
                ped_id,
                pairs: Vec::new(),
            });
        }
        let original = self.originals.slots[idx].as_mut().unwrap();
        original.ped_id = ped_id;
        let mut audit = Audit::default();
        let dest = stage(base, ped, character, Some((s, wear)), original, &mut audit);
        report(
            character,
            s,
            status,
            &dest
                .as_ref()
                .map_or("none".into(), |_| format!("0x{:08X}/0x{wear:08X}", s.id)),
            dest.is_some(),
            &audit,
        );
        if let Some(dest) = dest {
            self.pending = Some(dest);
            PENDING.store(true, Ordering::Release);
            ACTIVE.store(true, Ordering::Release);
        } else if !active() {
            self.clear()
        }
        Ok(())
    }
}
pub unsafe fn tick(me: [u64; 2], base: usize) {
    // Capture original hair pairs for the current character early, even when
    // this module has no active custom style yet.
    capture_current(base);
    let cmd = {
        let mut queue = COMMAND.lock().unwrap();
        APPLYING.store(
            matches!(*queue, Some(Command::Apply(..))),
            Ordering::Release,
        );
        queue.take()
    };
    if cmd.is_none() && !active() && !PENDING.load(Ordering::Acquire) {
        return;
    }
    let mut st = STATE.lock().unwrap();
    let ped = local_ped(base);
    if cmd.is_some() {
        st.cancel()
    }
    match cmd {
        Some(Command::Apply(character, s)) => {
            if let Err(reason) = st.apply(base, me, character, s) {
                if matches!(
                    reason,
                    "addon-loaded" | "file-open" | "file-read" | "file-mismatch" | "asset-api"
                ) {
                    BLOCKED.store(u32::MAX, Ordering::Release)
                } else if reason == "drawable" {
                    BLOCKED.store(s.id, Ordering::Release)
                }
                log(format!("hair hook install refused:{reason}"));
                report(
                    character,
                    s,
                    &format!("refused:{reason}"),
                    "none",
                    false,
                    &Audit::default(),
                );
                if !active() {
                    st.clear()
                }
            }
        }
        Some(Command::Restore) => {
            let mut audit = Audit::default();
            let character = refresh_outfit_snapshot(me, base).char_hash;
            let pending = if let Some((ped, ped_id)) = ped {
                if let Some(idx) = hair_slot(character) {
                    st.originals.update_ped(character, ped_id);
                    if let Some(o) = st.originals.slots[idx].as_mut()
                        && o.captured
                        && !o.pairs.is_empty()
                    {
                        stage(base, ped, character, None, o, &mut audit)
                    } else {
                        None
                    }
                } else {
                    None
                }
            } else {
                None
            };
            if let Some(pending) = pending {
                st.pending = Some(pending);
                PENDING.store(true, Ordering::Release);
            } else {
                log(format!(
                    "hair restore path=source char={} push=false reason={} result=failed {}",
                    outfit_char_name(character),
                    audit.reason,
                    audit.summary()
                ));
                if selected() == 0 {
                    st.clear()
                }
            }
        }
        None => {}
    }
    APPLYING.store(false, Ordering::Release);
    if let Some(mut pending) = st.pending.take() {
        pending.ticks += 1;
        let result = match ped {
            Some((p, id)) if pending.ped_id == id => pending.poll(base, p),
            _ => 2,
        };
        if result == 0 && pending.ticks < 300 {
            st.pending = Some(pending);
            return;
        }
        PENDING.store(false, Ordering::Release);

        log(format!(
            "hair {} path=temporary push={} ticks={} reason={} resolved_before={} resolved_after={} clothes_kept={}",
            if pending.restore { "restore" } else { "stream" },
            result,
            pending.ticks,
            match result {
                1 => "ok",
                3 => "clothes-changed",
                4 => "resolved-unreadable",
                5 => "resolved-mismatch",
                0 => "timeout",
                _ => "failed",
            },
            pending.live.worn().counts(),
            pending
                .readback
                .as_ref()
                .map_or_else(|| "unknown".into(), Worn::counts),
            result == 1
        ));
        if result == 1 {
            if pending.restore {
                st.clear()
            } else {
                SELECTED.commit(pending.desired[0])
            }
            // Rebase outfit_watch so the intentional hair change does not look
            // like an external outfit rewrite on the next poll.
            outfit_watch::after_restore(base);
        } else if selected() == 0 {
            st.clear()
        }
    }
}
pub unsafe fn detach() {
    // No natives or streaming under the loader lock. The source outfit is untouched.
    STATE.lock().unwrap_or_else(|e| e.into_inner()).clear();
}
#[test]
fn reset_supersedes_queued_style() {
    request(CHAR_HASH_JASON, 0);
    use crate::core::tab::Tab;
    crate::tabs::player::TAB.reset_defaults(&mut crate::menu::Menu::fake());
    assert!(matches!(
        COMMAND.lock().unwrap().take(),
        Some(Command::Restore)
    ));
}

#[test]
fn restore_keeps_wear_and_does_not_remove_other_slots() {
    let hair = 0x44e21c90_6324c736u64;
    let mut pairs = [hair, 0xdeadbeef];
    let mut obj = [0usize; 16];
    let addr = obj.as_mut_ptr() as usize;
    unsafe {
        std::ptr::write((addr + 0x4c) as *mut u32, 2);
        std::ptr::write((addr + 0x50) as *mut usize, pairs.as_mut_ptr() as usize);
        assert_eq!(take_kits(addr, is_hair), Some(vec![hair]));
        assert_eq!(worn_pairs(addr), Some(vec![0xdeadbeef]));
    }
}

#[test]
fn exact_clothing_guard_preserves_unknown_duplicates_order_wear_and_refs() {
    let old = 0x44e21c90_6324c736;
    let npc = 0x44e21c90_00000000 | LUCIA[0].id as u64;
    let before = split(vec![9, old, 7, 9], vec![[1, 2, 3]]);
    let same = split(vec![9, 7, 9, npc], before.refs.clone());
    assert!(same.keeps_exact(&before));
    assert!(same.keeps(&before));
    // Pre-compose guard rejects reordering; post-compose guard allows 0x2774AB0
    // priority-category reordering while still enforcing exact pair multiset.
    let reordered = split(vec![7, 9, 9, npc], before.refs.clone());
    assert!(!reordered.keeps_exact(&before));
    assert!(reordered.keeps(&before));
    for pairs in [
        vec![9, 7],
        vec![9, 7, 8],
        vec![9, 7, 9 + (1 << 32)],
        vec![9, 7, 9, 8],
        vec![7, 7, 9],
    ] {
        assert!(!split(pairs.clone(), before.refs.clone()).keeps_exact(&before));
        assert!(!split(pairs, before.refs.clone()).keeps(&before));
    }
    assert!(!split(vec![9, 7, 9], vec![]).keeps(&before));
}

#[test]
fn active_style_survives_clothing_until_restore() {
    let selection = Selection::default();
    let pair = 0x44e21c90_00000000 | LUCIA[0].id as u64;
    let second = 0x44e21c90_00000000 | LUCIA[1].id as u64;
    // Inactive: every clothing action reports hair_kept=true.
    assert!(outfit_hair_kept(0, false, 0, "applied"));
    selection.commit(pair);
    for _ in 0..3 {
        let clothing = split(vec![9, 7, pair], Vec::new());
        assert!(selection.accepts(pair, &clothing.hair));
        assert!(!selection.accepts(pair, &[0x44e21c90_6324c736]));
        assert!(!selection.accepts(0, &[]));
        assert_eq!(selection.for_clothing(), pair);
        assert!(outfit_hair_kept(pair, true, pair, "applied"));
        assert!(outfit_hair_kept(pair, false, 0, "already_worn"));
        assert!(!outfit_hair_kept(pair, false, pair, "timeout"));
        assert!(!outfit_hair_kept(pair, true, second, "applied"));
    }
    // ClothingHider never hides synthetic NPC hair (category 0) or stock hair.
    let hider = crate::clothing::config::Config::default();
    assert!(!hider.hides(0));
    assert!(!hider.hides(CAT_HAIR));
    // Picking another NPC hairstyle updates selection until Restore clears it.
    selection.commit(second);
    assert_eq!(selection.for_clothing(), second);
    assert!(selection.accepts(second, &[second]));
    assert!(!selection.accepts(pair, &[pair]));
    selection.commit(0);
    assert_eq!(selection.for_clothing(), 0);
    assert!(!selection.accepts(second, &[second]));
}

#[test]
fn live_garments_replace_stale_story_pairs_and_keep_unknowns() {
    let source = split(vec![9, 0x00be8414, 0x6324c736], vec![[1, 2, 3]]);
    let story_hair = 0x11223344u32; // non-catalog hair kit identified by game category
    let mut live = Live {
        ids: vec![0x00eaf759, 0x0129c96c, story_hair],
        hair_ids: vec![story_hair],
        resolved: vec![
            (9, 0),
            (0x12340000_00eaf759, 0x1d4c528a),
            (0x44e21c90_00000000 | story_hair as u64, CAT_HAIR),
        ],
    };
    assert!(live.clothing(&source).is_none());
    live.resolved.push((0x56780000_0129c96c, 0x7b420f92));
    let actual = live.clothing(&source).unwrap();
    assert_eq!(
        actual.clothes,
        [9, 0x12340000_00eaf759, 0x56780000_0129c96c]
    );
    assert_eq!(actual.hair, source.hair);
    assert_eq!(actual.refs, source.refs);
    assert_eq!(live.worn().hair, vec![0x44e21c90_00000000 | story_hair as u64]);
    let counts = actual.counts();
    assert!(counts.contains("Pants-1D4C528A=1"), "{counts}");
    assert!(counts.contains("Socks-7B420F92=1"), "{counts}");
    assert!(!counts.contains("hair"), "{counts}");
}

#[test]
fn resolver_reads_own_wear_state_category_and_fails_closed() {
    let mut resolver = [0usize; 40];
    let addr = resolver.as_mut_ptr() as usize;
    // Row 0: own_state=99, resolved_state=17 (e.g. hat/trousers override), category=CAT_HAIR.
    // Row 1: own_state=0 -> falls back to resolved_state=19.
    let rows = [[9u32, 99, 17, CAT_HAIR, 0, 0], [7, 0, 19, 0x1d4c528a, 0, 0]];
    unsafe {
        assert!(resolved_rows(addr).is_none());
        std::ptr::write((addr + 0x114) as *mut u32, 2);
        std::ptr::write((addr + 0x118) as *mut usize, rows.as_ptr() as usize);
        assert_eq!(
            resolved_rows(addr),
            Some(vec![
                ((99u64 << 32) | 9, CAT_HAIR),
                ((19u64 << 32) | 7, 0x1d4c528a),
            ])
        );
        std::ptr::write((addr + 0x114) as *mut u32, 256);
        assert!(resolved_rows(addr).is_none());
    }
}

#[test]
fn original_hair_is_per_character_never_overwritten_and_survives_ped_change() {
    let jason_hair = [0x44E21C90_6324C736u64, 0x1133_4455_6677_8899];
    let lucia_hair = [0x44E21C90_ABCDEF01u64];
    let mut o = Originals::empty();
    assert!(!o.available(CHAR_HASH_JASON));
    assert!(!o.available(CHAR_HASH_LUCIA));
    assert!(!o.available(0x1234_5678));
    assert!(!o.capture(CHAR_HASH_JASON, 11, &[]));
    assert!(o.capture(CHAR_HASH_JASON, 11, &jason_hair));
    assert_eq!(o.restore_pairs(CHAR_HASH_JASON), Some(jason_hair.as_slice()));
    // A second capture (e.g. custom style / changed outfit) never overwrites.
    assert!(!o.capture(CHAR_HASH_JASON, 99, &[0xDEAD_BEEF]));
    assert_eq!(o.restore_pairs(CHAR_HASH_JASON), Some(jason_hair.as_slice()));
    // Per-character independence.
    assert!(!o.available(CHAR_HASH_LUCIA));
    assert!(o.capture(CHAR_HASH_LUCIA, 22, &lucia_hair));
    assert_eq!(o.restore_pairs(CHAR_HASH_LUCIA), Some(lucia_hair.as_slice()));
    assert_eq!(o.restore_pairs(CHAR_HASH_JASON), Some(jason_hair.as_slice()));
    // Ped change (protagonist switch/respawn) retains pairs and updates ped.
    o.update_ped(CHAR_HASH_JASON, 77);
    assert_eq!(o.get(CHAR_HASH_JASON).unwrap().ped_id, 77);
    assert_eq!(o.restore_pairs(CHAR_HASH_JASON), Some(jason_hair.as_slice()));
    assert_eq!(o.restore_pairs(CHAR_HASH_LUCIA), Some(lucia_hair.as_slice()));
    // Availability gating: captured baseline + no busy/queued hair operation.
    assert!(restore_available(&o, CHAR_HASH_JASON, false, false));
    assert!(!restore_available(&o, CHAR_HASH_JASON, true, false));
    assert!(!restore_available(&o, CHAR_HASH_JASON, false, true));
    assert!(!restore_available(&o, 0, false, false));
}

#[test]
fn original_hair_persistence_roundtrips_full_pairs_and_ignores_other_keys() {
    let jason_hair = [0x44E21C90_6324C736u64, 0x0000_0000_0000_0001];
    let lucia_hair = [0xFFFFFFFF_00000002u64];
    let mut o = Originals::empty();
    assert!(o.capture(CHAR_HASH_JASON, 1, &jason_hair));
    assert!(o.capture(CHAR_HASH_LUCIA, 2, &lucia_hair));
    let mut ini = String::new();
    o.patch_into(&mut ini);
    assert!(ini.contains("JasonHair = 0x44E21C906324C736,0x0000000000000001"), "{ini}");
    assert!(ini.contains("LuciaHair = 0xFFFFFFFF00000002"), "{ini}");
    let entries = vec![
        ("JasonHair".to_string(), "0x44E21C906324C736,0x0000000000000001".to_string()),
        ("LuciaHair".to_string(), "0xFFFFFFFF00000002".to_string()),
        ("Jason".to_string(), "0x1234ABCD".to_string()),
    ];
    let mut loaded = Originals::empty();
    loaded.load_entries(&entries);
    assert_eq!(loaded.restore_pairs(CHAR_HASH_JASON), Some(jason_hair.as_slice()));
    assert_eq!(loaded.restore_pairs(CHAR_HASH_LUCIA), Some(lucia_hair.as_slice()));
    // Malformed/empty entries are ignored safely.
    let mut bad = Originals::empty();
    bad.load_entries(&[
        ("JasonHair".to_string(), "not-hex".to_string()),
        ("LuciaHair".to_string(), String::new()),
    ]);
    assert!(!bad.available(CHAR_HASH_JASON));
    assert!(!bad.available(CHAR_HASH_LUCIA));
}

#[test]
fn empty_source_outfit_object_reads_cleanly_for_rebuild() {
    let obj = [0usize; 16];
    let addr = obj.as_ptr() as usize;
    unsafe {
        let w = Worn::read_with(addr, 0, 0).unwrap();
        assert!(w.clothes.is_empty() && w.hair.is_empty() && w.refs.is_empty());
    }
}

#[test]
fn capture_eligibility_rejects_loading_default_synthetic_and_selected_styles() {
    let real_look = [0x44E21C90_A0FB660Au64];
    let story_look = [0x44E21C90_78A8F1D5u64];
    let lucia_look = [0x44E21C90_8F1EA0DAu64];
    let default_look = [0x44E21C90_6324C736u64];
    assert!(capture_eligible(CHAR_HASH_JASON, &real_look, 0));
    assert!(capture_eligible(CHAR_HASH_JASON, &story_look, 0));
    assert!(capture_eligible(CHAR_HASH_JASON, &default_look, 0));
    assert!(capture_eligible(CHAR_HASH_LUCIA, &lucia_look, 0));
    assert!(!capture_eligible(0x1234_5678, &real_look, 0));
    assert!(!capture_eligible(CHAR_HASH_JASON, &[], 0));
    // A cloned NPC catalog style must never become the persisted baseline.
    let synthetic = 0x44E21C90_00000000 | JASON[0].id as u64;
    assert!(pair_is_synthetic(synthetic));
    assert!(!pair_is_synthetic(real_look[0]));
    assert!(!capture_eligible(CHAR_HASH_JASON, &[synthetic], 0));
    // A current selection is rejected even if its id is not in the catalog.
    assert!(!capture_eligible(
        CHAR_HASH_JASON,
        &[0x44E21C90_A0FB660A],
        0x44E21C90_A0FB660A
    ));
    // Mixed original + synthetic is rejected as a whole.
    assert!(!capture_eligible(
        CHAR_HASH_JASON,
        &[0x44E21C90_A0FB660A, synthetic],
        0
    ));
}

#[test]
fn load_generation_advances_only_after_loading_to_ingame() {
    let mut saw_loading = false;
    let g0 = advance_load_generation(0, &mut saw_loading, true, false);
    assert_eq!(g0, 0);
    assert!(saw_loading);
    let g1 = advance_load_generation(g0, &mut saw_loading, false, true);
    assert_eq!(g1, 1);
    assert!(!saw_loading);
    // Pause/resume without a loading screen keeps the same load generation.
    let g2 = advance_load_generation(g1, &mut saw_loading, false, false);
    assert_eq!(g2, 1);
    let g3 = advance_load_generation(g2, &mut saw_loading, false, true);
    assert_eq!(g3, 1);
    // A fresh load (save/respawn/reload) advances the generation and allows
    // the stale baseline to be refreshed from the newly loaded real look.
    let g4 = advance_load_generation(g3, &mut saw_loading, true, false);
    assert_eq!(g4, 1);
    assert!(saw_loading);
    let g5 = advance_load_generation(g4, &mut saw_loading, false, true);
    assert_eq!(g5, 2);
    // A hot-loaded module that missed the loading screen still refreshes once.
    let mut missed = false;
    assert_eq!(advance_load_generation(0, &mut missed, false, true), 1);
    assert_eq!(advance_load_generation(1, &mut missed, false, true), 1);
}

#[test]
fn stale_persisted_baseline_refreshes_to_live_original_pair() {
    let stale = [0x44E21C90_6324C736u64];
    let live = [0x44E21C90_A0FB660Au64];
    let mut originals = Originals::empty();
    originals.load_entries(&[(
        "JasonHair".to_string(),
        encode_hair_pairs(&stale),
    )]);
    assert_eq!(originals.restore_pairs(CHAR_HASH_JASON), Some(stale.as_slice()));
    assert!(!originals.available(CHAR_HASH_LUCIA));
    assert!(originals.refresh(CHAR_HASH_JASON, 0x0046_0001, &live));
    assert_eq!(originals.restore_pairs(CHAR_HASH_JASON), Some(live.as_slice()));
    assert_eq!(originals.get(CHAR_HASH_JASON).unwrap().ped_id, 0x0046_0001);
    // Refresh is per character and rejects empty/unknown targets.
    assert!(!originals.available(CHAR_HASH_LUCIA));
    assert!(originals.refresh(CHAR_HASH_LUCIA, 0x0046_0002, &[0x44E21C90_8F1EA0DA]));
    assert_eq!(
        originals.restore_pairs(CHAR_HASH_LUCIA),
        Some([0x44E21C90_8F1EA0DA].as_slice())
    );
    assert!(!originals.refresh(CHAR_HASH_JASON, 9, &[]));
    assert!(!originals.refresh(0x1234_5678, 9, &live));
    assert_eq!(originals.restore_pairs(CHAR_HASH_JASON), Some(live.as_slice()));
    // The refreshed full 64-bit pair roundtrips to disk.
    let mut ini = String::new();
    originals.patch_into(&mut ini);
    assert!(ini.contains("JasonHair = 0x44E21C90A0FB660A"), "{ini}");
    assert!(!ini.contains("6324C736"), "{ini}");
}

#[test]
fn restore_selection_matches_exact_full_64_bit_hair_pair() {
    let old = 0x44E21C90_6324C736u64;
    let live = 0x44E21C90_A0FB660Au64;
    let same_id_wrong_wear = 0x1122_3344_A0FB660Au64;
    assert_ne!(old, live);
    assert_ne!(live, same_id_wrong_wear);
    assert!(!same_pairs(&[old], &[live]));
    assert!(!same_pairs(&[live], &[same_id_wrong_wear]));
    assert!(same_pairs(&[live], &[live]));
    let selection = Selection::default();
    selection.commit(live);
    assert!(selection.accepts(live, &[live]));
    assert!(!selection.accepts(live, &[same_id_wrong_wear]));
    assert!(!selection.accepts(old, &[old]));
}
