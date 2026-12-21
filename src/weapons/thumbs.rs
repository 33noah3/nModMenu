//! Weapon thumbnail & attachment icon pak readers.
//!
//! - `<dll_dir>\nModMenu\weapons\thumbs.pak` (MMVT0001, keyed by 32-bit weapon hash)
//! - `<dll_dir>\nModMenu\weapons\attachments.pak` (MMVT0001, keyed by 32-bit component
//!   hash + slot-category fallback keys `0x0001_0000_0000_0000 | icon_id`)
//!
//! The legacy `<dll_dir>\ModMenu\weapons\` folder is still read as fallback.
use crate::thumbs::{cache, pak::PakIndex};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{Mutex, OnceLock},
    time::Instant,
};

/// High-bit namespace for attachment icon cache entries in `crate::thumbs::cache`
/// so deduplicated icon offsets never collide with 32-bit weapon or 64-bit vehicle hashes.
const ATTACH_CACHE_NS: u64 = 0x4154_0000_0000_0000;

struct Store {
    loaded: bool,
    pak: Option<PakIndex>,
    blobs: HashMap<u32, Option<Vec<u8>>>,
}

static STORE: OnceLock<Mutex<Store>> = OnceLock::new();

fn store() -> &'static Mutex<Store> {
    STORE.get_or_init(|| {
        Mutex::new(Store {
            loaded: false,
            pak: None,
            blobs: HashMap::new(),
        })
    })
}

struct AttachStore {
    loaded: bool,
    pak: Option<PakIndex>,
    /// Cache key (`ATTACH_CACHE_NS | pak_offset`) already registered in `thumbs::cache`.
    registered: HashMap<u32, bool>,
}

static ATTACH_STORE: OnceLock<Mutex<AttachStore>> = OnceLock::new();

fn attach_store() -> &'static Mutex<AttachStore> {
    ATTACH_STORE.get_or_init(|| {
        Mutex::new(AttachStore {
            loaded: false,
            pak: None,
            registered: HashMap::new(),
        })
    })
}

fn pak_path() -> Option<PathBuf> {
    if let Some(p) = crate::asset_path("weapons/thumbs.pak")
        && p.exists()
    {
        return Some(p);
    }
    #[cfg(debug_assertions)]
    {
        // Preview shots/tests run from the worktree before the pak is installed.
        let dev = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../../weapon-thumbs/thumbs.pak");
        if dev.exists() {
            return Some(dev);
        }
    }
    None
}

fn attach_pak_path() -> Option<PathBuf> {
    if let Some(p) = crate::asset_path("weapons/attachments.pak")
        && p.exists()
    {
        return Some(p);
    }
    #[cfg(debug_assertions)]
    {
        // Preview shots/tests run from the worktree before the pak is installed.
        let local = PathBuf::from("attachments.pak");
        if local.exists() {
            return Some(local);
        }
        let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("attachments.pak");
        if manifest.exists() {
            return Some(manifest);
        }
    }
    None
}

impl Store {
    fn ensure_loaded(&mut self) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        if let Some(path) = pak_path()
            && let Ok(idx) = PakIndex::open(&path)
        {
            crate::log(format!(
                "weapons: action=thumbs path={} entries={} size={}KB result=loaded",
                path.display(),
                idx.len(),
                idx.file_size() / 1024
            ));
            self.pak = Some(idx);
        }
    }

    fn blob(&mut self, hash: u32) -> Option<Vec<u8>> {
        self.ensure_loaded();
        if let Some(hit) = self.blobs.get(&hash) {
            return hit.clone();
        }
        let blob = self
            .pak
            .as_ref()
            .and_then(|p| p.read_blob(hash as u64).ok().flatten())
            .filter(|b| !b.is_empty());
        self.blobs.insert(hash, blob.clone());
        blob
    }
}

