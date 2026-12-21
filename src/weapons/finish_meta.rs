//! Weapon finish metadata derived from packs/base/data/weapons/weapon_metadata.rpf
//! (GTA VI build 1.0.2.1). Finish item ids and per-weapon allow-lists are game
//! metadata facts; the order of FINISH_IDS follows the nine finish records.

#[allow(dead_code)]
pub const FINISH_IDS: [u32; 9] = [
    0x7E517C46,
    0xB7AD7FF8,
    0x698F0DF3,
    0xED3187B3,
    0x91850354,
    0x57A8AA18,
    0x67735E6F,
    0xDEBE7E51,
    0xC30B0AB2,
];

/// Sorted by weapon hash: (weapon hash, bitmask over FINISH_IDS).
pub const WEAPON_FINISHES: &[(u32, u16)] = &[
    (0x01B42DD9, 0x1EF),
    (0x13A8DC79, 0x1FF),
    (0x1CDD313E, 0x1BE),
    (0x1FEF3CBD, 0x0A7),
    (0x218CBD7D, 0x1FF),
    (0x241C85A2, 0x1FF),
    (0x298D4E30, 0x1AF),
    (0x29EB8AE0, 0x1FE),
    (0x2E40179C, 0x1FF),
    (0x2F824957, 0x1FF),
    (0x362C337E, 0x1FF),
    (0x3A7F4DE1, 0x1FF),
    (0x3B209582, 0x1FF),
    (0x3DB03763, 0x1FF),
    (0x3DEF9F33, 0x011),
    (0x40C2BFB8, 0x1FF),
    (0x42A2194A, 0x1FF),
    (0x4969611C, 0x041),
    (0x5694B416, 0x1FF),
    (0x5875B5DC, 0x1BE),
    (0x58A6DAA2, 0x1BE),
    (0x5DD5E66D, 0x1EF),
    (0x5DDF8E20, 0x0A7),
    (0x5EA6E528, 0x1FF),
    (0x62315124, 0x1FF),
    (0x63701876, 0x1FF),
    (0x63900E61, 0x1FF),
    (0x6B992EEE, 0x011),
    (0x6EE185AC, 0x1FF),
    (0x7115D13A, 0x1AF),
    (0x73C0E6BD, 0x1FF),
    (0x77080F3E, 0x1FF),
    (0x78F78BAD, 0x1FF),
    (0x796A1F2A, 0x1FF),
    (0x817F229B, 0x1FF),
    (0x8A47693C, 0x1FF),
    (0x8D6185FC, 0x041),
    (0x9A605B86, 0x0EF),
    (0x9B877501, 0x1FF),
    (0x9C7767FE, 0x0FF),
    (0x9FCAD864, 0x1BE),
    (0xA0F6D6A7, 0x1EF),
    (0xA17B7528, 0x011),
    (0xA4C51AAE, 0x1FF),
    (0xA96D4140, 0x1FF),
    (0xACBF3E81, 0x1FF),
    (0xB0942FB7, 0x1FF),
    (0xB371B958, 0x1BE),
    (0xB46F4EFE, 0x1FF),
    (0xBB98E9A9, 0x011),
    (0xC4E9D4ED, 0x1FF),
    (0xCF339C0D, 0x1FF),
    (0xD1882243, 0x1AF),
    (0xD20C3144, 0x1EF),
    (0xDD26FA33, 0x1FF),
    (0xE685E32F, 0x1FF),
    (0xEC26DA4A, 0x011),
    (0xEDDA1BF8, 0x1FF),
    (0xF238661C, 0x1FF),
    (0xF2FB85F4, 0x1AF),
    (0xF6A49C8C, 0x1FF),
    (0xF6F083A9, 0x1FF),
];

pub fn finish_mask(hash: u32) -> u16 {
    WEAPON_FINISHES
        .binary_search_by_key(&hash, |&(h, _)| h)
        .map(|i| WEAPON_FINISHES[i].1)
        .unwrap_or(0)
}

pub fn has_finishes(hash: u32) -> bool {
    finish_mask(hash) != 0
}

// First four A788A410 lists are separate surface channels. Each supplies
// a material (AA8CFE67) and an optional colour (5EA6038B). These are menu
// presets in FINISH_NAMES order, not object tint indices. Gold and Bronze
// use standalone plating, the others pair Coatrez Matte/Metallic with dye.
// Leave wood, decals, polymer and all mechanical parts alone.
const MATERIAL: [u32; 4] = [0x8D61D81B, 0x5730E388, 0x3890964E, 0xACCE6950];
const COLOUR: [u32; 4] = [0x79EED608, 0xBD041775, 0xAE484DBF, 0x4361AF5A];
const PRESETS: [([u32; 4], [u32; 4]); 8] = [
    ([0; 4], [0; 4]),
    ([0xD31F8092, 0xD79DA045, 0xEDA7DF36, 0x4FE8E2DF], [0x8E7D08D1, 0x57EDE785, 0x6BA1F186, 0xF435BE65]),
    ([0x86868BAC, 0x4584C959, 0xACBD5FB5, 0xB40028F7], [0xE8BD15D8, 0x1FF63D70, 0x7803709A, 0x4883B236]),
    ([0xEFFF2DA7, 0x6631F6D1, 0x7CC2C1EA, 0x585ACC94], [0; 4]),
    ([0xE5BFE173, 0xED4D8CF4, 0xEB5D78A3, 0x8409E54C], [0; 4]),
    ([0x86868BAC, 0x4584C959, 0xACBD5FB5, 0xB40028F7], [0x4BB968F3, 0xE1A64AF4, 0xFCA7B186, 0x5342D503]),
    ([0x86868BAC, 0x4584C959, 0xACBD5FB5, 0xB40028F7], [0x4BE59DFE, 0x2B920CC3, 0xA4585FEA, 0x4DD1A703]),
    ([0xD31F8092, 0xD79DA045, 0xEDA7DF36, 0x4FE8E2DF], [0x8B76DF25, 0x86C3DF45, 0x1154FDF5, 0xBD3269A2]),
];

pub const COUNT: usize = PRESETS.len();

pub fn supported(hash: u32) -> bool {
    finish_mask(hash) & 0xF != 0
}

pub(crate) fn components(hash: u32, index: usize) -> impl Iterator<Item = (u32, u32)> {
    let mask = finish_mask(hash);
    let (materials, colours) = PRESETS[index];
    (0..4).filter(move |&i| mask & (1 << i) != 0).flat_map(move |i| {
        [(MATERIAL[i], materials[i]), (COLOUR[i], colours[i])]
    })
}

pub fn readback(hash: u32, live: &[(u32, u32)]) -> Option<usize> {
    if !supported(hash) {
        return None;
    }
    (0..COUNT).find(|&index| {
        components(hash, index).all(|(slot, part)| {
            live.iter().find(|p| p.0 == slot).map_or(0, |p| p.1) == part
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn masks_are_sorted_and_in_range() {
        assert!(WEAPON_FINISHES.windows(2).all(|w| w[0].0 < w[1].0));
        assert!(WEAPON_FINISHES.iter().all(|&(_, m)| m != 0 && m < (1 << FINISH_IDS.len())));
        assert_eq!(finish_mask(0x362C337E), 0x1FF);
        assert_eq!(finish_mask(0xA13BCF8E), 0);
    }
}
