// Prefer components resolved for this outfit. A matching player template
// alone cannot provide the engine's per-component owner state.
use super::metadata::Snapshot;

pub const KIND_FEMALE: u8 = 1;
pub const KIND_MALE: u8 = 2;
pub const MAX_DETAILS: usize = 3;
pub const STUB_STATE: u32 = 0x6e40ccf6;

// Why an affected NPC did not take the detail path (published in NpcEntry).
pub const SKIP_NONE: u8 = 0;
pub const SKIP_NO_PLAYER: u8 = 1;
pub const SKIP_NOT_NAKED: u8 = 2;
pub const SKIP_GENDER_UNKNOWN: u8 = 3;
pub const SKIP_GENDER_OTHER: u8 = 4;
pub const SKIP_NO_BASE_BODY: u8 = 5;
pub const SKIP_VISIBLE_COVER: u8 = 6;

// Which source decided the NPC gender for the detail path (summary counters).
pub const SRC_NONE: u8 = 0;
pub const SRC_BODY_MALE: u8 = 1;
pub const SRC_BODY_FEMALE: u8 = 2;
pub const SRC_CAT_FEMALE: u8 = 3;
pub const SRC_ASSET_MALE: u8 = 4;
pub const SRC_ASSET_FEMALE: u8 = 5;

// Generated from all 2708 classified human zkits: component asset ids that occur
// only in male kits / only in female kits (u32 LE header counts + sorted arrays).
static GENDER_ASSETS: &[u8] = include_bytes!("detail_gender_assets.bin");

fn asset_range() -> (usize, usize, &'static [u8], &'static [u8]) {
    let n_m = u32::from_le_bytes(GENDER_ASSETS[0..4].try_into().unwrap()) as usize;
    let n_f = u32::from_le_bytes(GENDER_ASSETS[4..8].try_into().unwrap()) as usize;
    let m = 8;
    let f = m + n_m * 4;
    (n_m, n_f, &GENDER_ASSETS[m..f], &GENDER_ASSETS[f..f + n_f * 4])
}

