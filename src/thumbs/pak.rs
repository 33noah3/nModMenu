//! Compact single-file thumbnail pack (`thumbs.pak`) with O(1) in-memory index.
//!
//! Binary layout (little-endian):
//! - `0..8`   magic: `b"MMVT0001"`
//! - `8..12`  `u32 count`
//! - `12..`   `count` entries of `(u64 model_hash, u32 offset, u32 len)` sorted by `model_hash`
//! - `data`   concatenated raw JPEG blobs (zero NTFS cluster slack)

use std::{
    collections::{BTreeMap, HashMap},
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

const MAGIC: &[u8; 8] = b"MMVT0001";
const HEADER_LEN: usize = 12;
const ENTRY_LEN: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PakEntry {
    pub offset: u32,
    pub len: u32,
}

#[derive(Debug, Default)]
pub struct PakIndex {
    path: PathBuf,
    entries: HashMap<u64, PakEntry>,
    file_size: u64,
}

impl PakIndex {
    pub fn open(path: &Path) -> std::io::Result<Self> {
        let mut f = File::open(path)?;
        let file_size = f.metadata()?.len();
        if file_size < HEADER_LEN as u64 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "pak too small",
            ));
        }
        let mut hdr = [0u8; HEADER_LEN];
        f.read_exact(&mut hdr)?;
        if &hdr[..8] != MAGIC {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "bad pak magic",
            ));
        }
        let count = u32::from_le_bytes(hdr[8..12].try_into().unwrap()) as usize;
        let table_bytes = count
            .checked_mul(ENTRY_LEN)
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidData, "pak count overflow"))?;
        let data_start = HEADER_LEN + table_bytes;
        if data_start as u64 > file_size {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "pak table truncated",
            ));
        }
        let mut table = vec![0u8; table_bytes];
        f.read_exact(&mut table)?;
        let mut entries = HashMap::with_capacity(count);
        for chunk in table.chunks_exact(ENTRY_LEN) {
            let hash = u64::from_le_bytes(chunk[0..8].try_into().unwrap());
            let offset = u32::from_le_bytes(chunk[8..12].try_into().unwrap());
            let len = u32::from_le_bytes(chunk[12..16].try_into().unwrap());
            let end = (offset as u64).saturating_add(len as u64);
            if (offset as u64) < data_start as u64 || end > file_size || len == 0 {
                continue;
            }
            entries.insert(hash, PakEntry { offset, len });
        }
        Ok(Self {
            path: path.to_path_buf(),
            entries,
            file_size,
        })
    }

    pub fn contains(&self, hash: u64) -> bool {
        self.entries.contains_key(&hash)
    }

    pub fn entry(&self, hash: u64) -> Option<PakEntry> {
        self.entries.get(&hash).copied()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn file_size(&self) -> u64 {
        self.file_size
    }

    pub fn hashes(&self) -> impl Iterator<Item = u64> + '_ {
        self.entries.keys().copied()
    }

    pub fn read_blob(&self, hash: u64) -> std::io::Result<Option<Vec<u8>>> {
        let Some(entry) = self.entries.get(&hash) else {
            return Ok(None);
        };
        let mut f = File::open(&self.path)?;
        f.seek(SeekFrom::Start(entry.offset as u64))?;
        let mut buf = vec![0u8; entry.len as usize];
        f.read_exact(&mut buf)?;
        Ok(Some(buf))
    }
}

/// Writes a sorted, packed `thumbs.pak` atomically (`thumbs.pak.tmp` -> rename).
pub fn write_pak(path: &Path, items: &BTreeMap<u64, Vec<u8>>) -> std::io::Result<u64> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let count = u32::try_from(items.len())
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "too many entries"))?;
    let table_len = HEADER_LEN + items.len() * ENTRY_LEN;
    let mut cursor = u32::try_from(table_len)
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "pak too large"))?;

    let mut header_and_table = Vec::with_capacity(table_len);
    header_and_table.extend_from_slice(MAGIC);
    header_and_table.extend_from_slice(&count.to_le_bytes());

    for (&hash, blob) in items {
        let len = u32::try_from(blob.len())
            .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "blob too large"))?;
        header_and_table.extend_from_slice(&hash.to_le_bytes());
        header_and_table.extend_from_slice(&cursor.to_le_bytes());
        header_and_table.extend_from_slice(&len.to_le_bytes());
        cursor = cursor
            .checked_add(len)
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "pak > 4GB"))?;
    }

    let tmp = path.with_extension("pak.tmp");
    {
        let mut f = File::create(&tmp)?;
        f.write_all(&header_and_table)?;
        for blob in items.values() {
            f.write_all(blob)?;
        }
        f.sync_all()?;
    }
    if path.exists() {
        let _ = std::fs::remove_file(path);
    }
    std::fs::rename(&tmp, path)?;
    Ok(cursor as u64)
}

