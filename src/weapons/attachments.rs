//! Attachment changes run on the script fiber. No engine pointers cross ticks.
use super::*;
#[path = "build.rs"]
pub mod build;
use crate::weapons::finish_meta;
use crate::weapons::data::{Component, COMPONENTS, FOREGRIP, HANDGUARD};
use std::io::{Read, Seek, SeekFrom};

const ENTITY: usize = 0x1d89d0;
const OBJECT: usize = 0x4f39fd0;
const ADD: usize = 0x2551070;
const REMOVE: usize = 0x2551150;
const SUBMIT: usize = 0x3b16cb0;
// 0x534050 sets object+0x205a bit 2 and calls 0x10197f0(manager, object)
// only when 0x1018570 reports a change. The object tick 0x3b16810 only
// rebuilds the weapon model when that bit is set.
const REFRESH_QUEUE: usize = 0x10197f0;
const REFRESH_GLOBAL: usize = 0xab760a0;
const OBJECT_REFRESH_FLAGS: usize = 0x205a;
const OBJECT_REFRESH_BIT: u8 = 0x02;

// Build 1.0.2.1 .text starts at RVA 1000, raw offset 400. Hold the
// validated file open while the addresses are usable. Never read live code.
static IMAGE: std::sync::OnceLock<Option<std::fs::File>> = std::sync::OnceLock::new();
unsafe fn checked_image(base: usize) -> Option<std::fs::File> {
    use std::os::windows::ffi::OsStringExt;
    let mut path = [0u16; 4096];
    let n = GetModuleFileNameW(Some(HMODULE(base as _)), &mut path) as usize;
    if n == 0 || n >= path.len() {
        return None;
    }
    let mut file = std::fs::File::open(std::ffi::OsString::from_wide(&path[..n])).ok()?;
    for (rva, sig) in [
        (RVA_WEAPON_MANAGER, PROLOGUE_WEAPON_MANAGER),
        (RVA_CURRENT_WEAPON, PROLOGUE_CURRENT_WEAPON),
        (RVA_WEAPON_FROM_SLOT, PROLOGUE_WEAPON_FROM_SLOT),
        (
            ENTITY,
            [
                0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83,
                0xec, 0x38,
            ],
        ),
        (
            OBJECT,
            [
                0x89, 0xc8, 0x25, 0x00, 0x00, 0x3e, 0x00, 0x3d, 0x00, 0x00, 0x08, 0x00, 0x75, 0x3a,
                0x81, 0xe1,
            ],
        ),
        (
            ADD,
            [
                0x56, 0x57, 0x53, 0x4c, 0x8b, 0x0d, 0x0e, 0x1f, 0x3d, 0x08, 0x89, 0xd0, 0x4d, 0x85,
                0xc9, 0x0f,
            ],
        ),
        (
            REMOVE,
            [
                0x56, 0x57, 0x53, 0x4c, 0x8b, 0x0d, 0x2e, 0x1e, 0x3d, 0x08, 0x89, 0xd0, 0x4d, 0x85,
                0xc9, 0x0f,
            ],
        ),
        (
            SUBMIT,
            [
                0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x20, 0x8b, 0x05, 0x6f, 0x1e, 0x2f, 0x03, 0x65,
                0x4c, 0x8b,
            ],
        ),
        (
            REFRESH_QUEUE,
            [
                0x48, 0x89, 0xd0, 0x48, 0x8b, 0x15, 0xde, 0x17, 0x99, 0x08, 0x48, 0x2b, 0x02, 0x44,
                0x8b, 0x42,
            ],
        ),
    ] {
        if rva + 16 > IMAGE_SIZE.load(Ordering::Acquire) {
            return None;
        }
        let mut bytes = [0u8; 16];
        file.seek(SeekFrom::Start((rva - 0xc00) as u64)).ok()?;
        file.read_exact(&mut bytes).ok()?;
        if bytes != sig {
            return None;
        }
    }
    Some(file)
}
pub fn supported() -> bool {
    matches!(IMAGE.get(), Some(Some(_)))
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct View {
    pub hash: u32,
    pub bits: u64,
}
pub fn part_name(hash: u32) -> &'static str {
    COMPONENTS.iter().find(|c| c.hash == hash).map_or("None", |c| c.name)
}
impl View {
    // Suppressors and other muzzle devices share a mount but have separate pages.
    pub fn fitted(self, group: usize, slot: u32) -> u32 {
        self.choices().iter().enumerate().find_map(|(p, &i)| {
            let c = &COMPONENTS[i];
            (self.bits & (1 << p) != 0 && c.slot == slot
                && crate::weapons::data::group_of(c) == group).then_some(c.hash)
        }).unwrap_or(0)
    }

