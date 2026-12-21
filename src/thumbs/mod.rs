//! Vehicle thumbnail storage (thumbs.pak) and WIC codec.

pub mod cache;
pub mod pak;
pub mod wic;

use std::path::PathBuf;

/// Output thumbnail dimensions (16:9). Drawn 1:1 in the Vehicles preview banner.
pub const THUMB_W: u32 = 240;
pub const THUMB_H: u32 = 135;
/// WIC JPEG quality (~4-6 KB per 240x135 frame -> ~1.5 MB packed for ~300 models).
pub const JPEG_QUALITY: f32 = 0.70;
/// Packed archive filename inside `mods\nModMenu\vehicles\` (legacy
/// `mods\ModMenu\vehicles\` is still read as fallback).
pub const PAK_NAME: &str = "thumbs.pak";

/// Returns the thumbnail folder next to `nModMenu.dll`: `<dll_dir>\nModMenu\vehicles\`,
/// falling back to the legacy `<dll_dir>\ModMenu\vehicles\` when present.
pub fn vehicles_dir() -> Option<PathBuf> {
    crate::asset_path("vehicles")
}

/// Canonical loose filename stem for a vehicle entry:
/// uses `<model>` when `hash == model_hash(model)`, else `<model>_<hash:016x>`.
pub fn file_stem(model_name: &str, model_hash: u64) -> String {
    let clean: String = model_name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if crate::vehicle_preview::model_hash(model_name) == model_hash && !clean.is_empty() {
        clean
    } else if !clean.is_empty() {
        format!("{clean}_{model_hash:016x}")
    } else {
        format!("{model_hash:016x}")
    }
}

/// Loose JPEG path for a vehicle inside `dir`.
pub fn loose_jpg_path(dir: &std::path::Path, model_name: &str, model_hash: u64) -> PathBuf {
    dir.join(format!("{}.jpg", file_stem(model_name, model_hash)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_stem_uses_plain_model_for_canonical_hash_and_suffix_for_override() {
        let h = crate::vehicle_preview::model_hash("comet7");
        assert_eq!(file_stem("comet7", h), "comet7");
        assert_eq!(
            file_stem("coquette4", 0x1234_5678_9ABC_DEF0),
            "coquette4_123456789abcdef0"
        );
    }
}