/// Merges existing `thumbs.pak` entries with any loose `<stem>.jpg` files for `catalog`
/// into `thumbs.pak` and removes the packed loose `.jpg` files.
/// Returns `(total_entries, pak_bytes)`.
pub fn compact_loose_into_pak(
    dir: &Path,
    catalog: &[(&str, u64)],
) -> std::io::Result<(usize, u64)> {
    let pak_path = dir.join(super::PAK_NAME);
    let mut merged: BTreeMap<u64, Vec<u8>> = BTreeMap::new();

    if let Ok(existing) = PakIndex::open(&pak_path) {
        let hashes: Vec<u64> = existing.hashes().collect();
        for h in hashes {
            if let Ok(Some(blob)) = existing.read_blob(h) {
                merged.insert(h, blob);
            }
        }
    }

    let mut loose_to_remove = Vec::new();
    for &(model_name, hash) in catalog {
        let p = super::loose_jpg_path(dir, model_name, hash);
        if p.exists()
            && let Ok(bytes) = std::fs::read(&p)
            && !bytes.is_empty()
        {
            merged.insert(hash, bytes);
            loose_to_remove.push(p);
        }
    }

    if merged.is_empty() {
        return Ok((0, 0));
    }

    let total_bytes = write_pak(&pak_path, &merged)?;
    for p in loose_to_remove {
        let _ = std::fs::remove_file(p);
    }
    Ok((merged.len(), total_bytes))
}

/// Center-crops (16:9), scales to `THUMB_W x THUMB_H`, encodes WIC JPEG (`JPEG_QUALITY`),
/// and writes a single `thumbs.pak` from `(model_name, png_path)` pairs.
#[allow(dead_code)]
pub fn pack_png_pairs_to_pak(
    pairs: &[(String, PathBuf)],
    out_pak: &Path,
) -> std::result::Result<(usize, u64, usize, usize), String> {
    let mut items: BTreeMap<u64, Vec<u8>> = BTreeMap::new();
    let mut min_jpg = usize::MAX;
    let mut max_jpg = 0usize;
    for (model_name, png_path) in pairs {
        let png_bytes = std::fs::read(png_path)
            .map_err(|e| format!("read {}: {e}", png_path.display()))?;
        let img = super::wic::decode_pbgra(&png_bytes)
            .map_err(|e| format!("decode {}: {e}", png_path.display()))?;
        let crop = center_crop_16x9(img.width, img.height, 1.0);
        let jpg = super::wic::encode_jpeg_from_bgra(
            &img.pixels,
            img.width,
            img.height,
            Some(crop),
            super::THUMB_W,
            super::THUMB_H,
            super::JPEG_QUALITY,
        )
        .map_err(|e| format!("encode {model_name}: {e}"))?;
        min_jpg = min_jpg.min(jpg.len());
        max_jpg = max_jpg.max(jpg.len());
        items.insert(crate::vehicle_preview::model_hash(model_name), jpg);
    }
    let total_bytes =
        write_pak(out_pak, &items).map_err(|e| format!("write {}: {e}", out_pak.display()))?;
    Ok((items.len(), total_bytes, if items.is_empty() { 0 } else { min_jpg }, max_jpg))
}