    pub fn choices(self) -> &'static [usize] {
        WEAPONS
            .iter()
            .find(|w| w.hash == self.hash)
            .map_or(&[], |w| w.attachments)
    }
}
type Readback = (View, Option<usize>);
static VIEW: Mutex<Readback> = Mutex::new((View { hash: 0, bits: 0 }, None));
/// Last live component list read back from the game for the log line.
static LAST_LIVE: Mutex<String> = Mutex::new(String::new());
pub fn view() -> View {
    readback().0
}
pub fn readback() -> Readback {
    *VIEW.lock().unwrap()
}
#[derive(Clone, Copy, PartialEq)]
pub enum Action {
    Build(build::Build),
    Kit,
    Strip,
    All,
    Toggle(u32),
    Finish(usize),
    // Keep the intended change through the asynchronous toggle for one readback log.
    Cycle { group: usize, slot: u32, right: bool, from: u32, to: u32 },
    /// Fit the part if the slot is not already holding it (Auto Suppressor).
    Ensure(u32),
}
static AUTO: AtomicBool = AtomicBool::new(false);
/// Pending auto attach: (weapon, part, ticks left). Waits until the weapon is held.
static PENDING: Mutex<Option<(u32, u32, u32)>> = Mutex::new(None);
pub fn auto_suppressor(on: bool) {
    if AUTO.swap(on, Ordering::AcqRel) != on {
        log(format!("Weapon attach: action=auto_suppressor_setting weapon=0x00000000 part=0x00000000 result={}", if on { "on" } else { "off" }));
    }
}
/// Called after the menu gave a weapon: queue its suppressor if it has one.
pub fn queue_auto(hash: u32) {
    if !AUTO.load(Ordering::Acquire) {
        return;
    }
    if let Some(part) = crate::weapons::data::suppressor(hash) {
        *PENDING.lock().unwrap() = Some((hash, part, 300));
    }
}
static REQUEST: Mutex<Option<(u32, Action)>> = Mutex::new(None);
static FULL: AtomicBool = AtomicBool::new(false);
pub fn request(hash: u32, action: Action) {
    *REQUEST.lock().unwrap() = Some((hash, action))
}
pub fn fully(on: bool) {
    if FULL.swap(on, Ordering::AcqRel) != on {
        if on {
            request(0, Action::All)
        } else {
            log("Weapon attach: action=fully_off weapon=0x00000000 comp=0x00000000 path=setting before=1 after=0 ok=true".to_string())
        }
    }
}

/// Clears queued attachment work so a reset cannot apply an older kit/auto-suppressor request.
pub fn reset_pending() {
    build::cancel();
    *REQUEST.lock().unwrap_or_else(|e| e.into_inner()) = None;
    *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

#[derive(Clone, Copy, PartialEq)]
struct Target {
    entity_id: u32,
    object: usize,
    weapon: usize,
    hash: u32,
}
unsafe fn ptr(a: usize) -> Option<usize> {
    read_ptr(a).filter(|p| plausible_ptr(*p))
}

// 6C11E0 uses the same primary lookup for carried slots as 50975B0
// does for the held weapon. Reject its inventory-only fallback.
unsafe fn resolve(base: usize, entry: usize) -> Option<Target> {
    let owner = ptr(entry)?;
    read_u32(owner + OFF_ENTITY_ID)?;
    read_ptr(entry + 0x80)?;
    let entity: unsafe extern "C-unwind" fn(usize, usize) -> usize =
        core::mem::transmute(base + ENTITY);
    let ent = entity(entry + 0x80, owner);
    if !plausible_ptr(ent) {
        return None;
    }
    let id = read_u32(ent + OFF_ENTITY_ID)?;
    if id & 0x3e0000 != 0x80000 || id & 0x1ffff == 0x1ffff {
        return None;
    }
    let object_fn: unsafe extern "C-unwind" fn(u32) -> usize = core::mem::transmute(base + OBJECT);
    let object = object_fn(id);
    if !plausible_ptr(object) {
        return None;
    }
    let weapon = ptr(object + 0x1f08)?;
    let from_slot: unsafe extern "C-unwind" fn(usize) -> usize =
        core::mem::transmute(base + RVA_WEAPON_FROM_SLOT);
    if from_slot(entry) != weapon {
        return None;
    }
    let hash = read_u32(weapon + 0x10)?;
    let index = WEAPONS.iter().position(|w| w.hash == hash)?;
    weapon_valid(index).then_some(Target {
        entity_id: id,
        object,
        weapon,
        hash,
    })
}

type List = Vec<(u32, u32)>;
unsafe fn installed(t: Target) -> Option<List> {
    // 10187BC compares the effective build at +40 against the newly
    // assembled components. +1C0 is the input list, which can differ.
    components(t, 0x40)
}
unsafe fn components(t: Target, offset: usize) -> Option<List> {
    if ptr(t.object + 0x1f08)? != t.weapon {
        return None;
    }
    let head = t.weapon + offset;
    let n = read_u32(head + 4)?;
    if n > 40 || read_u32(head)? != 40 {
        return None;
    }
    let mut list = Vec::new();
    for i in 0..n as usize {
        let info = ptr(head + 8 + i * 8)?;
        let hash = read_u32(info + 0x20)?;
        let slot = read_u32(ptr(info + 0x10)? + 12)?;
        if hash == 0 || slot == 0 {
            return None;
        }
        list.push((slot, hash))
    }
    (read_u32(head + 4)? == n).then_some(list)
}
fn snapshot(hash: u32, list: &List) -> View {
    let mut v = View { hash, bits: 0 };
    let choices = v.choices();
    debug_assert!(choices.len() <= 64, "attachment bitmask overflow");
    for (i, &idx) in choices.iter().enumerate() {
        let c = &COMPONENTS[idx];
        if list.contains(&(c.slot, c.hash)) {
            v.bits |= 1 << i
        }
    }
    v
}

use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq)]
struct Plan {
    changes: Vec<(u32, u32, u32)>,
    required: Vec<u32>,
    removed: Vec<u32>,
}