impl AttachStore {
    fn ensure_loaded(&mut self) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        match attach_pak_path() {
            Some(path) => match PakIndex::open(&path) {
                Ok(idx) => {
                    crate::log(format!(
                        "weapons: action=attach_icons path={} entries={} size={}KB result=loaded",
                        path.display(),
                        idx.len(),
                        idx.file_size() / 1024
                    ));
                    self.pak = Some(idx);
                }
                Err(e) => {
                    crate::log(format!(
                        "weapons: action=attach_icons path={} result=error err={e}",
                        path.display()
                    ));
                }
            },
            None => {
                crate::log("weapons: action=attach_icons path=none result=missing");
            }
        }
    }

    fn resolve(&mut self, component_hash: u32, fallback_key: u64) -> Option<(u64, Option<Vec<u8>>)> {
        self.ensure_loaded();
        let pak = self.pak.as_ref()?;
        let lookup = if component_hash != 0 && pak.contains(component_hash as u64) {
            component_hash as u64
        } else if pak.contains(fallback_key) {
            fallback_key
        } else {
            return None;
        };
        let entry = pak.entry(lookup)?;
        let cache_key = ATTACH_CACHE_NS | (entry.offset as u64);
        if self.registered.get(&entry.offset).copied().unwrap_or(false) && cache::has_thumb(cache_key, "") {
            return Some((cache_key, None));
        }
        let blob = pak.read_blob(lookup).ok().flatten().filter(|b| !b.is_empty())?;
        self.registered.insert(entry.offset, true);
        Some((cache_key, Some(blob)))
    }
}

/// Ensures the thumbnail for `hash` is available to the shared preview-card
/// cache and returns whether a picture exists. Missing weapons stay absent.
pub fn prepare_override(hash: u32, model_name: &str) -> bool {
    let key = hash as u64;
    if cache::has_thumb(key, model_name) {
        return true;
    }
    let blob = {
        let mut s = store().lock().unwrap_or_else(|e| e.into_inner());
        s.blob(hash)
    };
    let Some(blob) = blob else {
        return false;
    };
    cache::set_override(key, blob);
    true
}

/// Ensures the attachment icon for `component_hash` (or slot `fallback_key`) is
/// registered in the shared decoded image cache and returns its cache key.
pub fn prepare_attach_icon(component_hash: u32, fallback_key: u64) -> Option<u64> {
    let (cache_key, blob) = {
        let mut s = attach_store().lock().unwrap_or_else(|e| e.into_inner());
        s.resolve(component_hash, fallback_key)?
    };
    if let Some(blob) = blob {
        cache::set_override(cache_key, blob);
    }
    Some(cache_key)
}

/// Returns `true` if `attachments.pak` was found and loaded.
pub fn attach_icons_loaded() -> bool {
    let mut s = attach_store().lock().unwrap_or_else(|e| e.into_inner());
    s.ensure_loaded();
    s.pak.is_some()
}

fn art_pak() -> Option<&'static PakIndex> {
    static ART: OnceLock<Option<PakIndex>> = OnceLock::new();
    ART.get_or_init(|| {
        let path = crate::asset_path("weapons/weapon_art.pak");
        #[cfg(debug_assertions)]
        let path = path.filter(|p| p.exists()).or_else(|| Some(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/weapon_art.pak")));
        let index = PakIndex::open(&path?).ok();
        crate::log(format!("weapons: action=weapon_art entries={}", index.as_ref().map_or(0,PakIndex::len)));
        index
    })
    .as_ref()
}

/// Original UI art has a separate cache namespace from the Armory JPEGs.
pub fn prepare_art(hash: u32) -> Option<(u64, bool)> {
    let pak = art_pak()?;
    let key = 0x5741_0000_0000_0000 | hash as u64;
    if !cache::has_thumb(key, "") {
        cache::set_override(key, pak.read_blob(hash as u64).ok()??);
    }
    let img = cache::get_decoded(key,"")?;
    Some((key, img.width == img.height))
}

// ---------------------------------------------------------------------------
// Lazy, bounded workbench preload
// ---------------------------------------------------------------------------

/// Per-frame work budget for the lazy workbench preload. At least one weapon
/// is always processed so every call makes progress even on a slow disk.
const PRELOAD_BUDGET_MS: f32 = 3.0;
const PRELOAD_COMPONENT_BATCH: usize = 64;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PreloadReport {
    pub weapons: usize,
    pub thumbnails: usize,
    pub missing_thumbs: usize,
    pub art: usize,
    pub missing_art: usize,
    pub components: usize,
    pub icons: usize,
    pub elapsed_ms: u64,
    pub rounds: u32,
    pub done: bool,
}

struct Preload {
    started: Option<Instant>,
    weapon: usize,
    component: usize,
    icon: usize,
    seen_icons: HashSet<u64>,
    report: PreloadReport,
}

impl Preload {
    fn new() -> Self {
        Self {
            started: None,
            weapon: 0,
            component: 0,
            icon: 0,
            seen_icons: HashSet::new(),
            report: PreloadReport::default(),
        }
    }
}

static PRELOAD: OnceLock<Mutex<Preload>> = OnceLock::new();

fn preload() -> &'static Mutex<Preload> {
    PRELOAD.get_or_init(|| Mutex::new(Preload::new()))
}