/// Computes a centered 16:9 crop rectangle `(x, y, w, h)` inside `(src_w, src_h)`.
pub fn center_crop_16x9(src_w: u32, src_h: u32, fill: f32) -> (u32, u32, u32, u32) {
    let fill = fill.clamp(0.25, 1.0);
    let mut ch = ((src_h as f32) * fill).round().max(16.0);
    let mut cw = (ch * (16.0 / 9.0)).round();
    if cw > src_w as f32 {
        cw = (src_w as f32 * fill).round().max(16.0);
        ch = (cw * (9.0 / 16.0)).round().max(9.0);
    }
    let cw = (cw as u32).min(src_w).max(1);
    let ch = (ch as u32).min(src_h).max(1);
    let cx = (src_w - cw) / 2;
    let cy = (src_h - ch) / 2;
    (cx, cy, cw, ch)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn center_crop_of_512x256_is_16x9() {
        let (x, y, w, h) = super::center_crop_16x9(512, 256, 1.0);
        assert_eq!((x, y, w, h), (28, 0, 455, 256));
    }

    #[test]
    #[ignore = "offline builder: reads rpf-out/pack_input.tsv and writes rpf-out/thumbs.pak"]
    fn build_thumbs_pak_from_rpf_out() {
        let tsv_path = Path::new("rpf-out").join("pack_input.tsv");
        let text = std::fs::read_to_string(&tsv_path)
            .unwrap_or_else(|e| panic!("failed to read {}: {e}", tsv_path.display()));
        let mut pairs = Vec::new();
        for line in text.lines() {
            let line = line.trim_start_matches('\u{feff}');
            if let Some((model, png)) = line.split_once('\t') {
                let model = model.trim();
                let png = png.trim();
                if !model.is_empty() && !png.is_empty() {
                    pairs.push((model.to_string(), PathBuf::from(png)));
                }
            }
        }
        assert!(
            pairs.iter().any(|(m, _)| m == "216cstreamer"),
            "first entry must not carry a UTF-8 BOM"
        );
        assert!(!pairs.is_empty(), "pack_input.tsv is empty");

        let out_pak = Path::new("rpf-out").join(super::super::PAK_NAME);
        let (count, total_bytes, min_b, max_b) =
            pack_png_pairs_to_pak(&pairs, &out_pak).expect("pack thumbs.pak");

        // Verify every single entry reads back cleanly and decodes to 240x135.
        let idx = PakIndex::open(&out_pak).expect("reopen thumbs.pak");
        assert_eq!(idx.len(), count);
        assert_eq!(idx.file_size(), total_bytes);
        for (model, _) in &pairs {
            let h = crate::vehicle_preview::model_hash(model);
            let blob = idx
                .read_blob(h)
                .expect("read_blob")
                .unwrap_or_else(|| panic!("missing {model} (0x{h:016x}) in pak"));
            let dec = super::super::wic::decode_pbgra(&blob)
                .unwrap_or_else(|e| panic!("decode {model} failed: {e}"));
            assert_eq!((dec.width, dec.height), (super::super::THUMB_W, super::super::THUMB_H));
            if model == "emerus" || model == "216cstreamer" || model == "bus2" {
                let sample = Path::new("rpf-out").join(format!("sample_240x135_{model}.jpg"));
                std::fs::write(&sample, &blob).unwrap();
            }
        }
        let avg = (total_bytes as usize) / count.max(1);
        println!(
            "PACKED_OK count={count} total_bytes={total_bytes} ({:.2} MB) avg={avg}B min={min_b}B max={max_b}B path={}",
            total_bytes as f64 / (1024.0 * 1024.0),
            out_pak.display()
        );
    }

    #[test]
    fn pak_roundtrip_and_compaction() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "modmenu_pak_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp_dir);
        std::fs::create_dir_all(&tmp_dir).unwrap();

        let h1 = crate::vehicle_preview::model_hash("emerus");
        let h2 = crate::vehicle_preview::model_hash("comet7");
        let mut items = BTreeMap::new();
        items.insert(h1, vec![0xFF, 0xD8, 0x01, 0x02, 0xFF, 0xD9]);
        items.insert(h2, vec![0xFF, 0xD8, 0x03, 0x04, 0x05, 0xFF, 0xD9]);

        let pak_path = tmp_dir.join(super::super::PAK_NAME);
        let sz = write_pak(&pak_path, &items).unwrap();
        assert_eq!(sz as usize, HEADER_LEN + 2 * ENTRY_LEN + 6 + 7);

        let idx = PakIndex::open(&pak_path).unwrap();
        assert_eq!(idx.len(), 2);
        assert!(idx.contains(h1));
        assert!(idx.contains(h2));
        assert!(!idx.contains(999));
        assert_eq!(idx.read_blob(h1).unwrap().unwrap(), items[&h1]);
        assert_eq!(idx.read_blob(h2).unwrap().unwrap(), items[&h2]);

        // Add a loose jpg and compact it into the pak.
        let h3 = crate::vehicle_preview::model_hash("furia");
        let p3 = super::super::loose_jpg_path(&tmp_dir, "furia", h3);
        let b3 = vec![0xFF, 0xD8, 0xAA, 0xBB, 0xFF, 0xD9];
        std::fs::write(&p3, &b3).unwrap();
        let (count, new_sz) = compact_loose_into_pak(&tmp_dir, &[("furia", h3)]).unwrap();
        assert_eq!(count, 3);
        assert!(new_sz > sz);
        assert!(!p3.exists());
        let idx2 = PakIndex::open(&pak_path).unwrap();
        assert_eq!(idx2.read_blob(h3).unwrap().unwrap(), b3);

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}
