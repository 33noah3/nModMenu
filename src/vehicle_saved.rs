//! Saved Vehicles (Kerosene 0.13.5 approach, MIT): the vehicle the player is
//! sitting in, saved 1:1 (model, kit, preset, dirt, every mod slot including
//! empty ones, every fitted/loose part and extras) to `vehicles_saved.ini`
//! beside `ModMenu.ini`, and restored through the script fiber after the
//! existing vehicle spawner creates the entity.
//!
//! Storage is a separate sectionless INI: `count = N` (10..200) and
//! `slot.N = name|model|key|kit|preset|dirt|slot:part,...|part,...|extras|presets`.
//! Hashes are hex; empty slots are kept as `slot:0`; extras is optional
//! (`X<hex>`) and presets is an optional comma list of fallback presets for
//! the saved kit captured from the game's current-kit preset array. Writes are
//! atomic, validated by decoding back before rename, and corrupt entries are
//! skipped without losing the other slots.
#![allow(dead_code)]

use crate::{DIR, log};
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

pub const FILE_NAME: &str = "vehicles_saved.ini";
pub const START_SLOTS: usize = 10;
pub const STEP_SLOTS: usize = 10;
pub const MAX_SLOTS: usize = 200;
pub const MAX_NAME_CHARS: usize = 32;
pub const MAX_SLOT_ENTRIES: usize = 1024;
pub const MAX_PART_ENTRIES: usize = 2048;
pub const MAX_PRESET_ENTRIES: usize = 64;
const MAX_FILE_BYTES: usize = 8 * 1024 * 1024;

const FILE_HEADER: &str = "\
; ModMenu saved vehicles (Vehicles > Saved Vehicles).
; count = slots shown (10 to 200).
; slot.N = name|model|key|kit|preset|dirt|slot:part,...|part,...|extras|presets
; Hashes are hex; an empty slot is slot:0; extras is optional X<hex>; presets is optional.
";

/// The game's kit -> first preset table (Kerosene data/vehicle_parts.txt, MIT)
/// used only when a saved kit has no remembered preset and the spawned car is
/// on another kit.
const KIT_FIRST_PRESET: &[(&str, u32, u32)] = include!("tabs/vehicles/kit_presets.in");

/// Kerosene's fallback slot list for builds where the game's slot path fails:
/// paint, livery, lights, tracker, boost and performance slots. Only filled
/// slots are kept off the game's own list (empty may not be a slot of the car).
const FALLBACK_SLOTS: &[u32] = &[
    0xFDB5_08CB,
    0x9685_3611,
    0x5A3D_8325,
    0x32A8_7BF6,
    0x805D_8F10,
    0x52B4_92A1,
    0x15CE_B2AA,
    0xD0A6_F538,
    0x8C57_0222,
    0xCF23_7743,
    0x1324_C9DA,
    0x3A25_339A,
    0x03BC_4FB4,
    0xE6DE_018F,
    0xFB1F_80FF,
    0xDA2A_A669,
    0xBA5D_EDEE,
    0x8A4A_3454,
    0x235E_97C9,
    0x3BE3_6A74,
    0x2163_7767,
    0x895F_E9CB,
    0x3850_B474,
    0x8A9A_DBB6,
    0x5396_4537,
    0x6D52_07FA,
    0x8456_94EE,
    0x2B3E_2378,
    0xEFF9_F698,
];

// Script native hashes (GTA VI build 1.0.2.1).
const NAT_GET_ENTITY_MODEL: u64 = 0x6DEF_2C9A_2589_560C;
const NAT_GET_VEHICLE_DIRT_LEVEL: u64 = 0x08DE_C777_10F8_6AAA;
const NAT_SET_VEHICLE_DIRT_LEVEL: u64 = 0x116E_A2F5_8A73_CB9F;
const NAT_APPLY_VEHICLE_PRESET: u64 = 0x6641_A3E9_5C5A_9BCF;

// VISE-informed timings on the script fiber (ticks are game frames).
const REMOVAL_DEADLINE: Duration = Duration::from_secs(3);
/// A removal shows a frame later; parts still there after this many ticks
/// without a change are ones the game refuses to take off.
const REMOVAL_STALL_TICKS: u8 = 10;
const SLOT_FALLBACK_DELAY: Duration = Duration::from_millis(400);
const SLOT_VERIFY_DEADLINE: Duration = Duration::from_secs(4);
/// No slot has changed for this long, retries included: the rest is refused.
const SLOT_STALL_DELAY: Duration = Duration::from_secs(1);
/// Part work per tick. One add alone can take longer (117 took 1.84 s: the game
/// runs a refresh inside every call, 0x3D1E98B), so a tick then does just one.
const TICK_BUDGET: Duration = Duration::from_micros(2500);
/// VISE's live copy-look recipe reads the target list back and repeats missing
/// removals/adds; three rounds were enough on 1.0.2.1.
const VERIFY_ROUNDS: u8 = 3;
const VERIFY_SETTLE_TICKS: u8 = 20;
/// An active restore job that has not advanced in this long is considered
/// stale (the script fiber may have stopped); the UI watchdog resets it so a
/// dead job cannot block future restores/spawns.
const RESTORE_STALE_TIMEOUT: Duration = Duration::from_secs(15);
/// Hard cap on one restore job even while the fiber is healthy.
const RESTORE_MAX_DURATION: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, PartialEq)]
pub struct SavedVehicle {
    pub name: String,
    pub model: String,
    pub key: u64,
    pub kit: u32,
    pub preset: u32,
    /// -1 when the game build could not read it; otherwise clamped 0..=1.
    pub dirt: f32,
    /// (slot hash, item hash); item 0 is an empty slot that must be emptied.
    pub slots: Vec<(u32, u32)>,
    /// Every part fitted on the car, including parts outside any slot.
    pub parts: Vec<u32>,
    /// Optional extras bitmask (0..=12) when readable on the build.
    pub extras: Option<u32>,
    /// Fallback presets of the saved kit, read from the game's current-kit
    /// preset array on the source car (VISE-style scrArray layout).
    pub kit_presets: Vec<u32>,
}

impl Default for SavedVehicle {
    fn default() -> Self {
        Self {
            name: String::new(),
            model: String::new(),
            key: 0,
            kit: 0,
            preset: 0,
            dirt: -1.0,
            slots: Vec::new(),
            parts: Vec::new(),
            extras: None,
            kit_presets: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Store {
    pub count: usize,
    pub slots: BTreeMap<usize, SavedVehicle>,
}

impl Default for Store {
    fn default() -> Self {
        Self {
            count: START_SLOTS,
            slots: BTreeMap::new(),
        }
    }
}

impl Store {
    pub fn used(&self) -> usize {
        self.slots.len()
    }
    pub fn slot(&self, n: usize) -> Option<&SavedVehicle> {
        self.slots.get(&n)
    }
    pub fn first_free(&self) -> Option<usize> {
        (1..=self.count).find(|n| !self.slots.contains_key(n))
    }
    pub fn set_slot(&mut self, n: usize, mut vehicle: SavedVehicle) -> bool {
        if n == 0 || n > self.count || vehicle.key == 0 {
            return false;
        }
        vehicle = normalize_vehicle(vehicle);
        if vehicle.name.is_empty() {
            vehicle.name = format!("Vehicle {n}");
        }
        self.slots.insert(n, vehicle);
        true
    }
    pub fn remove_slot(&mut self, n: usize) -> Option<SavedVehicle> {
        self.slots.remove(&n)
    }
    pub fn rename_slot(&mut self, n: usize, raw: &str) -> Result<String, ()> {
        let name = sanitize_name(raw);
        if name.is_empty() || !self.slots.contains_key(&n) {
            return Err(());
        }
        if let Some(v) = self.slots.get_mut(&n) {
            v.name = name.clone();
            Ok(name)
        } else {
            Err(())
        }
    }
    pub fn add_slots(&mut self) -> usize {
        self.count = (self.count + STEP_SLOTS).min(MAX_SLOTS);
        self.count
    }
    pub fn to_text(&self) -> String {
        let mut out = String::from(FILE_HEADER);
        out.push_str(&format!("count = {}\r\n", self.count.clamp(START_SLOTS, MAX_SLOTS)));
        for (&n, v) in &self.slots {
            if n == 0 || n > self.count {
                continue;
            }
            out.push_str(&format!("slot.{n} = {}\r\n", encode_vehicle(v)));
        }
        out
    }
    /// Decodes a serialized text back and checks it matches this store before
    /// the atomic rename (VISE-style commit validation).
    pub fn roundtrip_ok(&self, text: &str) -> bool {
        if text.len() > MAX_FILE_BYTES {
            return false;
        }
        let (parsed, corrupt) = parse_text(text);
        if corrupt != 0 {
            return false;
        }
        let expected_count = self.count.clamp(START_SLOTS, MAX_SLOTS);
        if parsed.count != expected_count {
            return false;
        }
        let expected_slots: Vec<usize> = self
            .slots
            .keys()
            .copied()
            .filter(|&n| n >= 1 && n <= expected_count)
            .collect();
        if parsed.used() != expected_slots.len() {
            return false;
        }
        for n in expected_slots {
            let Some(want) = self.slots.get(&n) else {
                return false;
            };
            let Some(got) = parsed.slot(n) else {
                return false;
            };
            let want = normalize_vehicle(want.clone());
            if got.name != want.name
                || got.model != want.model
                || got.key != want.key
                || got.kit != want.kit
                || got.preset != want.preset
                || got.slots != want.slots
                || got.parts != want.parts
                || got.extras != want.extras
                || got.kit_presets != want.kit_presets
                || (got.dirt - want.dirt).abs() > 5e-4
            {
                return false;
            }
        }
        true
    }
    pub fn write_to(&self, path: &Path) -> io::Result<()> {
        let text = self.to_text();
        if !self.roundtrip_ok(&text) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Saved Vehicles failed round-trip validation",
            ));
        }
        write_atomic(path, &text)
    }
}

/// Replaces separators, newlines and control characters with spaces, collapses
/// whitespace runs, trims and caps the name length (Unicode scalar values).
pub fn sanitize_name(raw: &str) -> String {
    let mut out = String::new();
    let mut count = 0usize;
    let mut pending_space = false;
    for ch in raw.chars() {
        let bad = ch == '|' || ch == '\r' || ch == '\n' || ch == '\t' || ch.is_control();
        let c = if bad { ' ' } else { ch };
        if c == ' ' {
            if !out.is_empty() {
                pending_space = true;
            }
            continue;
        }
        if pending_space {
            if count + 1 >= MAX_NAME_CHARS {
                break;
            }
            out.push(' ');
            count += 1;
            pending_space = false;
        }
        if count >= MAX_NAME_CHARS {
            break;
        }
        out.push(c);
        count += 1;
    }
    out
}

fn clean_model(raw: &str) -> String {
    let s: String = raw
        .trim()
        .chars()
        .map(|c| {
            if c == '|' || c.is_control() || c.is_whitespace() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let s: String = s.chars().take(64).collect();
    if s.is_empty() { "unknown".into() } else { s }
}

pub fn encode_vehicle(v: &SavedVehicle) -> String {
    let name = sanitize_name(&v.name);
    let model = clean_model(&v.model);
    let dirt = if v.dirt.is_finite() && v.dirt >= 0.0 {
        v.dirt.clamp(0.0, 1.0)
    } else {
        -1.0
    };
    let slots: Vec<String> = v
        .slots
        .iter()
        .filter(|(slot, _)| *slot != 0)
        .take(MAX_SLOT_ENTRIES)
        .map(|(slot, item)| format!("{slot:X}:{item:X}"))
        .collect();
    let mut seen_parts = HashSet::new();
    let parts: Vec<String> = v
        .parts
        .iter()
        .copied()
        .filter(|&p| p != 0 && seen_parts.insert(p))
        .take(MAX_PART_ENTRIES)
        .map(|p| format!("{p:X}"))
        .collect();
    let extras = v
        .extras
        .map(|m| format!("X{m:08X}"))
        .unwrap_or_default();
    let mut seen_presets = HashSet::new();
    let presets: Vec<String> = v
        .kit_presets
        .iter()
        .copied()
        .filter(|&p| p != 0 && seen_presets.insert(p))
        .take(MAX_PRESET_ENTRIES)
        .map(|p| format!("{p:X}"))
        .collect();
    format!(
        "{name}|{model}|{:016X}|{:08X}|{:08X}|{dirt:.3}|{}|{}|{}|{}",
        v.key,
        v.kit,
        v.preset,
        slots.join(","),
        parts.join(","),
        extras,
        presets.join(",")
    )
}

fn parse_hex32(s: &str) -> Option<u32> {
    let s = s.trim().strip_prefix("0x").or_else(|| s.trim().strip_prefix("0X")).unwrap_or(s.trim());
    if s.is_empty() {
        return None;
    }
    u32::from_str_radix(s, 16).ok()
}

fn parse_hex64(s: &str) -> Option<u64> {
    let t = s.trim();
    let s = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")).unwrap_or(t);
    if s.is_empty() {
        return None;
    }
    u64::from_str_radix(s, 16).ok()
}

/// Decodes one `slot.N` value. Returns None for empty/corrupt lines; malformed
/// individual slot/part tokens are skipped without rejecting the vehicle.
pub fn decode_vehicle(line: &str) -> Option<SavedVehicle> {
    let fields: Vec<&str> = line.split('|').collect();
    if fields.len() < 3 {
        return None;
    }
    let name = sanitize_name(fields[0]);
    let model = clean_model(fields[1]);
    let key = parse_hex64(fields[2])?;
    if key == 0 {
        return None;
    }
    let kit = fields.get(3).and_then(|f| parse_hex32(f)).unwrap_or(0);
    let preset = fields.get(4).and_then(|f| parse_hex32(f)).unwrap_or(0);
    let dirt = fields
        .get(5)
        .and_then(|f| f.trim().parse::<f32>().ok())
        .filter(|v| v.is_finite())
        .map(|v| if v < 0.0 { -1.0 } else { v.clamp(0.0, 1.0) })
        .unwrap_or(-1.0);
    let mut slots: Vec<(u32, u32)> = Vec::new();
    if let Some(f) = fields.get(6) {
        for kv in f.split(',') {
            let kv = kv.trim();
            if kv.is_empty() {
                continue;
            }
            let Some((slot_s, item_s)) = kv.split_once(':') else {
                continue;
            };
            let Some(slot) = parse_hex32(slot_s) else {
                continue;
            };
            if slot == 0 {
                continue;
            }
            let Some(item) = parse_hex32(item_s) else {
                continue;
            };
            if slots.len() >= MAX_SLOT_ENTRIES {
                break;
            }
            if let Some((_, old_item)) = slots.iter_mut().find(|(s, _)| *s == slot) {
                *old_item = item;
            } else {
                slots.push((slot, item));
            }
        }
    }
    let mut parts: Vec<u32> = Vec::new();
    let mut seen_parts = HashSet::new();
    if let Some(f) = fields.get(7) {
        for token in f.split(',') {
            let Some(p) = parse_hex32(token) else {
                continue;
            };
            if p != 0 && seen_parts.insert(p) {
                if parts.len() >= MAX_PART_ENTRIES {
                    break;
                }
                parts.push(p);
            }
        }
    }
    let extras = fields.get(8).and_then(|f| {
        let t = f.trim();
        if t.is_empty() {
            return None;
        }
        let h = t
            .strip_prefix('X')
            .or_else(|| t.strip_prefix('x'))
            .unwrap_or(t);
        parse_hex32(h)
    });
    let mut kit_presets: Vec<u32> = Vec::new();
    let mut seen_presets = HashSet::new();
    if let Some(f) = fields.get(9) {
        for token in f.split(',') {
            let Some(p) = parse_hex32(token) else {
                continue;
            };
            if p != 0 && seen_presets.insert(p) {
                if kit_presets.len() >= MAX_PRESET_ENTRIES {
                    break;
                }
                kit_presets.push(p);
            }
        }
    }
    let mut v = SavedVehicle {
        name: if name.is_empty() { model.clone() } else { name },
        model,
        key,
        kit,
        preset,
        dirt,
        slots,
        parts,
        extras,
        kit_presets,
    };
    v = normalize_vehicle(v);
    Some(v)
}

/// Parses the whole file; returns the store and how many non-empty entries
/// were corrupt and skipped. Missing/empty values are empty slots, not errors.
pub fn parse_text(text: &str) -> (Store, usize) {
    let mut store = Store::default();
    let mut corrupt = 0usize;
    let mut raw_count: Option<usize> = None;
    let mut max_slot = 0usize;
    let mut order: Vec<usize> = Vec::new();
    let mut pending: BTreeMap<usize, SavedVehicle> = BTreeMap::new();
    for raw_line in text.trim_start_matches('\u{feff}').lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            continue;
        }
        let Some((raw_key, raw_val)) = line.split_once('=') else {
            corrupt += 1;
            continue;
        };
        let key = raw_key.trim().to_ascii_lowercase();
        let val = raw_val.trim();
        if key == "count" {
            match val.parse::<usize>() {
                Ok(n) => raw_count = Some(n.clamp(START_SLOTS, MAX_SLOTS)),
                Err(_) => corrupt += 1,
            }
            continue;
        }
        let Some(n_str) = key.strip_prefix("slot.") else {
            continue;
        };
        let Ok(n) = n_str.parse::<usize>() else {
            corrupt += 1;
            continue;
        };
        if n == 0 || n > MAX_SLOTS {
            corrupt += 1;
            continue;
        }
        if val.is_empty() {
            continue;
        }
        match decode_vehicle(val) {
            Some(v) => {
                if !pending.contains_key(&n) {
                    order.push(n);
                }
                pending.insert(n, v);
                max_slot = max_slot.max(n);
            }
            None => corrupt += 1,
        }
    }
    let mut count = raw_count.unwrap_or(START_SLOTS).clamp(START_SLOTS, MAX_SLOTS);
    if max_slot > count {
        count = max_slot.min(MAX_SLOTS);
    }
    store.count = count;
    for n in order {
        if n <= count {
            if let Some(v) = pending.remove(&n) {
                store.slots.insert(n, v);
            }
        }
    }
    (store, corrupt)
}