fn thumbs_entries() -> usize {
    let mut s = store().lock().unwrap_or_else(|e| e.into_inner());
    s.ensure_loaded();
    s.pak.as_ref().map_or(0, PakIndex::len)
}

fn attach_entries() -> usize {
    let mut s = attach_store().lock().unwrap_or_else(|e| e.into_inner());
    s.ensure_loaded();
    s.pak.as_ref().map_or(0, PakIndex::len)
}

fn art_entries() -> usize {
    art_pak().map_or(0, PakIndex::len)
}

/// Lazily warms weapon thumbnails, original UI art, attachment icons and pak
/// metadata while the Weapons workbench is open. Work is split into small
/// per-frame slices (`PRELOAD_BUDGET_MS`) so opening Modify & Store never
/// stalls; repeated calls after completion are O(1).
pub fn warm_workbench() -> PreloadReport {
    let mut p = preload().lock().unwrap_or_else(|e| e.into_inner());
    if p.report.done {
        return p.report;
    }
    p.report.rounds = p.report.rounds.saturating_add(1);
    if p.started.is_none() {
        p.started = Some(Instant::now());
        crate::log(format!(
            "weapons: action=preload stage=start source=workbench weapons={} components={} groups={} thumb_entries={} attach_entries={} art_entries={} budget_ms={:.0} result=queued",
            crate::weapons::data::WEAPONS.len(),
            crate::weapons::data::COMPONENTS.len(),
            crate::weapons::data::GROUPS.len(),
            thumbs_entries(),
            attach_entries(),
            art_entries(),
            PRELOAD_BUDGET_MS,
        ));
    }
    let started = p.started.unwrap_or_else(Instant::now);
    let frame_start = Instant::now();
    let mut steps = 0usize;

    while p.weapon < crate::weapons::data::WEAPONS.len() {
        if steps > 0 && frame_start.elapsed().as_secs_f32() * 1000. >= PRELOAD_BUDGET_MS {
            break;
        }
        let w = &crate::weapons::data::WEAPONS[p.weapon];
        if prepare_override(w.hash, w.key)
            && cache::get_decoded(w.hash as u64, w.key).is_some()
        {
            p.report.thumbnails += 1;
        } else {
            p.report.missing_thumbs += 1;
        }
        if prepare_art(w.hash).is_some() {
            p.report.art += 1;
        } else {
            p.report.missing_art += 1;
        }
        p.weapon += 1;
        p.report.weapons = p.weapon;
        steps += 1;
    }

    if p.weapon >= crate::weapons::data::WEAPONS.len() {
        steps = 0;
        while p.component < crate::weapons::data::COMPONENTS.len() {
            if steps >= PRELOAD_COMPONENT_BATCH
                || (steps > 0 && frame_start.elapsed().as_secs_f32() * 1000. >= PRELOAD_BUDGET_MS)
            {
                break;
            }
            let c = &crate::weapons::data::COMPONENTS[p.component];
            let fallback = crate::weapons::preview::icon_fallback_key(
                crate::weapons::data::group_of(c),
            );
            if let Some(key) = prepare_attach_icon(c.hash, fallback)
                && p.seen_icons.insert(key)
                && cache::get_decoded(key, "").is_some()
            {
                p.report.icons += 1;
            }
            p.component += 1;
            p.report.components = p.component;
            steps += 1;
        }
        steps = 0;
        while p.icon < crate::weapons::data::GROUPS.len() {
            if steps >= PRELOAD_COMPONENT_BATCH
                || (steps > 0 && frame_start.elapsed().as_secs_f32() * 1000. >= PRELOAD_BUDGET_MS)
            {
                break;
            }
            let fallback = crate::weapons::preview::icon_fallback_key(p.icon);
            if let Some(key) = prepare_attach_icon(0, fallback)
                && p.seen_icons.insert(key)
                && cache::get_decoded(key, "").is_some()
            {
                p.report.icons += 1;
            }
            p.icon += 1;
            steps += 1;
        }
    }

    let finished = p.weapon >= crate::weapons::data::WEAPONS.len()
        && p.component >= crate::weapons::data::COMPONENTS.len()
        && p.icon >= crate::weapons::data::GROUPS.len();
    if finished {
        p.report.elapsed_ms = started.elapsed().as_millis() as u64;
        p.report.done = true;
        crate::log(format!(
            "weapons: action=preload stage=done source=workbench weapons={} thumbnails={} missing_thumbs={} art={} missing_art={} components={} icons={} elapsed_ms={} rounds={} result=ok",
            p.report.weapons,
            p.report.thumbnails,
            p.report.missing_thumbs,
            p.report.art,
            p.report.missing_art,
            p.report.components,
            p.report.icons,
            p.report.elapsed_ms,
            p.report.rounds,
        ));
    }
    p.report
}