fn slot_of_hash(h: u32) -> Option<u32> {
    COMPONENTS.iter().find(|c| c.hash == h).map(|c| c.slot)
}
fn choices_for(hash: u32) -> &'static [usize] {
    View { hash, bits: 0 }.choices()
}
fn slot_choices(hash: u32, slot: u32) -> Vec<&'static Component> {
    let mut out = Vec::new();
    for &i in choices_for(hash) {
        let c = &COMPONENTS[i];
        if c.slot == slot && !out.iter().any(|x: &&Component| x.hash == c.hash) {
            out.push(c);
        }
    }
    out
}
fn stock_for(hash: u32, slot: u32) -> u32 {
    crate::weapons::data::stock_part(hash, slot)
}
fn is_choice(hash: u32, slot: u32, id: u32) -> bool {
    choices_for(hash).iter().any(|&i| COMPONENTS[i].slot == slot && COMPONENTS[i].hash == id)
}
/// A slot may be changed when empty, factory standard, or one of our choices.
fn slot_mutable(hash: u32, slot: u32, old: u32) -> bool {
    old == 0 || old == stock_for(hash, slot) || is_choice(hash, slot, old)
}
fn to_map(list: &List) -> BTreeMap<u32, u32> {
    let mut m = BTreeMap::new();
    for &(slot, h) in list {
        m.insert(slot, h);
    }
    m
}
fn clause_ok(cl: &crate::weapons::data::Clause, map: &BTreeMap<u32, u32>) -> bool {
    for &p in cl.parts {
        let Some(slot) = slot_of_hash(p) else { return false };
        if map.get(&slot).copied().unwrap_or(0) != p {
            return false;
        }
    }
    for &s in cl.slots {
        if map.get(&s).copied().unwrap_or(0) == 0 {
            return false;
        }
    }
    true
}
fn rules_ok(weapon: u32, part: u32, map: &BTreeMap<u32, u32>) -> bool {
    let cls = crate::weapons::data::rules(weapon, part);
    cls.is_empty() || cls.iter().any(|cl| clause_ok(cl, map))
}
fn set_slot_raw(weapon: u32, map: &mut BTreeMap<u32, u32>, slot: u32, new: u32) -> Result<(), &'static str> {
    let old = map.get(&slot).copied().unwrap_or(0);
    if old == new {
        return Ok(());
    }
    if !slot_mutable(weapon, slot, old) {
        return Err("locked_slot");
    }
    if new == 0 {
        map.remove(&slot);
    } else {
        map.insert(slot, new);
    }
    Ok(())
}
fn ensure_requirements(
    weapon: u32,
    part: u32,
    map: &mut BTreeMap<u32, u32>,
    required: &mut Vec<u32>,
    visiting: &mut Vec<u32>,
) -> Result<(), &'static str> {
    if visiting.contains(&part) {
        return Ok(());
    }
    let cls = crate::weapons::data::rules(weapon, part);
    if cls.is_empty() || cls.iter().any(|cl| clause_ok(cl, map)) {
        return Ok(());
    }
    visiting.push(part);
    let mut last = "requirement_failed";
    let mut ok = false;
    for cl in cls {
        let mut trial = map.clone();
        let mut reqs = required.clone();
        let res = (|| -> Result<(), &'static str> {
            for &p in cl.parts {
                if p == part {
                    continue;
                }
                let Some(slot) = slot_of_hash(p) else { return Err("parent_missing") };
                if trial.get(&slot).copied().unwrap_or(0) == p {
                    continue;
                }
                if !is_choice(weapon, slot, p) && stock_for(weapon, slot) != p {
                    return Err("parent_unavailable");
                }
                set_slot_raw(weapon, &mut trial, slot, p)?;
                if !reqs.contains(&p) {
                    reqs.push(p);
                }
                ensure_requirements(weapon, p, &mut trial, &mut reqs, visiting)?;
            }
            for &s in cl.slots {
                if trial.get(&s).copied().unwrap_or(0) != 0 {
                    continue;
                }
                let mut pick = stock_for(weapon, s);
                if pick == 0 {
                    if let Some(c) = slot_choices(weapon, s).first() {
                        pick = c.hash;
                    }
                }
                if pick == 0 {
                    return Err("parent_slot_unavailable");
                }
                set_slot_raw(weapon, &mut trial, s, pick)?;
                if !reqs.contains(&pick) {
                    reqs.push(pick);
                }
                ensure_requirements(weapon, pick, &mut trial, &mut reqs, visiting)?;
            }
            if !clause_ok(cl, &trial) {
                return Err("requirement_failed");
            }
            Ok(())
        })();
        if res.is_ok() {
            *map = trial;
            *required = reqs;
            ok = true;
            break;
        }
        if let Err(e) = res {
            last = e;
        }
    }
    visiting.pop();
    if ok { Ok(()) } else { Err(last) }
}
fn remove_component(weapon: u32, map: &mut BTreeMap<u32, u32>, slot: u32, h: u32, removed: &mut Vec<u32>) {
    let stock = stock_for(weapon, slot);
    let new = if stock != h && (stock == 0 || rules_ok(weapon, stock, map)) {
        stock
    } else {
        0
    };
    if new == 0 {
        map.remove(&slot);
    } else {
        map.insert(slot, new);
    }
    if !removed.contains(&h) {
        removed.push(h);
    }
}
/// Remove fitted parts whose requirements are not met anymore (dependants of a
/// removed or replaced parent). Protected part is kept.
fn prune_invalid(weapon: u32, map: &mut BTreeMap<u32, u32>, protected: Option<u32>, removed: &mut Vec<u32>) -> bool {
    for _ in 0..64 {
        let mut changed = false;
        let entries: Vec<(u32, u32)> = map.iter().map(|(&s, &h)| (s, h)).collect();
        for (slot, h) in entries {
            if Some(h) == protected || map.get(&slot).copied().unwrap_or(0) != h {
                continue;
            }
            if !rules_ok(weapon, h, map) {
                remove_component(weapon, map, slot, h, removed);
                changed = true;
            }
        }
        if !changed {
            return true;
        }
    }
    true
}
fn settle_kit(weapon: u32, map: &mut BTreeMap<u32, u32>, required: &mut Vec<u32>, removed: &mut Vec<u32>) -> bool {
    for _ in 0..128 {
        let entries: Vec<(u32, u32)> = map.iter().map(|(&s, &h)| (s, h)).collect();
        let mut acted = false;
        for (slot, h) in entries {
            if map.get(&slot).copied().unwrap_or(0) != h || rules_ok(weapon, h, map) {
                continue;
            }
            let mut trial = map.clone();
            let mut req = Vec::new();
            if ensure_requirements(weapon, h, &mut trial, &mut req, &mut Vec::new()).is_ok()
                && rules_ok(weapon, h, &trial)
            {
                *map = trial;
                for r in req {
                    if !required.contains(&r) {
                        required.push(r);
                    }
                }
            } else {
                remove_component(weapon, map, slot, h, removed);
            }
            acted = true;
            break;
        }
        if !acted {
            return true;
        }
    }
    false
}

