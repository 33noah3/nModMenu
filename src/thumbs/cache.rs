//! In-memory thumbnail index + bounded LRU cache of decoded PBGRA images.
//!
//! `has_thumb` is O(1) against the loaded index (zero filesystem calls per scroll).
//! `get_decoded` caches up to `MAX_DECODED` premultiplied BGRA buffers. The
//! bound is large enough to hold the preloaded weapon set (95 original UI art
//! images, 90 weapon thumbnails and the 9 attachment icons) plus vehicle/UI
//! entries, while still capping memory (~50 MB worst case for weapons only).

use super::{pak::PakIndex, wic::DecodedImage};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
};

const MAX_DECODED: usize = 224;

struct Store {
    loaded: bool,
    dir: Option<PathBuf>,
    pak: Option<PakIndex>,
    loose_stems: HashSet<String>,
    overrides: HashMap<u64, Vec<u8>>,
    lru_order: VecDeque<u64>,
    decoded: HashMap<u64, Arc<DecodedImage>>,
}

impl Default for Store {
    fn default() -> Self {
        Self {
            loaded: false,
            dir: None,
            pak: None,
            loose_stems: HashSet::new(),
            overrides: HashMap::new(),
            lru_order: VecDeque::new(),
            decoded: HashMap::new(),
        }
    }
}

static STORE: OnceLock<Mutex<Store>> = OnceLock::new();

/// Preview shots run from the worktree before `thumbs.pak` is installed next to
/// the DLL: in debug builds (never in unit tests or release) fall back to the
/// tracked `assets/vehicle_thumbs.pak`.
#[cfg(all(debug_assertions, not(test)))]
fn dev_pak_path() -> Option<PathBuf> {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("assets")
        .join("vehicle_thumbs.pak");
    if manifest.exists() {
        return Some(manifest);
    }
    let local = PathBuf::from("assets").join("vehicle_thumbs.pak");
    local.exists().then_some(local)
}

#[cfg(any(not(debug_assertions), test))]
fn dev_pak_path() -> Option<PathBuf> {
    None
}

fn store() -> &'static Mutex<Store> {
    STORE.get_or_init(|| Mutex::new(Store::default()))
}

impl Store {
    fn ensure_loaded(&mut self) {
        if self.loaded {
            return;
        }
        self.reload();
    }

    fn reload(&mut self) {
        self.loaded = true;
        self.pak = None;
        self.loose_stems.clear();
        self.decoded.clear();
        self.lru_order.clear();

        let dir = self.dir.clone().or_else(super::vehicles_dir);
        let pak_path = dir
            .as_ref()
            .map(|d| d.join(super::PAK_NAME))
            .filter(|p| p.exists())
            .or_else(dev_pak_path);
        if let Some(pak_path) = pak_path
            && let Ok(pak) = PakIndex::open(&pak_path)
        {
            crate::log(format!(
                "thumbs: loaded {} ({} entries, {} KB)",
                pak_path.display(),
                pak.len(),
                pak.file_size() / 1024
            ));
            self.pak = Some(pak);
        }
        if let Some(dir) = &dir
            && let Ok(rd) = std::fs::read_dir(dir)
        {
            for entry in rd.flatten() {
                let p = entry.path();
                if p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("jpg") || e.eq_ignore_ascii_case("jpeg"))
                    && let Some(stem) = p.file_stem().and_then(|s| s.to_str())
                {
                    self.loose_stems.insert(stem.to_ascii_lowercase());
                }
            }
        }
    }

    fn has(&mut self, model_hash: u64, model_name: &str) -> bool {
        if self.overrides.contains_key(&model_hash) {
            return true;
        }
        self.ensure_loaded();
        if self.pak.as_ref().is_some_and(|p| p.contains(model_hash)) {
            return true;
        }
        if !self.loose_stems.is_empty() {
            let stem = super::file_stem(model_name, model_hash);
            return self.loose_stems.contains(&stem);
        }
        false
    }

    fn read_encoded(&mut self, model_hash: u64, model_name: &str) -> Option<Vec<u8>> {
        if let Some(bytes) = self.overrides.get(&model_hash) {
            return Some(bytes.clone());
        }
        self.ensure_loaded();
        let dir = self.dir.clone().or_else(super::vehicles_dir);
        if let Some(dir) = &dir {
            let stem = super::file_stem(model_name, model_hash);
            if self.loose_stems.contains(&stem) {
                let p = dir.join(format!("{stem}.jpg"));
                if let Ok(bytes) = std::fs::read(&p)
                    && !bytes.is_empty()
                {
                    return Some(bytes);
                }
            }
        }
        if let Some(pak) = &self.pak
            && let Ok(Some(bytes)) = pak.read_blob(model_hash)
        {
            return Some(bytes);
        }
        None
    }

    fn touch_lru(&mut self, hash: u64) {
        if let Some(pos) = self.lru_order.iter().position(|&h| h == hash) {
            self.lru_order.remove(pos);
        }
        self.lru_order.push_back(hash);
        while self.lru_order.len() > MAX_DECODED {
            if let Some(evict) = self.lru_order.pop_front() {
                self.decoded.remove(&evict);
            }
        }
    }
}