#[cfg(test)]
pub fn reset_preload_for_test() {
    *preload().lock().unwrap_or_else(|e| e.into_inner()) = Preload::new();
}

#[test]
fn original_art_lookup_and_missing_entries() {
    let pak = PakIndex::open(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/weapon_art.pak")).unwrap();
    let mut sizes = [0;2];
    for w in super::data::WEAPONS {
        if let Some(bytes) = pak.read_blob(w.hash as u64).unwrap() {
            let img = crate::thumbs::wic::decode_pbgra(&bytes).unwrap();
            assert!(matches!((img.width,img.height),(256 | 512,256)));
            sizes[(img.width==512) as usize]+=1;
        }
    }
    assert_eq!(sizes,[35,55]);
    assert!(pak.read_blob(0).unwrap().is_none());
}

#[test]
fn workbench_preload_is_bounded_and_warms_art_and_icons() {
    use crate::weapons::data::{COMPONENTS, GROUPS, WEAPONS};
    reset_preload_for_test();
    let mut report = warm_workbench();
    for _ in 0..400 {
        if report.done {
            break;
        }
        report = warm_workbench();
    }
    assert!(report.done, "preload did not finish: {report:?}");
    assert_eq!(report.weapons, WEAPONS.len());
    assert_eq!(report.art + report.missing_art, WEAPONS.len());
    assert!(report.art >= 90, "expected original art for weapon pack: {report:?}");
    assert_eq!(report.missing_art, 5);
    assert_eq!(report.components, COMPONENTS.len());
    assert_eq!(report.icons, 9, "expected the 9 deduplicated slot icons");
    assert!(report.icons <= GROUPS.len());
    assert!(report.rounds >= 1);
    // Subsequent frame calls are a cheap no-op.
    assert_eq!(warm_workbench(), report);
    // Every cached original art entry is already decoded (no WIC work on switch).
    let mut decoded_art = 0usize;
    for w in WEAPONS {
        if let Some((key, _)) = prepare_art(w.hash) {
            assert!(cache::get_decoded(key, "").is_some(), "{} art not warm", w.key);
            decoded_art += 1;
        }
    }
    assert_eq!(decoded_art, report.art);
    // Attachment icon metadata resolves to already-decoded cache entries.
    for g in 0..GROUPS.len() {
        let key = prepare_attach_icon(0, crate::weapons::preview::icon_fallback_key(g))
            .expect("fallback attachment icon");
        assert!(cache::get_decoded(key, "").is_some());
    }
}