pub(crate) fn simulate(hash: u32, list: &List, action: Action) -> Option<(List, Vec<u32>, Vec<u32>)> {
    let result = plan(hash, list, action)?;
    let mut fitted = to_map(list);
    for (slot, _, part) in result.changes {
        if part == 0 {
            fitted.remove(&slot);
        } else {
            fitted.insert(slot, part);
        }
    }
    Some((fitted.into_iter().collect(), result.required, result.removed))
}

fn plan(hash: u32, list: &List, action: Action) -> Option<Plan> {
    let choices = choices_for(hash);
    if choices.is_empty() && !matches!(action, Action::Finish(_) | Action::Build(_)) {
        return None;
    }
    let before = to_map(list);
    let mut map = before.clone();
    let mut required = Vec::new();
    let mut removed = Vec::new();
    match action {
        Action::Build(draft) => draft.overlay(hash, &mut map)?,
        Action::Cycle { group, slot, from, to, .. } => {
            if snapshot(hash, list).fitted(group, slot) != from {
                return None;
            }
            return plan(hash, list, Action::Toggle(if to == 0 { from } else { to }));
        }
        Action::Finish(index) => {
            if !finish_meta::supported(hash) || index >= finish_meta::COUNT {
                return None;
            }
            for (slot, part) in finish_meta::components(hash, index) {
                if part == 0 {
                    map.remove(&slot);
                } else {
                    map.insert(slot, part);
                }
            }
        }
        Action::Strip => {
            let mut seen = Vec::new();
            for &i in choices {
                let c = &COMPONENTS[i];
                if seen.contains(&c.slot) {
                    continue;
                }
                seen.push(c.slot);
                let stock = stock_for(hash, c.slot);
                let old = map.get(&c.slot).copied().unwrap_or(0);
                if old == stock || !slot_mutable(hash, c.slot, old) {
                    continue;
                }
                set_slot_raw(hash, &mut map, c.slot, stock).ok()?;
            }
            prune_invalid(hash, &mut map, None, &mut removed);
        }
        Action::Toggle(h) | Action::Ensure(h) => {
            let c = choices
                .iter()
                .map(|&i| &COMPONENTS[i])
                .find(|c| c.hash == h)?;
            let old = map.get(&c.slot).copied().unwrap_or(0);
            let ensure = matches!(action, Action::Ensure(_));
            let target = if !ensure && old == h {
                stock_for(hash, c.slot)
            } else {
                h
            };
            if !slot_mutable(hash, c.slot, old) {
                return None;
            }
            if old != target {
                if target == 0 {
                    map.remove(&c.slot);
                } else {
                    map.insert(c.slot, target);
                }
            }
            if target == h {
                ensure_requirements(hash, h, &mut map, &mut required, &mut Vec::new()).ok()?;
            }
            let protect = if map.get(&c.slot).copied().unwrap_or(0) == h {
                Some(h)
            } else {
                None
            };
            prune_invalid(hash, &mut map, protect, &mut removed);
            if protect == Some(h) && !rules_ok(hash, h, &map) {
                return None;
            }
        }
        Action::Kit | Action::All => {
            let mut seen = Vec::new();
            for &i in choices {
                let c = &COMPONENTS[i];
                if seen.contains(&c.slot) {
                    continue;
                }
                seen.push(c.slot);
                let old = map.get(&c.slot).copied().unwrap_or(0);
                let stock = stock_for(hash, c.slot);
                if old != stock || !slot_mutable(hash, c.slot, old) {
                    continue;
                }
                let mut target = 0;
                if c.slot == 0x853E480B {
                    if let Some(sh) = crate::weapons::data::suppressor(hash) {
                        if is_choice(hash, c.slot, sh) {
                            target = sh;
                        }
                    }
                }
                if target == 0 {
                    for d in slot_choices(hash, c.slot) {
                        if d.hash != stock {
                            target = d.hash;
                            break;
                        }
                    }
                }
                if target == 0 {
                    if let Some(d) = slot_choices(hash, c.slot).first() {
                        target = d.hash;
                    }
                }
                if target == 0 || target == stock {
                    continue;
                }
                map.insert(c.slot, target);
            }
            if !settle_kit(hash, &mut map, &mut required, &mut removed) {
                return None;
            }
        }
    }
    let mut changes = Vec::new();
    let mut slots: Vec<u32> = before.keys().chain(map.keys()).copied().collect();
    slots.sort();
    slots.dedup();
    for slot in slots {
        let old = before.get(&slot).copied().unwrap_or(0);
        let new = map.get(&slot).copied().unwrap_or(0);
        if old != new {
            changes.push((slot, old, new));
        }
    }
    if changes.is_empty() && matches!(action, Action::Toggle(_)) {
        return None;
    }
    Some(Plan { changes, required, removed })
}

