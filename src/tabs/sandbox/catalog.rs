//! Model pools for Sandbox spawning (Vehicle Launcher, Car Rain, Ped Rain,
//! Money Gun), derived strictly from our repository's existing vehicle and
//! spawner catalogs.

use crate::vehicle_preview::model_hash;
use std::sync::LazyLock;

pub(crate) const VEHICLE_CLASSES: &[(&str, Option<usize>)] = &[
    ("Any", None),
    ("Super", Some(1)),
    ("Sports", Some(2)),
    ("Muscle", Some(4)),
    ("SUVs & Pickups", Some(6)),
    ("Off-Road", Some(7)),
    ("Motorcycles & Bicycles", Some(8)),
    ("Police & Service", Some(12)),
    ("Emergency & Military", Some(11)),
    ("Helicopters", Some(14)),
    ("Planes", Some(15)),
];

pub(crate) const PED_RAIN_KINDS: &[&str] = &["People", "Animals", "People & Animals"];

pub(crate) const CASH_STYLES: &[(&str, u64)] = &[
    ("Cash Roll", 0),
    ("Cash Clip", 0),
    ("Cash Envelope", 0),
    ("Marked Bills", 0xCD61_8C56_1719_50A2),
];

const CASH_MODEL_NAMES: [&str; 3] = [
    "prop_am_com_cash_roll_pocket_01a",
    "prop_am_com_cash_clip_pocket_01b",
    "prop_am_com_cash_envelope_pocket_01a",
];

pub(crate) fn cash_model_key(style: usize) -> u64 {
    let idx = style.min(CASH_STYLES.len() - 1);
    if CASH_STYLES[idx].1 != 0 {
        CASH_STYLES[idx].1
    } else {
        model_hash(CASH_MODEL_NAMES[idx])
    }
}

struct Pools {
    vehicles: Vec<Vec<u64>>,
    people: Vec<u64>,
    animals: Vec<u64>,
}

static POOLS: LazyLock<Pools> = LazyLock::new(|| {
    let entries: &[(usize, &str, &str, Option<u64>)] = include!("../vehicles/catalog.in");
    let mut vehicles: Vec<Vec<u64>> = vec![Vec::new(); VEHICLE_CLASSES.len()];
    for &(cat, name, _, custom_key) in entries {
        // Skip Boats (13) and Special Versions (16) from generic "Any" launches/rain.
        let key = custom_key.unwrap_or_else(|| model_hash(name));
        if key == 0 {
            continue;
        }
        if cat != 13 && cat != 16 && !vehicles[0].contains(&key) {
            vehicles[0].push(key);
        }
        for (i, &(_, filter)) in VEHICLE_CLASSES.iter().enumerate().skip(1) {
            if filter == Some(cat) && !vehicles[i].contains(&key) {
                vehicles[i].push(key);
            }
        }
    }

    let mut people = Vec::new();
    let mut animals = Vec::new();
    for line in include_str!("../spawner/models.tsv").lines() {
        let mut cols = line.split('\t');
        let (Some(kind), Some(group), Some(name)) = (cols.next(), cols.next(), cols.next()) else {
            continue;
        };
        let key = model_hash(name);
        if key == 0 {
            continue;
        }
        if kind == "People"
            && matches!(
                group,
                "Everyday life"
                    | "Gangs"
                    | "Public safety"
                    | "Trades and services"
                    | "Visitors"
                    | "Hospitality"
                    | "Sport and leisure"
            )
        {
            if !people.contains(&key) {
                people.push(key);
            }
        } else if kind == "Animals" && group != "Fish" && !animals.contains(&key) {
            animals.push(key);
        }
    }

    Pools {
        vehicles,
        people,
        animals,
    }
});

pub(crate) fn pick_vehicle(class_idx: usize, seed: u64, skipped: &[u64]) -> Option<u64> {
    let idx = class_idx.min(VEHICLE_CLASSES.len() - 1);
    let list = &POOLS.vehicles[idx];
    if list.is_empty() {
        return None;
    }
    let start = (seed as usize) % list.len();
    for off in 0..list.len() {
        let k = list[(start + off) % list.len()];
        if !skipped.contains(&k) {
            return Some(k);
        }
    }
    None
}

pub(crate) fn pick_ped(kind_idx: usize, seed: u64, skipped: &[u64]) -> Option<u64> {
    let (a, b): (&[u64], &[u64]) = match kind_idx {
        0 => (&POOLS.people, &[]),
        1 => (&POOLS.animals, &[]),
        _ => (&POOLS.people, &POOLS.animals),
    };
    let total = a.len() + b.len();
    if total == 0 {
        return None;
    }
    let start = (seed as usize) % total;
    for off in 0..total {
        let i = (start + off) % total;
        let k = if i < a.len() { a[i] } else { b[i - a.len()] };
        if !skipped.contains(&k) {
            return Some(k);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ped_pools_preserve_source_order() {
        let mut people = Vec::new();
        let mut animals = Vec::new();
        for line in include_str!("../spawner/models.tsv").lines() {
            let mut fields = line.split('\t');
            let (kind, group, id) = (fields.next().unwrap(), fields.next().unwrap(), fields.next().unwrap());
            match kind {
                "People" if !matches!(group, "Named cast" | "Supporting roles" | "Encounters" | "Missions") => {
                    people.push(model_hash(id));
                }
                "Animals" if group != "Fish" => animals.push(model_hash(id)),
                _ => {}
            }
        }
        assert_eq!(people.len(), 1041);
        assert_eq!(animals.len(), 254);
        assert_eq!(POOLS.people, people);
        assert_eq!(POOLS.animals, animals);
    }

    #[test]
    fn catalogs_are_populated() {
        for i in 0..VEHICLE_CLASSES.len() {
            assert!(
                pick_vehicle(i, 7, &[]).is_some(),
                "vehicle class {} empty",
                VEHICLE_CLASSES[i].0
            );
        }
        for k in 0..PED_RAIN_KINDS.len() {
            assert!(
                pick_ped(k, 13, &[]).is_some(),
                "ped rain kind {} empty",
                PED_RAIN_KINDS[k]
            );
        }
        for s in 0..CASH_STYLES.len() {
            assert_ne!(cash_model_key(s), 0);
        }
    }
}
