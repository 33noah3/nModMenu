//! Animation catalog parser, category and subcategory grouping.
//!
//! Format of `catalog.txt`:
//!     category | subcategory | label | dict | clip | flags
//!
//! Lines starting with `#` and blank lines are ignored. Every entry is validated
//! for non-empty fields, known category and subcategory, known flags, and
//! uniqueness across both display labels and `(dict, clip)` pairs.

use std::collections::HashSet;
use std::sync::OnceLock;

pub const CATEGORIES: &[&str] = &[
    "Dances",
    "Emotes",
    "Gestures",
    "Sit & Lie",
    "Fitness",
    "Work",
    "Sports & Tricks",
    "Misc",
];

#[derive(Clone, Copy, Debug)]
pub struct SubcategoryDef {
    pub category: usize,
    pub name: &'static str,
    pub heading: &'static str,
    pub token: &'static str,
    pub key_name: &'static str,
}

pub const SUBCATEGORIES: &[SubcategoryDef] = &[
    // 0: Dances (0..6)
    SubcategoryDef { category: 0, name: "Hip Hop", heading: "ANIMATIONS / DANCES / HIP HOP", token: "AnimationsDancesHipHop", key_name: "Dances / Hip Hop" },
    SubcategoryDef { category: 0, name: "Latin", heading: "ANIMATIONS / DANCES / LATIN", token: "AnimationsDancesLatin", key_name: "Dances / Latin" },
    SubcategoryDef { category: 0, name: "Rock", heading: "ANIMATIONS / DANCES / ROCK", token: "AnimationsDancesRock", key_name: "Dances / Rock" },
    SubcategoryDef { category: 0, name: "Techno & EDM", heading: "ANIMATIONS / DANCES / TECHNO & EDM", token: "AnimationsDancesTechnoEdm", key_name: "Dances / Techno & EDM" },
    SubcategoryDef { category: 0, name: "Club & Groove", heading: "ANIMATIONS / DANCES / CLUB & GROOVE", token: "AnimationsDancesClubGroove", key_name: "Dances / Club & Groove" },
    SubcategoryDef { category: 0, name: "Twerk & Pole", heading: "ANIMATIONS / DANCES / TWERK & POLE", token: "AnimationsDancesTwerkPole", key_name: "Dances / Twerk & Pole" },
    // 1: Emotes (6..10)
    SubcategoryDef { category: 1, name: "Cheers & Social", heading: "ANIMATIONS / EMOTES / CHEERS & SOCIAL", token: "AnimationsEmotesCheers", key_name: "Emotes / Cheers & Social" },
    SubcategoryDef { category: 1, name: "Food, Drink & Smoke", heading: "ANIMATIONS / EMOTES / FOOD, DRINK & SMOKE", token: "AnimationsEmotesFoodDrink", key_name: "Emotes / Food, Drink & Smoke" },
    SubcategoryDef { category: 1, name: "Phone & Camera", heading: "ANIMATIONS / EMOTES / PHONE & CAMERA", token: "AnimationsEmotesPhoneCamera", key_name: "Emotes / Phone & Camera" },
    SubcategoryDef { category: 1, name: "Moods & Idles", heading: "ANIMATIONS / EMOTES / MOODS & IDLES", token: "AnimationsEmotesMoodsIdles", key_name: "Emotes / Moods & Idles" },
    // 2: Gestures (10..15)
    SubcategoryDef { category: 2, name: "Insults & Aggro", heading: "ANIMATIONS / GESTURES / INSULTS & AGGRO", token: "AnimationsGesturesInsults", key_name: "Gestures / Insults & Aggro" },
    SubcategoryDef { category: 2, name: "Nods & Head", heading: "ANIMATIONS / GESTURES / NODS & HEAD", token: "AnimationsGesturesNods", key_name: "Gestures / Nods & Head" },
    SubcategoryDef { category: 2, name: "Waves & Greetings", heading: "ANIMATIONS / GESTURES / WAVES & GREETINGS", token: "AnimationsGesturesWaves", key_name: "Gestures / Waves & Greetings" },
    SubcategoryDef { category: 2, name: "Shrugs & Expressive", heading: "ANIMATIONS / GESTURES / SHRUGS & EXPRESSIVE", token: "AnimationsGesturesShrugs", key_name: "Gestures / Shrugs & Expressive" },
    SubcategoryDef { category: 2, name: "Police", heading: "ANIMATIONS / GESTURES / POLICE", token: "AnimationsGesturesPolice", key_name: "Gestures / Police" },
    // 3: Sit & Lie (15..19)
    SubcategoryDef { category: 3, name: "Sitting", heading: "ANIMATIONS / SIT & LIE / SITTING", token: "AnimationsSitLieSitting", key_name: "Sit & Lie / Sitting" },
    SubcategoryDef { category: 3, name: "Lying & Beach", heading: "ANIMATIONS / SIT & LIE / LYING & BEACH", token: "AnimationsSitLieLying", key_name: "Sit & Lie / Lying & Beach" },
    SubcategoryDef { category: 3, name: "Leaning", heading: "ANIMATIONS / SIT & LIE / LEANING", token: "AnimationsSitLieLeaning", key_name: "Sit & Lie / Leaning" },
    SubcategoryDef { category: 3, name: "Kneel & Squat", heading: "ANIMATIONS / SIT & LIE / KNEEL & SQUAT", token: "AnimationsSitLieKneel", key_name: "Sit & Lie / Kneel & Squat" },
    // 4: Fitness (19..22)
    SubcategoryDef { category: 4, name: "Bodyweight & Warmup", heading: "ANIMATIONS / FITNESS / BODYWEIGHT & WARMUP", token: "AnimationsFitnessBodyweight", key_name: "Fitness / Bodyweight & Warmup" },
    SubcategoryDef { category: 4, name: "Free Weights", heading: "ANIMATIONS / FITNESS / FREE WEIGHTS", token: "AnimationsFitnessWeights", key_name: "Fitness / Free Weights" },
    SubcategoryDef { category: 4, name: "Gym Machines & Bars", heading: "ANIMATIONS / FITNESS / GYM MACHINES & BARS", token: "AnimationsFitnessMachines", key_name: "Fitness / Gym Machines & Bars" },
    // 5: Work (22..27)
    SubcategoryDef { category: 5, name: "Cleaning", heading: "ANIMATIONS / WORK / CLEANING", token: "AnimationsWorkCleaning", key_name: "Work / Cleaning" },
    SubcategoryDef { category: 5, name: "Construction & Repair", heading: "ANIMATIONS / WORK / CONSTRUCTION & REPAIR", token: "AnimationsWorkConstruction", key_name: "Work / Construction & Repair" },
    SubcategoryDef { category: 5, name: "Lawn & Garden", heading: "ANIMATIONS / WORK / LAWN & GARDEN", token: "AnimationsWorkLawn", key_name: "Work / Lawn & Garden" },
    SubcategoryDef { category: 5, name: "Food & Retail", heading: "ANIMATIONS / WORK / FOOD & RETAIL", token: "AnimationsWorkFoodRetail", key_name: "Work / Food & Retail" },
    SubcategoryDef { category: 5, name: "Security & Guard", heading: "ANIMATIONS / WORK / SECURITY & GUARD", token: "AnimationsWorkSecurity", key_name: "Work / Security & Guard" },
    // 6: Sports & Tricks (27..30)
    SubcategoryDef { category: 6, name: "Sports", heading: "ANIMATIONS / SPORTS & TRICKS / SPORTS", token: "AnimationsSportsSports", key_name: "Sports & Tricks / Sports" },
    SubcategoryDef { category: 6, name: "Flips", heading: "ANIMATIONS / SPORTS & TRICKS / FLIPS", token: "AnimationsSportsFlips", key_name: "Sports & Tricks / Flips" },
    SubcategoryDef { category: 6, name: "Dives", heading: "ANIMATIONS / SPORTS & TRICKS / DIVES", token: "AnimationsSportsDives", key_name: "Sports & Tricks / Dives" },
    // 7: Misc (30..33)
    SubcategoryDef { category: 7, name: "Reading & Tech", heading: "ANIMATIONS / MISC / READING & TECH", token: "AnimationsMiscReading", key_name: "Misc / Reading & Tech" },
    SubcategoryDef { category: 7, name: "Street & Errands", heading: "ANIMATIONS / MISC / STREET & ERRANDS", token: "AnimationsMiscErrands", key_name: "Misc / Street & Errands" },
    SubcategoryDef { category: 7, name: "Water & Wash", heading: "ANIMATIONS / MISC / WATER & WASH", token: "AnimationsMiscWater", key_name: "Misc / Water & Wash" },
];