// Save only a foregrip pruned during a guard change. No engine pointer survives
// the action. An empty rail is a valid factory configuration, including on Duke.
#[derive(Clone, Copy, Default)]
struct RailMemory {
    owner: Option<(u32, u32)>,
    grip: Option<u32>,
}
static RAIL: Mutex<RailMemory> = Mutex::new(RailMemory { owner: None, grip: None });

impl RailMemory {
    fn prepare(&mut self, entity: u32, hash: u32, before: &List, action: Action) -> Option<Plan> {
        let mut result = plan(hash, before, action)?;
        let owner = Some((entity, hash));
        if self.owner != owner {
            self.owner = owner;
            self.grip = None;
        }
        if matches!(action, Action::Strip | Action::All | Action::Kit | Action::Build(_)) {
            self.grip = None;
            return Some(result);
        }
        let guard_changed = result.changes.iter().any(|c| c.0 == HANDGUARD);
        if let Some(&(_, old, new)) = result.changes.iter().find(|c| c.0 == FOREGRIP) {
            self.grip = (guard_changed && new == 0 && result.removed.contains(&old)
                && is_choice(hash, FOREGRIP, old)).then_some(old);
        } else if before.iter().any(|c| c.0 == FOREGRIP) {
            self.grip = None;
        } else if guard_changed {
            if let Some(grip) = self.grip {
                let mut fitted = to_map(before);
                for &(slot, _, part) in &result.changes {
                    if part == 0 { fitted.remove(&slot); } else { fitted.insert(slot, part); }
                }
                // Validate against the final guard without forcing a different parent.
                if fitted.contains_key(&HANDGUARD) && rules_ok(hash, grip, &fitted) {
                    result.changes.push((FOREGRIP, 0, grip));
                    result.required.push(grip);
                    self.grip = None;
                }
            }
        }
        Some(result)
    }
}

// 4ABDAB0 and 4AA4E60 build two inline lists. 1018CDE processes
// removals before 101859D adds replacements, including magazine swaps.
fn verified(plan: &Plan, after: &List) -> bool {
    plan.changes.iter().all(|&(s, _, new)| after.iter().find(|p| p.0 == s).map_or(0, |p| p.1) == new)
}
unsafe fn submit_checked(base: usize, entry: usize, t: Target, before: &List, input: List, result: &Plan) -> Option<(List, Refresh)> {
    let changes = &result.changes;
    let mut delta = [0usize; 82];
    delta[0] = 40;
    delta[41] = 40;
    let extra = changes
        .iter()
        .filter(|(slot, _, new)| *new != 0 && !input.iter().any(|p| p.0 == *slot))
        .count();
    if input.len() + extra > 40 || before.len() + changes.iter().filter(|x| x.1 == 0).count() > 40 {
        return None;
    }
    for &(slot, old, new) in changes {
        if input.iter().any(|&(s, id)| s == slot && id != old) {
            return None;
        }
        for (rva, hash, index) in [(ADD, new, 0), (REMOVE, old, 41)] {
            if hash == 0 {
                continue;
            }
            let count = delta[index] >> 32;
            if count >= 40 { return None; }
            let append: unsafe extern "C-unwind" fn(*mut usize, u32) =
                core::mem::transmute(base + rva);
            append(delta.as_mut_ptr(), hash);
            if delta[index] >> 32 != count + 1 {
                return None;
            }
            // 2551070 resolves through the live component info table.
            let info = delta[index + count + 1];
            if !plausible_ptr(info)
                || read_u32(info + 0x20)? != hash
                || read_u32(ptr(info + 0x10)? + 12)? != slot
            {
                return None;
            }
        }
    }
    if resolve(base, entry)? != t || installed(t)? != *before || components(t, 0x1c0)? != input {
        return None;
    }
    let mut refresh = Refresh::None;
    if !changes.is_empty() {
        let submit: unsafe extern "C-unwind" fn(usize, *const usize) =
            core::mem::transmute(base + SUBMIT);
        submit(t.object, delta.as_ptr());
        refresh = ensure_refresh(base, t.object);
    }
    if resolve(base, entry)? != t {
        return None;
    }
    let after = installed(t)?;
    Some((after, refresh))
}
unsafe fn apply(base: usize, entry: usize, t: Target, action: Action) -> Option<Readback> {
    let before = installed(t)?;
    let input = components(t, 0x1c0)?;
    let mut rail = *RAIL.lock().unwrap();
    let result = rail.prepare(t.entity_id, t.hash, &before, action)?;
    let (mut after, refresh) = submit_checked(base, entry, t, &before, input, &result)?;
    if let Action::Build(draft) = action {
        if !draft.matches(t.hash, &after) || !verified(&result, &after) {
            // Revalidate the entity and both component lists on rollback too.
            let restored = build::rollback(&result, &after).and_then(|undo| {
                submit_checked(base, entry, t, &after, components(t, 0x1c0)?, &undo)
            });
            if let Some((live, _)) = restored { after = live; }
            log(format!("weapons: action=preset_rollback weapon=0x{:08X} restored={}", t.hash, to_map(&after)==to_map(&before)));
            report(t.hash,action,"mismatch",snapshot(t.hash,&before).bits,snapshot(t.hash,&after).bits,false,Some(&result),&after,refresh);
            return None;
        }
    }
    *LAST_LIVE.lock().unwrap() = after
        .iter()
        .map(|(s, h)| format!("0x{s:08X}:0x{h:08X}"))
        .collect::<Vec<_>>()
        .join(",");
    let v = snapshot(t.hash, &after);
    let ok = verified(&result, &after);
    if ok {
        *RAIL.lock().unwrap() = rail;
    }
    report(
        t.hash,
        action,
        "entity",
        snapshot(t.hash, &before).bits,
        v.bits,
        ok,
        Some(&result),
        after.as_slice(),
        refresh,
    );
    Some((v, finish_meta::readback(t.hash, &after)))
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Refresh {
    None,
    GameQueued,
    Forced,
    NoFlag,
    NoQueue,
}

impl Refresh {
    fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::GameQueued => "game_queued",
            Self::Forced => "forced_requeue",
            Self::NoFlag => "flag_unreadable",
            Self::NoQueue => "queue_unavailable",
        }
    }
}