pub fn load_from(path: &Path) -> io::Result<(Store, usize)> {
    if let Ok(meta) = fs::metadata(path)
        && meta.len() > MAX_FILE_BYTES as u64
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Saved Vehicles file exceeds size limit",
        ));
    }
    match fs::read_to_string(path) {
        Ok(text) => {
            if text.len() > MAX_FILE_BYTES {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Saved Vehicles file exceeds size limit",
                ));
            }
            Ok(parse_text(&text))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok((Store::default(), 0)),
        Err(e) => Err(e),
    }
}

fn write_atomic(path: &Path, content: &str) -> io::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(FILE_NAME);
    let tmp = path.with_file_name(format!("{name}.{}.tmp", std::process::id()));
    let mut f = fs::File::create(&tmp)?;
    let result = (|| {
        f.write_all(content.as_bytes())?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Drop saved tracker slots/parts so restoring or putting on a saved vehicle
/// can never re-fit a tracker (spawned vehicles must be tracker-free).
fn strip_tracker_targets(v: &mut SavedVehicle) {
    v.slots.retain(|&(slot, item)| {
        slot != crate::vehicle_tools::garage::TRACKER_SLOT_U32
            && !crate::vehicle_tools::garage::is_tracker_item(item)
    });
    v.parts
        .retain(|&p| !crate::vehicle_tools::garage::is_tracker_part(p));
}

fn normalize_vehicle(mut v: SavedVehicle) -> SavedVehicle {
    v.name = sanitize_name(&v.name);
    v.model = clean_model(&v.model);
    v.dirt = if v.dirt.is_finite() && v.dirt >= 0.0 {
        ((v.dirt.clamp(0.0, 1.0) * 1000.0).round() / 1000.0).clamp(0.0, 1.0)
    } else {
        -1.0
    };
    // Spawned vehicles must never carry a tracker; saved slots/parts captured
    // from a tracked car are filtered out here so restore cannot re-add one.
    strip_tracker_targets(&mut v);
    let mut seen_slots = HashSet::new();
    v.slots.retain(|&(slot, _)| slot != 0 && seen_slots.insert(slot));
    v.slots.truncate(MAX_SLOT_ENTRIES);
    let mut seen_parts = HashSet::new();
    v.parts.retain(|&p| p != 0 && seen_parts.insert(p));
    v.parts.truncate(MAX_PART_ENTRIES);
    let mut seen_presets = HashSet::new();
    v.kit_presets.retain(|&p| p != 0 && seen_presets.insert(p));
    v.kit_presets.truncate(MAX_PRESET_ENTRIES);
    v
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveRefusal {
    NotInVehicle,
    InvalidVehicle,
    AllSlotsFull,
    SlotOutOfRange,
    NoDataDir,
    WriteFailed,
}

impl SaveRefusal {
    pub fn reason(self) -> &'static str {
        match self {
            Self::NotInVehicle => "not_in_vehicle",
            Self::InvalidVehicle => "invalid_vehicle",
            Self::AllSlotsFull => "all_slots_full",
            Self::SlotOutOfRange => "slot_out_of_range",
            Self::NoDataDir => "no_data_dir",
            Self::WriteFailed => "write_failed",
        }
    }
    pub fn status(self) -> Option<&'static str> {
        match self {
            Self::NotInVehicle => Some("Get in a vehicle first"),
            Self::AllSlotsFull => Some("All slots are full: replace one, delete one, or Add More Slots"),
            _ => None,
        }
    }
}

/// Pure refusal gate for saving the current vehicle: no vehicle sitting in or
/// an invalid model must do nothing harmful and let the caller log why.
pub fn capture_check(
    in_vehicle: bool,
    valid_vehicle: bool,
    model_key: u64,
) -> Result<(), SaveRefusal> {
    if !in_vehicle {
        Err(SaveRefusal::NotInVehicle)
    } else if !valid_vehicle || model_key == 0 {
        Err(SaveRefusal::InvalidVehicle)
    } else {
        Ok(())
    }
}

pub fn auto_name(base: &str, slot: usize, store: &Store) -> String {
    let base = sanitize_name(base);
    let base = if base.is_empty() {
        format!("Vehicle {slot}")
    } else {
        base
    };
    let taken = store
        .slots
        .iter()
        .any(|(&n, v)| n != slot && v.name.eq_ignore_ascii_case(&base));
    if taken {
        let suffix = format!(" ({slot})");
        let max_base = MAX_NAME_CHARS.saturating_sub(suffix.chars().count());
        let trimmed: String = base.chars().take(max_base).collect();
        format!("{}{}", trimmed.trim_end(), suffix)
    } else {
        base
    }
}

pub fn allocate_slot(store: &Store, requested: Option<usize>) -> Result<usize, SaveRefusal> {
    match requested {
        Some(n) => {
            if n >= 1 && n <= store.count {
                Ok(n)
            } else {
                Err(SaveRefusal::SlotOutOfRange)
            }
        }
        None => store.first_free().ok_or(SaveRefusal::AllSlotsFull),
    }
}

/// Allocates (or validates) the slot, auto-names the vehicle and stores it.
/// Pure so slot allocation, overwrite, caps and duplicate names are testable.
pub fn store_captured(
    store: &mut Store,
    requested: Option<usize>,
    mut captured: SavedVehicle,
    display_name: &str,
) -> Result<usize, SaveRefusal> {
    if captured.key == 0 {
        return Err(SaveRefusal::InvalidVehicle);
    }
    let slot = allocate_slot(store, requested)?;
    let name = auto_name(display_name, slot, store);
    captured.name = name;
    captured = normalize_vehicle(captured);
    if captured.name.is_empty() {
        captured.name = auto_name(&captured.model, slot, store);
    }
    if !store.set_slot(slot, captured) {
        return Err(SaveRefusal::SlotOutOfRange);
    }
    Ok(slot)
}

/// VISE-style removal diff: currently installed parts that are neither in the
/// saved fitted list nor a saved slot part must be removed before fitting.
pub fn removal_diff(
    saved_parts: &[u32],
    saved_slots: &[(u32, u32)],
    current_parts: &[u32],
) -> Vec<u32> {
    let mut keep: HashSet<u32> = saved_parts.iter().copied().filter(|&p| p != 0).collect();
    for &(_, item) in saved_slots {
        if item != 0 {
            keep.insert(item);
        }
    }
    let mut seen = HashSet::new();
    current_parts
        .iter()
        .copied()
        .filter(|&p| p != 0 && !keep.contains(&p) && seen.insert(p))
        .collect()
}

/// Complete desired installed-item set for a saved vehicle: every fitted part
/// plus every non-empty saved slot item.
pub fn desired_item_set(saved_parts: &[u32], saved_slots: &[(u32, u32)]) -> HashSet<u32> {
    let mut desired: HashSet<u32> = saved_parts.iter().copied().filter(|&p| p != 0).collect();
    for &(_, item) in saved_slots {
        if item != 0 {
            desired.insert(item);
        }
    }
    desired
}

/// Exact item-list diff used by the final verify/repair rounds: desired items
/// missing from the target and target items that should not be installed.
pub fn installed_diff(desired: &HashSet<u32>, current_parts: &[u32]) -> (Vec<u32>, Vec<u32>) {
    let current: HashSet<u32> = current_parts.iter().copied().filter(|&p| p != 0).collect();
    let mut missing: Vec<u32> = desired
        .iter()
        .copied()
        .filter(|p| !current.contains(p))
        .collect();
    let mut unexpected: Vec<u32> = current
        .iter()
        .copied()
        .filter(|p| !desired.contains(p))
        .collect();
    missing.sort_unstable();
    unexpected.sort_unstable();
    (missing, unexpected)
}

/// Removal diff that leaves parts covered by a saved slot to the slot step
/// (SET_VEHICLE_MOD_ADD replaces the slot item; empty slots are cleared by
/// REMOVE_PART there). Only fitted parts outside the saved slot set are
/// removed up front.
pub fn removal_diff_for_restore(
    saved_parts: &[u32],
    saved_slots: &[(u32, u32)],
    current_parts: &[u32],
    slot_of: impl Fn(u32) -> Option<u32>,
) -> Vec<u32> {
    let saved_slot_hashes: HashSet<u32> = saved_slots.iter().map(|&(slot, _)| slot).collect();
    removal_diff(saved_parts, saved_slots, current_parts)
        .into_iter()
        .filter(|&hash| match slot_of(hash) {
            Some(slot) if slot != u32::MAX => !saved_slot_hashes.contains(&slot),
            _ => true,
        })
        .collect()
}

/// Missing loose parts for restore: saved parts not fitted now and not one of
/// the saved slots' parts (slot steps restore/clear those; Kerosene's check).
pub fn missing_loose_parts(
    saved_parts: &[u32],
    current_parts: &[u32],
    saved_slots: &[(u32, u32)],
) -> Vec<u32> {
    let mut have: HashSet<u32> = current_parts.iter().copied().collect();
    for &(_, item) in saved_slots {
        if item != 0 {
            have.insert(item);
        }
    }
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for &p in saved_parts {
        if p != 0 && !have.contains(&p) && seen.insert(p) {
            out.push(p);
        }
    }
    out
}

pub fn first_preset_for_kit(model: &str, kit: u32) -> Option<u32> {
    if kit == 0 {
        return None;
    }
    KIT_FIRST_PRESET
        .iter()
        .find(|&&(m, k, _)| k == kit && m.eq_ignore_ascii_case(model.trim()))
        .map(|&(_, _, preset)| preset)
}

// ---------------------------------------------------------------------------
// Production storage cache and fiber requests
// ---------------------------------------------------------------------------

static CACHE: Mutex<Option<Store>> = Mutex::new(None);
static SAVE_QUEUE: Mutex<VecDeque<SaveRequest>> = Mutex::new(VecDeque::new());
static STATUS: Mutex<Option<(&'static str, Instant)>> = Mutex::new(None);
const STATUS_TTL: Duration = Duration::from_secs(4);

fn data_path() -> Option<PathBuf> {
    DIR.get().map(|d| d.join(FILE_NAME))
}

fn store_cache(store: Store) {
    *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some(store);
}

/// Current saved list (loaded from `vehicles_saved.ini` on first use).
pub fn snapshot() -> Store {
    let Some(path) = data_path() else {
        return Store::default();
    };
    let mut guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_none() {
        let store = match load_from(&path) {
            Ok((store, corrupt)) => {
                if corrupt > 0 {
                    log(format!(
                        "Vehicles/Saved load path=\"{}\" count={} used={} corrupt_skipped={corrupt} result=ok",
                        path.display(),
                        store.count,
                        store.used()
                    ));
                }
                store
            }
            Err(e) => {
                log(format!(
                    "Vehicles/Saved load path=\"{}\" result=failed error={e}",
                    path.display()
                ));
                Store::default()
            }
        };
        *guard = Some(store);
    }
    guard.as_ref().unwrap().clone()
}

fn write_commit(store: Store) -> Result<(), String> {
    let Some(path) = data_path() else {
        return Err("no_data_dir".into());
    };
    match store.write_to(&path) {
        Ok(()) => {
            store_cache(store);
            Ok(())
        }
        Err(e) => Err(format!("{e}")),
    }
}

pub fn rename_slot(slot: usize, raw: &str) -> Result<String, String> {
    let name = sanitize_name(raw);
    let mut store = snapshot();
    let Some(old) = store.slots.get(&slot).cloned() else {
        log(format!(
            "Vehicles/Saved rename slot={slot} result=failed reason=slot_empty"
        ));
        return Err("slot_empty".into());
    };
    if name.is_empty() || store.rename_slot(slot, &name).is_err() {
        log(format!(
            "Vehicles/Saved rename slot={slot} old=\"{}\" result=failed reason=invalid_name",
            old.name
        ));
        return Err("invalid_name".into());
    }
    let new_name = store
        .slots
        .get(&slot)
        .map(|v| v.name.clone())
        .unwrap_or(name);
    if let Err(e) = write_commit(store) {
        log(format!(
            "Vehicles/Saved rename slot={slot} old=\"{}\" name=\"{new_name}\" result=failed error={e}",
            old.name
        ));
        return Err(e);
    }
    log(format!(
        "Vehicles/Saved rename slot={slot} old=\"{}\" name=\"{new_name}\" result=ok",
        old.name
    ));
    Ok(new_name)
}

pub fn delete_slot(slot: usize) -> Result<String, String> {
    let mut store = snapshot();
    let removed = store.remove_slot(slot);
    let name = removed
        .as_ref()
        .map(|v| v.name.clone())
        .unwrap_or_default();
    if removed.is_none() {
        log(format!(
            "Vehicles/Saved delete slot={slot} result=failed reason=slot_empty"
        ));
        return Err("slot_empty".into());
    }
    if let Err(e) = write_commit(store) {
        log(format!(
            "Vehicles/Saved delete slot={slot} name=\"{name}\" result=failed error={e}"
        ));
        return Err(e);
    }
    log(format!(
        "Vehicles/Saved delete slot={slot} name=\"{name}\" result=ok"
    ));
    Ok(name)
}

pub fn add_slots() -> Result<usize, String> {
    let mut store = snapshot();
    if store.count >= MAX_SLOTS {
        log(format!(
            "Vehicles/Saved add_slots count={} result=failed reason=max_slots",
            store.count
        ));
        return Err("max_slots".into());
    }
    let from = store.count;
    let count = store.add_slots();
    if let Err(e) = write_commit(store) {
        log(format!(
            "Vehicles/Saved add_slots from={from} count={count} result=failed error={e}"
        ));
        return Err(e);
    }
    log(format!(
        "Vehicles/Saved add_slots from={from} count={count} result=ok"
    ));
    Ok(count)
}

pub fn current_status() -> Option<&'static str> {
    let mut guard = STATUS.lock().unwrap_or_else(|e| e.into_inner());
    match *guard {
        Some((msg, at)) if at.elapsed() < STATUS_TTL => Some(msg),
        Some(_) => {
            *guard = None;
            None
        }
        None => None,
    }
}

fn set_status(status: Option<&'static str>) {
    *STATUS.lock().unwrap_or_else(|e| e.into_inner()) =
        status.map(|msg| (msg, Instant::now()));
}

#[derive(Clone, Copy, Debug)]
struct SaveRequest {
    slot: Option<usize>,
}

/// Queue "Save Current Vehicle" (None: first free slot) or "Save Current As..."
/// (Some(n): overwrite that slot). The capture runs on the script fiber.
pub fn request_save(slot: Option<usize>) {
    if let Some(n) = slot
        && (n == 0 || n > MAX_SLOTS)
    {
        log(format!(
            "Vehicles/Saved save slot={n} result=failed reason=slot_out_of_range"
        ));
        return;
    }
    let mut q = SAVE_QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    if q.len() >= 8 {
        log(format!(
            "Vehicles/Saved save slot={} result=failed reason=busy",
            slot.unwrap_or(0)
        ));
        return;
    }
    q.push_back(SaveRequest { slot });
    log(format!(
        "Vehicles/Saved save_request slot={} result=queued",
        slot.unwrap_or(0)
    ));
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RestoreKind {
    Spawn,
    PutOn,
}

impl RestoreKind {
    fn name(self) -> &'static str {
        match self {
            Self::Spawn => "spawn",
            Self::PutOn => "put_on",
        }
    }
}

enum RestoreRequest {
    Spawn {
        vehicle: [u64; 2],
        slot: usize,
        saved: SavedVehicle,
        /// Game recipe to dress the plain car in; 0 for a saved vehicle.
        version: u32,
    },
    PutOn(usize),
}

struct QueuedRestore {
    queued: Instant,
    request: RestoreRequest,
}

#[derive(Clone)]
struct RestoreJob {
    vehicle: [u64; 2],
    slot: usize,
    saved: SavedVehicle,
    kind: RestoreKind,
    version: u32,
    stage: Stage,
    started: Instant,
    last_progress: Instant,
    epoch: u64,
    preset: u32,
    preset_candidates: Vec<u32>,
    preset_try_index: usize,
    kit_before: u32,
    kit_after: u32,
    old_defs: Vec<(usize, u32)>,
    removal_hashes: Vec<u32>,
    removal_next: usize,
    removal_deadline: Option<Instant>,
    removal_failed: usize,
    pending_slots: Vec<SlotPending>,
    slot_started: Instant,
    slots_total: usize,
    slots_ok: usize,
    slots_failed: usize,
    slot_fail_detail: String,
    loose_queue: Vec<u32>,
    loose_attempted: Vec<u32>,
    loose_total: usize,
    loose_added: usize,
    loose_failed: usize,
    loose_verified_missing: usize,
    dirt_note: String,
    extras_note: String,
    visual_note: String,
    visual_ok: bool,
    visual_next: usize,
    visual_removed: usize,
    visual_failed: usize,
    verify_round: u8,
    verify_wait: u8,
    failure: Option<&'static str>,
    pace: Pace,
}

/// Progress of the budgeted steps and the time they took.
#[derive(Clone, Default)]
struct Pace {
    slot_next: usize,
    slot_changed: Option<Instant>,
    removal_left: usize,
    removal_stall: u8,
    slot_mismatch: Vec<(u32, u32)>,
    repairs: VecDeque<Repair>,
    last_diff: Option<Diff>,
    ticks: u32,
    longest: (Duration, &'static str),
    stages: Vec<(&'static str, Duration)>,
}

impl Pace {
    fn record(&mut self, stage: &'static str, took: Duration) {
        self.ticks += 1;
        if took > self.longest.0 || self.ticks == 1 {
            self.longest = (took, stage);
        }
        match self.stages.iter_mut().find(|(name, _)| *name == stage) {
            Some((_, sum)) => *sum += took,
            None => self.stages.push((stage, took)),
        }
    }

    fn summary(&self) -> String {
        let ms = |d: Duration| format!("{:.1}", d.as_secs_f64() * 1000.0);
        let stages: Vec<String> = self
            .stages
            .iter()
            .map(|&(name, sum)| format!("{name}={}", ms(sum)))
            .collect();
        format!(
            "ticks={} work_ms={} longest_tick_ms={} longest_stage={} stage_ms=[{}]",
            self.ticks,
            ms(self.stages.iter().map(|&(_, sum)| sum).sum()),
            ms(self.longest.0),
            self.longest.1,
            stages.join(" ")
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Repair {
    Add(u32),
    Slot(u32, u32),
    Remove(u32),
}

/// What still differs from the wanted look.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Diff {
    missing: Vec<u32>,
    unexpected: Vec<u32>,
    slots: Vec<(u32, u32)>,
}

impl Diff {
    /// Adds first, then slots, then removals. The slot step fits its own part.
    fn repairs(&self) -> VecDeque<Repair> {
        let in_slot = |hash: &u32| self.slots.iter().any(|(_, want)| want == hash);
        let adds = self.missing.iter().copied().filter(|h| !in_slot(h));
        adds.map(Repair::Add)
            .chain(self.slots.iter().map(|&(slot, want)| Repair::Slot(slot, want)))
            .chain(self.unexpected.iter().copied().map(Repair::Remove))
            .collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum VerifyStep {
    Done,
    Repair,
    /// The last round changed nothing (yet): look once more, repeat no calls.
    Wait,
    GiveUp,
}

fn verify_step(round: u8, now: &Diff, last: Option<&Diff>) -> VerifyStep {
    if *now == Diff::default() {
        VerifyStep::Done
    } else if round >= VERIFY_ROUNDS {
        VerifyStep::GiveUp
    } else if last != Some(now) {
        VerifyStep::Repair
    } else if round > 1 || (now.missing.is_empty() && now.slots.is_empty()) {
        VerifyStep::GiveUp
    } else {
        VerifyStep::Wait
    }
}

/// Runs `step` for the items from `next` on until `spent` reaches the budget,
/// at least one per tick. Returns the first item left for the next tick.
fn run_budget(
    next: usize,
    len: usize,
    spent: impl Fn() -> Duration,
    mut step: impl FnMut(usize),
) -> usize {
    let mut at = next;
    while at < len {
        step(at);
        at += 1;
        if spent() >= TICK_BUDGET {
            break;
        }
    }
    at
}

#[derive(Clone, Copy)]
struct SlotPending {
    slot: u32,
    want: u32,
    fallback_tried: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    WaitSettle(u8),
    Preset,
    PresetWait { frames: u8 },
    RemovalInit,
    Removal,
    SlotsMutate,
    SlotsWait,
    LooseInit,
    LooseAdd,
    PostPartsWait(u8),
    LooseVerify,
    Dirt,
    Extras,
    Visual,
}

impl Stage {
    fn name(self) -> &'static str {
        match self {
            Stage::WaitSettle(_) => "wait_settle",
            Stage::Preset => "preset",
            Stage::PresetWait { .. } => "preset_wait",
            Stage::RemovalInit => "removal_init",
            Stage::Removal => "removal",
            Stage::SlotsMutate => "slots_mutate",
            Stage::SlotsWait => "slots_wait",
            Stage::LooseInit => "loose_init",
            Stage::LooseAdd => "loose_add",
            Stage::PostPartsWait(_) => "post_parts_wait",
            Stage::LooseVerify => "loose_verify",
            Stage::Dirt => "dirt",
            Stage::Extras => "extras",
            Stage::Visual => "visual",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SlotPollOutcome {
    Match,
    RetryFallback,
    Timeout,
    Wait,
}

fn slot_poll_outcome(
    got: Option<u32>,
    want: u32,
    fallback_tried: bool,
    fallback_due: bool,
    timed_out: bool,
) -> SlotPollOutcome {
    if got == Some(want) {
        SlotPollOutcome::Match
    } else if !fallback_tried && fallback_due {
        SlotPollOutcome::RetryFallback
    } else if timed_out {
        SlotPollOutcome::Timeout
    } else {
        SlotPollOutcome::Wait
    }
}

fn dirt_note_failed(note: &str) -> bool {
    note.starts_with("called=false") || note.starts_with("skipped:")
}

fn extras_note_failed(note: &str) -> bool {
    (note.contains("failed=") && !note.contains("failed=0")) || note == "unavailable"
}

fn loose_next_stage(total: usize, queued: usize) -> Stage {
    if total == 0 {
        Stage::Dirt
    } else if queued == 0 {
        Stage::PostPartsWait(1)
    } else {
        Stage::LooseAdd
    }
}

fn duration_reached(now: Instant, since: Instant, limit: Duration) -> bool {
    now.checked_duration_since(since)
        .is_some_and(|elapsed| elapsed >= limit)
}

fn take_stale_at<T>(
    slot: &mut Option<T>,
    limit: Duration,
    age_of: impl Fn(&T) -> Duration,
) -> Option<(T, Duration)> {
    let stale = slot.as_ref().is_some_and(|value| age_of(value) >= limit);
    if !stale {
        return None;
    }
    let age = slot.as_ref().map(&age_of).unwrap_or_default();
    slot.take().map(|value| (value, age))
}

fn take_stale_restore_at(
    slot: &mut Option<RestoreJob>,
    now: Instant,
    limit: Duration,
) -> Option<(RestoreJob, Duration)> {
    take_stale_at(slot, limit, |job| {
        now.checked_duration_since(job.last_progress)
            .unwrap_or_default()
    })
}

enum RestoreStep {
    Continue(RestoreJob),
    Done(RestoreJob),
}

static RESTORE_QUEUE: Mutex<VecDeque<QueuedRestore>> = Mutex::new(VecDeque::new());
static RESTORE_JOB: Mutex<Option<RestoreJob>> = Mutex::new(None);
/// Snapshot of the job currently being advanced by the fiber (between taking it
/// from `RESTORE_JOB` and storing the next step). If the fiber stops inside a
/// step, this snapshot lets the UI watchdog report and reset the job with the
/// stage where it stopped.
static RESTORE_ACTIVE: Mutex<Option<RestoreJob>> = Mutex::new(None);
static RESTORE_EPOCH: AtomicU64 = AtomicU64::new(1);
static VERSIONS: Mutex<Vec<([u64; 2], u32)>> = Mutex::new(Vec::new());

fn restore_epoch() -> u64 {
    RESTORE_EPOCH.load(Ordering::Acquire)
}

fn restore_busy_from(has_job: bool, has_active: bool, queued: usize) -> bool {
    has_job || has_active || queued > 0
}

/// True while a restore job is stored, being stepped by the fiber, or queued.
/// Used to reject a second spawn (double-press) before it can spawn a duplicate
/// or switch the player away from the car being restored.
pub fn restore_busy() -> bool {
    let has_job = RESTORE_JOB
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_some();
    let has_active = RESTORE_ACTIVE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_some();
    let queued = RESTORE_QUEUE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .len();
    restore_busy_from(has_job, has_active, queued)
}

fn remember_preset(vehicle: [u64; 2], preset: u32) {
    if preset == 0 {
        return;
    }
    let mut list = VERSIONS.lock().unwrap_or_else(|e| e.into_inner());
    list.retain(|(v, _)| *v != vehicle);
    if list.len() >= 64 {
        list.remove(0);
    }
    list.push((vehicle, preset));
}

unsafe fn preset_of(vehicle: [u64; 2]) -> u32 {
    let mut list = VERSIONS.lock().unwrap_or_else(|e| e.into_inner());
    list.retain(|(v, _)| *v == vehicle || unsafe { crate::vehicle_tools::saved_entity_exists(*v) });
    list.iter()
        .find(|(v, _)| *v == vehicle)
        .map(|(_, p)| *p)
        .unwrap_or(0)
}

/// Spawn a saved slot with the existing vehicle spawner; the restore job is
/// queued by the spawner once the entity exists.
pub fn spawn_slot(slot: usize, inside: bool) {
    let store = snapshot();
    let Some(saved) = store.slot(slot).cloned() else {
        log(format!(
            "Vehicles/Saved spawn slot={slot} result=failed reason=slot_empty"
        ));
        set_status(Some("Slot is empty"));
        return;
    };
    if restore_busy() {
        log(format!(
            "Vehicles/Saved spawn_request slot={slot} name=\"{}\" model={} key=0x{:016X} inside={inside} result=failed reason=restore_busy",
            saved.name, saved.model, saved.key
        ));
        set_status(Some("Spawn failed: restore in progress"));
        return;
    }
    log(format!(
        "Vehicles/Saved spawn_request slot={slot} name=\"{}\" model={} key=0x{:016X} inside={inside} result=queued",
        saved.name, saved.model, saved.key
    ));
    if !crate::vehicle_preview::spawn_saved(saved, slot, inside) {
        set_status(Some("Spawn failed: see ModMenu.log"));
    }
}

/// Apply a saved slot's setup to the vehicle the player is currently in (same
/// model only; Kerosene's "Put On This Vehicle", RIGHT on a saved slot row).
pub fn request_put_on(slot: usize) {
    let mut q = RESTORE_QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    if q.len() >= 8 {
        log(format!(
            "Vehicles/Saved put_on slot={slot} result=failed reason=busy"
        ));
        return;
    }
    q.push_back(QueuedRestore {
        queued: Instant::now(),
        request: RestoreRequest::PutOn(slot),
    });
    log(format!("Vehicles/Saved put_on_request slot={slot} result=queued"));
}

/// Called by the spawner on the script fiber when the new entity exists.
pub fn begin_restore(vehicle: [u64; 2], slot: usize, saved: SavedVehicle) {
    queue_spawn_restore(vehicle, slot, saved, 0);
}

/// Dresses a freshly spawned plain car in one of the game's own recipes.
pub fn begin_version(vehicle: [u64; 2], model: u64, title: &str, version: u32) {
    let saved = SavedVehicle {
        name: title.into(),
        key: model,
        dirt: -1.0,
        ..Default::default()
    };
    queue_spawn_restore(vehicle, 0, saved, version);
}

fn queue_spawn_restore(vehicle: [u64; 2], slot: usize, saved: SavedVehicle, version: u32) {
    let mut q = RESTORE_QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    q.push_back(QueuedRestore {
        queued: Instant::now(),
        request: RestoreRequest::Spawn {
            vehicle,
            slot,
            saved,
            version,
        },
    });
}

/// Slot of the part that carries the whole body. Swapping it on a standing car
/// loses the body and turns the paint black, so a version keeps the fitted one.
const BODY_SLOT: u32 = 0xD418_625E;

/// A car saved from a version has that version's body. A standing car of another
/// build keeps its own (see `BODY_SLOT`) and gets everything else.
fn keep_fitted_body(
    saved: &mut SavedVehicle,
    fitted: &[u32],
    slot_of: impl Fn(u32) -> Option<u32>,
) {
    let is_body = |part: u32| slot_of(part) == Some(BODY_SLOT);
    let Some(body) = fitted.iter().copied().find(|&p| is_body(p)) else {
        return;
    };
    saved.slots.retain(|&(slot, _)| slot != BODY_SLOT);
    if !saved.parts.is_empty() {
        saved.parts.retain(|&p| !is_body(p));
        saved.parts.push(body);
    }
}

/// Restore target (slots, parts) for a version. Only slots the car offers and
/// the recipe fills once are set as slots; everything else is a loose part.
fn version_target(
    recipe: &[u32],
    fitted: &[u32],
    car_slots: &[u32],
    slot_of: impl Fn(u32) -> Option<u32>,
) -> Option<(Vec<(u32, u32)>, Vec<u32>)> {
    let body = fitted.iter().copied().find(|&p| slot_of(p) == Some(BODY_SLOT))?;
    let mut parts = vec![body];
    let mut slots: Vec<(u32, u32)> = Vec::new();
    let mut shared = HashSet::new();
    for &part in recipe {
        let slot = slot_of(part).filter(|&s| s != 0 && s != u32::MAX);
        if slot == Some(BODY_SLOT) || parts.contains(&part) {
            continue;
        }
        parts.push(part);
        if let Some(slot) = slot.filter(|s| car_slots.contains(s)) {
            if slots.iter().any(|&(s, _)| s == slot) {
                shared.insert(slot);
            } else {
                slots.push((slot, part));
            }
        }
    }
    slots.retain(|(slot, _)| !shared.contains(slot));
    Some((slots, parts))
}

/// The game built this car from the version's recipe: nothing left to fit.
unsafe fn log_built_version(job: &RestoreJob) {
    let v = job.vehicle;
    let fitted: Vec<u32> = unsafe { crate::vehicle_tools::saved_fitted_parts(v) }
        .unwrap_or_default()
        .into_iter()
        .map(|(_, hash)| hash)
        .collect();
    let recipe = unsafe { crate::vehicle_tools::saved_preset_parts(job.version, job.saved.key) };
    let missing = recipe.as_ref().map_or_else(
        |reason| reason.clone(),
        |parts| parts.iter().filter(|p| !fitted.contains(p)).count().to_string(),
    );
    log(format!(
        "Vehicles/Version built name=\"{}\" version=0x{:08X} kit=0x{:08X} fitted={} recipe={} missing={missing} result=ok",
        job.saved.name,
        job.version,
        job.kit_after,
        fitted.len(),
        recipe.map_or(0, |parts| parts.len())
    ));
}

unsafe fn load_version(job: &mut RestoreJob) -> Result<(), String> {
    let v = job.vehicle;
    let recipe = unsafe { crate::vehicle_tools::saved_preset_parts(job.version, job.saved.key) }?;
    let fitted: Vec<u32> = unsafe { crate::vehicle_tools::saved_fitted_parts(v) }?
        .into_iter()
        .map(|(_, hash)| hash)
        .collect();
    let car_slots = unsafe { crate::vehicle_tools::saved_slot_list(v) }?;
    (job.saved.slots, job.saved.parts) = version_target(&recipe, &fitted, &car_slots, |hash| {
        unsafe { crate::vehicle_tools::saved_mod_item_slot(hash) }
    })
    .ok_or("step=body_part_missing")?;
    strip_tracker_targets(&mut job.saved);
    log(format!(
        "Vehicles/Version load name=\"{}\" version=0x{:08X} recipe={} fitted={} slots={} parts={} result=ok",
        job.saved.name,
        job.version,
        recipe.len(),
        fitted.len(),
        job.saved.slots.len(),
        job.saved.parts.len()
    ));
    Ok(())
}

unsafe fn model_key(vehicle: [u64; 2]) -> Option<u64> {
    if !crate::vehicle_tools::raw_native_exists(NAT_GET_ENTITY_MODEL) {
        return None;
    }
    crate::vehicle_tools::raw_call(NAT_GET_ENTITY_MODEL, &[vehicle[0], vehicle[1]])
        .map(|r| r[0])
}

unsafe fn dirt_native_get(vehicle: [u64; 2]) -> Option<f32> {
    if !crate::vehicle_tools::raw_native_exists(NAT_GET_VEHICLE_DIRT_LEVEL) {
        return None;
    }
    let r = crate::vehicle_tools::raw_call(
        NAT_GET_VEHICLE_DIRT_LEVEL,
        &[vehicle[0], vehicle[1]],
    )?;
    let value = f32::from_bits(r[0] as u32);
    value.is_finite().then(|| value.clamp(0.0, 1.0))
}

/// Dirt read: VISE-confirmed GET_VEHICLE_DIRT_LEVEL first, then the existing
/// component +0xA4 readback. Returns the source label for logs.
unsafe fn dirt_get(vehicle: [u64; 2]) -> (Option<f32>, &'static str) {
    if let Some(value) = unsafe { dirt_native_get(vehicle) } {
        return (Some(value), "native");
    }
    if let Ok(value) = unsafe { crate::vehicle_tools::saved_dirt_readback(vehicle) }
        && value.is_finite()
    {
        return (Some(value.clamp(0.0, 1.0)), "component");
    }
    (None, "unavailable")
}

struct Capture {
    vehicle: SavedVehicle,
    display_name: String,
}

unsafe fn capture_live() -> Result<Capture, SaveRefusal> {
    let vehicle = crate::vehicle_tools::saved_current_vehicle();
    let has_vehicle = vehicle.is_some();
    if !has_vehicle {
        return Err(SaveRefusal::NotInVehicle);
    }
    let vehicle = vehicle.unwrap();
    let valid = crate::vehicle_tools::saved_entity_exists(vehicle);
    let key = if valid {
        unsafe { model_key(vehicle) }.unwrap_or(0)
    } else {
        0
    };
    capture_check(true, valid, key)?;
    let (model_name, display_name) = match crate::vehicle_tools::garage::owner::lookup_model_by_hash(key) {
        Some((name, title, _)) => (
            name.to_string(),
            if title.is_empty() {
                name.to_string()
            } else {
                title.to_string()
            },
        ),
        None => {
            let hex = format!("0x{key:016X}");
            (hex.clone(), hex)
        }
    };
    let preset = unsafe { preset_of(vehicle) };
    let kit = unsafe { crate::vehicle_tools::saved_kit(vehicle) }.unwrap_or(0);
    let (dirt_opt, dirt_source) = unsafe { dirt_get(vehicle) };
    let dirt = dirt_opt.unwrap_or(-1.0);
    let mut slots: Vec<(u32, u32)> = Vec::new();
    let mut from_game = false;
    if let Ok(list) = unsafe { crate::vehicle_tools::saved_slot_list(vehicle) }
        && !list.is_empty()
    {
        from_game = true;
        for slot in list {
            if let Some(item) = unsafe { crate::vehicle_tools::saved_slot_read(vehicle, slot) } {
                slots.push((slot, item));
            }
        }
    }
    if !from_game {
        for &slot in FALLBACK_SLOTS {
            if let Some(item) = unsafe { crate::vehicle_tools::saved_slot_read(vehicle, slot) }
                && item != 0
            {
                slots.push((slot, item));
            }
        }
    }
    let mut parts = Vec::new();
    let mut parts_readable = false;
    if let Ok(list) = unsafe { crate::vehicle_tools::saved_fitted_parts(vehicle) } {
        parts_readable = true;
        let mut seen = HashSet::new();
        for (_, hash) in list {
            if hash != 0 && seen.insert(hash) {
                parts.push(hash);
            }
        }
    }
    let extras = unsafe { crate::vehicle_tools::saved_read_extra_mask(vehicle) }.ok();
    let kit_presets = unsafe { crate::vehicle_tools::saved_possible_presets(vehicle) };
    let saved = normalize_vehicle(SavedVehicle {
        name: String::new(),
        model: model_name,
        key,
        kit,
        preset,
        dirt,
        slots,
        parts,
        extras,
        kit_presets,
    });
    log(format!(
        "Vehicles/Saved capture name=\"{}\" model={} key=0x{key:016X} kit=0x{:08X} preset=0x{preset:08X} slots={} ({}) parts={} dirt={dirt:.3} dirt_source={dirt_source} extras={} presets={} parts_readable={parts_readable} result=ok",
        display_name,
        saved.model,
        saved.kit,
        saved.slots.len(),
        if from_game { "game_slot_list" } else { "fallback_slots" },
        saved.parts.len(),
        saved.extras.map_or_else(|| "none".into(), |m| format!("0x{m:04X}")),
        saved.kit_presets.len(),
    ));
    Ok(Capture {
        vehicle: saved,
        display_name,
    })
}

unsafe fn process_save(req: SaveRequest) {
    let requested = req.slot;
    let result = (|| -> Result<(usize, SavedVehicle), SaveRefusal> {
        let cap = unsafe { capture_live() }?;
        let mut store = snapshot();
        let slot = store_captured(&mut store, requested, cap.vehicle, &cap.display_name)?;
        store.write_to(&data_path().ok_or(SaveRefusal::NoDataDir)?)
            .map_err(|_| SaveRefusal::WriteFailed)?;
        let saved = store.slots.get(&slot).cloned().unwrap_or_default();
        store_cache(store);
        Ok((slot, saved))
    })();
    match result {
        Ok((slot, saved)) => {
            log(format!(
                "Vehicles/Saved save slot={slot} name=\"{}\" model={} key=0x{:016X} kit=0x{:08X} preset=0x{:08X} slots={} parts={} dirt={:.3} extras={} presets={} result=ok",
                saved.name,
                saved.model,
                saved.key,
                saved.kit,
                saved.preset,
                saved.slots.len(),
                saved.parts.len(),
                saved.dirt,
                saved.extras.map_or_else(|| "none".into(), |m| format!("0x{m:04X}")),
                saved.kit_presets.len(),
            ));
            set_status(None);
        }
        Err(reason) => {
            log(format!(
                "Vehicles/Saved save slot={} result=failed reason={}",
                requested.unwrap_or(0),
                reason.reason()
            ));
            set_status(reason.status());
        }
    }
}

fn push_slot_failure(job: &mut RestoreJob, text: String) {
    if job.slot_fail_detail.is_empty() {
        job.slot_fail_detail = text;
    } else if job.slot_fail_detail.matches(';').count() < 3 {
        job.slot_fail_detail.push(';');
        job.slot_fail_detail.push_str(&text);
    }
}

fn opt_item(v: Option<u32>) -> String {
    v.map_or_else(|| "unknown".into(), |x| format!("0x{x:08X}"))
}

unsafe fn apply_preset_candidate(job: &mut RestoreJob) -> Result<(), &'static str> {
    let Some(&preset) = job.preset_candidates.get(job.preset_try_index) else {
        return Err("kit_unresolved");
    };
    if preset == 0 {
        return Err("kit_unresolved");
    }
    if !unsafe { crate::vehicle_tools::raw_native_exists(NAT_APPLY_VEHICLE_PRESET) } {
        return Err("preset_native_missing");
    }
    let v = job.vehicle;
    let applied = unsafe {
        crate::vehicle_tools::raw_call(
            NAT_APPLY_VEHICLE_PRESET,
            &[v[0], v[1], u64::from(preset)],
        )
    }
    .is_some();
    if !applied {
        return Err("preset_apply_failed");
    }
    job.preset = preset;
    remember_preset(v, preset);
    job.stage = Stage::PresetWait { frames: 0 };
    Ok(())
}

unsafe fn advance_restore(mut job: RestoreJob) -> RestoreStep {
    let v = job.vehicle;
    let begin = Instant::now();
    let spent = || begin.elapsed();
    let exists = unsafe { crate::vehicle_tools::saved_entity_exists(v) };
    match job.stage {
        Stage::WaitSettle(rem) => {
            if !exists {
                job.failure = Some("vehicle_gone");
                return finish_restore(job);
            }
            if rem > 1 {
                job.stage = Stage::WaitSettle(rem - 1);
            } else {
                job.stage = Stage::Preset;
            }
            RestoreStep::Continue(job)
        }
        Stage::Preset => {
            if !exists {
                job.failure = Some("vehicle_gone");
                return finish_restore(job);
            }
            job.kit_before = unsafe { crate::vehicle_tools::saved_kit(v) }.unwrap_or(0);
            job.kit_after = job.kit_before;
            let recipe = if job.version != 0 { job.version } else { job.saved.preset };
            let built = recipe != 0
                && unsafe { crate::vehicle_tools::saved_recipe(v) } == Some(recipe);
            if job.version != 0 && built {
                job.preset = recipe;
                remember_preset(v, recipe);
                unsafe { log_built_version(&job) };
                return finish_restore(job);
            }
            if job.version != 0 {
                if let Err(reason) = unsafe { load_version(&mut job) } {
                    log(format!(
                        "Vehicles/Version load name=\"{}\" version=0x{:08X} result=failed reason={reason}",
                        job.saved.name, job.version
                    ));
                    set_status(Some("Restore failed: see ModMenu.log"));
                    job.failure = Some("version_failed");
                    return finish_restore(job);
                }
                job.stage = Stage::RemovalInit;
                return RestoreStep::Continue(job);
            }
            if built && !job.saved.parts.is_empty() {
                job.preset = recipe;
                remember_preset(v, recipe);
                job.stage = Stage::RemovalInit;
                return RestoreStep::Continue(job);
            }
            if !built && crate::tabs::vehicles::is_version(recipe) {
                let fitted = unsafe { crate::vehicle_tools::saved_fitted_parts(v) }
                    .unwrap_or_default();
                let fitted: Vec<u32> = fitted.into_iter().map(|(_, hash)| hash).collect();
                keep_fitted_body(&mut job.saved, &fitted, |hash| unsafe {
                    crate::vehicle_tools::saved_mod_item_slot(hash)
                });
                job.stage = Stage::RemovalInit;
                return RestoreStep::Continue(job);
            }
            job.preset_candidates.clear();
            if job.saved.preset != 0 {
                job.preset_candidates.push(job.saved.preset);
            } else if job.saved.kit != 0 && job.kit_before != job.saved.kit {
                if let Some(p) = first_preset_for_kit(&job.saved.model, job.saved.kit) {
                    job.preset_candidates.push(p);
                }
                for &p in &job.saved.kit_presets {
                    if p != 0 && !job.preset_candidates.contains(&p) {
                        job.preset_candidates.push(p);
                    }
                }
            }
            job.preset_try_index = 0;
            if job.saved.preset == 0
                && (job.saved.kit == 0 || job.kit_before == job.saved.kit)
            {
                job.preset = 0;
                job.kit_after = job.kit_before;
                job.stage = Stage::RemovalInit;
            } else if job.preset_candidates.is_empty() {
                if job.failure.is_none() {
                    job.failure = Some("kit_unresolved");
                }
                job.kit_after = job.kit_before;
                job.stage = Stage::RemovalInit;
            } else if let Err(reason) = unsafe { apply_preset_candidate(&mut job) } {
                if job.failure.is_none() {
                    job.failure = Some(reason);
                }
                job.kit_after = job.kit_before;
                job.stage = Stage::RemovalInit;
            }
            RestoreStep::Continue(job)
        }
        Stage::PresetWait { frames } => {
            if !exists {
                job.failure = Some("vehicle_gone");
                return finish_restore(job);
            }
            let frames = frames.saturating_add(1);
            job.kit_after = unsafe { crate::vehicle_tools::saved_kit(v) }.unwrap_or(job.kit_after);
            let kit_ok = job.saved.kit == 0 || job.kit_after == job.saved.kit;
            if frames >= 5 {
                if kit_ok {
                    job.stage = Stage::RemovalInit;
                } else if job.preset_try_index + 1 < job.preset_candidates.len() {
                    job.preset_try_index += 1;
                    if let Err(reason) = unsafe { apply_preset_candidate(&mut job) } {
                        if job.failure.is_none() {
                            job.failure = Some(reason);
                        }
                        job.kit_after =
                            unsafe { crate::vehicle_tools::saved_kit(v) }.unwrap_or(job.kit_after);
                        job.stage = Stage::RemovalInit;
                    }
                } else if frames >= 30 {
                    if job.failure.is_none() {
                        job.failure = Some("kit_mismatch");
                    }
                    job.stage = Stage::RemovalInit;
                } else {
                    job.stage = Stage::PresetWait { frames };
                }
            } else {
                job.stage = Stage::PresetWait { frames };
            }
            RestoreStep::Continue(job)
        }
        Stage::RemovalInit => {
            if !exists {
                job.failure = Some("vehicle_gone");
                return finish_restore(job);
            }
            if job.old_defs.is_empty() {
                job.old_defs =
                    unsafe { crate::vehicle_tools::saved_fitted_parts(v) }.unwrap_or_default();
            }
            job.removal_hashes.clear();
            job.removal_next = 0;
            job.removal_deadline = None;
            if !job.saved.parts.is_empty() {
                match unsafe { crate::vehicle_tools::saved_fitted_parts(v) } {
                    Ok(now) => {
                        let current: Vec<u32> = now.into_iter().map(|(_, h)| h).collect();
                        job.removal_hashes = removal_diff_for_restore(
                            &job.saved.parts,
                            &job.saved.slots,
                            &current,
                            |hash| unsafe { crate::vehicle_tools::saved_mod_item_slot(hash) },
                        );
                        if job.removal_hashes.is_empty() {
                            job.stage = Stage::SlotsMutate;
                        } else {
                            log(format!(
                                "Vehicles/Saved restore slot={} stage=removal planned={} result=ok",
                                job.slot,
                                job.removal_hashes.len()
                            ));
                            job.stage = Stage::Removal;
                        }
                    }
                    Err(_) => {
                        log(format!(
                            "Vehicles/Saved restore slot={} stage=removal planned=unavailable result=skipped",
                            job.slot
                        ));
                        job.stage = Stage::SlotsMutate;
                    }
                }
            } else {
                job.stage = Stage::SlotsMutate;
            }
            RestoreStep::Continue(job)
        }
        Stage::Removal => {
            if !exists {
                job.failure = Some("vehicle_gone");
                return finish_restore(job);
            }
            if job.removal_next < job.removal_hashes.len() {
                job.removal_next =
                    run_budget(job.removal_next, job.removal_hashes.len(), spent, |i| {
                        let hash = job.removal_hashes[i];
                        let _ = unsafe { crate::vehicle_tools::saved_remove_part_hash(v, hash) };
                    });
                job.pace.removal_left = usize::MAX;
                job.removal_deadline = Some(Instant::now() + REMOVAL_DEADLINE);
                return RestoreStep::Continue(job);
            }
            let fitted: HashSet<u32> = unsafe { crate::vehicle_tools::saved_fitted_parts(v) }
                .map(|list| list.into_iter().map(|(_, h)| h).collect())
                .unwrap_or_default();
            let pending = job.removal_hashes.iter().filter(|h| fitted.contains(h)).count();
            if pending < job.pace.removal_left {
                job.pace.removal_left = pending;
                job.pace.removal_stall = 0;
            } else {
                job.pace.removal_stall += 1;
            }
            if pending == 0 {
                log(format!(
                    "Vehicles/Saved restore slot={} stage=removal removed={}/{} failed=0 result=ok",
                    job.slot,
                    job.removal_hashes.len(),
                    job.removal_hashes.len()
                ));
                job.stage = Stage::SlotsMutate;
            } else {
                let deadline = *job
                    .removal_deadline
                    .get_or_insert_with(|| Instant::now() + REMOVAL_DEADLINE);
                if job.pace.removal_stall >= REMOVAL_STALL_TICKS || Instant::now() >= deadline {
                    job.removal_failed = pending;
                    if job.failure.is_none() {
                        job.failure = Some("removal_timeout");
                    }
                    log(format!(
                        "Vehicles/Saved restore slot={} stage=removal removed={}/{} failed={pending} result=partial",
                        job.slot,
                        job.removal_hashes.len() - pending,
                        job.removal_hashes.len()
                    ));
                    job.stage = Stage::SlotsMutate;
                }
            }
            RestoreStep::Continue(job)
        }
        Stage::SlotsMutate => {
            if !exists {
                job.failure = Some("vehicle_gone");
                return finish_restore(job);
            }
            if job.old_defs.is_empty() {
                job.old_defs =
                    unsafe { crate::vehicle_tools::saved_fitted_parts(v) }.unwrap_or_default();
            }
            job.pace.slot_next =
                run_budget(job.pace.slot_next, job.saved.slots.len(), spent, |i| {
                    let (slot, item) = job.saved.slots[i];
                    job.slots_total += 1;
                    let cur = unsafe { crate::vehicle_tools::saved_slot_read(v, slot) };
                    if cur == Some(item) {
                        job.slots_ok += 1;
                        return;
                    }
                    let target = if item == 0 { None } else { Some(item) };
                    match unsafe { crate::vehicle_tools::saved_mutate_slot(v, slot, target) } {
                        Ok(_) => job.pending_slots.push(SlotPending {
                            slot,
                            want: item,
                            fallback_tried: false,
                        }),
                        Err(e) => {
                            job.slots_failed += 1;
                            push_slot_failure(&mut job, format!("0x{slot:08X}:{e}"));
                        }
                    }
                });
            if job.pace.slot_next < job.saved.slots.len() {
                return RestoreStep::Continue(job);
            }
            if job.pending_slots.is_empty() {
                job.stage = Stage::LooseInit;
            } else {
                job.slot_started = Instant::now();
                job.pace.slot_changed = Some(job.slot_started);
                job.stage = Stage::SlotsWait;
            }
            RestoreStep::Continue(job)
        }
        Stage::SlotsWait => {
            if !exists {
                job.failure = Some("vehicle_gone");
                return finish_restore(job);
            }
            let elapsed = job.slot_started.elapsed();
            let fallback_due = elapsed >= SLOT_FALLBACK_DELAY;
            let timed_out = elapsed >= SLOT_VERIFY_DEADLINE
                || job.pace.slot_changed.is_some_and(|at| at.elapsed() >= SLOT_STALL_DELAY);
            // Unsettled slots go to the back, so every slot gets its turn.
            run_budget(0, job.pending_slots.len(), spent, |_| {
                let mut pending = job.pending_slots.remove(0);
                let got = unsafe { crate::vehicle_tools::saved_slot_read(v, pending.slot) };
                match slot_poll_outcome(
                    got,
                    pending.want,
                    pending.fallback_tried,
                    fallback_due,
                    timed_out,
                ) {
                    SlotPollOutcome::Match => {
                        job.slots_ok += 1;
                        job.pace.slot_changed = Some(Instant::now());
                    }
                    SlotPollOutcome::RetryFallback => {
                        if let Some(cur) = got
                            && cur != 0
                            && cur != pending.want
                        {
                            let _ = unsafe {
                                crate::vehicle_tools::saved_remove_part_hash(v, cur)
                            };
                        }
                        if pending.want != 0 {
                            let _ = unsafe {
                                crate::vehicle_tools::saved_add_part_hash(v, pending.want)
                            };
                        }
                        pending.fallback_tried = true;
                        job.pace.slot_changed = Some(Instant::now());
                        job.pending_slots.push(pending);
                    }
                    SlotPollOutcome::Timeout => {
                        job.slots_failed += 1;
                        push_slot_failure(
                            &mut job,
                            format!(
                                "0x{:08X}:want=0x{:08X}:got={}",
                                pending.slot,
                                pending.want,
                                opt_item(got)
                            ),
                        );
                    }
                    SlotPollOutcome::Wait => job.pending_slots.push(pending),
                }
            });
            if job.pending_slots.is_empty() {
                job.stage = Stage::LooseInit;
                log(format!(
                    "Vehicles/Saved restore slot={} stage=slots ok={}/{} failed={} result={}",
                    job.slot,
                    job.slots_ok,
                    job.slots_total,
                    job.slots_failed,
                    if job.slots_failed == 0 { "ok" } else { "partial" }
                ));
            }
            RestoreStep::Continue(job)
        }
        Stage::LooseInit => {
            if !exists {
                job.failure = Some("vehicle_gone");
                return finish_restore(job);
            }
            match unsafe { crate::vehicle_tools::saved_fitted_parts(v) } {
                Ok(now) => {
                    let current: Vec<u32> = now.iter().map(|&(_, h)| h).collect();
                    let missing = missing_loose_parts(&job.saved.parts, &current, &job.saved.slots);
                    job.loose_total = missing.len();
                    let mut queue = Vec::new();
                    let mut invalid = 0usize;
                    for hash in missing {
                        if let Some(slot) = unsafe { crate::vehicle_tools::saved_mod_item_slot(hash) }
                            && slot == u32::MAX
                        {
                            invalid += 1;
                            continue;
                        }
                        queue.push(hash);
                    }
                    job.loose_queue = queue;
                    job.loose_failed = invalid;
                    if job.loose_total > 0 && job.loose_queue.is_empty() && job.failure.is_none() {
                        job.failure = Some("loose_parts_failed");
                    }
                    log(format!(
                        "Vehicles/Saved restore slot={} stage=loose planned={} queued={} invalid={invalid} result={}",
                        job.slot,
                        job.loose_total,
                        job.loose_queue.len(),
                        if job.loose_total == 0 || job.loose_queue.len() == job.loose_total {
                            "ok"
                        } else {
                            "partial"
                        }
                    ));
                    job.stage = loose_next_stage(job.loose_total, job.loose_queue.len());
                }
                Err(_) => {
                    job.loose_failed = job.saved.parts.len();
                    job.loose_total = job.saved.parts.len();
                    if job.failure.is_none() {
                        job.failure = Some("parts_unreadable");
                    }
                    job.stage = Stage::PostPartsWait(1);
                }
            }
            RestoreStep::Continue(job)
        }
        Stage::LooseAdd => {
            if !exists {
                job.failure = Some("vehicle_gone");
                return finish_restore(job);
            }
            let taken = run_budget(0, job.loose_queue.len(), spent, |i| {
                let hash = job.loose_queue[i];
                let (added, refused) =
                    unsafe { crate::vehicle_tools::saved_add_parts_by_hash(v, &[hash]) };
                job.loose_added += added;
                job.loose_failed += refused;
            });
            job.loose_attempted.extend(job.loose_queue.drain(..taken));
            if job.loose_queue.is_empty() {
                log(format!(
                    "Vehicles/Saved restore slot={} stage=loose added={}/{} refused={} result={}",
                    job.slot,
                    job.loose_added,
                    job.loose_total,
                    job.loose_failed,
                    if job.loose_failed == 0 {
                        "ok"
                    } else {
                        "partial"
                    }
                ));
                if job.loose_failed > 0 && job.failure.is_none() {
                    job.failure = Some("loose_parts_failed");
                }
                job.stage = Stage::PostPartsWait(3);
            }
            RestoreStep::Continue(job)
        }
        Stage::PostPartsWait(rem) => {
            if !exists {
                job.failure = Some("vehicle_gone");
                return finish_restore(job);
            }
            if rem > 1 {
                job.stage = Stage::PostPartsWait(rem - 1);
            } else if !job.loose_attempted.is_empty() {
                job.stage = Stage::LooseVerify;
            } else {
                job.stage = Stage::Dirt;
            }
            RestoreStep::Continue(job)
        }
        Stage::LooseVerify => {
            if !exists {
                job.failure = Some("vehicle_gone");
                return finish_restore(job);
            }
            match unsafe { crate::vehicle_tools::saved_fitted_parts(v) } {
                Ok(now) => {
                    let current: HashSet<u32> = now.into_iter().map(|(_, h)| h).collect();
                    let missing = job
                        .loose_attempted
                        .iter()
                        .copied()
                        .filter(|h| !current.contains(h))
                        .count();
                    job.loose_verified_missing = missing;
                    if missing > 0 {
                        if job.failure.is_none() {
                            job.failure = Some("loose_verify_missing");
                        }
                    } else if job.loose_failed > 0 && job.failure.is_none() {
                        job.failure = Some("loose_parts_failed");
                    }
                    log(format!(
                        "Vehicles/Saved restore slot={} stage=loose_verify added={}/{} missing={missing} refused={} result={}",
                        job.slot,
                        job.loose_added,
                        job.loose_total,
                        job.loose_failed,
                        if missing == 0 && job.loose_failed == 0 {
                            "ok"
                        } else {
                            "partial"
                        }
                    ));
                }
                Err(_) => {
                    log(format!(
                        "Vehicles/Saved restore slot={} stage=loose_verify readback=unavailable result=unknown",
                        job.slot
                    ));
                }
            }
            job.stage = Stage::Dirt;
            RestoreStep::Continue(job)
        }
        Stage::Dirt => {
            if !exists {
                job.failure = Some("vehicle_gone");
                return finish_restore(job);
            }
            if job.saved.dirt >= 0.0 {
                if unsafe { crate::vehicle_tools::raw_native_exists(NAT_SET_VEHICLE_DIRT_LEVEL) } {
                    let value = job.saved.dirt.clamp(0.0, 1.0);
                    let called = unsafe {
                        crate::vehicle_tools::raw_call(
                            NAT_SET_VEHICLE_DIRT_LEVEL,
                            &[v[0], v[1], value.to_bits() as u64],
                        )
                    }
                    .is_some();
                    let (readback, source) = unsafe { dirt_get(v) };
                    job.dirt_note = format!(
                        "called={called} value={value:.3} readback={} readback_source={source}",
                        readback.map_or_else(|| "n/a".into(), |x| format!("{x:.3}"))
                    );
                    if !called && job.failure.is_none() {
                        job.failure = Some("dirt_native_failed");
                    }
                } else {
                    job.dirt_note = "skipped:native_missing".into();
                    if job.failure.is_none() {
                        job.failure = Some("dirt_native_missing");
                    }
                }
            } else {
                job.dirt_note = "skipped".into();
            }
            let dirt_failed = dirt_note_failed(&job.dirt_note);
            log(format!(
                "Vehicles/Saved restore slot={} stage=dirt {} result={}",
                job.slot,
                job.dirt_note,
                if dirt_failed { "partial" } else { "ok" }
            ));
            job.stage = Stage::Extras;
            RestoreStep::Continue(job)
        }
        Stage::Extras => {
            if !exists {
                job.failure = Some("vehicle_gone");
                return finish_restore(job);
            }
            if let Some(mask) = job.saved.extras {
                match (
                    unsafe { crate::vehicle_tools::saved_extras_available_mask(v) },
                    unsafe { crate::vehicle_tools::saved_read_extra_mask(v) },
                ) {
                    (Ok(avail), Ok(cur)) => {
                        let mut changed = 0usize;
                        let mut failed = 0usize;
                        for bit in 0..13u32 {
                            let flag = 1u32 << bit;
                            if avail & flag == 0 {
                                continue;
                            }
                            let want = mask & flag != 0;
                            let have = cur & flag != 0;
                            if want != have {
                                match unsafe {
                                    crate::vehicle_tools::saved_set_extra_bit(v, bit, want)
                                } {
                                    Ok(()) => changed += 1,
                                    Err(_) => failed += 1,
                                }
                            }
                        }
                        job.extras_note = format!(
                            "changed={changed} failed={failed} avail=0x{avail:04X}"
                        );
                        if failed > 0 && job.failure.is_none() {
                            job.failure = Some("extras_failed");
                        }
                    }
                    _ => job.extras_note = "unavailable".into(),
                }
            } else {
                job.extras_note = "skipped".into();
            }
            let extras_failed = extras_note_failed(&job.extras_note);
            log(format!(
                "Vehicles/Saved restore slot={} stage=extras {} result={}",
                job.slot,
                job.extras_note,
                if extras_failed { "partial" } else { "ok" }
            ));
            // Let the game apply the queued mod changes to the visible car
            // before the native-only visual verification/settle pass.
            job.verify_wait = VERIFY_SETTLE_TICKS;
            job.stage = Stage::Visual;
            RestoreStep::Continue(job)
        }
        Stage::Visual => {
            if !exists {
                job.failure = Some("vehicle_gone");
                return finish_restore(job);
            }
            if !job.pace.repairs.is_empty() {
                let taken = run_budget(0, job.pace.repairs.len(), spent, |i| unsafe {
                    match job.pace.repairs[i] {
                        Repair::Add(hash) => {
                            crate::vehicle_tools::saved_add_part_hash(v, hash);
                        }
                        Repair::Slot(slot, want) => {
                            let target = (want != 0).then_some(want);
                            let _ = crate::vehicle_tools::saved_mutate_slot(v, slot, target);
                        }
                        Repair::Remove(hash) => {
                            if crate::vehicle_tools::saved_remove_part_hash(v, hash) {
                                job.visual_removed += 1;
                            }
                        }
                    }
                });
                job.pace.repairs.drain(..taken);
                return RestoreStep::Continue(job);
            }
            if job.verify_wait > 0 {
                job.verify_wait -= 1;
                return RestoreStep::Continue(job);
            }
            job.visual_next = run_budget(job.visual_next, job.saved.slots.len(), spent, |i| {
                let (slot, want) = job.saved.slots[i];
                if unsafe { crate::vehicle_tools::saved_slot_read(v, slot) } != Some(want) {
                    job.pace.slot_mismatch.push((slot, want));
                }
            });
            if job.visual_next < job.saved.slots.len() {
                return RestoreStep::Continue(job);
            }
            job.visual_next = 0;
            // Native-only repaint/settle: VISE's live copy-look recipe uses
            // SET_VEHICLE_MOD_ADD/REMOVE (no raw internal visual routine) and
            // reads the installed list back after ~1.5 s, repeating missing
            // changes for up to three rounds. This keeps the script fiber alive
            // even if the build's internal visual routines change.
            let desired = desired_item_set(&job.saved.parts, &job.saved.slots);
            let current_parts = match unsafe { crate::vehicle_tools::saved_fitted_parts(v) } {
                Ok(list) => list.into_iter().map(|(_, h)| h).collect::<Vec<_>>(),
                Err(_) => {
                    job.visual_ok = false;
                    job.visual_note = "native_settle verified=false readback=unavailable".into();
                    if job.failure.is_none() {
                        job.failure = Some("parts_unreadable");
                    }
                    log(format!(
                        "Vehicles/Saved restore slot={} stage=visual {} result=partial",
                        job.slot, job.visual_note
                    ));
                    return finish_restore(job);
                }
            };
            let (missing, unexpected) = installed_diff(&desired, &current_parts);
            let diff = Diff {
                missing,
                unexpected,
                slots: std::mem::take(&mut job.pace.slot_mismatch),
            };
            let step = verify_step(job.verify_round, &diff, job.pace.last_diff.as_ref());
            if step == VerifyStep::Done {
                job.removal_failed = 0;
                job.slots_failed = 0;
                job.slots_ok = job.slots_total;
                job.slot_fail_detail.clear();
                job.loose_failed = 0;
                job.loose_verified_missing = 0;
                if matches!(
                    job.failure,
                    Some(
                        "removal_timeout"
                            | "loose_parts_failed"
                            | "loose_verify_missing"
                            | "verify_mismatch"
                    )
                ) {
                    job.failure = None;
                }
                if job.failure.is_none() {
                    if dirt_note_failed(&job.dirt_note) {
                        job.failure = Some("dirt_failed");
                    } else if extras_note_failed(&job.extras_note) {
                        job.failure = Some("extras_failed");
                    }
                }
                job.visual_ok = true;
                job.visual_note = format!(
                    "native_settle verified=true items={} slots={}/{} missing=0 unexpected=0 removed={} failed=0",
                    desired.len(),
                    job.slots_total,
                    job.slots_total,
                    job.visual_removed
                );
                log(format!(
                    "Vehicles/Saved restore slot={} stage=visual {} result=ok",
                    job.slot, job.visual_note
                ));
                return finish_restore(job);
            }
            if step != VerifyStep::GiveUp {
                job.verify_round += 1;
                if step == VerifyStep::Repair {
                    job.pace.repairs = diff.repairs();
                }
                job.visual_note = format!(
                    "native_settle round={} missing={} unexpected={} slot_mismatch={} calls={}",
                    job.verify_round,
                    diff.missing.len(),
                    diff.unexpected.len(),
                    diff.slots.len(),
                    job.pace.repairs.len()
                );
                log(format!(
                    "Vehicles/Saved restore slot={} stage=visual {} result=retry",
                    job.slot, job.visual_note
                ));
                job.pace.last_diff = Some(diff);
                job.verify_wait = VERIFY_SETTLE_TICKS;
                return RestoreStep::Continue(job);
            }
            job.visual_ok = false;
            if job.failure.is_none() {
                job.failure = Some("verify_mismatch");
            }
            job.visual_note = format!(
                "native_settle verified=false rounds={} missing={} unexpected={} slot_mismatch={}",
                job.verify_round,
                diff.missing.len(),
                diff.unexpected.len(),
                diff.slots.len()
            );
            log(format!(
                "Vehicles/Saved restore slot={} stage=visual {} result=partial",
                job.slot, job.visual_note
            ));
            finish_restore(job)
        }
    }
}

fn restore_result(job: &RestoreJob, entity_ok: bool) -> &'static str {
    let any_fail = job.failure.is_some()
        || job.removal_failed > 0
        || job.slots_failed > 0
        || job.loose_failed > 0
        || job.loose_verified_missing > 0
        || job.visual_failed > 0
        || !job.visual_ok;
    let restored_any = job.slots_ok > 0
        || job.loose_added > 0
        || job.preset != 0
        || job.kit_after != 0;
    if !entity_ok {
        "failed"
    } else if any_fail && !restored_any {
        "failed"
    } else if any_fail {
        "partial"
    } else {
        "ok"
    }
}

/// Logs the one stable final restore summary line. Safe to call from the UI
/// watchdog too: it never touches the game, it only formats job state.
fn log_restore_summary(job: &RestoreJob, result: &'static str) {
    log(format!(
        "Vehicles/Saved restore slot={} stage={} kind={} vehicle=0x{:x}:0x{:x} name=\"{}\" model={} preset=0x{:08X} kit_before=0x{:08X} kit_after=0x{:08X} kit_saved=0x{:08X} removal_failed={} slots_ok={}/{} slots_failed={} slot_failures=[{}] loose_added={}/{} loose_failed={} loose_missing_after={} dirt={} extras={} visual={} failure={} result={result}",
        job.slot,
        job.stage.name(),
        job.kind.name(),
        job.vehicle[0],
        job.vehicle[1],
        job.saved.name,
        job.saved.model,
        job.preset,
        job.kit_before,
        job.kit_after,
        job.saved.kit,
        job.removal_failed,
        job.slots_ok,
        job.slots_total,
        job.slots_failed,
        job.slot_fail_detail,
        job.loose_added,
        job.loose_total,
        job.loose_failed,
        job.loose_verified_missing,
        job.dirt_note,
        job.extras_note,
        job.visual_note,
        job.failure.unwrap_or("none"),
    ));
}

fn finish_restore(job: RestoreJob) -> RestoreStep {
    let entity_ok = unsafe { crate::vehicle_tools::saved_entity_exists(job.vehicle) };
    let result = restore_result(&job, entity_ok);
    log_restore_summary(&job, result);
    RestoreStep::Done(job)
}

fn log_restore_timing(job: &RestoreJob) {
    log(format!(
        "Vehicles/Saved restore slot={} stage=timing name=\"{}\" version=0x{:08X} total_ms={} {}",
        job.slot,
        job.saved.name,
        job.version,
        job.started.elapsed().as_millis(),
        job.pace.summary()
    ));
}

unsafe fn start_restore_request(req: RestoreRequest) {
    match req {
        RestoreRequest::Spawn {
            vehicle,
            slot,
            mut saved,
            version,
        } => {
            strip_tracker_targets(&mut saved);
            if !unsafe { crate::vehicle_tools::saved_entity_exists(vehicle) } {
                log(format!(
                    "Vehicles/Saved restore slot={slot} kind=spawn vehicle=0x{:x}:0x{:x} result=failed reason=vehicle_gone",
                    vehicle[0], vehicle[1]
                ));
                set_status(Some("Restore failed: see ModMenu.log"));
                return;
            }
            log(format!(
                "Vehicles/Saved restore_start slot={slot} kind=spawn vehicle=0x{:x}:0x{:x} name=\"{}\" model={} key=0x{:016X} preset=0x{:08X} kit=0x{:08X} slots={} parts={} presets={}",
                vehicle[0],
                vehicle[1],
                saved.name,
                saved.model,
                saved.key,
                saved.preset,
                saved.kit,
                saved.slots.len(),
                saved.parts.len(),
                saved.kit_presets.len()
            ));
            let job = RestoreJob {
                vehicle,
                slot,
                saved,
                kind: RestoreKind::Spawn,
                version,
                stage: Stage::WaitSettle(4),
                started: Instant::now(),
                last_progress: Instant::now(),
                epoch: restore_epoch(),
                preset: 0,
                preset_candidates: Vec::new(),
                preset_try_index: 0,
                kit_before: 0,
                kit_after: 0,
                old_defs: Vec::new(),
                removal_hashes: Vec::new(),
                removal_next: 0,
                removal_deadline: None,
                removal_failed: 0,
                pending_slots: Vec::new(),
                slot_started: Instant::now(),
                slots_total: 0,
                slots_ok: 0,
                slots_failed: 0,
                slot_fail_detail: String::new(),
                loose_queue: Vec::new(),
                loose_attempted: Vec::new(),
                loose_total: 0,
                loose_added: 0,
                loose_failed: 0,
                loose_verified_missing: 0,
                dirt_note: "skipped".into(),
                extras_note: "skipped".into(),
                visual_note: "skipped".into(),
                visual_ok: true,
                visual_next: 0,
                visual_removed: 0,
                visual_failed: 0,
                verify_round: 0,
                verify_wait: 0,
                failure: None,
                pace: Pace::default(),
            };
            *RESTORE_JOB.lock().unwrap_or_else(|e| e.into_inner()) = Some(job);
        }
        RestoreRequest::PutOn(slot) => {
            let store = snapshot();
            let Some(mut saved) = store.slot(slot).cloned() else {
                log(format!(
                    "Vehicles/Saved put_on slot={slot} result=failed reason=slot_empty"
                ));
                set_status(Some("Slot is empty"));
                return;
            };
            strip_tracker_targets(&mut saved);
            let Some(vehicle) = (unsafe { crate::vehicle_tools::saved_current_vehicle() }) else {
                log(format!(
                    "Vehicles/Saved put_on slot={slot} result=failed reason=not_in_vehicle"
                ));
                set_status(Some("Get in a vehicle first"));
                return;
            };
            let key = unsafe { model_key(vehicle) }.unwrap_or(0);
            if key != saved.key {
                log(format!(
                    "Vehicles/Saved put_on slot={slot} vehicle=0x{:x}:0x{:x} model=0x{key:016X} expected=0x{:016X} result=failed reason=wrong_model",
                    vehicle[0], vehicle[1], saved.key
                ));
                set_status(Some("That saved vehicle is another model: spawn it instead"));
                return;
            }
            log(format!(
                "Vehicles/Saved restore_start slot={slot} kind=put_on vehicle=0x{:x}:0x{:x} name=\"{}\" model={} key=0x{:016X} preset=0x{:08X} kit=0x{:08X} slots={} parts={} presets={}",
                vehicle[0],
                vehicle[1],
                saved.name,
                saved.model,
                saved.key,
                saved.preset,
                saved.kit,
                saved.slots.len(),
                saved.parts.len(),
                saved.kit_presets.len()
            ));
            let job = RestoreJob {
                vehicle,
                slot,
                saved,
                kind: RestoreKind::PutOn,
                version: 0,
                stage: Stage::WaitSettle(4),
                started: Instant::now(),
                last_progress: Instant::now(),
                epoch: restore_epoch(),
                preset: 0,
                preset_candidates: Vec::new(),
                preset_try_index: 0,
                kit_before: 0,
                kit_after: 0,
                old_defs: Vec::new(),
                removal_hashes: Vec::new(),
                removal_next: 0,
                removal_deadline: None,
                removal_failed: 0,
                pending_slots: Vec::new(),
                slot_started: Instant::now(),
                slots_total: 0,
                slots_ok: 0,
                slots_failed: 0,
                slot_fail_detail: String::new(),
                loose_queue: Vec::new(),
                loose_attempted: Vec::new(),
                loose_total: 0,
                loose_added: 0,
                loose_failed: 0,
                loose_verified_missing: 0,
                dirt_note: "skipped".into(),
                extras_note: "skipped".into(),
                visual_note: "skipped".into(),
                visual_ok: true,
                visual_next: 0,
                visual_removed: 0,
                visual_failed: 0,
                verify_round: 0,
                verify_wait: 0,
                failure: None,
                pace: Pace::default(),
            };
            *RESTORE_JOB.lock().unwrap_or_else(|e| e.into_inner()) = Some(job);
        }
    }
}

/// Runs once per ViceHook script fiber tick (from the Vehicles tab tick).
pub unsafe fn tick() {
    if let Some(req) = SAVE_QUEUE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .pop_front()
    {
        if crate::vehicle_tools::saved_service_ready() {
            unsafe { process_save(req) };
        } else {
            log(format!(
                "Vehicles/Saved save slot={} result=failed reason=service_unavailable",
                req.slot.unwrap_or(0)
            ));
        }
    }
    let active = RESTORE_JOB
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take();
    if let Some(mut job) = active {
        let now = Instant::now();
        if duration_reached(now, job.started, RESTORE_MAX_DURATION) {
            *RESTORE_ACTIVE.lock().unwrap_or_else(|e| e.into_inner()) = None;
            if job.failure.is_none() {
                job.failure = Some("restore_timeout");
            }
            log_restore_summary(&job, "failed");
            log_restore_timing(&job);
            return;
        }
        job.last_progress = now;
        let stage = job.stage.name();
        *RESTORE_ACTIVE.lock().unwrap_or_else(|e| e.into_inner()) = Some(job.clone());
        match unsafe { advance_restore(job) } {
            RestoreStep::Continue(mut job) => {
                job.pace.record(stage, now.elapsed());
                if job.epoch == restore_epoch() {
                    job.last_progress = Instant::now();
                    *RESTORE_JOB.lock().unwrap_or_else(|e| e.into_inner()) = Some(job);
                }
                *RESTORE_ACTIVE.lock().unwrap_or_else(|e| e.into_inner()) = None;
            }
            RestoreStep::Done(mut job) => {
                job.pace.record(stage, now.elapsed());
                log_restore_timing(&job);
                *RESTORE_ACTIVE.lock().unwrap_or_else(|e| e.into_inner()) = None;
            }
        }
    } else if let Some(queued) = RESTORE_QUEUE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .pop_front()
    {
        unsafe { start_restore_request(queued.request) };
    }
}

fn clear_restore_queue_logged(reason: &str, now: Instant) -> usize {
    let mut queue = RESTORE_QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let cleared = queue.len();
    let oldest_ms = queue
        .front()
        .map(|queued| {
            now.checked_duration_since(queued.queued)
                .unwrap_or_default()
                .as_millis()
        })
        .unwrap_or(0);
    queue.clear();
    drop(queue);
    if cleared > 0 {
        log(format!(
            "Vehicles/Saved restore_queue cleared={cleared} oldest_age_ms={oldest_ms} result=failed reason={reason}"
        ));
    }
    cleared
}

/// UI-thread watchdog: a restore job that has not ticked for
/// [`RESTORE_STALE_TIMEOUT`] (for example because a fault stopped the script
/// fiber) is cleared and gets a final summary line with `failure=stale_timeout`.
/// This never calls game code.
pub fn watchdog() {
    let now = Instant::now();
    let (any_job, stale) = {
        let mut job_guard = RESTORE_JOB.lock().unwrap_or_else(|e| e.into_inner());
        let mut active_guard = RESTORE_ACTIVE
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let stale = take_stale_restore_at(&mut job_guard, now, RESTORE_STALE_TIMEOUT)
            .or_else(|| take_stale_restore_at(&mut active_guard, now, RESTORE_STALE_TIMEOUT));
        if stale.is_some() {
            job_guard.take();
            active_guard.take();
        }
        (job_guard.is_some() || active_guard.is_some(), stale)
    };
    if let Some((mut job, age)) = stale {
        RESTORE_EPOCH.fetch_add(1, Ordering::AcqRel);
        if job.failure.is_none() {
            job.failure = Some("stale_timeout");
        }
        log(format!(
            "Vehicles/Saved restore slot={} stale_reset stage={} age_ms={} result=failed reason=stale_timeout",
            job.slot,
            job.stage.name(),
            age.as_millis()
        ));
        log_restore_summary(&job, "failed");
        log_restore_timing(&job);
        clear_restore_queue_logged("stale_restore", now);
        return;
    }
    if !any_job {
        let queue_stale = RESTORE_QUEUE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .front()
            .is_some_and(|queued| duration_reached(now, queued.queued, RESTORE_STALE_TIMEOUT));
        if queue_stale {
            clear_restore_queue_logged("stale_queue", now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(key: u64) -> SavedVehicle {
        SavedVehicle {
            name: "Banshee".into(),
            model: "banshee".into(),
            key,
            kit: 0x0303_3181,
            preset: 0xBDDD_879C,
            dirt: 0.42,
            slots: vec![
                (0x1324_C9DA, 0x1D07_C02C),
                (0x8CB8_1681, 0),
                (0x975A_C445, 0x18A4_FBC0),
            ],
            parts: vec![0x1D07_C02C, 0x18A4_FBC0, 0x0178_32A4],
            extras: Some(0x0000_0105),
            kit_presets: vec![0x0654_0D01, 0x1A46_5A63],
        }
    }

    #[test]
    fn encode_decode_roundtrips_every_saved_field() {
        let v = sample(0xEFB6_6E4C_27A5_07ED);
        let encoded = encode_vehicle(&v);
        assert!(encoded.contains("1D07C02C") && encoded.contains("8CB81681:0"));
        assert!(encoded.ends_with("|X00000105|6540D01,1A465A63"), "{encoded}");
        assert_eq!(decode_vehicle(&encoded), Some(v.clone()));
        let mut store = Store::default();
        assert!(store.set_slot(1, v.clone()));
        let text = store.to_text();
        let (reloaded, corrupt) = parse_text(&text);
        assert_eq!(corrupt, 0);
        assert_eq!(reloaded.count, START_SLOTS);
        assert_eq!(reloaded.slot(1), Some(&v));
    }

    #[test]
    fn names_with_separators_and_newlines_are_sanitized_and_roundtrip() {
        let mut v = sample(7);
        v.name = "  My | Car\r\n\t Name  ".into();
        let encoded = encode_vehicle(&v);
        assert!(!encoded.contains('\n') && !encoded.contains('\r'));
        assert_eq!(encoded.split('|').count(), 10, "no extra separators: {encoded}");
        let decoded = decode_vehicle(&encoded).unwrap();
        assert_eq!(decoded.name, "My Car Name");
        let long = "A".repeat(100);
        let sanitized = sanitize_name(&long);
        assert_eq!(sanitized.chars().count(), MAX_NAME_CHARS);
        assert_eq!(sanitize_name(" |\n\t "), "");
        // Manual corrupt name field with separators still cannot break the line.
        let raw = format!("bad\r\nname|banshee|{:016X}|0|0|-1|||", 7u64);
        let decoded = decode_vehicle(&raw).unwrap();
        assert_eq!(decoded.name, "bad name");
        assert_eq!(decoded.key, 7);
    }

    #[test]
    fn empty_and_corrupt_entries_are_tolerated_and_count_is_clamped() {
        let text = "\
; comment
count = 2
slot.1 =
slot.2 = garbage line
slot.3 = Good|banshee|0000000000000001|0|0|0.25|1324C9DA:1D07C02C|1D07C02C
slot.4 = BadKey|banshee|0000000000000000|0|0|-1||
slot.999999 = TooBig|banshee|0000000000000002|0|0|-1||
slot.5 = Clamped|comet|0000000000000003|0|0|5.5|0:1,1324C9DA:ZZ,975AC445:18A4FBC0|1111,1111,0,2222
";
        let (store, corrupt) = parse_text(text);
        assert_eq!(store.count, START_SLOTS, "count below 10 clamps up");
        assert_eq!(corrupt, 3, "garbage, BadKey and out-of-range slot");
        assert!(store.slot(1).is_none() && store.slot(2).is_none() && store.slot(4).is_none());
        let good = store.slot(3).unwrap();
        assert_eq!(good.name, "Good");
        assert_eq!(good.slots, vec![(0x1324_C9DA, 0x1D07_C02C)]);
        let clamped = store.slot(5).unwrap();
        assert_eq!(clamped.dirt, 1.0);
        // Invalid slot token (0:1) and malformed item are skipped; valid kept.
        assert_eq!(clamped.slots, vec![(0x975A_C445, 0x18A4_FBC0)]);
        assert_eq!(clamped.parts, vec![0x1111, 0x2222]);
        let (high, _) = parse_text("count = 999\n");
        assert_eq!(high.count, MAX_SLOTS);
        let (expanded, _) = parse_text("count = 10\nslot.12 = Hi|comet|1|0|0|-1||\n");
        assert_eq!(expanded.count, 12);
    }

    #[test]
    fn validation_clamps_dirt_limits_and_duplicates() {
        let mut v = SavedVehicle {
            name: String::new(),
            model: "banshee".into(),
            key: 1,
            dirt: f32::NAN,
            slots: (1..=(MAX_SLOT_ENTRIES as u32 + 20))
                .map(|i| (i, i))
                .chain(std::iter::once((5, 0x5555)))
                .chain(std::iter::once((0, 0x9999)))
                .collect(),
            parts: (1..=(MAX_PART_ENTRIES as u32 + 20))
                .map(|i| i)
                .chain(std::iter::once(5))
                .chain(std::iter::once(0))
                .collect(),
            extras: None,
            ..Default::default()
        };
        let normalized = normalize_vehicle(v.clone());
        assert_eq!(normalized.dirt, -1.0);
        assert_eq!(normalized.name, "");
        assert_eq!(normalized.slots.len(), MAX_SLOT_ENTRIES);
        assert!(normalized.slots.iter().all(|(slot, _)| *slot != 0));
        // Duplicate slot 5 keeps the first value (5, 5), drops the later one.
        assert_eq!(
            normalized.slots.iter().filter(|(slot, _)| *slot == 5).count(),
            1
        );
        assert!(normalized.slots.contains(&(5, 5)));
        assert!(normalized.slots.contains(&(1, 1)));
        assert_eq!(normalized.parts.len(), MAX_PART_ENTRIES);
        assert!(normalized.parts.iter().all(|p| *p != 0));
        // Dirt above one clamps to one; negative stays the -1 sentinel.
        v.dirt = 4.0;
        assert_eq!(normalize_vehicle(v.clone()).dirt, 1.0);
        v.dirt = -0.5;
        assert_eq!(normalize_vehicle(v).dirt, -1.0);
        let decoded = decode_vehicle("Neg|banshee|1|0|0|-2|||").unwrap();
        assert_eq!(decoded.dirt, -1.0);
        let decoded = decode_vehicle("High|banshee|1|0|0|3|||").unwrap();
        assert_eq!(decoded.dirt, 1.0);
    }

    #[test]
    fn normalize_strips_tracker_slot_and_tracker_parts_from_saved_restore() {
        let mut v = sample(1);
        v.slots = vec![
            (0x8C57_0222, 0x3A40_2C7E),
            (0x1324_C9DA, 0x1D07_C02C),
            (0x975A_C445, 0x8BC8_BE8D),
        ];
        v.parts = vec![
            0x3A40_2C7E,
            0x8BC8_BE8D,
            0xBCD8_A25F,
            0x2147_F71C,
            0x6CFD_DD3E,
            0x8C57_0222,
            0x1D07_C02C,
        ];
        let normalized = normalize_vehicle(v);
        assert_eq!(normalized.slots, vec![(0x1324_C9DA, 0x1D07_C02C)]);
        assert_eq!(normalized.parts, vec![0x1D07_C02C]);
        // Decoding an old saved line that still carries the tracker slot drops it too.
        let decoded = decode_vehicle(
            "Tracked|banshee|1|0|0|-1|8C570222:3A402C7E,1324C9DA:1D07C02C|3A402C7E,1D07C02C||",
        )
        .unwrap();
        assert_eq!(decoded.slots, vec![(0x1324_C9DA, 0x1D07_C02C)]);
        assert_eq!(decoded.parts, vec![0x1D07_C02C]);
    }

    #[test]
    fn auto_name_uses_display_name_and_slot_suffix_for_duplicates() {
        let mut store = Store::default();
        let mut a = sample(1);
        a.name = "Banshee".into();
        assert!(store.set_slot(1, a));
        assert_eq!(auto_name("Banshee", 2, &store), "Banshee (2)");
        assert_eq!(auto_name("  ", 3, &store), "Vehicle 3");
        assert_eq!(auto_name("Comet\r\nS2", 4, &store), "Comet S2");
        // Overwriting the same slot does not suffix its own old name.
        assert_eq!(auto_name("Banshee", 1, &store), "Banshee");
    }

    #[test]
    fn slot_allocation_overwrite_full_and_add_more_limits() {
        let mut store = Store::default();
        for n in 1..=START_SLOTS {
            let mut v = sample(1_000 + n as u64);
            v.name = format!("Car {n}");
            assert!(store.set_slot(n, v));
        }
        assert_eq!(store.first_free(), None);
        assert_eq!(allocate_slot(&store, None), Err(SaveRefusal::AllSlotsFull));
        let mut cap = sample(99);
        cap.name.clear();
        assert_eq!(
            store_captured(&mut store, None, cap.clone(), "Cap"),
            Err(SaveRefusal::AllSlotsFull)
        );
        // Overwriting an occupied slot is allowed and auto-names.
        let slot = store_captured(&mut store, Some(4), cap.clone(), "New Car").unwrap();
        assert_eq!(slot, 4);
        assert_eq!(store.slot(4).unwrap().name, "New Car");
        assert_eq!(
            allocate_slot(&store, Some(0)),
            Err(SaveRefusal::SlotOutOfRange)
        );
        assert_eq!(
            allocate_slot(&store, Some(START_SLOTS + 1)),
            Err(SaveRefusal::SlotOutOfRange)
        );
        assert_eq!(
            store_captured(&mut store, Some(11), cap.clone(), "X"),
            Err(SaveRefusal::SlotOutOfRange)
        );
        // Bad model key is refused before allocation.
        let mut bad = cap;
        bad.key = 0;
        assert_eq!(
            store_captured(&mut store, Some(1), bad, "X"),
            Err(SaveRefusal::InvalidVehicle)
        );
        // Add More Slots 10 at a time up to 200, then refuses.
        let mut prev = store.count;
        while store.count < MAX_SLOTS {
            let n = store.add_slots();
            assert_eq!(n, prev + STEP_SLOTS);
            prev = n;
        }
        assert_eq!(store.count, MAX_SLOTS);
        assert_eq!(store.add_slots(), MAX_SLOTS);
        assert_eq!(allocate_slot(&store, Some(MAX_SLOTS)), Ok(MAX_SLOTS));
        assert_eq!(
            allocate_slot(&store, Some(MAX_SLOTS + 1)),
            Err(SaveRefusal::SlotOutOfRange)
        );
    }

    #[test]
    fn delete_rename_and_reload_persistence_are_atomic() {
        let dir = std::env::temp_dir().join(format!(
            "modmenu-saved-vehicles-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE_NAME);
        let mut store = Store::default();
        assert!(store.set_slot(2, sample(123)));
        assert!(store.set_slot(5, sample(456)));
        store.write_to(&path).unwrap();
        let (loaded, corrupt) = load_from(&path).unwrap();
        assert_eq!(corrupt, 0);
        assert_eq!(loaded, store);
        let leftovers: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "temp files left: {leftovers:?}");
        let mut loaded = loaded;
        assert_eq!(loaded.rename_slot(2, "  Renamed\nCar "), Ok("Renamed Car".into()));
        assert_eq!(loaded.rename_slot(5, "|\r\n"), Err(()));
        assert_eq!(loaded.rename_slot(9, "Gone"), Err(()));
        assert!(loaded.remove_slot(2).is_some());
        assert!(loaded.remove_slot(2).is_none());
        loaded.write_to(&path).unwrap();
        let (reloaded, _) = load_from(&path).unwrap();
        assert_eq!(reloaded.slot(2), None);
        assert_eq!(reloaded.slot(5).unwrap().name, "Banshee");
        // Missing file is an empty default store.
        let (missing, corrupt) = load_from(&dir.join("missing.ini")).unwrap();
        assert_eq!(missing, Store::default());
        assert_eq!(corrupt, 0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reset_to_defaults_keeps_saved_vehicles_file() {
        let dir = std::env::temp_dir().join(format!(
            "modmenu-saved-vehicles-reset-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let ini = dir.join("ModMenu.ini");
        let saved_path = dir.join(FILE_NAME);
        let mut store = Store::default();
        assert!(store.set_slot(1, sample(321)));
        store.write_to(&saved_path).unwrap();
        let before = fs::read_to_string(&saved_path).unwrap();
        fs::write(&ini, "[ModMenu]\r\nLanguage = de\r\n[Vehicles]\r\nSpawnInside = 0\r\n").unwrap();
        let mut m = crate::menu::Menu::fake();
        assert!(crate::tabs::settings::reset_everything(&mut m, Some(&ini)));
        assert_eq!(fs::read_to_string(&saved_path).unwrap(), before);
        assert_eq!(load_from(&saved_path).unwrap().0, store);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn not_in_vehicle_and_invalid_vehicle_are_refused() {
        assert_eq!(
            capture_check(false, false, 0),
            Err(SaveRefusal::NotInVehicle)
        );
        assert_eq!(
            capture_check(true, false, 0),
            Err(SaveRefusal::InvalidVehicle)
        );
        assert_eq!(
            capture_check(true, true, 0),
            Err(SaveRefusal::InvalidVehicle)
        );
        assert_eq!(capture_check(true, true, 0xEFB6), Ok(()));
        assert_eq!(SaveRefusal::NotInVehicle.reason(), "not_in_vehicle");
        assert_eq!(
            SaveRefusal::NotInVehicle.status(),
            Some("Get in a vehicle first")
        );
        assert_eq!(SaveRefusal::AllSlotsFull.reason(), "all_slots_full");
        // With the native gate uninitialized (offline tests), capture reads no
        // current vehicle and refuses cleanly instead of touching anything.
        assert!(matches!(
            unsafe { capture_live() },
            Err(SaveRefusal::NotInVehicle)
        ));
    }

    #[test]
    fn kit_preset_fallback_and_missing_loose_parts() {
        assert_eq!(
            first_preset_for_kit("lowline", 0x5542_604E),
            Some(0x25A2_17E7)
        );
        assert_eq!(
            first_preset_for_kit("Lowline", 0x5542_604E),
            Some(0x25A2_17E7)
        );
        assert_eq!(first_preset_for_kit("banshee", 0), None);
        assert_eq!(first_preset_for_kit("unknownmodel", 0x1234), None);
        assert_eq!(
            missing_loose_parts(
                &[1, 2, 3, 4, 3],
                &[2],
                &[(0x10, 3), (0x11, 0)]
            ),
            vec![1, 4]
        );
        assert!(missing_loose_parts(&[], &[1], &[]).is_empty());
        assert_eq!(
            missing_loose_parts(&[3], &[], &[(0x10, 3)]),
            Vec::<u32>::new(),
            "a saved slot's part is left to the slot step"
        );
    }

    #[test]
    fn kit_presets_roundtrip_clamp_and_old_files_decode() {
        let mut v = sample(77);
        v.kit_presets = vec![0x1111_2222, 0, 0x1111_2222, 0x3333_4444];
        let encoded = encode_vehicle(&v);
        assert!(encoded.ends_with("|11112222,33334444"), "{encoded}");
        let decoded = decode_vehicle(&encoded).unwrap();
        assert_eq!(decoded.kit_presets, vec![0x1111_2222, 0x3333_4444]);
        // Older 9-field (extras) and 8-field (Kerosene) lines decode with no presets.
        let old9 = "Old|banshee|1|0|0|-1|||X00000001";
        assert_eq!(decode_vehicle(old9).unwrap().kit_presets, Vec::<u32>::new());
        let old8 = "Old|banshee|1|0|0|-1||";
        let decoded = decode_vehicle(old8).unwrap();
        assert_eq!(decoded.kit_presets, Vec::<u32>::new());
        assert_eq!(decoded.extras, None);
        // Limits and dedupe apply.
        let mut huge = sample(88);
        huge.kit_presets = (0..(MAX_PRESET_ENTRIES as u32 + 10)).collect();
        assert_eq!(
            normalize_vehicle(huge).kit_presets.len(),
            MAX_PRESET_ENTRIES
        );
    }

    #[test]
    fn removal_diff_keeps_saved_parts_and_slots_and_removes_others() {
        assert_eq!(
            removal_diff(
                &[1, 2, 0],
                &[(0x10, 3), (0x11, 0)],
                &[1, 4, 2, 5, 4, 0]
            ),
            vec![4, 5]
        );
        assert!(removal_diff(&[], &[], &[1, 2]).len() == 2);
        assert!(removal_diff(&[1, 2], &[], &[2, 1]).is_empty());
    }

    #[test]
    fn full_200_slots_roundtrip_validation_and_failed_write_leave_old_file() {
        let dir = std::env::temp_dir().join(format!(
            "modmenu-saved-vehicles-full-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE_NAME);
        let mut store = Store::default();
        while store.count < MAX_SLOTS {
            store.add_slots();
        }
        for n in 1..=MAX_SLOTS {
            let mut v = sample(10_000 + n as u64);
            v.name = format!("Car {n}");
            assert!(store.set_slot(n, v));
        }
        assert_eq!(store.used(), MAX_SLOTS);
        store.write_to(&path).unwrap();
        let (loaded, corrupt) = load_from(&path).unwrap();
        assert_eq!(corrupt, 0);
        assert_eq!(loaded, store);
        assert!(store.roundtrip_ok(&store.to_text()));
        assert!(!store.roundtrip_ok("slot.1 = corrupt"));
        // Failed write (target is a directory): no partial replacement, no temp left.
        let before = fs::read_to_string(&path).unwrap();
        let blocked = dir.join("blocked.ini");
        fs::create_dir_all(&blocked).unwrap();
        assert!(store.write_to(&blocked).is_err());
        assert!(blocked.is_dir());
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
        let leftovers: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "temp files left: {leftovers:?}");
        let _ = fs::remove_dir_all(&dir);
    }

    fn restore_job_fixture(now: Instant, last_progress: Instant) -> RestoreJob {
        RestoreJob {
            vehicle: [0x1111, 0x2222],
            slot: 1,
            saved: sample(0xEFB6_6E4C_27A5_07ED),
            kind: RestoreKind::Spawn,
            version: 0,
            stage: Stage::SlotsWait,
            started: now,
            last_progress,
            epoch: restore_epoch(),
            preset: 0,
            preset_candidates: Vec::new(),
            preset_try_index: 0,
            kit_before: 0,
            kit_after: 0,
            old_defs: Vec::new(),
            removal_hashes: Vec::new(),
            removal_next: 0,
            removal_deadline: None,
            removal_failed: 0,
            pending_slots: Vec::new(),
            slot_started: now,
            slots_total: 0,
            slots_ok: 0,
            slots_failed: 0,
            slot_fail_detail: String::new(),
            loose_queue: Vec::new(),
            loose_attempted: Vec::new(),
            loose_total: 0,
            loose_added: 0,
            loose_failed: 0,
            loose_verified_missing: 0,
            dirt_note: "skipped".into(),
            extras_note: "skipped".into(),
            visual_note: "skipped".into(),
            visual_ok: true,
            visual_next: 0,
            visual_removed: 0,
            visual_failed: 0,
            verify_round: 0,
            verify_wait: 0,
            failure: None,
            pace: Pace::default(),
        }
    }

    #[test]
    fn restore_stage_decisions_cover_slot_fallback_loose_and_visual_batches() {
        assert_eq!(
            slot_poll_outcome(Some(7), 7, false, false, true),
            SlotPollOutcome::Match
        );
        assert_eq!(
            slot_poll_outcome(Some(0), 7, false, true, false),
            SlotPollOutcome::RetryFallback
        );
        assert_eq!(
            slot_poll_outcome(Some(0), 7, true, true, false),
            SlotPollOutcome::Wait
        );
        assert_eq!(
            slot_poll_outcome(Some(0x0060_4380), 0, false, true, false),
            SlotPollOutcome::RetryFallback,
            "a slot that should be empty retries clearing its old item"
        );
        assert_eq!(
            slot_poll_outcome(Some(0), 0, false, true, false),
            SlotPollOutcome::Match,
            "clearing a slot matches wanted 0 without fallback"
        );
        assert_eq!(
            slot_poll_outcome(None, 7, true, true, true),
            SlotPollOutcome::Timeout
        );
        assert_eq!(loose_next_stage(0, 0), Stage::Dirt);
        assert_eq!(loose_next_stage(3, 0), Stage::PostPartsWait(1));
        assert_eq!(loose_next_stage(3, 2), Stage::LooseAdd);
        assert_eq!(Stage::SlotsWait.name(), "slots_wait");
        assert_eq!(Stage::LooseAdd.name(), "loose_add");
        assert_eq!(Stage::Dirt.name(), "dirt");
        assert_eq!(Stage::Extras.name(), "extras");
        assert_eq!(Stage::Visual.name(), "visual");
    }

    #[test]
    fn stale_restore_job_is_taken_after_timeout_and_fresh_is_kept() {
        let now = Instant::now();
        let old = now
            .checked_sub(RESTORE_STALE_TIMEOUT + Duration::from_millis(1))
            .unwrap();
        let mut stale = Some(restore_job_fixture(now, old));
        let (job, age) = take_stale_restore_at(&mut stale, now, RESTORE_STALE_TIMEOUT)
            .expect("stale restore must be reset");
        assert_eq!(job.slot, 1);
        assert_eq!(job.stage, Stage::SlotsWait);
        assert!(age >= RESTORE_STALE_TIMEOUT);
        assert!(stale.is_none());

        let mut fresh = Some(restore_job_fixture(now, now));
        assert!(take_stale_restore_at(&mut fresh, now, RESTORE_STALE_TIMEOUT).is_none());
        assert!(fresh.is_some(), "fresh restore must not be cleared");

        let mut boundary = Some(restore_job_fixture(now, now));
        assert!(
            take_stale_restore_at(
                &mut boundary,
                now + RESTORE_STALE_TIMEOUT,
                RESTORE_STALE_TIMEOUT
            )
            .is_some()
        );
    }

    #[test]
    fn restore_result_maps_failures_and_restored_work() {
        let now = Instant::now();
        let mut job = restore_job_fixture(now, now);
        assert_eq!(restore_result(&job, true), "ok");
        assert_eq!(restore_result(&job, false), "failed");
        job.slots_ok = 376;
        job.failure = Some("loose_parts_failed");
        assert_eq!(restore_result(&job, true), "partial");
        job.slots_ok = 0;
        assert_eq!(
            restore_result(&job, true),
            "failed",
            "failure with no restored work is failed"
        );
        job.failure = None;
        job.slots_ok = 376;
        job.visual_failed = 1;
        assert_eq!(restore_result(&job, true), "partial");
    }

    #[test]
    fn desired_diff_and_removal_filter_cover_slot_and_loose_parts() {
        let saved_parts = [1u32, 2, 0];
        let saved_slots = [(0x10u32, 3u32), (0x11, 0)];
        let desired = desired_item_set(&saved_parts, &saved_slots);
        assert_eq!(desired.len(), 3);
        assert!(desired.contains(&1) && desired.contains(&2) && desired.contains(&3));
        let (missing, unexpected) = installed_diff(&desired, &[1, 2, 3, 4, 4, 5, 0]);
        assert_eq!(missing, Vec::<u32>::new());
        assert_eq!(unexpected, vec![4, 5]);
        let (missing, unexpected) = installed_diff(&desired, &[1, 9]);
        assert_eq!(missing, vec![2, 3]);
        assert_eq!(unexpected, vec![9]);

        // Slot-covered current items are left to the slot step; loose current
        // items outside the saved slot set still go through the removal stage.
        let current = [3u32, 4, 5, 6, 1];
        let diff = removal_diff_for_restore(
            &saved_parts,
            &saved_slots,
            &current,
            |hash| match hash {
                3 => Some(0x10), // saved slot -> handled by slot step
                4 => Some(0x11), // saved slot (wanted empty) -> cleared by slot step
                5 => Some(0x99), // slot not in saved list -> remove up front
                6 => None,       // loose part -> remove up front
                _ => Some(u32::MAX),
            },
        );
        assert_eq!(diff, vec![5, 6]);
    }

    #[test]
    fn restore_busy_covers_stored_active_and_queued_work() {
        assert!(!restore_busy_from(false, false, 0));
        assert!(restore_busy_from(true, false, 0));
        assert!(restore_busy_from(false, true, 0));
        assert!(restore_busy_from(false, false, 1));
    }

    #[test]
    fn budget_does_one_slow_part_or_many_quick_ones_per_tick() {
        let run = |next: usize, len: usize, cost_us: u64| {
            let clock = std::cell::Cell::new(Duration::ZERO);
            let mut done = Vec::new();
            let left = run_budget(next, len, || clock.get(), |i| {
                clock.set(clock.get() + Duration::from_micros(cost_us));
                done.push(i);
            });
            (left, done)
        };
        assert_eq!(run(0, 117, 16_000), (1, vec![0]), "one add is over the budget");
        assert_eq!(run(116, 117, 16_000), (117, vec![116]));
        assert_eq!(run(0, 117, 500), (5, vec![0, 1, 2, 3, 4]));
        assert_eq!(run(3, 6, 1), (6, vec![3, 4, 5]));
        assert_eq!(run(6, 6, 1), (6, vec![]));
    }

    #[test]
    fn verify_repeats_calls_only_after_a_change() {
        let diff = |missing: &[u32], unexpected: &[u32], slots: &[(u32, u32)]| Diff {
            missing: missing.into(),
            unexpected: unexpected.into(),
            slots: slots.into(),
        };
        let none = Diff::default();
        let first = diff(&[7, 8], &[9], &[(0x10, 8), (0x11, 0)]);
        assert_eq!(verify_step(0, &none, None), VerifyStep::Done);
        assert_eq!(verify_step(VERIFY_ROUNDS, &none, Some(&first)), VerifyStep::Done);
        assert_eq!(verify_step(0, &first, None), VerifyStep::Repair);
        assert_eq!(verify_step(1, &first, Some(&first)), VerifyStep::Wait);
        assert_eq!(verify_step(2, &first, Some(&first)), VerifyStep::GiveUp);
        assert_eq!(verify_step(1, &diff(&[7], &[], &[]), Some(&first)), VerifyStep::Repair);
        assert_eq!(verify_step(VERIFY_ROUNDS, &first, None), VerifyStep::GiveUp);
        let refused = diff(&[], &[9], &[]);
        assert_eq!(verify_step(0, &refused, None), VerifyStep::Repair);
        assert_eq!(verify_step(1, &refused, Some(&refused)), VerifyStep::GiveUp);

        // 8 belongs to slot 0x10, so only the slot step fits it.
        assert_eq!(
            first.repairs(),
            [Repair::Add(7), Repair::Slot(0x10, 8), Repair::Slot(0x11, 0), Repair::Remove(9)]
        );
    }

    #[test]
    fn timing_names_the_longest_tick_and_sums_stages() {
        let mut pace = Pace::default();
        pace.record("preset", Duration::from_millis(2));
        pace.record("slots_mutate", Duration::from_millis(16));
        pace.record("slots_mutate", Duration::from_millis(33));
        pace.record("visual", Duration::from_millis(1));
        assert_eq!(
            pace.summary(),
            "ticks=4 work_ms=52.0 longest_tick_ms=33.0 longest_stage=slots_mutate stage_ms=[preset=2.0 slots_mutate=49.0 visual=1.0]"
        );
    }

    #[test]
    fn saved_version_keeps_the_body_of_another_build() {
        let slot_of = |p: u32| Some(if p <= 2 { BODY_SLOT } else { 0x100 });
        let mut saved = SavedVehicle {
            slots: vec![(BODY_SLOT, 2), (0x100, 10)],
            parts: vec![2, 10],
            ..Default::default()
        };
        let mut unreadable = SavedVehicle { parts: Vec::new(), ..saved.clone() };
        keep_fitted_body(&mut saved, &[1, 11], slot_of);
        assert_eq!((saved.slots, saved.parts), (vec![(0x100, 10)], vec![10, 1]));
        keep_fitted_body(&mut unreadable, &[1, 11], slot_of);
        assert_eq!((unreadable.slots, unreadable.parts), (vec![(0x100, 10)], vec![]));
    }

    #[test]
    fn version_keeps_the_body_and_sets_only_unique_car_slots() {
        // part -> slot: 1/2 bodies, 10/11 share a slot, 20 unique, 30 not on the car.
        let slot_of = |p: u32| match p {
            1 | 2 => Some(BODY_SLOT),
            10 | 11 => Some(0x100),
            20 | 21 => Some(0x200),
            30 => Some(0x300),
            _ => Some(u32::MAX),
        };
        let recipe = [2, 10, 11, 20, 20, 30, 40];
        let car_slots = [BODY_SLOT, 0x100, 0x200];
        let (slots, parts) = version_target(&recipe, &[21, 1], &car_slots, slot_of).unwrap();
        assert_eq!(slots, vec![(0x200, 20)]);
        assert_eq!(parts, vec![1, 10, 11, 20, 30, 40]);
        assert!(version_target(&recipe, &[21], &car_slots, slot_of).is_none());
    }
}