pub const SUBCATEGORY_COUNT: usize = SUBCATEGORIES.len();

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct AnimFlags {
    pub default_loop: bool,
    pub default_upper: bool,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct AnimEntry {
    pub category: usize,
    pub subcategory: usize,
    pub label: String,
    pub dict: String,
    pub clip: String,
    pub dict_hash: u32,
    pub clip_hash: u32,
    pub flags: AnimFlags,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Catalog {
    pub entries: Vec<AnimEntry>,
    pub by_category: Vec<Vec<usize>>,
    pub by_subcategory: Vec<Vec<usize>>,
    pub subs_in_category: Vec<Vec<usize>>,
}

impl Catalog {
    pub fn entries_in(&self, category: usize) -> &[usize] {
        self.by_category.get(category).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn entries_in_sub(&self, subcategory: usize) -> &[usize] {
        self.by_subcategory
            .get(subcategory)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn subcategories_of(&self, category: usize) -> &[usize] {
        self.subs_in_category
            .get(category)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn get(&self, idx: usize) -> Option<&AnimEntry> {
        self.entries.get(idx)
    }

    pub fn subcategory_count(&self, subcategory: usize) -> usize {
        self.entries_in_sub(subcategory).len()
    }

    pub fn find_by_hashes(&self, dict_hash: u32, clip_hash: u32) -> Option<usize> {
        self.entries
            .iter()
            .position(|e| e.dict_hash == dict_hash && e.clip_hash == clip_hash)
    }
}

/// Lowercase ASCII Jenkins one-at-a-time hash matching GTA VI's `joaat`.
pub const fn joaat(s: &str) -> u32 {
    let bytes = s.as_bytes();
    let mut h: u32 = 0;
    let mut i = 0;
    while i < bytes.len() {
        let mut c = bytes[i];
        if c >= b'A' && c <= b'Z' {
            c += 32;
        }
        h = h.wrapping_add(c as u32);
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
        i += 1;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h = h.wrapping_add(h << 15);
    h
}

pub fn category_index(name: &str) -> Option<usize> {
    CATEGORIES.iter().position(|&c| c == name)
}

pub fn subcategory_index(category: usize, name: &str) -> Option<usize> {
    SUBCATEGORIES
        .iter()
        .position(|s| s.category == category && s.name == name)
}

pub fn parse_flags(raw: &str) -> Result<AnimFlags, String> {
    let mut out = AnimFlags::default();
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("empty flags".into());
    }
    for tok in trimmed.split('+') {
        match tok.trim() {
            "loop" => out.default_loop = true,
            "once" => out.default_loop = false,
            "upper" => out.default_upper = true,
            other => return Err(format!("unknown anim flag '{other}'")),
        }
    }
    Ok(out)
}

pub fn parse_catalog(src: &str) -> Result<Catalog, String> {
    let mut entries = Vec::new();
    let mut by_category: Vec<Vec<usize>> = vec![Vec::new(); CATEGORIES.len()];
    let mut by_subcategory: Vec<Vec<usize>> = vec![Vec::new(); SUBCATEGORIES.len()];
    let mut subs_in_category: Vec<Vec<usize>> = vec![Vec::new(); CATEGORIES.len()];
    for (si, def) in SUBCATEGORIES.iter().enumerate() {
        subs_in_category[def.category].push(si);
    }

    let mut seen_pairs: HashSet<(String, String)> = HashSet::new();
    let mut seen_labels: HashSet<String> = HashSet::new();

    for (line_idx, raw_line) in src.lines().enumerate() {
        let line_no = line_idx + 1;
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = line.split('|').map(str::trim).collect();
        if parts.len() != 6 {
            return Err(format!(
                "line {line_no}: expected 6 '|'-separated fields, got {}",
                parts.len()
            ));
        }
        let (cat_name, sub_name, label, dict, clip, flags_str) =
            (parts[0], parts[1], parts[2], parts[3], parts[4], parts[5]);
        let category = category_index(cat_name)
            .ok_or_else(|| format!("line {line_no}: unknown category '{cat_name}'"))?;
        let subcategory = subcategory_index(category, sub_name).ok_or_else(|| {
            format!("line {line_no}: unknown subcategory '{sub_name}' in '{cat_name}'")
        })?;
        if label.is_empty() || dict.is_empty() || clip.is_empty() {
            return Err(format!("line {line_no}: empty label, dict, or clip"));
        }
        let flags = parse_flags(flags_str).map_err(|e| format!("line {line_no}: {e}"))?;

        let label_key = label.to_ascii_lowercase();
        if !seen_labels.insert(label_key) {
            return Err(format!("line {line_no}: duplicate label '{label}'"));
        }
        let pair_key = (dict.to_ascii_lowercase(), clip.to_ascii_lowercase());
        if !seen_pairs.insert(pair_key) {
            return Err(format!(
                "line {line_no}: duplicate (dict, clip) '{dict}' / '{clip}'"
            ));
        }

        let idx = entries.len();
        entries.push(AnimEntry {
            category,
            subcategory,
            label: label.to_string(),
            dict: dict.to_string(),
            clip: clip.to_string(),
            dict_hash: joaat(dict),
            clip_hash: joaat(clip),
            flags,
        });
        by_category[category].push(idx);
        by_subcategory[subcategory].push(idx);
    }

    for (ci, bucket) in by_category.iter().enumerate() {
        if bucket.is_empty() {
            return Err(format!("category '{}' is empty", CATEGORIES[ci]));
        }
    }
    for (si, bucket) in by_subcategory.iter().enumerate() {
        if bucket.is_empty() {
            let def = &SUBCATEGORIES[si];
            return Err(format!(
                "subcategory '{} / {}' is empty",
                CATEGORIES[def.category], def.name
            ));
        }
    }

    Ok(Catalog {
        entries,
        by_category,
        by_subcategory,
        subs_in_category,
    })
}

const RAW_CATALOG: &str = include_str!("catalog.txt");
static CATALOG: OnceLock<Catalog> = OnceLock::new();

pub fn catalog() -> &'static Catalog {
    CATALOG.get_or_init(|| {
        parse_catalog(RAW_CATALOG).expect("embedded animations catalog.txt must be valid")
    })
}

/// Case-insensitive label search ranked like the global Search tab:
/// label prefix, word prefix, substring. Catalog order breaks ties.
pub fn search(query: &str) -> Vec<usize> {
    let query = query.trim().to_ascii_lowercase();
    if query.is_empty() {
        return Vec::new();
    }
    let mut ranked = Vec::new();
    for (idx, entry) in catalog().entries.iter().enumerate() {
        let label = entry.label.to_ascii_lowercase();
        let rank = if label.starts_with(&query) {
            0
        } else if label.split_whitespace().any(|w| w.starts_with(&query)) {
            1
        } else if label.contains(&query) {
            2
        } else {
            continue;
        };
        ranked.push((rank, idx));
    }
    ranked.sort_by_key(|&(rank, _)| rank);
    ranked.into_iter().map(|(_, idx)| idx).collect()
}