fn needs_forced_refresh(flags: u8) -> bool {
    flags & OBJECT_REFRESH_BIT == 0
}

/// The submit path (`0x534050`) only sets the object rebuild bit and queues
/// `0x10197f0` when `0x1018570` returns true. If that did not happen, force
/// the bit and queue the same manager entry so `0x3b16810` rebuilds the model.
unsafe fn ensure_refresh(base: usize, object: usize) -> Refresh {
    let flags_addr = object + OBJECT_REFRESH_FLAGS;
    let mut flags = [0u8; 1];
    if !safe_read_bytes(flags_addr, &mut flags) {
        return Refresh::NoFlag;
    }
    if !needs_forced_refresh(flags[0]) {
        return Refresh::GameQueued;
    }
    let queue: unsafe extern "C-unwind" fn(usize, usize) =
        core::mem::transmute(base + REFRESH_QUEUE);
    let manager = ptr(base + REFRESH_GLOBAL)
        .and_then(|g| ptr(g + 0x440))
        .and_then(|m| ptr(m + 0x230));
    let Some(manager) = manager else {
        return Refresh::NoQueue;
    };
    core::ptr::write_volatile(flags_addr as *mut u8, flags[0] | OBJECT_REFRESH_BIT);
    queue(manager, object);
    let mut after = [0u8; 1];
    if safe_read_bytes(flags_addr, &mut after) && !needs_forced_refresh(after[0]) {
        Refresh::Forced
    } else {
        Refresh::NoFlag
    }
}
fn report(
    hash: u32,
    action: Action,
    path: &str,
    before: u64,
    after: u64,
    ok: bool,
    plan: Option<&Plan>,
    live: &[(u32, u32)],
    refresh: Refresh,
) {
    let required = plan.map(|p| p.required.as_slice()).unwrap_or(&[]);
    let removed = plan.map(|p| p.removed.as_slice()).unwrap_or(&[]);
    let req = if required.is_empty() {
        "none".to_string()
    } else {
        required.iter().map(|h| format!("0x{h:08X}")).collect::<Vec<_>>().join(",")
    };
    let rem = if removed.is_empty() {
        "none".to_string()
    } else {
        removed.iter().map(|h| format!("0x{h:08X}")).collect::<Vec<_>>().join(",")
    };
    let live_s = live
        .iter()
        .map(|(s, h)| format!("0x{s:08X}:0x{h:08X}"))
        .collect::<Vec<_>>()
        .join(",");
    let refresh_s = refresh.as_str();
    let detail = || format!(
        "weapon=0x{hash:08X} required={req} removed={rem} path={path} refresh={refresh_s} before=0x{before:X} after=0x{after:X} live=[{live_s}]"
    );
    let (name, id) = match action {
        Action::Build(_) => ("preset", 0),
        Action::All => ("fully", 0),
        Action::Kit => ("kit", 0),
        Action::Strip => ("strip", 0),
        Action::Finish(index) => {
            let detail = detail();
            let actual = if path == "no_entity" { None } else { finish_meta::readback(hash, live) };
            let result = if ok && actual == Some(index) { "ok" } else { "fail" };
            let value = actual.map_or("unknown".to_string(), |i| i.to_string());
            log(format!("weapons: action=finish source=components index={index} result={result} readback={value} {detail}"));
            return;
        }
        Action::Cycle { group, slot, right, from, to } => {
            let detail = detail();
            let actual = View { hash, bits: after }.fitted(group, slot);
            log(format!(
                "Weapon attach: action=cycle slot={} dir={} from={} to={} result={} readback={} {detail}",
                crate::weapons::data::slot_name(group, slot), if right { "right" } else { "left" },
                part_name(from), part_name(to), if ok && actual == to { "ok" } else { "fail" },
                if path == "no_entity" { "Unknown" } else { part_name(actual) },
            ));
            return;
        }
        Action::Toggle(h) => ("toggle", h),
        Action::Ensure(_) => return, // logged once by tick as auto_suppressor
    };
    let slot = slot_of_hash(id).unwrap_or(0);
    log(format!(
        "Weapon attach: action={name} weapon=0x{hash:08X} part=0x{id:08X} slot=0x{slot:08X} required={req} removed={rem} path={path} refresh={refresh_s} before=0x{before:X} after=0x{after:X} live=[{live_s}] ok={ok} name={:?}",
        COMPONENTS.iter().find(|c| c.hash == id).map_or("none", |c| c.name)
    ));
}
unsafe fn update(base: usize, req: Option<(u32, Action)>) -> Option<(Readback, bool)> {
    let (_, id) = local_ped(base)?;
    let manager: unsafe extern "C-unwind" fn(u32) -> usize =
        core::mem::transmute(base + RVA_WEAPON_MANAGER);
    let mgr = manager(id);
    if !plausible_ptr(mgr) {
        return None;
    }
    let count = read_u16(mgr + OFF_MANAGER_SLOT_COUNT)? as usize;
    if count > 32 {
        return None;
    }
    let mut index = [255];
    if !safe_read_bytes(mgr + OFF_WEAPON_MANAGER_CURRENT + 0x88, &mut index) {
        return None;
    }
    let all = matches!(req, Some((_, Action::All)));
    let mut v = Readback::default();
    let mut fitted = Vec::new();
    let mut handled = false;
    let mut seen = Vec::new();
    for i in 0..count {
        let held = i == index[0] as usize;
        if !held && !all {
            continue;
        }
        let Some(entry) = ptr(ptr(mgr + OFF_MANAGER_SLOTS)? + 8 * i) else {
            continue;
        };
        let Some(t) = resolve(base, entry) else {
            continue;
        };
        if seen.contains(&t.weapon) {
            continue;
        }
        seen.push(t.weapon);
        if held {
            if current_weapon(id) != t.weapon {
                continue;
            }
            if let Some(list) = installed(t) {
                v = (snapshot(t.hash, &list), finish_meta::readback(t.hash, &list));
                fitted = list;
            }
        }
        if let Some((hash, a)) = req {
            if !all && hash != t.hash {
                continue;
            }
            if all
                && (View {
                    hash: t.hash,
                    bits: 0,
                })
                .choices()
                .is_empty()
            {
                continue;
            }
            if matches!(a, Action::Build(_)) && v.0.hash != hash { continue; }
            handled = true;
            match apply(base, entry, t, a) {
                Some(after) if held => v = after,
                Some(_) => (),
                None if matches!(a, Action::Build(_)) => v = Readback::default(),
                None if matches!(a, Action::Cycle { .. } | Action::Finish(_)) => {
                    let path = if v.0.hash == t.hash { "rejected" } else { "no_entity" };
                    report(t.hash, a, path, v.0.bits, v.0.bits, false, None, &fitted, Refresh::None);
                }
                None => report(t.hash, a, "rejected", 0, 0, false, None, &[], Refresh::None),
            }
        }
    }
    Some((v, handled))
}
pub(super) unsafe fn tick(base: usize, frame: u32) {
    IMAGE.get_or_init(|| {
        let image = checked_image(base);
        log(format!("Weapon attach: action=init weapon=0x00000000 comp=0x00000000 path=file before=0 after={} ok={}", image.is_some() as u8, image.is_some()));
        image
    });
    if build::tick(base) || !supported() { return; }
    let mut req = REQUEST.lock().unwrap().take();
    let mut auto = None;
    if req.is_none() {
        auto = *PENDING.lock().unwrap();
        req = auto.map(|(w, p, _)| (w, Action::Ensure(p)));
    }
    if req.is_none() && frame % 12 != 0 {
        return;
    }
    let ((v, finish), handled) = update(base, req).unwrap_or_default();
    if let Some((w, p, left)) = auto {
        let have = v.hash == w && v.choices().iter().position(|&i| COMPONENTS[i].hash == p).is_some_and(|b| v.bits & (1 << b) != 0);
        if have || left <= 1 {
            *PENDING.lock().unwrap() = None;
            let slot = COMPONENTS.iter().find(|c| c.hash == p).map_or(0, |c| c.slot);
            let live = LAST_LIVE.lock().unwrap().clone();
            log(format!(
                "Weapon attach: action=auto_suppressor weapon=0x{w:08X} part=0x{p:08X} slot=0x{slot:08X} required=none removed=none path=entity before=0x{before_bits:X} after=0x{after_bits:X} live=[{live}] result={} name={:?}",
                if have { "ok" } else { "timeout" },
                COMPONENTS.iter().find(|c| c.hash == p).map_or("none", |c| c.name),
                before_bits = 0u64,
                after_bits = v.bits,
            ));
        } else {
            *PENDING.lock().unwrap() = Some((w, p, left - 1));
        }
    } else if let Some((hash, a)) = req {
        if !handled {
            report(hash, a, "no_entity", 0, 0, false, None, &[], Refresh::None)
        }
    }
    let mut last = VIEW.lock().unwrap();
    if *last != (v, finish) {
        if FULL.load(Ordering::Acquire)
            && req.is_none()
            && last.0.hash != v.hash
            && !v.choices().is_empty()
        {
            request(v.hash, Action::Kit)
        }
        *last = (v, finish);
        TABLE_REV.fetch_add(1, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn duke_restores_only_the_same_entitys_pruned_foregrip() {
        let hash = 0x298D4E30;
        let long = 0x2F384F1F;
        let pistol = 0x390B62C5;
        let grip = 0x53F74B88;
        let cycle = |from, to| Action::Cycle { group: 8, slot: HANDGUARD, from, to, right: true };
        let fitted = vec![(HANDGUARD, long), (FOREGRIP, grip), (0x31CD13B0, 0x276D19EB),
                          (0x7E1B9DF0, 0x77D431B1)];
        let mut rail = RailMemory::default();
        let change = rail.prepare(1, hash, &fitted, cycle(long, pistol)).unwrap();
        assert!(change.removed.contains(&grip));
        assert!(change.removed.contains(&0x77D431B1));
        let short = vec![(HANDGUARD, pistol), (0x31CD13B0, 0x0D9EE64F)];
        for mut other in [RailMemory::default(), rail] {
            let result = other.prepare(2, hash, &short, cycle(pistol, long)).unwrap();
            assert!(!result.changes.iter().any(|c| c.0 == FOREGRIP));
        }
        let restored = rail.prepare(1, hash, &short, cycle(pistol, long)).unwrap();
        assert_eq!(restored.required, [grip]);
        assert!(restored.changes.contains(&(FOREGRIP, 0, grip)));
        assert!(!restored.changes.iter().any(|c| c.0 == 0x7E1B9DF0));
        assert_eq!(rail.grip, None);
        let empty = vec![(HANDGUARD, long), (0x31CD13B0, 0x276D19EB)];
        rail.prepare(1, hash, &empty, cycle(long, pistol)).unwrap();
        assert!(rail.prepare(1, hash, &short, cycle(pistol, long)).unwrap().required.is_empty());
    }

    #[test]
    fn occupied_slots_and_standard_magazine() {
        let hash = 0x5875B5DC;
        let v = View { hash, bits: 0 };
        let mag = v
            .choices()
            .iter()
            .map(|&i| &COMPONENTS[i])
            .find(|c| c.slot == 0x476B7339)
            .unwrap();
        let stock = vec![(mag.slot, 0x82896332)];
        let p = plan(hash, &stock, Action::Kit).unwrap();
        assert!(p.changes.iter().any(|x| x.0 == mag.slot));
        let mut slots = std::collections::HashSet::new();
        assert!(p.changes.iter().all(|x| slots.insert(x.0)));
        let fitted: List = p.changes.iter().map(|&(s, _, id)| (s, id)).collect();
        assert!(plan(hash, &fitted, Action::Kit).unwrap().changes.is_empty());
        assert!(plan(hash, &fitted, Action::Strip)
            .unwrap()
            .changes
            .iter()
            .any(|&(s, _, id)| s == mag.slot && id == 0x82896332));
        assert!(plan(hash, &stock, Action::Toggle(0)).is_none());
        assert!(plan(0, &stock, Action::Kit).is_none());
    }
    #[test]
    fn kit_fits_suppressor() {
        let hash = 0x5875B5DC;
        let part = crate::weapons::data::suppressor(hash).unwrap();
        let c = COMPONENTS.iter().find(|c| c.hash == part).unwrap();
        assert!(plan(hash, &vec![], Action::Kit)
            .unwrap()
            .changes
            .contains(&(c.slot, 0, part)));
    }
    #[test]
    fn ensure_adds_once_and_never_removes() {
        let hash = 0x5875B5DC;
        let part = crate::weapons::data::suppressor(hash).unwrap();
        let c = COMPONENTS.iter().find(|c| c.hash == part).unwrap();
        let c1 = plan(hash, &vec![], Action::Ensure(part)).unwrap();
        assert_eq!(c1.changes, vec![(c.slot, 0, part)]);
        assert!(plan(hash, &vec![(c.slot, part)], Action::Ensure(part))
            .unwrap()
            .changes
            .is_empty());
    }
    #[test]
    fn required_parent_is_auto_fitted_and_dependants_removed() {
        // Duke 556 grip requires a handguard (FD5AC13D).
        let hash = 0x298D4E30;
        let v = View { hash, bits: 0 };
        let grip = v
            .choices()
            .iter()
            .map(|&i| &COMPONENTS[i])
            .find(|c| c.slot == 0x3D546D27 && crate::weapons::data::rules(hash, c.hash).len() > 0)
            .unwrap();
        let p = plan(hash, &vec![], Action::Toggle(grip.hash)).unwrap();
        assert!(p.changes.iter().any(|&(s, _, id)| s == grip.slot && id == grip.hash));
        let parent = p
            .changes
            .iter()
            .find(|&&(s, _, _)| s == 0xFD5AC13D)
            .map(|&(_, _, id)| id)
            .expect("handguard auto-fitted");
        assert!(p.required.contains(&parent));
        // Toggling the grip again restores its slot default and leaves the parent.
        let fitted: List = p.changes.iter().map(|&(s, _, id)| (s, id)).collect();
        let off = plan(hash, &fitted, Action::Toggle(grip.hash)).unwrap();
        assert!(off.changes.iter().any(|&(s, _, id)| s == grip.slot && id != grip.hash));
    }
    #[test]
    fn refresh_bit_decides_whether_to_force_the_object_rebuild() {
        assert!(needs_forced_refresh(0x00));
        assert!(needs_forced_refresh(0x01));
        assert!(needs_forced_refresh(0xfd));
        assert!(!needs_forced_refresh(0x02));
        assert!(!needs_forced_refresh(0x12));
        assert_eq!(Refresh::GameQueued.as_str(), "game_queued");
        assert_eq!(Refresh::Forced.as_str(), "forced_requeue");
        assert_eq!(Refresh::NoQueue.as_str(), "queue_unavailable");
        assert_eq!(Refresh::None.as_str(), "none");
    }
}