/// Returns `true` if a cached thumbnail exists for `(model_hash, model_name)`.
pub fn has_thumb(model_hash: u64, model_name: &str) -> bool {
    let mut s = store().lock().unwrap_or_else(|e| e.into_inner());
    s.has(model_hash, model_name)
}

/// Returns a cached decoded PBGRA thumbnail, loading and decoding via WIC on first access.
pub fn get_decoded(model_hash: u64, model_name: &str) -> Option<Arc<DecodedImage>> {
    let encoded = {
        let mut s = store().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(img) = s.decoded.get(&model_hash).cloned() {
            s.touch_lru(model_hash);
            return Some(img);
        }
        s.read_encoded(model_hash, model_name)?
    };
    let decoded = Arc::new(super::wic::decode_pbgra(&encoded).ok()?);
    let mut s = store().lock().unwrap_or_else(|e| e.into_inner());
    s.decoded.insert(model_hash, Arc::clone(&decoded));
    s.touch_lru(model_hash);
    Some(decoded)
}

/// Reloads `thumbs.pak` and loose `.jpg` presence from disk (called after capture finishes).
pub fn reload() {
    let mut s = store().lock().unwrap_or_else(|e| e.into_inner());
    s.reload();
}

/// Registers an in-memory JPEG override (used by `--shots` preview and unit tests).
pub fn set_override(model_hash: u64, jpeg: Vec<u8>) {
    let mut s = store().lock().unwrap_or_else(|e| e.into_inner());
    s.overrides.insert(model_hash, jpeg);
    s.decoded.remove(&model_hash);
}

/// Clears one in-memory override.
pub fn remove_override(model_hash: u64) {
    let mut s = store().lock().unwrap_or_else(|e| e.into_inner());
    s.overrides.remove(&model_hash);
    s.decoded.remove(&model_hash);
}

/// Clears all in-memory overrides.
pub fn clear_overrides() {
    let mut s = store().lock().unwrap_or_else(|e| e.into_inner());
    let keys: Vec<u64> = s.overrides.keys().copied().collect();
    s.overrides.clear();
    for k in keys {
        s.decoded.remove(&k);
    }
}

#[cfg(test)]
pub fn set_test_dir(dir: Option<PathBuf>) {
    let mut s = store().lock().unwrap_or_else(|e| e.into_inner());
    s.dir = dir;
    s.reload();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn override_and_lru_cache_work() {
        let h = 0xCAFE_BABE_0000_0001u64;
        let jpg = super::super::wic::generate_sample_thumb_jpeg().unwrap();
        set_override(h, jpg);
        assert!(has_thumb(h, "test_cache_car"));
        let img = get_decoded(h, "test_cache_car").expect("decoded");
        assert_eq!((img.width, img.height), (super::super::THUMB_W, super::super::THUMB_H));
        // Second fetch hits in-memory LRU cache.
        let img2 = get_decoded(h, "test_cache_car").expect("cached");
        assert!(Arc::ptr_eq(&img, &img2));
        remove_override(h);
    }
}