fn sorted_has(bytes: &[u8], asset: u32) -> bool {
    let mut lo = 0usize;
    let mut hi = bytes.len() / 4;
    while lo < hi {
        let mid = (lo + hi) / 2;
        let v = u32::from_le_bytes(bytes[mid * 4..mid * 4 + 4].try_into().unwrap());
        if v == asset {
            return true;
        }
        if v < asset {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    false
}

// Counts of outfit components whose component id occurs only in male / only in
// female kits. Shared ids do not vote.
pub fn outfit_asset_vote(now: &Snapshot) -> (usize, usize) {
    let (_, _, male, female) = asset_range();
    let mut votes = (0usize, 0usize);
    for item in now.items.iter().take(64) {
        if item.asset == 0 {
            continue;
        }
        if sorted_has(male, item.asset) {
            votes.0 += 1;
        } else if sorted_has(female, item.asset) {
            votes.1 += 1;
        }
    }
    votes
}

// Categories seen only in female kits (0 or a handful of male kits out of 2708).
// Used only as a cross-check when the body asset pools point at male while the
// loaded player is female (shared/anomalous body component case).
const FEMALE_CATEGORIES: [u32; 4] = [
    0xa997270c, // Bras (290 female kits, 0 male kits)
    0xa0e3ab7f, // Skirts (192 female kits, 1 male kit)
    0xc612ee21, // Anklets (62 female kits, 3 male kits)
    0x30a19102, // BodyChains (14 female kits, 0 male kits)
];
pub fn female_category_hint(now: &Snapshot) -> bool {
    now.items.iter().take(64).any(|i| i.asset != 0 && FEMALE_CATEGORIES.contains(&i.category))
}

pub const BODYLOWERS: u32 = 0x44925bfd;
pub const BODYUPPERS: u32 = 0x3817131d;
pub const NIPPLES: u32 = 0x560bfb65;
pub const FEMALE_GROIN: u32 = 0xc8bc4e01;
pub const BODYGENITALS: u32 = 0x2a7a13a4;
pub const MALE_GROIN2: u32 = 0x8c8f5410;
pub const BODYHAIR: u32 = 0xa228cc57;

// Detail categories recognised in an outfit.
pub fn detail_category(kind: u8, category: u32) -> bool {
    match kind {
        KIND_FEMALE => matches!(category, NIPPLES | FEMALE_GROIN | BODYHAIR),
        KIND_MALE => matches!(category, BODYGENITALS | MALE_GROIN2 | BODYHAIR),
        _ => false,
    }
}

// Visible pieces that cover the torso or lower body. Accessories (hats, glasses,
// jewelry, shoes) left on by their switch do not count as covering the body.
const COVERING: [u32; 8] = [
    0x1d4c528a, // Pants
    0xa997270c, // Bras
    0x640fa6a8, // UpperShirt
    0x3f50f104, // TankTops
    0xa0e3ab7f, // Skirts
    0x917311a8, // Shorts
    0x768bc00a, // Undies
    0xa87ecfc9, // OuterLayer
];

// Fix the copied player detail descriptor/row so 0x27a5b30's per-pass/LOD
// guards accept it on NPC draws and no garment cover mask applies. The gfx
// header's per-index exclude mask (gfx+0x38c, set = skipped) is cleared for
// appended indices in fill_proxy.
pub fn sanitize_detail_component(desc: &mut [u8; 0x10], row: &mut [u8; 0x60]) {
    desc[0x0a] &= !0x03; // no arg11/bit1 rejection
    desc[0x0a] |= 0x44; // bit2 (arg12) and bit6 (arg14) required on some passes
    desc[0x0b] &= !0x0e; // LOD mask 0 = accepted at every level
    row[0x4b] |= 0x09; // active bit0, mode-5 bit3
    desc[0..8].fill(0xff); // cover ids u32::MAX = no garment mask
}

/// Gender of the detail components present in the loaded player outfit (1 female,
/// 2 male, 0 unknown). Bodyhair alone is shared and never decides the kind.
pub fn player_kind(now: &Snapshot) -> u8 {
    let mut kind = 0u8;
    for item in &now.items {
        if item.asset == 0 {
            continue;
        }
        match item.category {
            NIPPLES | FEMALE_GROIN => kind |= KIND_FEMALE,
            BODYGENITALS | MALE_GROIN2 => kind |= KIND_MALE,
            _ => {}
        }
    }
    kind
}

/// Source component indices (in outfit/gfx order) of the player's loaded detail
/// components for `kind`, in item order, at most `MAX_DETAILS`.
pub fn detail_indices(now: &Snapshot, kind: u8) -> [Option<usize>; MAX_DETAILS] {
    let mut out = [None; MAX_DETAILS];
    if kind != KIND_FEMALE && kind != KIND_MALE {
        return out;
    }
    let mut n = 0usize;
    for (i, item) in now.items.iter().take(64).enumerate() {
        if item.asset != 0 && detail_category(kind, item.category) && n < out.len() {
            out[n] = Some(i);
            n += 1;
        }
    }
    out
}

/// Blocking reason for the undress check, or `SKIP_NONE` when the outfit is naked.
/// `hide` must be the same predicate the worker uses to hide components.
pub fn undressed_block(now: &Snapshot, hide: &dyn Fn(u32) -> bool) -> u8 {
    let mut body = false;
    for item in now.items.iter().take(64) {
        if item.asset == 0 || item.category == 0 {
            continue;
        }
        let c = item.category;
        if c == BODYLOWERS || c == BODYUPPERS {
            body = true;
            continue;
        }
        if detail_category(KIND_FEMALE, c) || detail_category(KIND_MALE, c) {
            continue;
        }
        if hide(c) {
            continue;
        }
        if COVERING.contains(&c) {
            return SKIP_VISIBLE_COVER;
        }
    }
    if body { SKIP_NONE } else { SKIP_NO_BASE_BODY }
}

/// Outfit component index whose draw call carries the appended detail draw for
/// this NPC (bodyuppers preferred, else bodylowers). `usize::MAX` when none.
pub fn detail_trigger_index(now: &Snapshot) -> usize {
    let mut lower = usize::MAX;
    for (i, item) in now.items.iter().take(64).enumerate() {
        if item.asset == 0 {
            continue;
        }
        if item.category == BODYUPPERS {
            return i;
        }
        if item.category == BODYLOWERS && lower == usize::MAX {
            lower = i;
        }
    }
    lower
}

/// True when no covering garment is still visible on the outfit. Requires a
/// visible base body (bodylowers or bodyuppers) so a ped with no body components
/// is skipped.
pub fn is_undressed(now: &Snapshot, hide: &dyn Fn(u32) -> bool) -> bool {
    undressed_block(now, hide) == SKIP_NONE
}

// Base body assets of all 2715 shipped character_kits_streamed.rpak zkits
// (extracted read-only; 2708 human kits classified, the 7 unresolved non-human
// kits carry none of these body assets). Male and female pools are disjoint.
// An asset outside both pools still skips the NPC instead of guessing a gender.
const MALE_LOWER: &[u32] = &[
    0x00028212, 0x045f5069, 0x05761ffc, 0x0bcdb82f, 0x0d0ffbae, 0x0eafad52, 0x0fc7487d, 0x115c9349, 
    0x11b6b925, 0x152847e3, 0x18518089, 0x1b56a917, 0x1e035c9a, 0x1fec0af4, 0x200d85a5, 0x202cb730, 
    0x2199dbd1, 0x21aa33c7, 0x25789079, 0x2a34516f, 0x2b6da9b3, 0x2bd18cbe, 0x2c4eaa09, 0x2ef59e4f, 
    0x316cc30d, 0x3289b83d, 0x32b4fa79, 0x3737c189, 0x3ad598a9, 0x3c5b19a3, 0x3ce14fa2, 0x46022fcb, 
    0x48ef0dcd, 0x49bec1e7, 0x4f23e598, 0x4f699234, 0x53a75c53, 0x554797bd, 0x566682c8, 0x56e7ff6f, 
    0x5813e06e, 0x61705aa2, 0x6326fdcb, 0x66e3ae8a, 0x6834c5ba, 0x692aa56e, 0x6a18f72f, 0x6a6c6808, 
    0x6d069bf3, 0x70117f90, 0x70145642, 0x733ffe41, 0x74b2ebcc, 0x777bfb28, 0x7b97ac83, 0x7d87d261, 
    0x7e445d8c, 0x844acb15, 0x849b790d, 0x871da597, 0x895e5845, 0x8ab7c48b, 0x8b0bee98, 0x8bbc73e1, 
    0x952f57c7, 0x96956faa, 0x983ef93c, 0x9f5a28cf, 0xa0816e1c, 0xa653999b, 0xa8b4983d, 0xb3f74cf7, 
    0xb471ebf7, 0xb54c5b99, 0xb812545a, 0xb82539b7, 0xb95973cf, 0xbdea9948, 0xbe995b8b, 0xc148fef2, 
    0xc1ad5152, 0xc2f66410, 0xc772d775, 0xc9161533, 0xc9efa29b, 0xcad079d6, 0xcf7d5c3d, 0xd2d31d4a, 
    0xd62ae4a6, 0xd865f7f2, 0xdfd9ce6f, 0xe13a2b84, 0xe256a63c, 0xe92d39f4, 0xea15e940, 0xeba01e6e, 
    0xf040caef, 0xf319ce40, 0xfb235731, 0xfc5e3fda, 0xfcd435c5, 
];
const MALE_UPPER: &[u32] = &[
    0x021208c8, 0x07f31306, 0x0a573cec, 0x0e7ba402, 0x0f6195a2, 0x11dbdfbf, 0x18cf22e3, 0x23fb7350, 
    0x25c1121d, 0x29ad4ce4, 0x2a1422a5, 0x2b0f4374, 0x2bf65238, 0x2dfad671, 0x30cde5d7, 0x353f4e41, 
    0x3799c88d, 0x3bf8665e, 0x3c04a054, 0x3cc9d6e0, 0x3cd54088, 0x41d08dc6, 0x42a8ebf6, 0x460f9188, 
    0x47c590ab, 0x47cafaad, 0x480e73df, 0x4845169d, 0x4aa86d70, 0x4d485049, 0x4dacb222, 0x504d0d6a, 
    0x50d6b36c, 0x53590a90, 0x57dfac1f, 0x592d4d31, 0x5af53216, 0x5d8ed1f5, 0x5effb36c, 0x6219b6a2, 
    0x666a58cd, 0x69131d39, 0x6bfccada, 0x733367a8, 0x74d1e44c, 0x75555c96, 0x772bb96a, 0x77cb8151, 
    0x7ffd5c92, 0x83cc9a1f, 0x8669b4b1, 0x86b5d970, 0x8995b9ae, 0x8c0d8093, 0x8c352341, 0x9290502f, 
    0x96a43c63, 0x9c664103, 0x9d4b2c81, 0xa41f5ddc, 0xa4b8479a, 0xa64618da, 0xa70f21ed, 0xa739def6, 
    0xa8cf75c3, 0xaa4c0a3f, 0xab5052f7, 0xaba81af2, 0xad345c49, 0xb120dfcf, 0xb1d557c7, 0xb9bab173, 
    0xba0bfa29, 0xbd301170, 0xbeed6fa9, 0xbfdc9a15, 0xc3a643c5, 0xc8d1932d, 0xcb78f440, 0xcc6385ee, 
    0xcd5e45c6, 0xcec42742, 0xcecb7e21, 0xcf1e9c66, 0xd2163e88, 0xd5d8e958, 0xd908929b, 0xe07e2a37, 
    0xe08002b4, 0xe140a6b3, 0xe233efe1, 0xe2e69a09, 0xe38c4ee7, 0xe4bfafef, 0xe729afc3, 0xec2efb45, 
    0xed4bd41e, 0xee1dee1c, 0xeef8bb15, 0xf0810be0, 0xf2e21aa4, 0xf402fbe2, 0xf46061ae, 0xfd44db9a, 
];
const FEMALE_LOWER: &[u32] = &[
    0x0182b7aa, 0x02506232, 0x05f44112, 0x06bed6f8, 0x073a8c85, 0x07d27af3, 0x085575a3, 0x09a9d095, 
    0x0ee96377, 0x0f82e799, 0x117e020c, 0x19c25032, 0x19cc4248, 0x1a0a7f6c, 0x26ed03a6, 0x2c755322, 
    0x2d338191, 0x31a2cfa7, 0x31ac978d, 0x322b75c7, 0x3634aca6, 0x3a8a6095, 0x3f8850ed, 0x45d060fd, 
    0x49cb9eee, 0x4b891809, 0x4b8b68f3, 0x54b23226, 0x5ad90258, 0x5b3822d1, 0x5f6a7308, 0x5fe60723, 
    0x60124542, 0x60170e12, 0x634a1faf, 0x6483b111, 0x681eeb51, 0x6a1d45a7, 0x6c6b7602, 0x6e4a125f, 
    0x6fa197ca, 0x72056928, 0x7ad0ca24, 0x88eb74e6, 0x899ea17f, 0x8b28959c, 0x8fac31b1, 0x91733798, 
    0x987ee551, 0x99f82f55, 0x9af18562, 0x9e820110, 0xa1137023, 0xa62011e6, 0xaa9b62e4, 0xab917c53, 
    0xabeaf1c0, 0xb22555ba, 0xb50cef8a, 0xb5fa0e99, 0xb7b40577, 0xc517bf66, 0xc5d39b36, 0xc5df3398, 
    0xc692bc3f, 0xcd13a1a6, 0xd1287440, 0xd1f69b2d, 0xd53a1198, 0xd8d24eca, 0xdc180dce, 0xe1b598c9, 
    0xe6cf1ba8, 0xe85b5efb, 0xefcb58c4, 0xf31d3444, 0xfe39b611, 0xff8e3bfa, 
];
const FEMALE_UPPER: &[u32] = &[
    0x0001dc74, 0x011d3ed8, 0x06a2205d, 0x08ca27b9, 0x098bb855, 0x0c71db69, 0x0e8b4827, 0x0e906361, 
    0x116a380f, 0x1d03c7d6, 0x1e7f7f84, 0x2366074b, 0x23fe51e5, 0x2ab6b041, 0x2e983408, 0x305e66de, 
    0x30a94419, 0x3245bd99, 0x358259ae, 0x43a9fe7c, 0x45270712, 0x47756642, 0x48f70771, 0x492eee75, 
    0x499da9b2, 0x4a287ab6, 0x4a290db3, 0x4a597a36, 0x4d941afd, 0x4fbb8803, 0x54e56996, 0x58c1192a, 
    0x5a9a53b4, 0x5c9871da, 0x5ca56403, 0x6229fa4a, 0x6408bc24, 0x6675a3a8, 0x6a54ab80, 0x6f03ebe5, 
    0x6f26c44b, 0x6f7a39cd, 0x79b6fd59, 0x7cdde247, 0x7d34a61d, 0x806b7d17, 0x8bca760a, 0x8e2911d8, 
    0x8eaa5ca8, 0x904b9e7a, 0x9bade3ef, 0x9f67ff4d, 0xa6577e3d, 0xb52b167e, 0xbc717a02, 0xc4ff7635, 
    0xc689737e, 0xc842ddd5, 0xcb047daf, 0xcbf26f3a, 0xced9d89f, 0xd1478b4f, 0xd16402d4, 0xd43f473d, 
    0xd74a821c, 0xd80b4e87, 0xd8b2c602, 0xdedbc979, 0xdee9f8e6, 0xe4a47f31, 0xe4e0dcdb, 0xef1ee0e9, 
    0xef539b45, 0xf177fc87, 0xf3fa8655, 0xf552f633, 0xf63e681a, 0xfa713808, 0xfae51b9c, 
];

fn pool_kind(category: u32, asset: u32) -> u8 {
    if category == BODYLOWERS {
        if MALE_LOWER.contains(&asset) {
            KIND_MALE
        } else if FEMALE_LOWER.contains(&asset) {
            KIND_FEMALE
        } else {
            0
        }
    } else if category == BODYUPPERS {
        if MALE_UPPER.contains(&asset) {
            KIND_MALE
        } else if FEMALE_UPPER.contains(&asset) {
            KIND_FEMALE
        } else {
            0
        }
    } else {
        0
    }
}

/// Gender inferred from the visible base-body assets of the outfit. Returns 0
/// when unknown or contradictory.
pub fn body_kind(now: &Snapshot) -> u8 {
    let mut seen = 0u8;
    for item in now.items.iter().take(64) {
        if item.asset == 0 {
            continue;
        }
        let k = pool_kind(item.category, item.asset);
        if k == 0 {
            continue;
        }
        if seen != 0 && seen != k {
            return 0;
        }
        seen = k;
    }
    seen
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Status {
    pub gender: u8,
    pub source: &'static str,
    pub skip: &'static str,
    pub components: usize,
}

pub fn status(now: &Snapshot, hide: &dyn Fn(u32) -> bool, player: bool,
              template: u8, uncovered: u64) -> Status {
    let own = player_kind(now);
    let gender = match own {
        KIND_FEMALE | KIND_MALE => own,
        0 => inferred_kind(now).0,
        _ => 0,
    };
    let mut result = Status { gender, source: "none", skip: "none", components: 0 };
    let indices = detail_indices(now, own);
    result.components = indices.iter().flatten().count();
    result.skip = match undressed_block(now, hide) {
        SKIP_NO_BASE_BODY => "no_body",
        SKIP_VISIBLE_COVER => "visible_cover",
        _ if gender == 0 => "gender_unknown",
        _ if result.components != 0 => {
            result.source = if player { "player" } else { "own" };
            if indices.iter().flatten().any(|i| uncovered & (1u64 << i) == 0) {
                "masked"
            } else { "none" }
        }
        _ if player || template == 0 => "no_components",
        _ if gender != template => "gender_other",
        _ => "unsafe_owner_slots",
    };
    result
}

/// (detail kind, skip reason, gender source) for this NPC under the current
/// player detail kind. `hide` is the worker's component-hide predicate.
pub fn npc_detail_decision(now: &Snapshot, hide: &dyn Fn(u32) -> bool, player_detail_kind: u8) -> (u8, u8, u8) {
    // No proxy or player-gender requirement for an existing native slot.
    if matches!(player_kind(now), KIND_MALE | KIND_FEMALE) {
        return (0, undressed_block(now, hide), SRC_NONE);
    }
    if player_detail_kind != KIND_FEMALE && player_detail_kind != KIND_MALE {
        return (0, SKIP_NO_PLAYER, SRC_NONE);
    }
    let block = undressed_block(now, hide);
    if block != SKIP_NONE {
        return (0, block, SRC_NONE);
    }
    let (kind, src) = inferred_kind(now);
    if kind == 0 {
        return (0, SKIP_GENDER_UNKNOWN, SRC_NONE);
    }
    if kind != player_detail_kind {
        return (0, SKIP_GENDER_OTHER, src);
    }
    (player_detail_kind, SKIP_NONE, src)
}

fn inferred_kind(now: &Snapshot) -> (u8, u8) {
    let body = body_kind(now);
    let (vote_m, vote_f) = outfit_asset_vote(now);
    let vote = if vote_f >= 2 && vote_f > vote_m {
        KIND_FEMALE
    } else if vote_m >= 2 && vote_m > vote_f {
        KIND_MALE
    } else {
        0
    };
    let src_vote = if vote == KIND_FEMALE { SRC_ASSET_FEMALE } else { SRC_ASSET_MALE };
    let hint = female_category_hint(now);
    let (kind, src) = if hint && body != KIND_FEMALE {
        (KIND_FEMALE, SRC_CAT_FEMALE)
    } else if body != 0 && vote != 0 && vote != body {
        (vote, src_vote)
    } else if body != 0 {
        (body, if body == KIND_FEMALE { SRC_BODY_FEMALE } else { SRC_BODY_MALE })
    } else if vote != 0 {
        (vote, src_vote)
    } else {
        (0, SRC_NONE)
    };
    (kind, src)
}

/// Whether the component draw selector must hide an unstubbed groin component
/// so it cannot poke through trousers. `resolve()` always unstubs groin slots
/// at outfit-build time (so turning Undress on later works immediately without
/// an outfit rebuild); this gate keeps them hidden everywhere that is not
/// actively undressed (player while off, wardrobe previews, cutscene copies,
/// and dressed NPCs).
pub fn should_hide_stubbed_component(
    is_player: bool,
    enabled: bool,
    include_npcs: bool,
    npc_undressed: bool,
    stub_matched: bool,
) -> bool {
    if !stub_matched {
        return false;
    }
    if is_player {
        // The player's own body detail only appears while Undress is On.
        !enabled
    } else {
        // Nearby NPCs are undressed independently of the player's Undress
        // switch; every other non-player owner (wardrobe preview, cutscene
        // copy, dressed NPC) stays hidden.
        !(include_npcs && npc_undressed)
    }
}

/// Test helper: detail kind only (0 when skipped).
#[cfg(test)]
pub fn npc_detail_kind(now: &Snapshot, hide: &dyn Fn(u32) -> bool, player_detail_kind: u8) -> u8 {
    npc_detail_decision(now, hide, player_detail_kind).0
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::config;
    use super::super::metadata::Item;

    fn item(asset: u32, category: u32) -> Item {
        Item { asset, category, ..Default::default() }
    }
    fn snap(items: Vec<Item>) -> Snapshot {
        Snapshot { player: 1, owner: 2, handle: 3, outfit: 4, items }
    }

    #[test]
    fn detail_categories_are_gender_specific_and_bodyhair_shared() {
        assert!(detail_category(KIND_FEMALE, NIPPLES));
        assert!(detail_category(KIND_FEMALE, FEMALE_GROIN));
        assert!(detail_category(KIND_FEMALE, BODYHAIR));
        assert!(!detail_category(KIND_FEMALE, BODYGENITALS));
        assert!(!detail_category(KIND_FEMALE, MALE_GROIN2));
        assert!(detail_category(KIND_MALE, BODYGENITALS));
        assert!(detail_category(KIND_MALE, MALE_GROIN2));
        assert!(detail_category(KIND_MALE, BODYHAIR));
        assert!(!detail_category(KIND_MALE, NIPPLES));
        assert!(!detail_category(0, NIPPLES));
        assert!(!detail_category(KIND_FEMALE, BODYLOWERS));
    }

    #[test]
    fn player_kind_and_indices_follow_the_loaded_outfit() {
        let female = snap(vec![
            item(0x111, BODYLOWERS),
            item(0x5ba5864b, FEMALE_GROIN),
            item(0xc4a50ff5, NIPPLES),
            item(0x1058a252, BODYHAIR),
            item(0x222, 0x1d4c528a),
        ]);
        assert_eq!(player_kind(&female), KIND_FEMALE);
        assert_eq!(detail_indices(&female, KIND_FEMALE), [Some(1), Some(2), Some(3)]);
        // Bodyhair is shared, the female-only parts are not male details.
        assert_eq!(detail_indices(&female, KIND_MALE), [Some(3), None, None]);

        let male = snap(vec![
            item(0x7d49e472, BODYGENITALS),
            item(0x76978833, MALE_GROIN2),
        ]);
        assert_eq!(player_kind(&male), KIND_MALE);
        assert_eq!(detail_indices(&male, KIND_MALE), [Some(0), Some(1), None]);

        // A zero asset never becomes a detail source; more than three truncates.
        let more = snap(vec![
            item(0, NIPPLES),
            item(1, NIPPLES),
            item(2, FEMALE_GROIN),
            item(3, BODYHAIR),
            item(4, NIPPLES),
            item(5, BODYGENITALS),
        ]);
        assert_eq!(detail_indices(&more, KIND_FEMALE), [Some(1), Some(2), Some(3)]);
        assert_eq!(player_kind(&more), KIND_FEMALE | KIND_MALE);
    }

    #[test]
    fn undressed_needs_base_body_and_no_visible_covering_garment() {
        let cfg = config::Config::default();
        let hide = |c: u32| cfg.hides(c);
        let naked = snap(vec![
            item(0x8b28959c, BODYLOWERS),
            item(0xb52b167e, BODYUPPERS),
            item(0x1058a252, BODYHAIR),
        ]);
        assert!(is_undressed(&naked, &hide));

        // A covering garment whose switch is off stays visible and blocks details.
        let dressed = snap(vec![
            item(0x8b28959c, BODYLOWERS),
            item(0xb52b167e, BODYUPPERS),
            item(0x1234, 0x1d4c528a), // Pants, hidden by default
        ]);
        assert!(is_undressed(&dressed, &hide));
        let mut off = cfg.clone();
        off.hide[config::SWITCHES.iter().position(|v| v.1 == 0x1d4c528a).unwrap()] = false;
        assert!(!is_undressed(&dressed, &|c| off.hides(c)));

        // Accessories left visible do not count as covering the body.
        let accessory = snap(vec![
            item(0x8b28959c, BODYLOWERS),
            item(0x5678, 0x284f1925), // Necklaces, off by default
            item(0x9999, 0x9925c067), // Hats hidden by extra_hide only
        ]);
        assert!(is_undressed(&accessory, &hide));
        assert!(is_undressed(&accessory, &|c| cfg.hides(c) || c == 0x9925c067));
        // Visible default-kept hat/glasses/jewelry do not block the detail path.
        let dressed_accessories = snap(vec![
            item(0x8b28959c, BODYLOWERS),
            item(0xb52b167e, BODYUPPERS),
            item(0x9999, 0x9925c067), // Hats
            item(0x8888, 0xd49a5421), // Shades
            item(0x7777, 0x284f1925), // Necklaces
            item(0x6666, 0xe42fa6f7), // Bracelets
        ]);
        assert_eq!(npc_detail_decision(&dressed_accessories, &hide, KIND_FEMALE),
            (KIND_FEMALE, SKIP_NONE, SRC_BODY_FEMALE));

        // No body components at all -> not eligible.
        assert!(!is_undressed(&snap(vec![item(1, 0x1d4c528a)]), &hide));
        assert!(!is_undressed(&snap(vec![]), &hide));
    }

    #[test]
    fn body_kind_uses_disjoint_gendered_pools() {
        let male = snap(vec![
            item(0xbe995b8b, BODYLOWERS),
            item(0xf2e21aa4, BODYUPPERS),
        ]);
        assert_eq!(body_kind(&male), KIND_MALE);
        let female = snap(vec![
            item(0x8b28959c, BODYLOWERS),
            item(0xb52b167e, BODYUPPERS),
        ]);
        assert_eq!(body_kind(&female), KIND_FEMALE);
        // Unknown assets are ignored; one known component decides.
        assert_eq!(body_kind(&snap(vec![
            item(0x8b28959c, BODYLOWERS),
            item(0xdeadbeef, BODYUPPERS),
        ])), KIND_FEMALE);
        // Contradictory pools fail closed.
        assert_eq!(body_kind(&snap(vec![
            item(0xbe995b8b, BODYLOWERS),
            item(0xb52b167e, BODYUPPERS),
        ])), 0);
        // Assets outside the previously sampled pools are classified too.
        assert_eq!(body_kind(&snap(vec![
            item(0x0bcdb82f, BODYLOWERS),
            item(0x06a2205d, BODYUPPERS),
        ])), 0);
        assert_eq!(body_kind(&snap(vec![
            item(0x0bcdb82f, BODYLOWERS),
            item(0xf2e21aa4, BODYUPPERS),
        ])), KIND_MALE);
        assert_eq!(body_kind(&snap(vec![item(0x06a2205d, BODYUPPERS)])), KIND_FEMALE);
        assert_eq!(body_kind(&snap(vec![item(0xdeadbeef, BODYLOWERS)])), 0);
    }

    #[test]
    fn npc_detail_kind_requires_matching_gender_and_nudity() {
        let cfg = config::Config::default();
        let hide = |c: u32| cfg.hides(c);
        let female = snap(vec![
            item(0x8b28959c, BODYLOWERS),
            item(0xb52b167e, BODYUPPERS),
        ]);
        assert_eq!(npc_detail_kind(&female, &hide, KIND_FEMALE), KIND_FEMALE);
        assert_eq!(npc_detail_kind(&female, &hide, KIND_MALE), 0);
        assert_eq!(npc_detail_kind(&female, &hide, 0), 0);
        let male = snap(vec![
            item(0xbe995b8b, BODYLOWERS),
            item(0xf2e21aa4, BODYUPPERS),
        ]);
        assert_eq!(npc_detail_kind(&male, &hide, KIND_MALE), KIND_MALE);
        assert_eq!(npc_detail_kind(&male, &hide, KIND_FEMALE), 0);
        // A visible covering garment blocks details.
        let dressed = snap(vec![
            item(0x8b28959c, BODYLOWERS),
            item(0xb52b167e, BODYUPPERS),
            item(0x4321, 0x768bc00a), // Undies
        ]);
        assert_eq!(npc_detail_kind(&dressed, &hide, KIND_FEMALE), KIND_FEMALE);
        assert_eq!(npc_detail_kind(&dressed, &|_| false, KIND_FEMALE), 0);

        // Skip reasons explain every affected NPC that does not get details.
        assert_eq!(npc_detail_decision(&female, &hide, 0), (0, SKIP_NO_PLAYER, SRC_NONE));
        assert_eq!(npc_detail_decision(&female, &hide, KIND_FEMALE), (KIND_FEMALE, SKIP_NONE, SRC_BODY_FEMALE));
        assert_eq!(npc_detail_decision(&dressed, &|_| false, KIND_FEMALE), (0, SKIP_VISIBLE_COVER, SRC_NONE));
        let nobody = snap(vec![item(0x4321, 0x768bc00a)]); // Undies only, hidden
        assert_eq!(npc_detail_decision(&nobody, &hide, KIND_FEMALE), (0, SKIP_NO_BASE_BODY, SRC_NONE));
        assert_eq!(npc_detail_decision(&nobody, &|_| false, KIND_FEMALE), (0, SKIP_VISIBLE_COVER, SRC_NONE));
        let unknown = snap(vec![
            item(0xdeadbeef, BODYLOWERS),
            item(0xdeadbeee, BODYUPPERS),
        ]);
        assert_eq!(npc_detail_decision(&unknown, &hide, KIND_FEMALE), (0, SKIP_GENDER_UNKNOWN, SRC_NONE));
        assert_eq!(npc_detail_decision(&male, &hide, KIND_FEMALE), (0, SKIP_GENDER_OTHER, SRC_BODY_MALE));
        assert_eq!(npc_detail_decision(&male, &hide, KIND_MALE), (KIND_MALE, SKIP_NONE, SRC_BODY_MALE));
        // A female-only clothing category cross-checks an anomalous/shared body asset.
        let male_body_female_clothes = snap(vec![
            item(0xbe995b8b, BODYLOWERS),
            item(0xf2e21aa4, BODYUPPERS),
            item(0x1111, 0xa997270c), // Bras
        ]);
        assert_eq!(npc_detail_decision(&male_body_female_clothes, &hide, KIND_FEMALE),
            (KIND_FEMALE, SKIP_NONE, SRC_CAT_FEMALE));
        assert_eq!(npc_detail_decision(&male_body_female_clothes, &hide, KIND_MALE),
            (0, SKIP_GENDER_OTHER, SRC_CAT_FEMALE));
        assert!(female_category_hint(&male_body_female_clothes));
        assert!(!female_category_hint(&male));
    }

    #[test]
    fn own_components_are_independent_of_player_gender() {
        for (kind, category, other) in [(KIND_MALE, BODYGENITALS, KIND_FEMALE),
                                         (KIND_FEMALE, FEMALE_GROIN, KIND_MALE)] {
            let now = snap(vec![item(1, BODYLOWERS), item(2, category), item(3, 0x1d4c528a)]);
            let own = status(&now, &|_| true, false, other, 2);
            assert_eq!(npc_detail_decision(&now, &|_| true, other), (0, SKIP_NONE, SRC_NONE));
            assert_eq!(own, Status { gender: kind, source: "own", skip: "none", components: 1 });
            assert_eq!(status(&now, &|_| true, true, kind, 2).source, "player");
            assert_eq!(status(&now, &|_| true, false, 0, 0).skip, "masked");
            assert_eq!(status(&now, &|_| false, false, other, 2).skip, "visible_cover");
        }
    }

    #[test]
    fn missing_components_do_not_claim_a_draw() {
        let now = snap(vec![item(1, BODYLOWERS), item(2, 0xa997270c)]);
        assert_eq!(status(&now, &|_| true, false, KIND_FEMALE, 1).skip, "unsafe_owner_slots");
        assert_eq!(status(&now, &|_| true, false, KIND_MALE, 1).skip, "gender_other");
        assert_eq!(status(&now, &|_| true, false, 0, 1).skip, "no_components");
    }

    #[test]
    fn trigger_prefers_bodyuppers_then_bodylowers() {
        let s = snap(vec![
            item(1, BODYHAIR),
            item(2, BODYLOWERS),
            item(3, BODYUPPERS),
        ]);
        assert_eq!(detail_trigger_index(&s), 2);
        let only_lower = snap(vec![item(1, BODYHAIR), item(2, BODYLOWERS)]);
        assert_eq!(detail_trigger_index(&only_lower), 1);
        let zero_lower = snap(vec![item(0, BODYLOWERS), item(5, BODYUPPERS)]);
        assert_eq!(detail_trigger_index(&zero_lower), 1);
        assert_eq!(detail_trigger_index(&snap(vec![item(4, BODYHAIR)])), usize::MAX);
        assert_eq!(detail_trigger_index(&snap(vec![item(0, BODYUPPERS)])), usize::MAX);
    }

    #[test]
    fn appended_detail_component_clears_draw_guards_and_cover_ids() {
        let mut desc = [0u8; 0x10];
        desc[0..8].fill(0x12);
        desc[0x0a] = 0x93; // bits 0,1,4,7
        desc[0x0b] = 0x0f; // LOD mask in bits 1..3
        let mut row = [0u8; 0x60];
        row[0x4b] = 0x02; // bit1 kept
        sanitize_detail_component(&mut desc, &mut row);
        assert_eq!(desc[0x0a] & 0x03, 0); // rejecting bits cleared
        assert_eq!(desc[0x0a] & 0x44, 0x44); // required bits set
        assert_eq!(desc[0x0a] & 0x98, 0x90); // bit3/bit7 kept
        assert_eq!(desc[0x0b] & 0x0e, 0); // LOD mask open
        assert_eq!(desc[0x0b] & 0xf1, 0x01); // other flag bits untouched
        assert_eq!(&desc[0..8], &[0xff; 8]);
        assert_eq!(row[0x4b], 0x0b); // active + mode-5 + kept bit1
    }

    #[test]
    fn stubbed_groin_guard_hides_every_non_undressed_owner_and_exposes_undressed_ones() {
        // Non-stubbed components are never touched by the stub guard.
        for is_player in [false, true] {
            for enabled in [false, true] {
                for include_npcs in [false, true] {
                    for npc_undressed in [false, true] {
                        assert!(!should_hide_stubbed_component(
                            is_player, enabled, include_npcs, npc_undressed, false
                        ));
                    }
                }
            }
        }
        // Player: hidden while Undress is Off, shown while Undress is On,
        // even when Nearby NPCs is also On.
        assert!(should_hide_stubbed_component(true, false, false, false, true));
        assert!(should_hide_stubbed_component(true, false, true, true, true));
        assert!(!should_hide_stubbed_component(true, true, false, false, true));
        assert!(!should_hide_stubbed_component(true, true, true, false, true));
        // Non-player (wardrobe preview, cutscene copy, NPC): hidden unless
        // Nearby NPCs is On and this NPC is actually undressed; the player's
        // Undress switch does not gate the NPC view.
        assert!(should_hide_stubbed_component(false, false, false, false, true));
        assert!(should_hide_stubbed_component(false, false, true, false, true));
        assert!(!should_hide_stubbed_component(false, false, true, true, true));
        assert!(should_hide_stubbed_component(false, true, false, true, true));
        assert!(should_hide_stubbed_component(false, true, true, false, true));
        assert!(!should_hide_stubbed_component(false, true, true, true, true));
    }
}
