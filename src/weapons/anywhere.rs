use super::{
    F_ANYWHERE, IMAGE_BASE, IMAGE_SIZE, NAT_IS_WEAPON_VALID, WEAPONS, call_native4,
    carried_weapons, flags, local_ped, log, native_exists, player_ref, read_u32,
    safe_read_bytes,
};
use std::{
    ffi::c_void,
    fs::File,
    os::windows::{ffi::OsStringExt, fs::FileExt},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::HMODULE,
    System::{LibraryLoader::GetModuleFileNameW, Threading::GetCurrentProcess},
};

const INTERIOR: u64 = 0xA89B_909E_4BE8_9767;
const CURRENT: u64 = 0x465F_E2AB_C578_1BB4;
const SELECTION_DISABLED: u64 = 0x1DCC_2C16_FEAF_F6BF;
const ENABLE_SELECTION: u64 = 0xF3EC_1BE5_8156_9450;
const DISABLE_SELECTION: u64 = 0x91C8_8489_A4B3_C205;
const GET_CONFIG: u64 = 0x376D_4AEC_811A_CEE7;
const SET_CONFIG: u64 = 0x40BE_3B9C_E6EC_01B3;
const DRAW: u64 = 0xAB68_83F3_5209_6D4D;
const HIDE_WEAPONS: u64 = 0x21C3_9C13_0333_7791;
const ENABLE_CONTROL_ACTION: u64 = 0xA29B_3EAA_CAED_DFDA;
// Verified in the ViceHook/VISE 1.0.2.1 tables:
// ANIMSCENE::_IS_CUTSCENE_PLAYING (RVA 0x04BF56C0, 0 args -> bool) and
// PED::IS_PED_IN_ANY_VEHICLE (RVA 0x04BF5E90, ped + 3 bools -> bool).
const CUTSCENE_PLAYING: u64 = 0x5729_0336_25ED_A6F2;
const IS_PED_IN_ANY_VEHICLE: u64 = 0xE2DA_35F4_6685_4298;
// WEAPON::IS_PED_WEAPON_READY_TO_SHOOT (hash 0x0D0D98B647F35D6B,
// handler RVA 0x04A89470 -> 0x04AA7ED0). The impl resolves the ped's weapon
// manager (0x4F3A1D0 -> +0x1410), takes the current weapon (0x50975B0) and
// returns byte [weapon + 0x1058] == 0. This is the real drawn/ready readout:
// GET_CURRENT_PED_WEAPON keeps returning the selected hash while holstered, so
// the old "current == 0 / changed" test never detected a forced holster.
const IS_READY_TO_SHOOT: u64 = 0x0D0D_98B6_47F3_5D6B;
// The shared script's cutscene/activity helper sets this flag while a place
// forbids weapons and clears it in its own restore path (bytecode
// 0x6503c7/0x650ac4). It is not hit at shops, but it is part of the script
// weapon-block family and stays covered.
const CONFIG_FLAG: u64 = 542;
// ePedScriptConfigFlags 197 = PCF_BlockWeaponSwitching (ped-flags audit).
// This is the flag behind "can't pull out / switch a weapon".
const CONFIG_FLAG_SWITCH: u64 = 197;
// Other ped config flags that can gate firing / aiming.
const DIAG_FLAGS: [(u64, &str); 2] = [(25, "disable_melee"), (724, "disable_lockon")];
// GTA V unarmed hash and GTA VI's default unarmed weapon spec
// joaat32("weaponspec_unarmed_default") == 0x5595784F. IS_WEAPON_VALID
// accepts the spec (live log current=0x5595784F in the apartment), so both
// hashes must be excluded from armed/redraw logic.
const UNARMED: u32 = 0xA271_9263;
const UNARMED_SPEC: u32 = 0x5595_784F;

// Read-only internal game functions used only to validate redraw candidates
// through the same inventory/ownership path the request route uses:
//   0x1AEEA70(ped_ptr, hash) -> item_ptr (null when the item is not in the
//   ped's inventory item map; 0x4AA2E50 silently returns on null).
//   0x1F89460(ped_ptr, item_ptr) -> bool (0x4AA2F10 cell6=0 ownership check;
//   cell6=1 skips it).
// Both are file-image signature-verified in init and live-memory checked
// before each call; no bytes are patched. If either is unavailable the
// planner falls back to the manager-slot carried scan + rotation.
const ITEM_LOOKUP_RVA: usize = 0x01AE_EA70;
const ITEM_LOOKUP_SIG: [u8; 16] = [
    0x56, 0x57, 0x48, 0x83, 0xEC, 0x38, 0x8B, 0x89, 0x9C, 0x00, 0x00, 0x00, 0x89, 0xD6, 0xE8, 0x4D,
];
const OWNERSHIP_CHECK_RVA: usize = 0x01F8_9460;
const OWNERSHIP_CHECK_SIG: [u8; 16] = [
    0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x40, 0x48, 0x89, 0xCB, 0x8A, 0x4A,
];
static ITEM_LOOKUP_OK: AtomicBool = AtomicBool::new(false);
static OWNERSHIP_CHECK_OK: AtomicBool = AtomicBool::new(false);

const CONTROL_LAYERS: [u64; 3] = [0, 1, 2];
// PAD::ENABLE_CONTROL_ACTION(layer, action, bool). The 1.0.2.1 handler
// (RVA 0x04BC9A60 -> 0x04BECC40) only reads cells 0 and 1 and always enables;
// the third script cell is not read by the handler. Pass true (1) anyway so
// the call follows the native's signature (int, uint, bool).
const CONTROL_ENABLE: u64 = 1;
// JOAAT hashes of the game's weapon control actions (names recovered from
// shipped UI prompt strings; INPUT_ATTACK/INPUT_AIM/...).
const WEAPON_CONTROLS: [u32; 14] = [
    0x07CE_1E61, // INPUT_ATTACK
    0xF84F_A74F, // INPUT_AIM
    0x9469_BE68, // INPUT_DRAW_WEAPON
    0xB238_FE0B, // INPUT_TOGGLE_HOLSTER
    0xAC4B_D4F1, // INPUT_OPEN_WHEEL_MENU
    0x77E5_6FB3, // INPUT_SELECT_NEXT_WHEEL
    0x55B9_8C7D, // INPUT_QUICK_SWAP_WEAPON
    0x7339_01F3, // INPUT_WEAPON_SPECIAL
    0x1C69_712E, // INPUT_WEAPON_SPECIAL_THREE
    0x2B3C_B3D5, // INPUT_WEAPON_SUB_ACTION
    0xB2F3_77E8, // INPUT_MELEE_ATTACK
    0xB5EE_EFB7, // INPUT_MELEE_BLOCK
    0x406A_DFAE, // INPUT_ACCURATE_AIM
    0x2BEC_BDEC, // INPUT_QUICK_THROW_AIM
];

// --- Runtime patches (file-image verified, like src/gore.rs) ---
//
// Live apartment log (interior 0x00060A01): selection_disabled is re-set to 1
// every frame after our fiber calls ENABLE_WEAPON_SELECTION. Static proof:
// bit 25 of the component returned by 0x4EDA820(ped_id) (byte +0x13 mask 2) is
// only written by 0x4AB6100, called only from the two native wrappers:
//   DISABLE_WEAPON_SELECTION 0x4A80B10 -> 0x4AB6BB0 -> 0x4AB6100 (bit 25 = 1)
//   ENABLE_WEAPON_SELECTION  0x4A81440 -> 0x4AB60D0 -> 0x4AB6100 (bit 25 = 0)
// Club logs add two more paths:
//   - scripts queue holster/hide requests via _HIDE_PED_EQUIPPED_WEAPONS
//     (impl 0x5E8BCA0) and _CONCEAL_PED_WEAPON (impl 0x4ABB5D0), and
//   - scripts/engine re-apply config flag 197 (PCF_BlockWeaponSwitching,
//     C40+0x28 bit 5) every frame, which blocks the weapon-action gate
//     0x11BC020 via helper 0x11BC390 and eight other C40 reader functions.
// Per the independent club RE report the complete, minimal neutralisation is:
//   - keep the v5 impl patches (byte0 C3 at 0x4AB6BB0 and 0x5E8BCA0),
//   - add the CONCEAL impl patch (byte0 C3 at 0x4ABB5D0),
//   - NOP both flag-197 subscriber branches in each of the nine C40 reader
//     functions (all patch sites are small 2- or 6-byte conditional jumps;
//     the rest of every function stays intact, GET_PED_CONFIG_FLAG readback
//     keeps reporting the game's value, and all script/engine/bulk writers
//     become irrelevant while On).
// No flag-197 writer is patched and the fiber stops clearing config197 every
// tick (leaving the game's flag value alone avoids script re-application
// churn and matches the RE recommendation). v8 adds one more script-facing
// restriction path: interior scripts pair _HIDE_PED_WEAPONS with
// SET_CURRENT_PED_WEAPON(player, 0x5595784F unarmed spec); the local-player
// unarmed-select guard below (0x4AA2E68 -> cave 0x55E824C) neutralizes it.
// Original bytes are verified against the module's backing file at init and
// against live memory before each write; toggling Off, a cutscene, or DLL
// unload restores them.
#[derive(Clone, Copy)]
struct PatchSpec {
    name: &'static str,
    rva: usize,
    sig: &'static [u8; 16],
    patch: &'static [u8],
}

const PATCH_COUNT: usize = 42;

const PATCHES: [PatchSpec; PATCH_COUNT] = [
    PatchSpec {
        name: "disable_selection_impl",
        rva: 0x04AB_6BB0,
        sig: &[
            0x48, 0x83, 0xEC, 0x28, 0x89, 0xD0, 0x4C, 0x8D, 0x4C, 0x24, 0x24, 0x48, 0x89, 0xCA,
            0x31, 0xC9,
        ],
        patch: &[0xC3],
    },
    PatchSpec {
        name: "hide_weapons_impl",
        rva: 0x05E8_BCA0,
        sig: &[
            0x53, 0x48, 0x83, 0xEC, 0x50, 0x48, 0x8B, 0x01, 0x48, 0x8B, 0x49, 0x08, 0x48, 0x89,
            0x44, 0x24,
        ],
        patch: &[0xC3],
    },
    PatchSpec {
        name: "conceal_weapon_impl",
        rva: 0x04ABB_5D0,
        sig: &[
            0x53, 0x48, 0x83, 0xEC, 0x50, 0x48, 0x8B, 0x01, 0x48, 0x8B, 0x49, 0x08, 0x48, 0x89,
            0x44, 0x24,
        ],
        patch: &[0xC3],
    },
    PatchSpec {
        name: "reader_11bc390_b1",
        rva: 0x011BC3B4,
        sig: &[
            0x75, 0x49, 0xF6, 0x80, 0xB4, 0x00, 0x00, 0x00, 0x20, 0x75, 0x40, 0x89, 0xF9, 0xE8,
            0x7A, 0x26,
        ],
        patch: &[0x90, 0x90],
    },
    PatchSpec {
        name: "reader_11bc390_b2",
        rva: 0x011BC3BD,
        sig: &[
            0x75, 0x40, 0x89, 0xF9, 0xE8, 0x7A, 0x26, 0xCB, 0x03, 0x48, 0x85, 0xC0, 0x74, 0x32,
            0x48, 0x89,
        ],
        patch: &[0x90, 0x90],
    },
    PatchSpec {
        name: "reader_94f2c0_b1",
        rva: 0x0094F2EF,
        sig: &[
            0x75, 0x16, 0xF6, 0x80, 0xB4, 0x00, 0x00, 0x00, 0x20, 0x75, 0x0D, 0x48, 0x85, 0xFF,
            0x74, 0x06,
        ],
        patch: &[0x90, 0x90],
    },
    PatchSpec {
        name: "reader_94f2c0_b2",
        rva: 0x0094F2F8,
        sig: &[
            0x75, 0x0D, 0x48, 0x85, 0xFF, 0x74, 0x06, 0xF6, 0x47, 0x48, 0x20, 0x75, 0x02, 0x31,
            0xF6, 0x89,
        ],
        patch: &[0x90, 0x90],
    },
    PatchSpec {
        name: "reader_a398d0_b1",
        rva: 0x00A398FF,
        sig: &[
            0x0F, 0x85, 0x41, 0x01, 0x00, 0x00, 0xF6, 0x80, 0xB4, 0x00, 0x00, 0x00, 0x20, 0x0F,
            0x85, 0x34,
        ],
        patch: &[0x90, 0x90, 0x90, 0x90, 0x90, 0x90],
    },
    PatchSpec {
        name: "reader_a398d0_b2",
        rva: 0x00A3990C,
        sig: &[
            0x0F, 0x85, 0x34, 0x01, 0x00, 0x00, 0x48, 0x89, 0xF9, 0xE8, 0x76, 0x01, 0x00, 0x00,
            0x84, 0xC0,
        ],
        patch: &[0x90, 0x90, 0x90, 0x90, 0x90, 0x90],
    },
    PatchSpec {
        name: "reader_a46bc0_b1",
        rva: 0x00A46C1F,
        sig: &[
            0x75, 0x55, 0xF6, 0x80, 0xB4, 0x00, 0x00, 0x00, 0x20, 0x75, 0x4C, 0x48, 0x8B, 0x4E,
            0x10, 0xE8,
        ],
        patch: &[0x90, 0x90],
    },
    PatchSpec {
        name: "reader_a46bc0_b2",
        rva: 0x00A46C28,
        sig: &[
            0x75, 0x4C, 0x48, 0x8B, 0x4E, 0x10, 0xE8, 0x5D, 0x2E, 0xFF, 0xFF, 0x84, 0xC0, 0x75,
            0x3F, 0x8B,
        ],
        patch: &[0x90, 0x90],
    },
    PatchSpec {
        name: "reader_a4a7a0_b1",
        rva: 0x00A4A7F0,
        sig: &[
            0x75, 0x44, 0xF6, 0x80, 0xB4, 0x00, 0x00, 0x00, 0x20, 0x75, 0x3B, 0x89, 0xD9, 0xE8,
            0xCE, 0xF9,
        ],
        patch: &[0x90, 0x90],
    },
    PatchSpec {
        name: "reader_a4a7a0_b2",
        rva: 0x00A4A7F9,
        sig: &[
            0x75, 0x3B, 0x89, 0xD9, 0xE8, 0xCE, 0xF9, 0x4E, 0x04, 0x48, 0x85, 0xC0, 0x74, 0x2F,
            0x48, 0x8B,
        ],
        patch: &[0x90, 0x90],
    },
    PatchSpec {
        name: "reader_14eb830_b1",
        rva: 0x014EBB52,
        sig: &[
            0x75, 0x57, 0xF6, 0x80, 0xB4, 0x00, 0x00, 0x00, 0x20, 0x75, 0x4E, 0x48, 0x8B, 0x4C,
            0x24, 0x48,
        ],
        patch: &[0x90, 0x90],
    },
    PatchSpec {
        name: "reader_14eb830_b2",
        rva: 0x014EBB5B,
        sig: &[
            0x75, 0x4E, 0x48, 0x8B, 0x4C, 0x24, 0x48, 0x48, 0x85, 0xC9, 0x0F, 0x85, 0xB6, 0x02,
            0x00, 0x00,
        ],
        patch: &[0x90, 0x90],
    },
    PatchSpec {
        name: "reader_1ba1860_b1",
        rva: 0x01BA18B2,
        sig: &[
            0x0F, 0x85, 0xF1, 0x05, 0x00, 0x00, 0xF6, 0x80, 0xB4, 0x00, 0x00, 0x00, 0x20, 0x0F,
            0x85, 0xE4,
        ],
        patch: &[0x90, 0x90, 0x90, 0x90, 0x90, 0x90],
    },
    PatchSpec {
        name: "reader_1ba1860_b2",
        rva: 0x01BA18BF,
        sig: &[
            0x0F, 0x85, 0xE4, 0x05, 0x00, 0x00, 0x89, 0xE9, 0xE8, 0xD4, 0x94, 0x62, 0x03, 0x49,
            0x89, 0xC6,
        ],
        patch: &[0x90, 0x90, 0x90, 0x90, 0x90, 0x90],
    },
    PatchSpec {
        name: "reader_210a9c0_b1",
        rva: 0x0210A9F6,
        sig: &[
            0x75, 0x3C, 0xF6, 0x80, 0xB4, 0x00, 0x00, 0x00, 0x20, 0x75, 0x33, 0x84, 0xDB, 0x74,
            0x0D, 0x48,
        ],
        patch: &[0x90, 0x90],
    },
    PatchSpec {
        name: "reader_210a9c0_b2",
        rva: 0x0210A9FF,
        sig: &[
            0x75, 0x33, 0x84, 0xDB, 0x74, 0x0D, 0x48, 0x89, 0xF1, 0xB2, 0x01, 0x45, 0x31, 0xC0,
            0xE8, 0x4E,
        ],
        patch: &[0x90, 0x90],
    },
    PatchSpec {
        name: "reader_2838000_b1",
        rva: 0x02838032,
        sig: &[
            0x75, 0x0D, 0xF6, 0x80, 0xB4, 0x00, 0x00, 0x00, 0x20, 0x75, 0x04, 0xB0, 0x01, 0xEB,
            0x02, 0x31,
        ],
        patch: &[0x90, 0x90],
    },
    PatchSpec {
        name: "reader_2838000_b2",
        rva: 0x0283803B,
        sig: &[
            0x75, 0x04, 0xB0, 0x01, 0xEB, 0x02, 0x31, 0xC0, 0x48, 0x83, 0xC4, 0x20, 0x5E, 0xC3,
            0xCC, 0xCC,
        ],
        patch: &[0x90, 0x90],
    },
    // Club/interior restriction scripts pair _HIDE_PED_WEAPONS with
    // SET_CURRENT_PED_WEAPON(local player, 0x5595784F = unarmed spec) in the
    // same block (e.g. 71fb4cd86ca79011 @0x37E56/0x37EAF, 749b10952e8dfb45
    // @0x2B752/0x408A0, 960587c486ad4437 @0x732DD/0x73308, d2601e252151e04b
    // @0xCF014/0xCF036). v7 patched HIDE/CONCEAL/DISABLE but not this force-
    // unarmed select, so scripts can keep the player unarmed and revert manual
    // draw. Guard lives in 52 bytes of verified 0xCC padding at 0x55E824C:
    //   cmp edx, 0x5595784F
    //   jne normal
    //   mov rax, [local player ped ptr] ; cmp rax, rdi ; je 0x4AA2EFE (ret path)
    //   normal: mov ecx, [rcx+0x9c] ; jmp 0x4AA2E6E
    // and is entered from 0x4AA2E68 (inside 0x4AA2E50 equip impl) with a 6-byte
    // jmp E9 DF 53 B4 00 (next RIP 0x4AA2E6D + rel32 0x00B453DF = 0x55E824C).
    // v8 wrote E9 DE 53 B4 00 here, whose target was 0x55E824B (the untouched
    // 0xCC/INT3 byte before the cave); v9 fixes the off-by-one rel32.
    // Cave chunks are applied first and restored last (sync_patches), so
    // the guard entry never points at uncleared padding.
    PatchSpec {
        name: "unarmed_guard_cave_1",
        rva: 0x055E_824C,
        sig: &[0xCC; 16],
        patch: &[
            0x81, 0xFA, 0x4F, 0x78, 0x95, 0x55, 0x75, 0x10, 0x48, 0x8B, 0x05, 0xDD, 0xEB, 0x56,
            0x05, 0x48,
        ],
    },
    PatchSpec {
        name: "unarmed_guard_cave_2",
        rva: 0x055E_825C,
        sig: &[0xCC; 16],
        patch: &[
            0x39, 0xF8, 0x0F, 0x84, 0x9A, 0xAC, 0x4B, 0xFF, 0x8B, 0x89, 0x9C, 0x00, 0x00, 0x00,
            0xE9, 0xFF,
        ],
    },
    PatchSpec {
        name: "unarmed_guard_cave_3",
        rva: 0x055E_826C,
        sig: &[0xCC; 16],
        patch: &[0xAB, 0x4B, 0xFF],
    },
    PatchSpec {
        name: "unarmed_guard_entry",
        rva: 0x04AA_2E68,
        sig: &[
            0x8B, 0x89, 0x9C, 0x00, 0x00, 0x00, 0x44, 0x89, 0xCE, 0x44, 0x89, 0xC3, 0x89, 0xD5,
            0xE8, 0x55,
        ],
        patch: &[0xE9, 0xDF, 0x53, 0xB4, 0x00, 0x90],
    },
    // Fresh v9.1 live failure inside interior 0x0006EC01: SET_CURRENT_PED_WEAPON
    // request route silently rejects both carried armed candidates even with
    // cell6=1 (skip 0x1F89460) and validated item lookup. Two verified gates
    // on the request path can reject based on interior/ped state:
    //   0x1138F10: test byte [CPedECS_C12+0x10], 2 ; jne fail (0x1139087)
    //     -> NOP the 6-byte jne at 0x1138F50.
    //   0x1138760: multi-gate request validator called by 0x1A84C40; force
    //     return true (mov al,1; ret) at its entry. Signature verified against
    //     the game file image; restored byte-for-byte on Off/cutscene/unload.
    // These are validation-only gates on the equip request path; no weapon
    // removal/BY_GUID implementation is blanket-disabled.
    PatchSpec {
        name: "equip_gate_c12_bit",
        rva: 0x0113_8F50,
        sig: &[
            0x0F, 0x85, 0x31, 0x01, 0x00, 0x00, 0x89, 0xE9, 0xE8, 0x73, 0x21, 0xF7, 0x03, 0x31,
            0xED, 0x83,
        ],
        patch: &[0x90, 0x90, 0x90, 0x90, 0x90, 0x90],
    },
    PatchSpec {
        name: "equip_gate_request_validator",
        rva: 0x0113_8760,
        sig: &[
            0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81,
            0xEC, 0xB8,
        ],
        patch: &[0xB0, 0x01, 0xC3],
    },
    // v9.3 live failure follow-up inside 0x0006EC01: even with the request
    // gates patched, the interior script still clears the local player's
    // selected weapon (C19+0x88 -> null -> GET_CURRENT returns 0x5595784F)
    // and the subsequent redraw request is rejected. The script stow must
    // therefore be stopped before the request route is needed. Existing v8
    // guard covers standard SET_CURRENT_PED_WEAPON(0x5595784F) only; the
    // remaining unguarded ways to clear the selected slot while keeping the
    // inventory items are:
    //   * common equip impl 0x4AA2F10 reached by SET_CURRENT_PED_WEAPON_BY_GUID
    //     (0x4AA3160) and internal callback 0x255CB00 with an unarmed/default
    //     item (item hash at [item+0x78]+0x20, fallback [item+0x38]+0x08);
    //   * _TOGGLE_PED_WEAPON_BY_GUID impl 0x4A998D0 (clears item+0x60 bit0 and
    //     calls 0x2EE5830, bypasses the standard hash guard).
    // Both guards are local-player-only (compare ped pointer with global
    // [0xAB56E38]) and only while Weapons Anywhere is On:
    //   A) entry 0x4AA2F10 -> cave 0x5F40966; block local player when target
    //      item hash is 0, 0x5595784F or 0xA2719263; otherwise replay the
    //      original push r15/r14/r13 and jump to 0x4AA2F16.
    //   B) 0x4A99907 (mov ecx,[rax+0x9c]) -> cave 0x5F409C0; skip local player
    //      toggle-by-GUID by jumping to the balanced epilogue 0x4A99A8E;
    //      otherwise replay mov ecx,[rax+0x9c] and jump to 0x4A9990D.
    // All cave bytes live in 154 bytes of verified 0xCC padding at 0x5F40966
    // (0x5F40966..0x5F409FF) and are restored byte-for-byte on Off/cutscene/
    // unload (caves applied first, restored last).
    PatchSpec {
        name: "unarmed_route_cave_a1",
        rva: 0x05F4_0966,
        sig: &[0xCC; 16],
        patch: &[
            0x4C, 0x8B, 0x15, 0xCB, 0x64, 0xC1, 0x04, 0x4C, 0x39, 0xD1, 0x75, 0x31, 0x48, 0x85,
            0xD2, 0x74,
        ],
    },
    PatchSpec {
        name: "unarmed_route_cave_a2",
        rva: 0x05F4_0976,
        sig: &[0xCC; 16],
        patch: &[
            0x2C, 0x48, 0x8B, 0x42, 0x78, 0x48, 0x85, 0xC0, 0x74, 0x05, 0x8B, 0x40, 0x20, 0xEB,
            0x0C, 0x48,
        ],
    },
    PatchSpec {
        name: "unarmed_route_cave_a3",
        rva: 0x05F4_0986,
        sig: &[0xCC; 16],
        patch: &[
            0x8B, 0x42, 0x38, 0x48, 0x85, 0xC0, 0x74, 0x15, 0x8B, 0x40, 0x08, 0x85, 0xC0, 0x74,
            0x19, 0x3D,
        ],
    },
    PatchSpec {
        name: "unarmed_route_cave_a4",
        rva: 0x05F4_0996,
        sig: &[0xCC; 16],
        patch: &[
            0x4F, 0x78, 0x95, 0x55, 0x74, 0x12, 0x3D, 0x63, 0x92, 0x71, 0xA2, 0x74, 0x0B, 0x41,
            0x57, 0x41,
        ],
    },
    PatchSpec {
        name: "unarmed_route_cave_a5",
        rva: 0x05F4_09A6,
        sig: &[0xCC; 16],
        patch: &[0x56, 0x41, 0x55, 0xE9, 0x68, 0x25, 0xB6, 0xFE, 0xC3],
    },
    PatchSpec {
        name: "toggle_guid_guard_cave_b1",
        rva: 0x05F4_09C0,
        sig: &[0xCC; 16],
        patch: &[
            0x4C, 0x8B, 0x15, 0x71, 0x64, 0xC1, 0x04, 0x4C, 0x39, 0xD0, 0x74, 0x0B, 0x8B, 0x88,
            0x9C, 0x00,
        ],
    },
    PatchSpec {
        name: "toggle_guid_guard_cave_b2",
        rva: 0x05F4_09D0,
        sig: &[0xCC; 16],
        patch: &[
            0x00, 0x00, 0xE9, 0x36, 0x8F, 0xB5, 0xFE, 0xE9, 0xB2, 0x90, 0xB5, 0xFE,
        ],
    },
    PatchSpec {
        name: "local_equip_unarmed_guard_entry",
        rva: 0x04AA_2F10,
        sig: &[
            0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81,
            0xEC, 0x98,
        ],
        patch: &[0xE9, 0x51, 0xDA, 0x49, 0x01, 0x90],
    },
    PatchSpec {
        name: "local_toggle_by_guid_guard_entry",
        rva: 0x04A9_9907,
        sig: &[
            0x8B, 0x88, 0x9C, 0x00, 0x00, 0x00, 0xE8, 0x5E, 0x3B, 0xA4, 0xFB, 0x48, 0x85, 0xC0,
            0x0F, 0x84,
        ],
        patch: &[0xE9, 0xB4, 0x70, 0x4A, 0x01, 0x90],
    },
    // v9.4 review of research/WEAPONS_ANYWHERE_V92_STORE_RE.md:
    //   1) The remaining redraw rejection after the v9.2 request gates is the
    //      second weapon-action condition evaluation in 0x11396E0 mode-0
    //      fallback: 0x1D86450 -> 0x544050, whose per-entry filter 0x544730
    //      is called at 0x544146. Force its false result to true only for the
    //      local player while Weapons Anywhere is On, so 0x1D86450 produces a
    //      real condition entry and 0x11396E0/0x534A00/0x11390A0 can complete
    //      the normal engine slot write. Non-local peds keep the original
    //      filter result.
    //   2) v9.3 guards 0x4AA2F10 and 0x4A998D0 do not cover the direct engine
    //      hide/submit request at 0x36C1FA4 inside 0x36C1AE0 -> 0x1A899A0
    //      (the only unpatched hide-shaped direct caller). Skip that call for
    //      the local player only; non-local hide requests continue unchanged.
    // Cave sites must not overlap the v9.3 cave at 0x5F40966..0x5F409FF, so
    // these use other verified free 0xCC padding runs:
    //   0x55FF284..0x55FF2BF (60 CC bytes): 25-byte condition-filter stub;
    //   0x55FFD07..0x55FFD3F (57 CC bytes): 19-byte hide-guard stub.
    // Cave chunks are applied first and restored last (reverse order).
    PatchSpec {
        name: "cond_filter_cave_1",
        rva: 0x055F_F284,
        sig: &[0xCC; 16],
        patch: &[
            0xE8, 0xA7, 0x54, 0xF4, 0xFA, 0x84, 0xC0, 0x75, 0x0B, 0x48, 0x3B, 0x3D, 0xA4, 0x7B,
            0x55, 0x05,
        ],
    },
    PatchSpec {
        name: "cond_filter_cave_2",
        rva: 0x055F_F294,
        sig: &[0xCC; 16],
        patch: &[0x75, 0x02, 0xB0, 0x01, 0xE9, 0xAE, 0x4E, 0xF4, 0xFA],
    },
    PatchSpec {
        name: "hide_guard_cave_1",
        rva: 0x055F_FD07,
        sig: &[0xCC; 16],
        patch: &[
            0x4C, 0x3B, 0x35, 0x2A, 0x71, 0x55, 0x05, 0x74, 0x05, 0xE8, 0x8B, 0x9C, 0x48, 0xFC,
            0xE9, 0x8F,
        ],
    },
    PatchSpec {
        name: "hide_guard_cave_2",
        rva: 0x055F_FD17,
        sig: &[0xCC; 16],
        patch: &[0x22, 0x0C, 0xFE],
    },
    PatchSpec {
        name: "local_condition_filter_entry",
        rva: 0x0054_4146,
        sig: &[
            0xE8, 0xE5, 0x05, 0x00, 0x00, 0x84, 0xC0, 0x75, 0x12, 0x44, 0x89, 0xFD, 0x4C, 0x89,
            0xF6, 0x49,
        ],
        patch: &[0xE9, 0x39, 0xB1, 0x0B, 0x05],
    },
    PatchSpec {
        name: "local_hide_request_guard_entry",
        rva: 0x036C_1FA4,
        sig: &[
            0xE8, 0xF7, 0x79, 0x3C, 0xFE, 0x8B, 0x56, 0x24, 0x48, 0x89, 0xF9, 0xE8, 0xDC, 0x0A,
            0x00, 0x00,
        ],
        patch: &[0xE9, 0x5E, 0xDD, 0xF3, 0x01],
    },
];

// ~3 seconds at the 60 Hz script fiber: window after entering a new interior
// in which a game-forced holster is redrawn once. Shortcut: a manual holster
// inside that window can also trigger the one-shot redraw.
const ENTER_WINDOW_TICKS: u16 = 180;
// Re-enable the weapon control actions on activation/episode changes and at
// most once every 2 seconds afterwards instead of 42 native calls every tick.
const CONTROL_REFRESH_TICKS: u32 = 120;
// A succeeded SET_CURRENT_PED_WEAPON request can take a few frames to become
// ready; after this many ticks without confirmation it counts as unconfirmed.
const PENDING_CONFIRM_TICKS: u16 = 24;
// After a failed or unconfirmed attempt, wait this long before retrying so a
// broken request cannot spam SET_CURRENT_PED_WEAPON every tick.
const RETRY_COOLDOWN_TICKS: u16 = 30;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn VirtualProtect(
        addr: *mut c_void,
        len: usize,
        new_protect: u32,
        old_protect: *mut u32,
    ) -> i32;
    fn FlushInstructionCache(process: *mut c_void, addr: *const c_void, len: usize) -> i32;
}

pub(super) unsafe fn supported() -> bool {
    [
        INTERIOR,
        CURRENT,
        SELECTION_DISABLED,
        ENABLE_SELECTION,
        DISABLE_SELECTION,
        GET_CONFIG,
        SET_CONFIG,
        DRAW,
        HIDE_WEAPONS,
        ENABLE_CONTROL_ACTION,
        CUTSCENE_PLAYING,
        IS_PED_IN_ANY_VEHICLE,
        IS_READY_TO_SHOOT,
        NAT_IS_WEAPON_VALID,
    ]
    .into_iter()
    .all(|hash| native_exists(hash))
}

type Ped = [u64; 2];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Sample {
    selection_disabled: bool,
    config_flag: bool,
    config_switch: bool,
    current: u32,
    current_valid: bool,
    // First real owned armed weapon hash from the carried inventory when the
    // current weapon is unarmed/default; 0 if none is readable or current is
    // already a real armed hash.
    owned_armed: u32,
    // Second distinct real owned armed hash from the same carried scan, used
    // as the next fallback candidate when the first/last-drawn target is
    // rejected by the engine inside a restricted interior.
    owned_alt: u32,
    // True when the last real armed weapon the player had selected/drawn is
    // still present in the carried inventory as a valid armed hash.
    last_drawn_owned: bool,
    // IS_PED_WEAPON_READY_TO_SHOOT: true while the selected weapon is out and
    // ready; false when holstered/hidden. Note: the engine can report ready=1
    // even while GET_CURRENT_PED_WEAPON still returns the unarmed spec, so
    // ready alone must never count as a drawn armed weapon.
    ready: bool,
    interior: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Gate {
    interior: u32,
    selection_disabled: bool,
    config542: bool,
    config197: bool,
    in_vehicle: bool,
    cutscene: bool,
}

/// Weapons Anywhere is active everywhere except cutscenes: keeping the
/// selection block disabled and flags clear in every area means no restricted
/// interior/zone (apartment/safehouse, shops, mission zones, vehicles) is left
/// out. Cutscenes pause all writes and restore the game's blocking handlers.
fn should_counter(gate: Gate) -> bool {
    !gate.cutscene
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Plan {
    enable_selection: bool,
    clear_config: bool,
    enable_controls: bool,
    // Non-zero only when a one-shot redraw of a real armed weapon is due.
    redraw: u32,
    // True when the redraw request for `redraw` should skip the engine
    // ownership/availability check (SET_CURRENT_PED_WEAPON cell6=1); used only
    // after the standard request for the same episode failed.
    redraw_skip_check: bool,
    // Non-zero when a pending redraw is now confirmed ready by the engine.
    confirmed: u32,
}

impl Default for Plan {
    fn default() -> Self {
        Self {
            enable_selection: false,
            clear_config: false,
            enable_controls: false,
            redraw: 0,
            redraw_skip_check: false,
            confirmed: 0,
        }
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
struct Cleared {
    selection: bool,
    config: bool,
    drew: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Outcome {
    Drawn,
    Pending,
    CallFailed,
    ReadbackFailed,
    Ready,
    Held,
    Unarmed,
    Cleared,
}

impl Outcome {
    fn name(self) -> &'static str {
        match self {
            Outcome::Drawn => "drawn",
            Outcome::Pending => "pending",
            Outcome::CallFailed => "call_failed",
            Outcome::ReadbackFailed => "readback_failed",
            Outcome::Ready => "ready",
            Outcome::Held => "held",
            Outcome::Unarmed => "unarmed",
            Outcome::Cleared => "cleared",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct LogKey {
    interior: u32,
    redraw: bool,
}

#[derive(Default)]
struct Entry {
    ped: Ped,
    prev_drawn: u32,
    // Last real armed valid hash observed as the current weapon (prefers the
    // weapon the player actually had drawn/selected across interior
    // transitions and pauses). Never an unarmed/default hash.
    last_drawn: u32,
    interior: u32,
    blocked: bool,
    started: bool,
    redraw_used: bool,
    enter_window: u16,
    pending_redraw: u32,
    pending_owned: bool,
    pending_ticks: u16,
    retry_cooldown: u16,
    // Set when the last attempt failed/timed out so the planner retries once
    // after RETRY_COOLDOWN_TICKS even for non-owned/classic targets. Cleared
    // when the retry fires or any real draw is confirmed.
    retry_pending: bool,
    // Rotates through the real candidate weapons first (standard request) and
    // then the same candidates with skip_check=1. Advances on failure/timeout
    // so a target rejected inside an interior falls through to the next real
    // carried weapon instead of retrying only the rejected hash forever.
    attempt_step: u32,
    candidate_count: u8,
    // Owned/last-drawn target hash whose redraw was actually confirmed by the
    // engine readback in this episode; stays set so a later manual holster is
    // left alone. Never set just because a request was issued; reset on
    // failure/unconfirmed timeout/interior change or owned/ped change.
    owned_used: u32,
    control_tick: u32,
    cleared: Cleared,
    logged: Option<LogKey>,
    diag_interior: Option<u32>,
}

impl Entry {
    fn plan(&mut self, ped: Ped, sample: Sample) -> Plan {
        if self.ped != ped {
            *self = Self::default();
            self.ped = ped;
        }
        let fresh = !self.started;
        self.started = true;
        let interior_changed = self.interior != sample.interior;
        self.interior = sample.interior;
        let current_weapon = !is_unarmed_hash(sample.current) && sample.current_valid;
        let last_drawn = if self.last_drawn != 0 && !is_unarmed_hash(self.last_drawn) {
            self.last_drawn
        } else {
            0
        };
        // Never keep an unarmed/default hash in the last-drawn preference.
        self.last_drawn = last_drawn;
        // Build the ordered real-armed candidate list: last drawn/selected gun
        // when still carried, then the owned inventory scan fallbacks. Each
        // candidate gets a standard attempt and a skip-ownership-check retry.
        let (candidates, candidate_count) =
            Self::redraw_candidates(current_weapon, sample, last_drawn);
        self.candidate_count = candidate_count as u8;
        let period = candidate_count.max(1) * 2;
        self.attempt_step %= period as u32;
        let step = self.attempt_step as usize;
        let (redraw_target, redraw_skip_check) = if candidate_count == 0 {
            (0, false)
        } else if step < candidate_count {
            (candidates[step], false)
        } else {
            (candidates[step - candidate_count], true)
        };
        let using_owned = !current_weapon && redraw_target != 0;
        let drawn = current_weapon && sample.ready;
        let blocked =
            sample.selection_disabled || sample.config_flag || sample.config_switch;
        let restricted = blocked || sample.interior != 0;
        let episode_start = restricted && !self.blocked;

        if interior_changed {
            self.enter_window = 0;
            self.owned_used = 0;
            // A pending request from the previous interior/ped state is stale;
            // drop it so the new interior can issue its own bounded attempt
            // starting again from the preferred candidate.
            self.pending_redraw = 0;
            self.pending_owned = false;
            self.pending_ticks = 0;
            self.retry_cooldown = 0;
            self.retry_pending = false;
            self.attempt_step = 0;
            if sample.interior != 0 {
                if self.prev_drawn != 0 {
                    self.enter_window = ENTER_WINDOW_TICKS;
                    self.redraw_used = false;
                }
            } else {
                self.redraw_used = false;
            }
        }
        if !restricted {
            self.enter_window = 0;
            self.redraw_used = false;
            self.logged = None;
            if self.owned_used == 0 && self.pending_redraw == 0 {
                self.cleared = Cleared::default();
            }
        }
        if self.enter_window > 0 {
            self.enter_window -= 1;
        }
        if self.retry_cooldown > 0 {
            self.retry_cooldown -= 1;
        }

        let mut confirmed = 0;
        if drawn {
            if self.pending_redraw != 0 && self.pending_redraw == sample.current {
                confirmed = self.pending_redraw;
                if self.pending_owned {
                    self.owned_used = self.pending_redraw;
                }
                self.last_drawn = self.pending_redraw;
            }
            self.pending_redraw = 0;
            self.pending_owned = false;
            self.pending_ticks = 0;
            self.retry_pending = false;
            self.attempt_step = 0;
        } else if self.pending_redraw != 0 {
            if current_weapon && !sample.ready && self.pending_redraw == sample.current {
                // Engine already selected the requested armed hash but it is
                // holstered (ready=0). Retrying SET_CURRENT_PED_WEAPON cannot
                // make it ready; treat as held/manual holster and clear the
                // pending/retry state instead of looping.
                self.mark_same_target_holstered(sample.current);
            } else if self.pending_owned && redraw_target != 0 && redraw_target != self.pending_redraw {
                // Owned/last-drawn candidate list changed while the old
                // attempt was unconfirmed: drop it and start from the new
                // preferred candidate.
                self.pending_redraw = 0;
                self.pending_owned = false;
                self.pending_ticks = 0;
                self.owned_used = 0;
                self.attempt_step = 0;
            } else {
                self.pending_ticks = self.pending_ticks.saturating_add(1);
                if self.pending_ticks >= PENDING_CONFIRM_TICKS {
                    self.pending_redraw = 0;
                    self.pending_owned = false;
                    self.pending_ticks = 0;
                    self.owned_used = 0;
                    self.redraw_used = false;
                    self.retry_cooldown = RETRY_COOLDOWN_TICKS;
                    self.retry_pending = true;
                    self.advance_attempt();
                }
            }
        }

        // If the current weapon already equals the redraw target but is
        // holstered, never keep retrying the same target (e.g. after a failed
        // call or previous timeout). An intentional first enter/episode
        // classic_due attempt remains allowed once; retries are suppressed.
        let same_target_holstered =
            current_weapon && !sample.ready && redraw_target == sample.current;
        if same_target_holstered && self.retry_pending {
            self.mark_same_target_holstered(sample.current);
        }

        // One-shot redraw only:
        //  * first tick after toggling On / ped change while in a restricted
        //    place or under a block flag (bring the selected gun back out),
        //  * entering a new interior shortly after having had the gun drawn
        //    (game force-holstered it at the door),
        //  * a new block-flag episode where the previously drawn gun is now
        //    holstered,
        //  * current weapon is the unarmed spec while a real owned/last-drawn
        //    armed hash is readable (fresh, after entering an interior, or when
        //    the inventory first becomes readable) - once per episode/target.
        // owned_used is only set once the engine readback confirms the real
        // target hash; a mere issued request never burns the one-shot. A
        // manual holster later in the same episode is left alone; failed or
        // unconfirmed attempts retry after RETRY_COOLDOWN_TICKS.
        let can_redraw = !drawn
            && redraw_target != 0
            && !is_unarmed_hash(redraw_target)
            && self.pending_redraw == 0
            && self.retry_cooldown == 0;
        let classic_due = !self.redraw_used
            && ((fresh && restricted)
                || (self.enter_window > 0 && sample.interior != 0)
                || (episode_start && blocked && self.prev_drawn != 0));
        let owned_due = using_owned && self.owned_used != redraw_target;
        let retry_due = self.retry_pending;
        let redraw = if can_redraw && (classic_due || owned_due || retry_due) {
            if classic_due {
                self.redraw_used = true;
            }
            self.pending_redraw = redraw_target;
            self.pending_owned = using_owned;
            self.pending_ticks = 0;
            self.retry_pending = false;
            redraw_target
        } else {
            0
        };

        if current_weapon {
            self.last_drawn = sample.current;
        }
        if restricted {
            self.cleared.selection |= sample.selection_disabled;
            self.cleared.config |= sample.config_flag;
        }
        self.prev_drawn = if drawn { sample.current } else { 0 };
        self.blocked = restricted;

        // With the restriction impls and flag-197 reader branches patched,
        // avoid blind per-tick writes: clear selection/542 only when sampled
        // set, never clear config197 (its readers are patched and leaving the
        // game's value alone avoids script re-application churn), and refresh
        // weapon controls on activation/episode changes and at most once every
        // 2 seconds afterwards.
        let enable_selection =
            sample.selection_disabled || fresh || episode_start || interior_changed;
        let flags_set = sample.selection_disabled || sample.config_flag;
        let mut enable_controls =
            fresh || episode_start || interior_changed || flags_set;
        if enable_controls {
            self.control_tick = 0;
        } else {
            self.control_tick = self.control_tick.saturating_add(1);
            if self.control_tick >= CONTROL_REFRESH_TICKS {
                self.control_tick = 0;
                enable_controls = true;
            }
        }

        Plan {
            enable_selection,
            clear_config: sample.config_flag,
            enable_controls,
            redraw,
            redraw_skip_check: redraw != 0 && redraw_skip_check,
            confirmed,
        }
    }

    fn redraw_candidates(
        current_weapon: bool,
        sample: Sample,
        last_drawn: u32,
    ) -> ([u32; 3], usize) {
        let mut out = [0u32; 3];
        let mut n = 0usize;
        let mut push = |hash: u32| {
            if n >= out.len()
                || hash == 0
                || is_unarmed_hash(hash)
                || out[..n].contains(&hash)
            {
                return;
            }
            out[n] = hash;
            n += 1;
        };
        if current_weapon {
            push(sample.current);
        } else {
            if last_drawn != 0 && sample.last_drawn_owned {
                push(last_drawn);
            }
            push(sample.owned_armed);
            push(sample.owned_alt);
        }
        (out, n)
    }

    fn advance_attempt(&mut self) {
        let n = usize::from(self.candidate_count).max(1);
        let period = (n * 2) as u32;
        self.attempt_step = (self.attempt_step + 1) % period;
    }

    /// Current armed hash already equals the requested target but is
    /// holstered: stop pending/retry loops, mark the one-shot used so classic
    /// enter/episode redraws do not re-trigger, and leave manual holster alone.
    fn mark_same_target_holstered(&mut self, current: u32) {
        if self.pending_redraw == current {
            if self.pending_owned {
                self.owned_used = current;
            }
            self.pending_redraw = 0;
            self.pending_owned = false;
            self.pending_ticks = 0;
        }
        self.retry_cooldown = 0;
        self.retry_pending = false;
        self.attempt_step = 0;
        self.redraw_used = true;
    }

    fn note_draw(&mut self, called: bool) {
        if called {
            self.cleared.drew = true;
        } else {
            if self.pending_owned {
                self.owned_used = 0;
            }
            self.pending_redraw = 0;
            self.pending_owned = false;
            self.pending_ticks = 0;
            self.redraw_used = false;
            self.retry_cooldown = RETRY_COOLDOWN_TICKS;
            self.retry_pending = true;
            self.advance_attempt();
        }
    }

    fn note_redraw_outcome(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::Drawn => {
                let target = self.pending_redraw;
                if target != 0 && !is_unarmed_hash(target) {
                    if self.pending_owned {
                        self.owned_used = target;
                    }
                    self.last_drawn = target;
                }
                self.pending_redraw = 0;
                self.pending_owned = false;
                self.pending_ticks = 0;
                self.retry_pending = false;
                self.attempt_step = 0;
            }
            Outcome::Pending => {}
            Outcome::Held => {
                // Requested armed hash is already selected but holstered
                // (ready=0): stop retrying and respect the manual holster.
                let target = self.pending_redraw;
                if target != 0 && !is_unarmed_hash(target) {
                    self.mark_same_target_holstered(target);
                } else {
                    self.pending_redraw = 0;
                    self.pending_owned = false;
                    self.pending_ticks = 0;
                    self.retry_cooldown = 0;
                    self.retry_pending = false;
                    self.attempt_step = 0;
                }
            }
            Outcome::CallFailed | Outcome::ReadbackFailed => {
                if self.pending_owned {
                    self.owned_used = 0;
                }
                self.pending_redraw = 0;
                self.pending_owned = false;
                self.pending_ticks = 0;
                self.redraw_used = false;
                self.retry_cooldown = RETRY_COOLDOWN_TICKS;
                self.retry_pending = true;
                self.advance_attempt();
            }
            _ => {}
        }
    }

    fn needs_log(&self, key: LogKey) -> bool {
        self.logged != Some(key)
    }

    fn mark_logged(&mut self, key: LogKey) {
        self.logged = Some(key);
    }

    fn pause(&mut self, ped: Ped, sample: Sample) {
        if self.ped != ped {
            *self = Self::default();
            self.ped = ped;
        }
        self.started = true;
        self.interior = sample.interior;
        self.blocked = false;
        self.redraw_used = false;
        self.enter_window = 0;
        self.pending_redraw = 0;
        self.pending_owned = false;
        self.pending_ticks = 0;
        self.retry_cooldown = 0;
        self.retry_pending = false;
        self.attempt_step = 0;
        self.candidate_count = 0;
        self.owned_used = 0;
        self.control_tick = 0;
        let current_weapon = sample.current_valid && !is_unarmed_hash(sample.current);
        if current_weapon {
            self.last_drawn = sample.current;
        }
        self.prev_drawn = if current_weapon && sample.ready {
            sample.current
        } else {
            0
        };
        self.logged = None;
    }

    fn needs_diag(&self, interior: u32) -> bool {
        self.diag_interior != Some(interior)
    }

    fn mark_diag(&mut self, interior: u32) {
        self.diag_interior = Some(interior);
    }
}

#[derive(Clone, Copy)]
struct Restore {
    ped: Ped,
    interior: u32,
    cleared: Cleared,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PatchAction {
    Apply,
    Restore,
    None,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
struct PatchSlot {
    verified: bool,
    applied: bool,
    failed: bool,
}

fn patch_action(desired: bool, slot: PatchSlot) -> PatchAction {
    if desired && !slot.applied && slot.verified && !slot.failed {
        PatchAction::Apply
    } else if !desired && slot.applied && !slot.failed {
        PatchAction::Restore
    } else {
        PatchAction::None
    }
}

fn hex_bytes(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join("")
}

fn patch_status_name(slot: PatchSlot) -> &'static str {
    if slot.applied {
        "applied"
    } else if slot.failed {
        "failed"
    } else if slot.verified {
        "verified"
    } else {
        "unverified"
    }
}

fn patch_status_list(patches: &[PatchSlot; PATCH_COUNT]) -> String {
    PATCHES
        .iter()
        .enumerate()
        .map(|(i, spec)| {
            format!(
                "{}:0x{:X}:{}",
                spec.name,
                spec.rva,
                patch_status_name(patches[i])
            )
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn verify_file_sig(base: usize, image_size: usize, rva: usize, expected: &[u8; 16]) -> bool {
    const TEXT_RVA_START: usize = 4096;
    const TEXT_FILE_DELTA: usize = 0xC00;
    if base == 0
        || rva < TEXT_RVA_START
        || rva.checked_add(expected.len()).is_none_or(|end| end > image_size)
    {
        return false;
    }
    let file_off = (rva - TEXT_FILE_DELTA) as u64;
    let mut path = [0u16; 4096];
    let len = unsafe { GetModuleFileNameW(Some(HMODULE(base as _)), &mut path) } as usize;
    if len == 0 || len >= path.len() {
        return false;
    }
    let Ok(file) = File::open(std::ffi::OsString::from_wide(&path[..len])) else {
        return false;
    };
    let mut bytes = vec![0u8; expected.len()];
    file.seek_read(&mut bytes, file_off).ok() == Some(expected.len())
        && bytes.as_slice() == expected
}

unsafe fn write_bytes(addr: usize, bytes: &[u8]) -> bool {
    if addr < 0x10000 || bytes.is_empty() || addr.checked_add(bytes.len()).is_none() {
        return false;
    }
    let mut old = 0u32;
    if VirtualProtect(addr as *mut c_void, bytes.len(), 0x40, &mut old) == 0 {
        return false;
    }
    core::ptr::copy_nonoverlapping(bytes.as_ptr(), addr as *mut u8, bytes.len());
    let mut ignored = 0u32;
    let _ = VirtualProtect(addr as *mut c_void, bytes.len(), old, &mut ignored);
    let _ = FlushInstructionCache(
        GetCurrentProcess().0 as *mut c_void,
        addr as *const c_void,
        bytes.len(),
    );
    true
}

unsafe fn apply_patch(
    patches: &mut [PatchSlot; PATCH_COUNT],
    idx: usize,
    reason: &str,
) -> bool {
    let spec = &PATCHES[idx];
    if patches[idx].applied {
        return true;
    }
    if !patches[idx].verified || patches[idx].failed {
        return false;
    }
    let base = IMAGE_BASE.load(Ordering::Acquire);
    let image_size = IMAGE_SIZE.load(Ordering::Acquire);
    let rva = spec.rva;
    if base == 0 || rva.checked_add(16).is_none_or(|end| end > image_size) {
        patches[idx].failed = true;
        log(format!(
            "weapons anywhere patch name={} rva=0x{rva:X} result=skipped reason=image_unavailable",
            spec.name
        ));
        return false;
    }
    let addr = base.wrapping_add(rva);
    let mut live = [0u8; 16];
    if !safe_read_bytes(addr, &mut live) {
        patches[idx].failed = true;
        log(format!(
            "weapons anywhere patch name={} rva=0x{rva:X} result=skipped reason=runtime_unreadable",
            spec.name
        ));
        return false;
    }
    if &live != spec.sig {
        patches[idx].failed = true;
        log(format!(
            "weapons anywhere patch name={} rva=0x{rva:X} result=skipped reason=runtime_mismatch got=0x{:02X}{:02X}{:02X}{:02X}",
            spec.name,
            live[0],
            live[1],
            live[2],
            live[3]
        ));
        return false;
    }
    if spec.patch.is_empty() || spec.patch.len() > 16 {
        patches[idx].failed = true;
        return false;
    }
    if !write_bytes(addr, spec.patch) {
        patches[idx].failed = true;
        log(format!(
            "weapons anywhere patch name={} rva=0x{rva:X} result=skipped reason=write_failed",
            spec.name
        ));
        return false;
    }
    patches[idx].applied = true;
    let orig = &spec.sig[..spec.patch.len()];
    log(format!(
        "weapons anywhere patch name={} rva=0x{rva:X} result=applied reason={reason} bytes=0x{}->0x{}",
        spec.name,
        hex_bytes(orig),
        hex_bytes(spec.patch)
    ));
    true
}

unsafe fn restore_patch(
    patches: &mut [PatchSlot; PATCH_COUNT],
    idx: usize,
    reason: &str,
) -> bool {
    let spec = &PATCHES[idx];
    if !patches[idx].applied {
        return true;
    }
    let base = IMAGE_BASE.load(Ordering::Acquire);
    let image_size = IMAGE_SIZE.load(Ordering::Acquire);
    let rva = spec.rva;
    if base == 0 || rva.checked_add(16).is_none_or(|end| end > image_size) {
        patches[idx].failed = true;
        log(format!(
            "weapons anywhere patch name={} rva=0x{rva:X} result=skipped reason=restore_image_unavailable",
            spec.name
        ));
        return false;
    }
    let addr = base.wrapping_add(rva);
    let len = spec.patch.len();
    let orig = &spec.sig[..len];
    if !write_bytes(addr, orig) {
        patches[idx].failed = true;
        log(format!(
            "weapons anywhere patch name={} rva=0x{rva:X} result=skipped reason=restore_failed",
            spec.name
        ));
        return false;
    }
    let mut live = [0u8; 16];
    if !safe_read_bytes(addr, &mut live) || &live[..len] != orig {
        patches[idx].failed = true;
        log(format!(
            "weapons anywhere patch name={} rva=0x{rva:X} result=skipped reason=restore_unverified",
            spec.name
        ));
        return false;
    }
    patches[idx].applied = false;
    log(format!(
        "weapons anywhere patch name={} rva=0x{rva:X} result=restored reason={reason} bytes=0x{}",
        spec.name,
        hex_bytes(orig)
    ));
    true
}

unsafe fn sync_patches(
    patches: &mut [PatchSlot; PATCH_COUNT],
    desired: bool,
    reason: &str,
) {
    // Apply in table order (guard cave bytes before the entry redirect) and
    // restore in reverse so the redirect disappears before its code cave.
    if desired {
        for idx in 0..PATCH_COUNT {
            if patch_action(true, patches[idx]) == PatchAction::Apply {
                apply_patch(patches, idx, reason);
            }
        }
    } else {
        for idx in (0..PATCH_COUNT).rev() {
            if patch_action(false, patches[idx]) == PatchAction::Restore {
                restore_patch(patches, idx, reason);
            }
        }
    }
}

pub(super) unsafe fn init(base: usize, image_size: usize) {
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    for (idx, spec) in PATCHES.iter().enumerate() {
        let verified = verify_file_sig(base, image_size, spec.rva, spec.sig);
        state.patches[idx] = PatchSlot {
            verified,
            applied: false,
            failed: false,
        };
        log(format!(
            "weapons anywhere patch name={} rva=0x{:X} result={} reason={}",
            spec.name,
            spec.rva,
            if verified { "verified" } else { "skipped" },
            if verified { "file_image_ok" } else { "file_image_mismatch" }
        ));
    }
    let item_lookup = verify_file_sig(base, image_size, ITEM_LOOKUP_RVA, &ITEM_LOOKUP_SIG);
    let ownership = verify_file_sig(base, image_size, OWNERSHIP_CHECK_RVA, &OWNERSHIP_CHECK_SIG);
    ITEM_LOOKUP_OK.store(item_lookup, Ordering::Release);
    OWNERSHIP_CHECK_OK.store(ownership, Ordering::Release);
    log(format!(
        "weapons anywhere helper item_lookup_rva=0x{ITEM_LOOKUP_RVA:X}:{} ownership_rva=0x{OWNERSHIP_CHECK_RVA:X}:{} reason=file_image_check",
        if item_lookup { "verified" } else { "skipped" },
        if ownership { "verified" } else { "skipped" }
    ));
}

struct State {
    entry: Option<Entry>,
    restore: Option<Restore>,
    last_log: Option<Instant>,
    suppressed: u32,
    patches: [PatchSlot; PATCH_COUNT],
}

impl State {
    const fn new() -> Self {
        Self {
            entry: None,
            restore: None,
            last_log: None,
            suppressed: 0,
            patches: [PatchSlot {
                verified: false,
                applied: false,
                failed: false,
            }; PATCH_COUNT],
        }
    }

    unsafe fn sync_patches(&mut self, desired: bool, reason: &str) {
        sync_patches(&mut self.patches, desired, reason);
    }

    fn toggle(&mut self, on: bool) -> bool {
        if self.entry.is_some() == on {
            return false;
        }
        if on {
            self.entry = Some(Entry::default());
            self.restore = None;
        } else if let Some(entry) = self.entry.take() {
            let cleared = entry.cleared;
            if cleared.selection || cleared.config || cleared.drew {
                self.restore = Some(Restore {
                    ped: entry.ped,
                    interior: entry.interior,
                    cleared,
                });
            }
        }
        self.suppressed = 0;
        true
    }

    fn take_log_slot(&mut self, now: Instant) -> bool {
        if self
            .last_log
            .is_some_and(|last| now.duration_since(last) < Duration::from_secs(1))
        {
            return false;
        }
        self.last_log = Some(now);
        true
    }
}

static STATE: Mutex<State> = Mutex::new(State::new());

pub fn set_anywhere(on: bool) {
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if state.toggle(on) {
        let supported = flags() & F_ANYWHERE != 0;
        let result = if !on {
            "stopped"
        } else if supported {
            "started"
        } else {
            "unavailable"
        };
        drop(state);
        log(format!(
            "weapons: action=weapons_anywhere on={on} supported={} path=ENABLE_WEAPON_SELECTION+SET_PED_CONFIG_FLAG+ENABLE_CONTROL_ACTION+SET_CURRENT_PED_WEAPON+PATCH_DISABLE_WEAPON_SELECTION+PATCH_HIDE_PED_WEAPONS+PATCH_SET_CURRENT_UNARMED_GUARD result={result}",
            u8::from(supported)
        ));
    }
}

/// Restores the game's blocking handlers on DLL unload.
pub(super) unsafe fn shutdown() {
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    state.sync_patches(false, "shutdown");
    state.entry = None;
    state.restore = None;
}

unsafe fn current(ped: Ped) -> Option<u32> {
    let mut hash = [0u64; 2];
    let ok = call_native4(
        CURRENT,
        &[ped[0], ped[1], hash.as_mut_ptr() as u64, 0, 0],
    )?[0]
        & 0xff
        != 0;
    Some(if ok { hash[0] as u32 } else { 0 })
}

unsafe fn selection_disabled(ped: Ped) -> Option<bool> {
    Some(call_native4(SELECTION_DISABLED, &[ped[0], ped[1], 0])?[0] & 0xff != 0)
}

unsafe fn config_flag(ped: Ped, flag: u64) -> Option<bool> {
    Some(call_native4(GET_CONFIG, &[ped[0], ped[1], flag])?[0] & 0xff != 0)
}

unsafe fn ready_to_shoot(ped: Ped) -> Option<bool> {
    Some(call_native4(IS_READY_TO_SHOOT, &[ped[0], ped[1]])?[0] & 0xff != 0)
}

fn is_unarmed_hash(hash: u32) -> bool {
    hash == 0 || hash == UNARMED || hash == UNARMED_SPEC
}

/// True engine-confirmation of a redraw request. The post-call readback must
/// show the requested real armed target as the current weapon AND ready to
/// shoot; `ready=1` on the unarmed/invalid spec (observed live at 0x5595784F)
/// or any other hash never counts as drawn. If the requested real armed hash
/// is already current but `ready=0`, it is Held (already selected but
/// holstered -> stop retrying, respect manual holster). A mismatched/unarmed
/// readback stays Pending so the planner keeps the attempt bounded and retries.
fn redraw_outcome(called: bool, target: u32, readback: Option<(u32, bool)>) -> Outcome {
    if !called {
        return Outcome::CallFailed;
    }
    let Some((current, ready)) = readback else {
        return Outcome::ReadbackFailed;
    };
    let target_armed = target != 0 && !is_unarmed_hash(target);
    if target_armed && current == target && !is_unarmed_hash(current) && ready {
        Outcome::Drawn
    } else if target_armed && current == target && !is_unarmed_hash(current) {
        Outcome::Held
    } else {
        Outcome::Pending
    }
}

unsafe fn valid_weapon(hash: u32) -> bool {
    if is_unarmed_hash(hash) {
        return false;
    }
    if WEAPONS.iter().any(|w| w.hash == hash) {
        return true;
    }
    call_native4(NAT_IS_WEAPON_VALID, &[hash as u64]).is_some_and(|r| r[0] & 0xff != 0)
}

unsafe fn verified_internal_fn(
    rva: usize,
    sig: &[u8; 16],
    ok: &AtomicBool,
) -> Option<usize> {
    if !ok.load(Ordering::Acquire) {
        return None;
    }
    let base = IMAGE_BASE.load(Ordering::Acquire);
    if base == 0 {
        return None;
    }
    let addr = base.wrapping_add(rva);
    let mut live = [0u8; 16];
    if !safe_read_bytes(addr, &mut live) || &live != sig {
        return None;
    }
    Some(addr)
}

unsafe fn inventory_item_lookup(ped_ptr: usize, hash: u32) -> Option<usize> {
    let addr = verified_internal_fn(ITEM_LOOKUP_RVA, &ITEM_LOOKUP_SIG, &ITEM_LOOKUP_OK)?;
    let lookup: unsafe extern "C-unwind" fn(usize, u32) -> usize =
        core::mem::transmute(addr);
    Some(lookup(ped_ptr, hash))
}

unsafe fn ownership_check(ped_ptr: usize, item: usize) -> Option<bool> {
    let addr =
        verified_internal_fn(OWNERSHIP_CHECK_RVA, &OWNERSHIP_CHECK_SIG, &OWNERSHIP_CHECK_OK)?;
    let check: unsafe extern "C-unwind" fn(usize, usize) -> u8 = core::mem::transmute(addr);
    Some(check(ped_ptr, item) != 0)
}

/// Scans the player's carried weapon list (current + manager slots) for real
/// armed weapons, never unarmed/default. Returns:
///  * the first real owned armed hash,
///  * the second distinct real owned armed hash (fallback candidate), and
///  * whether `preferred` (the last real armed weapon observed as current) is
///    still carried AND passes the actual inventory lookup + ownership check
///    (so it is safe to target first with the standard request args).
/// Manager-slot hashes are validated through the same read-only functions the
/// request route uses (`0x1AEEA70` item lookup, `0x1F89460` ownership). Hashes
/// absent from the inventory item map are dropped; hashes failing only the
/// ownership check are kept behind usable candidates in the fallback tier. If
/// the helper functions are unavailable the manager-slot order is preserved.
/// Shortcut: if inventory helpers are unavailable returns (0, 0, false) and
/// manual draw remains.
unsafe fn carried_armed_info(preferred: u32) -> (u32, u32, bool) {
    let base = IMAGE_BASE.load(Ordering::Acquire);
    if base == 0 {
        return (0, 0, false);
    }
    let Some((ped_ptr, id)) = local_ped(base) else {
        return (0, 0, false);
    };
    let mut weapons = [0usize; 33];
    let Some(n) = carried_weapons(id, &mut weapons) else {
        return (0, 0, false);
    };
    let prefer = preferred != 0 && !is_unarmed_hash(preferred);
    let mut found = [0u32; 33];
    let mut found_n = 0usize;
    for &weapon in &weapons[..n] {
        let Some(hash) = read_u32(weapon.wrapping_add(0x10)) else {
            continue;
        };
        if is_unarmed_hash(hash) || !valid_weapon(hash) {
            continue;
        }
        if !found[..found_n].contains(&hash) {
            found[found_n] = hash;
            found_n += 1;
        }
    }
    let mut tier1 = [0u32; 33];
    let mut tier2 = [0u32; 33];
    let mut n1 = 0usize;
    let mut n2 = 0usize;
    for &hash in &found[..found_n] {
        match inventory_item_lookup(ped_ptr, hash) {
            Some(0) => {
                // Absent from the ped inventory item map: 0x4AA2E50 would
                // silently return before reaching the equip impl.
            }
            Some(item) => {
                // Ownership check false: still keep the carried hash as a
                // later candidate (skip_check=1 retry may reach it).
                if ownership_check(ped_ptr, item).unwrap_or(true) {
                    tier1[n1] = hash;
                    n1 += 1;
                } else {
                    tier2[n2] = hash;
                    n2 += 1;
                }
            }
            None => {
                // Helper verification unavailable: preserve manager-slot order.
                tier1[n1] = hash;
                n1 += 1;
            }
        }
    }
    let preferred_pass =
        prefer && tier1[..n1].contains(&preferred);
    let has_preferred =
        preferred_pass || (prefer && tier2[..n2].contains(&preferred));
    let mut first = 0u32;
    let mut second = 0u32;
    let mut taken = 0usize;
    for &hash in tier1[..n1].iter().chain(tier2[..n2].iter()) {
        if preferred_pass && hash == preferred {
            continue;
        }
        if taken == 0 {
            first = hash;
            taken = 1;
        } else {
            second = hash;
            break;
        }
    }
    (first, second, has_preferred)
}

const fn control_args(layer: u64, action: u32) -> [u64; 3] {
    [layer, action as u64, CONTROL_ENABLE]
}

// SET_CURRENT_PED_WEAPON 8-cell layout: ped[2], hash, equipNow=1, attach=0,
// cell5=0 (GUID/request route), cell6=skip ownership/availability check,
// cell7=4. Only ever sent with a real armed hash and ready==false. Standard
// attempts use cell6=0; retries after a rejected attempt may use cell6=1 to
// bypass a state/interior ownership check for a hash we already read from the
// player's carried inventory.
const fn draw_args_mode(ped: Ped, hash: u32, skip_check: bool) -> [u64; 8] {
    [
        ped[0],
        ped[1],
        hash as u64,
        1,
        0,
        if skip_check { 1 } else { 0 },
        0,
        4,
    ]
}

#[cfg(test)]
const fn draw_args(ped: Ped, hash: u32) -> [u64; 8] {
    draw_args_mode(ped, hash, false)
}

unsafe fn clear_control_actions() {
    for layer in CONTROL_LAYERS {
        for action in WEAPON_CONTROLS {
            let _ = call_native4(ENABLE_CONTROL_ACTION, &control_args(layer, action));
        }
    }
}

unsafe fn restore_game_block(restore: Restore) {
    let Some(ped) = player_ref() else { return };
    if ped != restore.ped {
        return;
    }
    if restore.interior != 0 {
        let interior = call_native4(INTERIOR, &ped)
            .map(|r| r[0] as u32)
            .unwrap_or(0);
        if interior != restore.interior {
            return;
        }
    }
    let cleared = restore.cleared;
    let mut actions = Vec::new();
    if cleared.selection {
        let _ = call_native4(DISABLE_SELECTION, &[ped[0], ped[1], 1, 0]);
        actions.push("DISABLE_WEAPON_SELECTION");
    }
    if cleared.config {
        let _ = call_native4(SET_CONFIG, &[ped[0], ped[1], CONFIG_FLAG, 1]);
        actions.push("SET_PED_CONFIG_FLAG");
    }
    if cleared.drew {
        let _ = call_native4(HIDE_WEAPONS, &[ped[0], ped[1], 0, 1]);
        actions.push("HIDE_PED_WEAPONS");
    }
    if !actions.is_empty() {
        log(format!(
            "weapons anywhere tick reason=restore action={} result=restored selection={} config542={} hid={}",
            actions.join("+"),
            u8::from(cleared.selection),
            u8::from(cleared.config),
            u8::from(cleared.drew)
        ));
    }
}

fn action_list(actions: &[&str]) -> String {
    if actions.is_empty() {
        "none".to_string()
    } else {
        actions.join("+")
    }
}

unsafe fn control_list() -> String {
    WEAPON_CONTROLS
        .iter()
        .map(|hash| format!("0x{hash:08X}"))
        .collect::<Vec<_>>()
        .join(",")
}

pub(super) unsafe fn step() {
    let now = Instant::now();
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let active = state.entry.is_some() && flags() & F_ANYWHERE != 0;
    if !active {
        state.sync_patches(false, "weapons_anywhere_off");
        let restore = state.restore.take();
        drop(state);
        if let Some(restore) = restore {
            restore_game_block(restore);
        }
        return;
    }
    let Some(ped) = player_ref() else { return };
    let Some(cutscene) = call_native4(CUTSCENE_PLAYING, &[])
        .map(|r| r[0] & 0xff != 0)
    else {
        return;
    };
    if cutscene {
        state.sync_patches(false, "cutscene");
    } else {
        state.sync_patches(true, "weapons_anywhere_on");
    }
    let Some(disabled) = selection_disabled(ped) else { return };
    let Some(flagged) = config_flag(ped, CONFIG_FLAG) else { return };
    let Some(switch_blocked) = config_flag(ped, CONFIG_FLAG_SWITCH) else {
        return;
    };
    let Some(hash) = current(ped) else { return };
    let Some(ready) = ready_to_shoot(ped) else { return };
    let Some(in_vehicle) = call_native4(IS_PED_IN_ANY_VEHICLE, &[ped[0], ped[1], 0, 0, 0])
        .map(|r| r[0] & 0xff != 0)
    else {
        return;
    };
    let interior = call_native4(INTERIOR, &ped)
        .map(|r| r[0] as u32)
        .unwrap_or(0);
    let current_valid = valid_weapon(hash);
    let unarmed = is_unarmed_hash(hash);
    let last_drawn = state
        .entry
        .as_ref()
        .map(|entry| entry.last_drawn)
        .unwrap_or(0);
    // Compute the owned fallback whenever no real armed weapon is selected,
    // even outside an interior / without block flags: the player may have
    // been left on the unarmed spec by an earlier restriction or script, and
    // the carried inventory can become readable a few ticks later. Also check
    // whether last_drawn is still a real carried armed hash so it can be
    // preferred as the redraw target.
    let (owned_armed, owned_alt, last_drawn_owned) = if current_valid {
        (0, 0, false)
    } else {
        carried_armed_info(last_drawn)
    };
    let drawn = current_valid && ready;
    let sample = Sample {
        selection_disabled: disabled,
        config_flag: flagged,
        config_switch: switch_blocked,
        current: hash,
        current_valid,
        owned_armed,
        owned_alt,
        last_drawn_owned,
        ready,
        interior,
    };
    let gate = Gate {
        interior,
        selection_disabled: disabled,
        config542: flagged,
        config197: switch_blocked,
        in_vehicle,
        cutscene,
    };
    let counter = should_counter(gate);

    // One-shot diagnostic per new interior/ped while the toggle is on. It is
    // emitted before the counter writes so it reflects what the game set.
    let diag_needed = state
        .entry
        .as_ref()
        .is_some_and(|entry| entry.needs_diag(interior));
    let mut diag_line = None;
    if diag_needed {
        let extra = DIAG_FLAGS
            .iter()
            .map(|(flag, name)| {
                let value = config_flag(ped, *flag)
                    .map(u8::from)
                    .unwrap_or(2);
                format!("{name}={value}")
            })
            .collect::<Vec<_>>()
            .join(" ");
        if let Some(entry) = state.entry.as_mut() {
            entry.mark_diag(interior);
        }
        diag_line = Some(format!(
            "weapons anywhere diag interior=0x{interior:08X} selection_disabled={} config542={} config197={} can_switch={} current=0x{hash:08X} current_valid={} unarmed={} owned_armed=0x{owned_armed:08X} owned_alt=0x{owned_alt:08X} last_drawn=0x{last_drawn:08X} last_drawn_owned={} drawn={} ready={} holstered={} in_vehicle={} cutscene={} counter={} patches=[{}] controls_enabled_by_mod=[{}] {}",
            u8::from(disabled),
            u8::from(flagged),
            u8::from(switch_blocked),
            u8::from(!switch_blocked),
            u8::from(current_valid),
            u8::from(unarmed),
            u8::from(last_drawn_owned),
            u8::from(drawn),
            u8::from(ready),
            u8::from(current_valid && !ready),
            u8::from(in_vehicle),
            u8::from(cutscene),
            u8::from(counter),
            patch_status_list(&state.patches),
            control_list(),
            extra
        ));
    }

    if !counter {
        if let Some(entry) = state.entry.as_mut() {
            entry.pause(ped, sample);
        }
        drop(state);
        if let Some(line) = diag_line {
            log(line);
        }
        return;
    }

    let plan = state
        .entry
        .as_mut()
        .map(|entry| entry.plan(ped, sample))
        .unwrap_or_default();

    if plan.enable_selection {
        let _ = call_native4(ENABLE_SELECTION, &[ped[0], ped[1], 1]);
    }
    if plan.clear_config {
        let _ = call_native4(SET_CONFIG, &[ped[0], ped[1], CONFIG_FLAG, 0]);
    }
    if plan.enable_controls {
        clear_control_actions();
    }

    let mut raw_readback = None;
    let draw_called = if plan.redraw != 0 && !is_unarmed_hash(plan.redraw) {
        let called = call_native4(
            DRAW,
            &draw_args_mode(ped, plan.redraw, plan.redraw_skip_check),
        )
        .is_some();
        if called {
            raw_readback = match (current(ped), ready_to_shoot(ped)) {
                (Some(readback_hash), Some(readback_ready)) => {
                    Some((readback_hash, readback_ready))
                }
                _ => None,
            };
        }
        if let Some(entry) = state.entry.as_mut() {
            entry.note_draw(called);
        }
        called
    } else {
        false
    };

    let mut outcome = if plan.redraw != 0 {
        // True confirmation: read current weapon + ready back from the engine
        // and require the requested real target hash. ready=1 on the unarmed
        // spec (live 0x5595784F) or a different/unchanged hash stays Pending.
        redraw_outcome(draw_called, plan.redraw, raw_readback)
    } else if plan.confirmed != 0 {
        Outcome::Drawn
    } else if drawn {
        Outcome::Ready
    } else if current_valid {
        Outcome::Held
    } else if unarmed {
        Outcome::Unarmed
    } else {
        Outcome::Cleared
    };
    if plan.redraw != 0 {
        if let Some(entry) = state.entry.as_mut() {
            entry.note_redraw_outcome(outcome);
        }
    }
    if outcome == Outcome::ReadbackFailed {
        outcome = Outcome::Pending;
    }
    let readback_hash = if plan.redraw != 0 {
        raw_readback.map(|(h, _)| h).unwrap_or(0)
    } else {
        hash
    };

    let key = LogKey { interior, redraw: plan.redraw != 0 };
    let needed = state
        .entry
        .as_ref()
        .is_some_and(|entry| entry.needs_log(key));
    let mut line = None;
    if needed && state.take_log_slot(now) {
        let suppressed = state.suppressed;
        if let Some(entry) = state.entry.as_mut() {
            entry.mark_logged(key);
        }
        state.suppressed = 0;
        let mut actions = Vec::new();
        if plan.enable_selection {
            actions.push("ENABLE_WEAPON_SELECTION");
        }
        if plan.clear_config {
            actions.push("SET_PED_CONFIG_FLAG");
        }
        if plan.redraw != 0 {
            actions.push("SET_CURRENT_PED_WEAPON");
        }
        if plan.enable_controls {
            actions.push("ENABLE_CONTROL_ACTION");
        }
        let action_text = action_list(&actions);
        let weapon = if plan.redraw != 0 { plan.redraw } else { hash };
        line = Some(format!(
            "weapons anywhere tick reason=restricted action={} weapon=0x{:08X} skip_check={} interior=0x{:08X} selection_disabled={} config542={} config197={} before=0x{:08X} readback=0x{:08X} current_valid={} unarmed={} owned_armed=0x{:08X} owned_alt=0x{:08X} last_drawn=0x{:08X} last_drawn_owned={} drawn={} ready={} holstered={} result={} suppressed={suppressed} patches=[{}]",
            action_text,
            weapon,
            u8::from(plan.redraw != 0 && plan.redraw_skip_check),
            interior,
            u8::from(disabled),
            u8::from(flagged),
            u8::from(switch_blocked),
            hash,
            readback_hash,
            u8::from(current_valid),
            u8::from(unarmed),
            owned_armed,
            owned_alt,
            last_drawn,
            u8::from(last_drawn_owned),
            u8::from(drawn),
            u8::from(ready),
            u8::from(current_valid && !ready),
            outcome.name(),
            patch_status_list(&state.patches)
        ));
    } else if needed {
        state.suppressed = state.suppressed.wrapping_add(1);
    }
    let confirm_line = if plan.confirmed != 0 {
        let suppressed = state.suppressed;
        state.suppressed = 0;
        Some(format!(
            "weapons anywhere tick reason=redraw_confirmed action=none weapon=0x{:08X} interior=0x{:08X} ready=1 drawn=1 result=drawn suppressed={suppressed}",
            plan.confirmed, interior
        ))
    } else {
        None
    };
    drop(state);
    if let Some(line) = diag_line {
        log(line);
    }
    if let Some(line) = line {
        log(line);
    }
    if let Some(line) = confirm_line {
        log(line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const PED: Ped = [10, 20];
    // Standard Pistol from the weapon catalogue (real armed hash).
    const GUN: u32 = 0x7F02_43FE;

    fn sample(
        selection: bool,
        config: bool,
        switch: bool,
        current: u32,
        valid: bool,
        ready: bool,
    ) -> Sample {
        Sample {
            selection_disabled: selection,
            config_flag: config,
            config_switch: switch,
            current,
            current_valid: valid,
            owned_armed: 0,
            owned_alt: 0,
            last_drawn_owned: false,
            ready,
            interior: 1,
        }
    }

    fn gate(
        interior: u32,
        selection: bool,
        config542: bool,
        config197: bool,
        in_vehicle: bool,
        cutscene: bool,
    ) -> Gate {
        Gate {
            interior,
            selection_disabled: selection,
            config542,
            config197,
            in_vehicle,
            cutscene,
        }
    }

    #[test]
    fn counter_runs_everywhere_except_cutscene() {
        assert!(should_counter(gate(5, false, false, false, false, false)));
        assert!(should_counter(gate(0, false, false, false, false, false)));
        for flags in [
            (true, false, false),
            (false, true, false),
            (false, false, true),
            (true, true, true),
        ] {
            let g = gate(0, flags.0, flags.1, flags.2, false, false);
            assert!(should_counter(g));
            let in_car = gate(0, flags.0, flags.1, flags.2, true, false);
            assert!(should_counter(in_car), "vehicle must not disable weapons anywhere");
            let cutscene = gate(5, flags.0, flags.1, flags.2, false, true);
            assert!(!should_counter(cutscene));
        }
        assert!(!should_counter(gate(5, true, true, true, true, true)));
    }

    #[test]
    fn control_action_arguments_request_enable() {
        let args = control_args(0, 0x07CE_1E61);
        assert_eq!(args, [0, 0x07CE_1E61, 1]);
        assert_eq!(CONTROL_ENABLE, 1);
        for layer in CONTROL_LAYERS {
            for action in WEAPON_CONTROLS {
                assert_eq!(control_args(layer, action)[2], 1);
            }
        }
    }

    #[test]
    fn entering_interior_holstered_redraws_once_without_known_flags() {
        let mut e = Entry::default();
        // Outside, weapon drawn and ready -> prev_drawn tracks GUN.
        let outside = Sample { interior: 0, ..sample(false, false, false, GUN, true, true) };
        let plan = e.plan(PED, outside);
        assert_eq!(plan.redraw, 0);
        assert_eq!(e.prev_drawn, GUN);
        // Enter interior; game hid the weapon (current hash unchanged, ready=false).
        let in_shop = sample(false, false, false, GUN, true, false);
        let plan = e.plan(PED, in_shop);
        assert_eq!(plan.redraw, GUN);
        assert!(plan.enable_selection && !plan.clear_config);
        assert!(e.cleared.drew == false);
        e.note_draw(true);
        assert!(e.cleared.drew);
        // Next tick pending, no repeat redraw.
        let plan = e.plan(PED, in_shop);
        assert_eq!(plan.redraw, 0);
    }

    #[test]
    fn entering_interior_with_holstered_weapon_does_not_redraw() {
        let mut e = Entry::default();
        let outside_holstered = Sample {
            interior: 0,
            ..sample(false, false, false, GUN, true, false)
        };
        assert_eq!(e.plan(PED, outside_holstered).redraw, 0);
        let inside_holstered = sample(false, false, false, GUN, true, false);
        assert_eq!(e.plan(PED, inside_holstered).redraw, 0);
    }

    #[test]
    fn toggle_on_inside_interior_redraws_selected_weapon_once() {
        let mut e = Entry::default();
        let plan = e.plan(PED, sample(true, false, false, GUN, true, false));
        assert_eq!(plan.redraw, GUN);
        assert_eq!(e.pending_redraw, GUN);
        // Player holsters manually later: no endless re-draw.
        e.note_draw(false);
        let plan = e.plan(PED, sample(true, false, false, GUN, true, false));
        assert_eq!(plan.redraw, 0);
        for _ in 0..20 {
            assert_eq!(e.plan(PED, sample(true, false, false, GUN, true, false)).redraw, 0);
        }
    }

    #[test]
    fn player_holsters_manually_inside_zone_is_left_unarmed() {
        let mut e = Entry::default();
        e.plan(PED, sample(false, false, false, GUN, true, true));
        // Same episode, no block flags: player manually holsters -> ready=false.
        for _ in 0..10 {
            let plan = e.plan(PED, sample(false, false, false, GUN, true, false));
            assert_eq!(plan.redraw, 0);
        }
    }

    #[test]
    fn flag_197_episode_redraws_without_clearing_the_flag() {
        let mut e = Entry::default();
        // Outside interior, gun drawn then game forces it holstered with flag 197.
        e.plan(PED, Sample { interior: 0, ..sample(false, false, false, GUN, true, true) });
        let in_zone = Sample {
            interior: 0,
            ..sample(false, false, true, GUN, true, false)
        };
        let plan = e.plan(PED, in_zone);
        assert_eq!(plan.redraw, GUN);
        assert!(plan.enable_selection);
        assert!(!plan.clear_config);
        // Flag 197 is not cleared any more; its reader branches are patched.
        assert_eq!(e.cleared, Cleared::default());
    }

    #[test]
    fn unarmed_current_redraws_owned_armed_hash_once() {
        let mut e = Entry::default();
        let initial = Sample {
            owned_armed: GUN,
            ..sample(true, false, false, UNARMED_SPEC, false, false)
        };
        let plan = e.plan(PED, initial);
        assert_eq!(plan.redraw, GUN);
        assert_eq!(e.pending_redraw, GUN);
        e.note_draw(true);
        e.note_redraw_outcome(Outcome::Pending);
        // Engine now reports the real armed hash and ready state -> confirmed.
        let plan = e.plan(
            PED,
            Sample {
                owned_armed: 0,
                ..sample(false, false, false, GUN, true, true)
            },
        );
        assert_eq!(plan.confirmed, GUN);
        assert_eq!(plan.redraw, 0);
        // Manual holster later: no endless redraw.
        let plan = e.plan(
            PED,
            Sample {
                owned_armed: GUN,
                ..sample(false, false, false, GUN, true, false)
            },
        );
        assert_eq!(plan.redraw, 0);
    }

    #[test]
    fn unarmed_current_without_real_owned_weapon_does_not_redraw() {
        let mut e = Entry::default();
        for owned in [0, UNARMED, UNARMED_SPEC] {
            let mut e2 = Entry::default();
            let candidate = Sample {
                owned_armed: owned,
                ..sample(true, false, false, UNARMED_SPEC, false, false)
            };
            let plan = e2.plan(PED, candidate);
            assert_eq!(plan.redraw, 0);
            assert_eq!(e2.pending_redraw, 0);
        }
        let plan = e.plan(PED, sample(true, false, false, UNARMED_SPEC, false, false));
        assert_eq!(plan.redraw, 0);
    }

    #[test]
    fn live_owned_armed_hash_is_real_weapon() {
        assert!(!is_unarmed_hash(0x5875_B5DC));
        assert!(WEAPONS.iter().any(|w| w.hash == 0x5875_B5DC));
        assert!(unsafe { valid_weapon(0x5875_B5DC) });
    }

    #[test]
    fn empty_action_log_reads_none() {
        assert_eq!(action_list(&[]), "none");
        assert_eq!(action_list(&["ENABLE_WEAPON_SELECTION", "SET_CURRENT_PED_WEAPON"]), "ENABLE_WEAPON_SELECTION+SET_CURRENT_PED_WEAPON");
    }

    #[test]
    fn fresh_unarmed_at_interior_zero_with_owned_armed_redraws_once() {
        let mut e = Entry::default();
        let s = Sample {
            interior: 0,
            owned_armed: GUN,
            ..sample(false, false, false, UNARMED_SPEC, false, false)
        };
        let plan = e.plan(PED, s);
        assert_eq!(plan.redraw, GUN);
        assert!(plan.enable_selection && plan.enable_controls);
        assert_eq!(e.pending_redraw, GUN);
        assert!(e.pending_owned);
        e.note_draw(true);
        assert!(e.cleared.drew);
        e.note_redraw_outcome(Outcome::Pending);
        for _ in 0..PENDING_CONFIRM_TICKS - 1 {
            assert_eq!(e.plan(PED, s).redraw, 0);
        }
        // Engine now reports the real weapon drawn and ready -> confirmed.
        let drawn = Sample {
            interior: 0,
            owned_armed: 0,
            ..sample(false, false, false, GUN, true, true)
        };
        let plan = e.plan(PED, drawn);
        assert_eq!(plan.confirmed, GUN);
        assert_eq!(plan.redraw, 0);
        // Manual holster later in the same episode: current stays GUN with
        // ready=false; never auto-redrawn, even if owned_armed is repeated.
        let holstered = Sample {
            interior: 0,
            owned_armed: GUN,
            ..sample(false, false, false, GUN, true, false)
        };
        for _ in 0..20 {
            assert_eq!(e.plan(PED, holstered).redraw, 0);
        }
    }

    #[test]
    fn owned_armed_appears_after_interior_change_without_prev_drawn_or_blocked() {
        let mut e = Entry::default();
        let outside = Sample {
            interior: 0,
            owned_armed: 0,
            ..sample(false, false, false, UNARMED_SPEC, false, false)
        };
        assert_eq!(e.plan(PED, outside).redraw, 0);
        let inside = Sample {
            interior: 0x0006_EC01,
            owned_armed: GUN,
            ..sample(false, false, false, UNARMED_SPEC, false, false)
        };
        let plan = e.plan(PED, inside);
        assert_eq!(plan.redraw, GUN);
        assert!(e.pending_owned);
        e.note_draw(true);
        e.note_redraw_outcome(Outcome::Pending);
        let drawn = Sample {
            interior: 0x0006_EC01,
            owned_armed: 0,
            ..sample(false, false, false, GUN, true, true)
        };
        let plan = e.plan(PED, drawn);
        assert_eq!(plan.confirmed, GUN);
        for _ in 0..20 {
            let plan = e.plan(PED, drawn);
            assert_eq!(plan.redraw, 0);
            assert_eq!(plan.confirmed, 0);
        }
    }

    #[test]
    fn owned_armed_becoming_readable_later_in_same_interior_redraws_once() {
        let mut e = Entry::default();
        let no_owned = Sample {
            interior: 0x0006_EC01,
            owned_armed: 0,
            ..sample(false, false, false, UNARMED_SPEC, false, false)
        };
        assert_eq!(e.plan(PED, no_owned).redraw, 0);
        let with_owned = Sample {
            owned_armed: GUN,
            ..no_owned
        };
        let plan = e.plan(PED, with_owned);
        assert_eq!(plan.redraw, GUN);
        e.note_draw(true);
        e.note_redraw_outcome(Outcome::Pending);
        for _ in 0..10 {
            assert_eq!(e.plan(PED, with_owned).redraw, 0);
        }
    }

    #[test]
    fn failed_redraw_retries_after_cooldown() {
        let mut e = Entry::default();
        let s = Sample {
            interior: 1,
            owned_armed: GUN,
            ..sample(false, false, false, UNARMED_SPEC, false, false)
        };
        assert_eq!(e.plan(PED, s).redraw, GUN);
        e.note_draw(false);
        assert_eq!(e.pending_redraw, 0);
        assert_eq!(e.owned_used, 0);
        assert_eq!(e.retry_cooldown, RETRY_COOLDOWN_TICKS);
        for _ in 0..RETRY_COOLDOWN_TICKS - 1 {
            assert_eq!(e.plan(PED, s).redraw, 0);
        }
        assert_eq!(e.plan(PED, s).redraw, GUN);
    }

    #[test]
    fn unconfirmed_redraw_times_out_and_retries_after_cooldown() {
        let mut e = Entry::default();
        let s = Sample {
            interior: 1,
            owned_armed: GUN,
            ..sample(false, false, false, UNARMED_SPEC, false, false)
        };
        assert_eq!(e.plan(PED, s).redraw, GUN);
        e.note_draw(true);
        e.note_redraw_outcome(Outcome::Pending);
        assert_eq!(e.pending_redraw, GUN);
        for _ in 0..PENDING_CONFIRM_TICKS - 1 {
            assert_eq!(e.plan(PED, s).redraw, 0);
            assert_eq!(e.pending_redraw, GUN);
        }
        assert_eq!(e.plan(PED, s).redraw, 0);
        assert_eq!(e.pending_redraw, 0);
        assert_eq!(e.owned_used, 0);
        assert_eq!(e.retry_cooldown, RETRY_COOLDOWN_TICKS);
        for _ in 0..RETRY_COOLDOWN_TICKS - 1 {
            assert_eq!(e.plan(PED, s).redraw, 0);
        }
        assert_eq!(e.plan(PED, s).redraw, GUN);
    }

    #[test]
    fn owned_hash_change_while_unconfirmed_redraws_new_hash() {
        const GUN2: u32 = 0x362C_337E;
        let mut e = Entry::default();
        let s1 = Sample {
            interior: 1,
            owned_armed: GUN,
            ..sample(false, false, false, UNARMED_SPEC, false, false)
        };
        assert_eq!(e.plan(PED, s1).redraw, GUN);
        e.note_draw(true);
        e.note_redraw_outcome(Outcome::Pending);
        let s2 = Sample {
            owned_armed: GUN2,
            ..s1
        };
        assert_eq!(e.plan(PED, s2).redraw, GUN2);
        assert!(e.pending_owned);
        // owned_used is only marked once the real target hash is confirmed.
        assert_eq!(e.owned_used, 0);
        let drawn = Sample {
            owned_armed: 0,
            ..sample(false, false, false, GUN2, true, true)
        };
        let plan = e.plan(PED, drawn);
        assert_eq!(plan.confirmed, GUN2);
        assert_eq!(e.owned_used, GUN2);
    }

    #[test]
    fn pending_redraw_confirms_when_ready_becomes_true() {
        let mut e = Entry::default();
        let plan = e.plan(PED, sample(true, false, false, GUN, true, false));
        assert_eq!(plan.redraw, GUN);
        e.note_draw(true);
        e.note_redraw_outcome(Outcome::Pending);
        let plan = e.plan(PED, sample(false, false, false, GUN, true, true));
        assert_eq!(plan.confirmed, GUN);
        assert_eq!(plan.redraw, 0);
        assert_eq!(e.pending_redraw, 0);
        let plan = e.plan(PED, sample(false, false, false, GUN, true, true));
        assert_eq!(plan.confirmed, 0);
    }

    #[test]
    fn immediate_drawn_clears_pending_without_confirmation_spam() {
        let mut e = Entry::default();
        let plan = e.plan(PED, sample(true, false, false, GUN, true, false));
        assert_eq!(plan.redraw, GUN);
        e.note_draw(true);
        e.note_redraw_outcome(Outcome::Drawn);
        assert_eq!(e.pending_redraw, 0);
        let plan = e.plan(PED, sample(false, false, false, GUN, true, true));
        assert_eq!(plan.confirmed, 0);
    }

    #[test]
    fn current_already_ready_skips_redraw() {
        let mut e = Entry::default();
        let plan = e.plan(PED, sample(true, false, false, GUN, true, true));
        assert_eq!(plan.redraw, 0);
    }

    #[test]
    fn released_state_clears_history_so_next_restriction_logs_again() {
        let mut e = Entry::default();
        e.plan(PED, sample(true, true, false, GUN, true, true));
        let key = LogKey { interior: 1, redraw: false };
        assert!(e.needs_log(key));
        e.mark_logged(key);
        assert!(!e.needs_log(key));
        let outside = Sample { interior: 0, ..sample(false, false, false, GUN, true, true) };
        e.plan(PED, outside);
        assert_eq!(e.cleared, Cleared::default());
        assert!(e.needs_log(key));
    }

    #[test]
    fn toggle_off_records_only_real_clears_for_restore_and_toggle_on_cancels_it() {
        let mut s = State::new();
        assert!(s.toggle(true));
        s.entry
            .as_mut()
            .unwrap()
            .plan(PED, sample(false, false, false, GUN, true, true));
        let plan = s
            .entry
            .as_mut()
            .unwrap()
            .plan(PED, sample(true, true, true, 0, false, false));
        assert_eq!(plan.redraw, 0);
        s.entry.as_mut().unwrap().note_draw(true);
        assert!(s.toggle(false));
        let restore = s.restore.unwrap();
        assert_eq!(restore.ped, PED);
        assert_eq!(
            restore.cleared,
            Cleared {
                selection: true,
                config: true,
                drew: true
            }
        );
        assert!(s.toggle(true));
        assert!(s.restore.is_none());
        assert!(s.entry.is_some());
        assert!(s.toggle(false));
        assert!(s.restore.is_none());
    }

    #[test]
    fn diag_is_one_shot_per_new_interior_and_resets_with_ped() {
        let mut e = Entry::default();
        assert!(e.needs_diag(3));
        e.mark_diag(3);
        assert!(!e.needs_diag(3));
        assert!(e.needs_diag(4));
        e.mark_diag(4);
        assert!(!e.needs_diag(4));
        let _ = e.plan([11, 21], sample(false, false, false, 0, false, false));
        assert_eq!(e.ped, [11, 21]);
        // Ped change replaces the whole entry (diag history cleared too).
        assert!(e.needs_diag(4));
    }

    #[test]
    fn weapon_control_actions_are_unique_and_complete() {
        let mut seen = std::collections::BTreeSet::new();
        for hash in WEAPON_CONTROLS {
            assert!(seen.insert(hash), "duplicate control 0x{hash:08X}");
        }
        assert!(seen.contains(&0x07CE_1E61)); // attack
        assert!(seen.contains(&0xF84F_A74F)); // aim
        assert!(seen.contains(&0x9469_BE68)); // draw
        assert!(seen.contains(&0xAC4B_D4F1)); // weapon wheel
        assert_eq!(seen.len(), WEAPON_CONTROLS.len());
    }

    #[test]
    fn log_slot_is_rate_limited_to_one_second() {
        let mut s = State::new();
        let now = Instant::now();
        assert!(s.take_log_slot(now));
        assert!(!s.take_log_slot(now + Duration::from_millis(999)));
        assert!(s.take_log_slot(now + Duration::from_secs(1)));
    }

    #[test]
    fn changing_ped_resets_drawn_history_and_clears() {
        let mut e = Entry::default();
        e.plan(PED, sample(false, false, false, GUN, true, true));
        assert_eq!(e.prev_drawn, GUN);
        let plan = e.plan([11, 21], sample(true, false, false, 0, false, false));
        assert_eq!(plan.redraw, 0);
        assert_eq!(e.prev_drawn, 0);
        assert!(e.cleared.selection && !e.cleared.config);
    }

    #[test]
    fn pause_keeps_cleared_and_diag_but_drops_episode_state() {
        let mut e = Entry::default();
        e.plan(PED, sample(false, false, false, GUN, true, true));
        e.plan(PED, sample(true, true, true, GUN, true, false));
        e.mark_diag(1);
        e.mark_logged(LogKey { interior: 1, redraw: false });
        e.pause(PED, sample(true, true, true, GUN, true, false));
        assert!(!e.blocked);
        assert!(!e.redraw_used);
        assert_eq!(e.enter_window, 0);
        assert_eq!(e.prev_drawn, 0);
        assert!(e.logged.is_none());
        assert!(e.cleared.selection && e.cleared.config);
        assert!(!e.needs_diag(1));
        assert!(e.needs_diag(2));
    }

    #[test]
    fn patch_actions_apply_restore_and_skip_failed_or_unverified() {
        let ready = PatchSlot { verified: true, applied: false, failed: false };
        let applied = PatchSlot { verified: true, applied: true, failed: false };
        let unverified = PatchSlot { verified: false, applied: false, failed: false };
        let failed = PatchSlot { verified: true, applied: false, failed: true };
        assert_eq!(patch_action(true, ready), PatchAction::Apply);
        assert_eq!(patch_action(true, applied), PatchAction::None);
        assert_eq!(patch_action(true, unverified), PatchAction::None);
        assert_eq!(patch_action(true, failed), PatchAction::None);
        assert_eq!(patch_action(false, applied), PatchAction::Restore);
        assert_eq!(patch_action(false, ready), PatchAction::None);
        assert_eq!(patch_action(false, unverified), PatchAction::None);
        let broken_restore = PatchSlot { verified: false, applied: true, failed: false };
        assert_eq!(patch_action(false, broken_restore), PatchAction::Restore);
        let failed_applied = PatchSlot { verified: true, applied: true, failed: true };
        assert_eq!(patch_action(false, failed_applied), PatchAction::None);
    }

    #[test]
    fn unarmed_spec_is_treated_as_unarmed() {
        assert_eq!(UNARMED_SPEC, 0x5595_784F);
        assert_eq!(UNARMED, 0xA271_9263);
        assert!(is_unarmed_hash(UNARMED_SPEC));
        assert!(is_unarmed_hash(UNARMED));
        assert!(is_unarmed_hash(0));
        assert!(!is_unarmed_hash(GUN));
        assert!(!unsafe { valid_weapon(UNARMED_SPEC) });
        assert!(!unsafe { valid_weapon(UNARMED) });
        assert!(unsafe { valid_weapon(GUN) });
        assert!(WEAPONS.iter().any(|w| w.hash == GUN));
    }

    #[test]
    fn unarmed_spec_never_redraws_even_if_marked_valid() {
        let mut e = Entry::default();
        let plan = e.plan(PED, sample(true, false, false, UNARMED_SPEC, false, false));
        assert_eq!(plan.redraw, 0);
        assert_eq!(e.prev_drawn, 0);
        // IS_WEAPON_VALID accepts the unarmed spec; still never redraw it.
        let mut e2 = Entry::default();
        let plan = e2.plan(PED, sample(true, false, false, UNARMED_SPEC, true, false));
        assert_eq!(plan.redraw, 0);
        assert_eq!(e2.prev_drawn, 0);
        // A real armed hash does redraw.
        let mut e3 = Entry::default();
        let plan = e3.plan(PED, sample(true, false, false, GUN, true, false));
        assert_eq!(plan.redraw, GUN);
    }

    #[test]
    fn draw_args_use_request_route_cells() {
        let args = draw_args(PED, GUN);
        assert_eq!(args, [10, 20, GUN as u64, 1, 0, 0, 0, 4]);
        assert_eq!(args[3], 1);
        assert_eq!(args[4], 0);
        assert_eq!(args[5], 0);
        assert_eq!(args[6], 0);
        assert_eq!(args[7], 4);
        // Escalated retry keeps the request route but skips the ownership /
        // availability check (cell6=1) for a carried real hash.
        assert_eq!(
            draw_args_mode(PED, GUN, true),
            [10, 20, GUN as u64, 1, 0, 1, 0, 4]
        );
        assert_eq!(draw_args_mode(PED, GUN, false), args);
    }

    fn retry_after_cooldown(e: &mut Entry, s: Sample) -> Plan {
        for _ in 0..RETRY_COOLDOWN_TICKS - 1 {
            assert_eq!(e.plan(PED, s).redraw, 0);
        }
        let plan = e.plan(PED, s);
        assert_ne!(plan.redraw, 0);
        plan
    }

    #[test]
    fn rejected_last_drawn_target_falls_back_to_second_owned_candidate() {
        const K17: u32 = 0x5875_B5DC;
        const DRX: u32 = 0x9FCA_D864;
        let mut e = Entry::default();
        let outside = Sample {
            interior: 0,
            ..sample(false, false, false, K17, true, true)
        };
        e.plan(PED, outside);
        assert_eq!(e.last_drawn, K17);
        // Fresh live failure: inside 0x6EC01 current stays unarmed with
        // ready=1, last_drawn K17 still carried, owned scan first is DRX.
        let inside = Sample {
            interior: 0x0006_EC01,
            owned_armed: DRX,
            last_drawn_owned: true,
            ..sample(false, false, false, UNARMED_SPEC, false, true)
        };
        let plan = e.plan(PED, inside);
        assert_eq!(plan.redraw, K17);
        assert!(!plan.redraw_skip_check);
        e.note_draw(true);
        assert_eq!(
            redraw_outcome(true, plan.redraw, Some((UNARMED_SPEC, true))),
            Outcome::Pending
        );
        e.note_redraw_outcome(Outcome::Pending);
        for _ in 0..PENDING_CONFIRM_TICKS - 1 {
            let p = e.plan(PED, inside);
            assert_eq!(p.redraw, 0);
            assert_eq!(p.confirmed, 0);
        }
        // Timeout advances to the next real candidate after cooldown.
        assert_eq!(e.plan(PED, inside).redraw, 0);
        assert_eq!(e.pending_redraw, 0);
        let plan = retry_after_cooldown(&mut e, inside);
        assert_eq!(plan.redraw, DRX);
        assert!(!plan.redraw_skip_check);
        e.note_draw(true);
        e.note_redraw_outcome(Outcome::Pending);
        let drawn = Sample {
            interior: 0x0006_EC01,
            owned_armed: 0,
            last_drawn_owned: true,
            ..sample(false, false, false, DRX, true, true)
        };
        let plan = e.plan(PED, drawn);
        assert_eq!(plan.confirmed, DRX);
        assert_eq!(plan.redraw, 0);
        assert_eq!(e.owned_used, DRX);
        assert_eq!(e.last_drawn, DRX);
        // No repeated redraw/confirmation afterwards.
        for _ in 0..20 {
            let plan = e.plan(PED, drawn);
            assert_eq!(plan.redraw, 0);
            assert_eq!(plan.confirmed, 0);
        }
    }

    #[test]
    fn failed_candidate_escalates_skip_check_then_rotates() {
        const K17: u32 = 0x5875_B5DC;
        const DRX: u32 = 0x9FCA_D864;
        let mut e = Entry::default();
        let s = Sample {
            interior: 1,
            owned_armed: K17,
            owned_alt: DRX,
            ..sample(false, false, false, UNARMED_SPEC, false, true)
        };
        // candidates [K17, DRX] -> standard K17, standard DRX, skip-check K17,
        // skip-check DRX, then wrap back to standard K17.
        let plan = e.plan(PED, s);
        assert_eq!(plan.redraw, K17);
        assert!(!plan.redraw_skip_check);
        e.note_draw(false);
        let plan = retry_after_cooldown(&mut e, s);
        assert_eq!(plan.redraw, DRX);
        assert!(!plan.redraw_skip_check);
        e.note_draw(false);
        let plan = retry_after_cooldown(&mut e, s);
        assert_eq!(plan.redraw, K17);
        assert!(plan.redraw_skip_check);
        e.note_draw(false);
        let plan = retry_after_cooldown(&mut e, s);
        assert_eq!(plan.redraw, DRX);
        assert!(plan.redraw_skip_check);
        e.note_draw(false);
        let plan = retry_after_cooldown(&mut e, s);
        assert_eq!(plan.redraw, K17);
        assert!(!plan.redraw_skip_check);
    }

    #[test]
    fn unarmed_owned_alt_is_never_targeted() {
        const K17: u32 = 0x5875_B5DC;
        for bad in [0, UNARMED, UNARMED_SPEC] {
            let mut e = Entry::default();
            let s = Sample {
                interior: 1,
                owned_armed: K17,
                owned_alt: bad,
                ..sample(false, false, false, UNARMED_SPEC, false, true)
            };
            let plan = e.plan(PED, s);
            assert_eq!(plan.redraw, K17);
            assert!(!is_unarmed_hash(plan.redraw));
        }
    }

    #[test]
    fn inventory_rejected_last_drawn_targets_owned_candidate_immediately() {
        const K17: u32 = 0x5875_B5DC;
        const DRX: u32 = 0x9FCA_D864;
        let mut e = Entry::default();
        e.plan(
            PED,
            Sample {
                interior: 0,
                ..sample(false, false, false, K17, true, true)
            },
        );
        assert_eq!(e.last_drawn, K17);
        // carried_armed_info validation drops K17 (not in item map / failed
        // ownership) so last_drawn_owned=false and DRX is the first candidate.
        let inside = Sample {
            interior: 0x0006_EC01,
            owned_armed: DRX,
            owned_alt: 0,
            last_drawn_owned: false,
            ..sample(false, false, false, UNARMED_SPEC, false, true)
        };
        let plan = e.plan(PED, inside);
        assert_eq!(plan.redraw, DRX);
        assert!(!plan.redraw_skip_check);
        assert_eq!(e.last_drawn, K17);
    }

    #[test]
    fn controls_refresh_on_activation_and_periodically() {
        let mut e = Entry::default();
        let first = e.plan(PED, sample(false, false, false, GUN, true, true));
        assert!(first.enable_controls);
        let mut due = None;
        for i in 1..=CONTROL_REFRESH_TICKS {
            let plan = e.plan(PED, sample(false, false, false, GUN, true, true));
            assert!(!plan.enable_selection || i == CONTROL_REFRESH_TICKS);
            if plan.enable_controls {
                due = Some(i);
                break;
            }
        }
        assert_eq!(due, Some(CONTROL_REFRESH_TICKS));
    }

    #[test]
    fn patch_table_matches_impls_and_reader_branches() {
        assert_eq!(PATCH_COUNT, 42);
        assert_eq!(PATCHES[0].name, "disable_selection_impl");
        assert_eq!(PATCHES[0].rva, 0x04AB_6BB0);
        assert_eq!(PATCHES[0].sig[0], 0x48);
        assert_eq!(PATCHES[0].patch, &[0xC3]);
        assert_eq!(PATCHES[1].name, "hide_weapons_impl");
        assert_eq!(PATCHES[1].rva, 0x05E8_BCA0);
        assert_eq!(PATCHES[1].sig[0], 0x53);
        assert_eq!(PATCHES[1].patch, &[0xC3]);
        assert_eq!(PATCHES[2].name, "conceal_weapon_impl");
        assert_eq!(PATCHES[2].rva, 0x04ABB_5D0);
        assert_eq!(PATCHES[2].sig[0], 0x53);
        assert_eq!(PATCHES[2].patch, &[0xC3]);
        // Guard cave chunks are listed before the entry redirect, so apply
        // order writes the stub before any jump can reach it; restore order
        // is reversed in sync_patches.
        assert_eq!(PATCHES[21].name, "unarmed_guard_cave_1");
        assert_eq!(PATCHES[21].rva, 0x055E_824C);
        assert_eq!(PATCHES[21].sig, &[0xCC; 16]);
        assert_eq!(PATCHES[22].name, "unarmed_guard_cave_2");
        assert_eq!(PATCHES[22].rva, 0x055E_825C);
        assert_eq!(PATCHES[23].name, "unarmed_guard_cave_3");
        assert_eq!(PATCHES[23].rva, 0x055E_826C);
        assert_eq!(PATCHES[23].patch, &[0xAB, 0x4B, 0xFF]);
        assert_eq!(PATCHES[24].name, "unarmed_guard_entry");
        assert_eq!(PATCHES[24].rva, 0x04AA_2E68);
        assert_eq!(
            PATCHES[24].sig,
            &[
                0x8B, 0x89, 0x9C, 0x00, 0x00, 0x00, 0x44, 0x89, 0xCE, 0x44, 0x89, 0xC3, 0x89,
                0xD5, 0xE8, 0x55
            ]
        );
        assert_eq!(PATCHES[24].patch, &[0xE9, 0xDF, 0x53, 0xB4, 0x00, 0x90]);
        assert_eq!(PATCHES[25].name, "equip_gate_c12_bit");
        assert_eq!(PATCHES[25].rva, 0x0113_8F50);
        assert_eq!(&PATCHES[25].sig[..2], &[0x0F, 0x85]);
        assert_eq!(PATCHES[25].patch, &[0x90; 6]);
        assert_eq!(PATCHES[26].name, "equip_gate_request_validator");
        assert_eq!(PATCHES[26].rva, 0x0113_8760);
        assert_eq!(&PATCHES[26].sig[..3], &[0x41, 0x57, 0x41]);
        assert_eq!(PATCHES[26].patch, &[0xB0, 0x01, 0xC3]);
        // v9.3 local-player stow guards: cave chunks first, entries last.
        let expected_v93 = [
            ("unarmed_route_cave_a1", 0x05F4_0966usize, 16usize),
            ("unarmed_route_cave_a2", 0x05F4_0976, 16),
            ("unarmed_route_cave_a3", 0x05F4_0986, 16),
            ("unarmed_route_cave_a4", 0x05F4_0996, 16),
            ("unarmed_route_cave_a5", 0x05F4_09A6, 9),
            ("toggle_guid_guard_cave_b1", 0x05F4_09C0, 16),
            ("toggle_guid_guard_cave_b2", 0x05F4_09D0, 12),
            ("local_equip_unarmed_guard_entry", 0x04AA_2F10, 6),
            ("local_toggle_by_guid_guard_entry", 0x04A9_9907, 6),
        ];
        for (i, (name, rva, len)) in expected_v93.iter().enumerate() {
            let spec = &PATCHES[27 + i];
            assert_eq!(spec.name, *name);
            assert_eq!(spec.rva, *rva);
            assert_eq!(spec.patch.len(), *len);
            if i < 7 {
                assert_eq!(spec.sig, &[0xCC; 16]);
            }
        }
        assert_eq!(PATCHES[34].sig[0], 0x41);
        assert_eq!(PATCHES[34].sig[6], 0x41);
        assert_eq!(PATCHES[35].sig[0], 0x8B);
        assert_eq!(&PATCHES[35].sig[..6], &[0x8B, 0x88, 0x9C, 0x00, 0x00, 0x00]);
        // v9.4 store-interior condition-filter and engine-hide guards.
        let expected_v94 = [
            ("cond_filter_cave_1", 0x055F_F284usize, 16usize),
            ("cond_filter_cave_2", 0x055F_F294, 9),
            ("hide_guard_cave_1", 0x055F_FD07, 16),
            ("hide_guard_cave_2", 0x055F_FD17, 3),
            ("local_condition_filter_entry", 0x0054_4146, 5),
            ("local_hide_request_guard_entry", 0x036C_1FA4, 5),
        ];
        for (i, (name, rva, len)) in expected_v94.iter().enumerate() {
            let spec = &PATCHES[36 + i];
            assert_eq!(spec.name, *name);
            assert_eq!(spec.rva, *rva);
            assert_eq!(spec.patch.len(), *len);
            if i < 4 {
                assert_eq!(spec.sig, &[0xCC; 16]);
            }
        }
        assert_eq!(&PATCHES[40].sig[..5], &[0xE8, 0xE5, 0x05, 0x00, 0x00]);
        assert_eq!(&PATCHES[40].patch[..5], &[0xE9, 0x39, 0xB1, 0x0B, 0x05]);
        assert_eq!(&PATCHES[41].sig[..5], &[0xE8, 0xF7, 0x79, 0x3C, 0xFE]);
        assert_eq!(&PATCHES[41].patch[..5], &[0xE9, 0x5E, 0xDD, 0xF3, 0x01]);
        let stub: Vec<u8> = PATCHES[21..24]
            .iter()
            .flat_map(|spec| spec.patch.iter().copied())
            .collect();
        assert_eq!(stub.len(), 35);
        assert_eq!(&stub[..6], &[0x81, 0xFA, 0x4F, 0x78, 0x95, 0x55]);
        assert_eq!(&stub[24..30], &[0x8B, 0x89, 0x9C, 0x00, 0x00, 0x00]);
        let expected = [
            ("reader_11bc390_b1", 0x011BC3B4usize, 2usize),
            ("reader_11bc390_b2", 0x011BC3BD, 2),
            ("reader_94f2c0_b1", 0x0094F2EF, 2),
            ("reader_94f2c0_b2", 0x0094F2F8, 2),
            ("reader_a398d0_b1", 0x00A398FF, 6),
            ("reader_a398d0_b2", 0x00A3990C, 6),
            ("reader_a46bc0_b1", 0x00A46C1F, 2),
            ("reader_a46bc0_b2", 0x00A46C28, 2),
            ("reader_a4a7a0_b1", 0x00A4A7F0, 2),
            ("reader_a4a7a0_b2", 0x00A4A7F9, 2),
            ("reader_14eb830_b1", 0x014EBB52, 2),
            ("reader_14eb830_b2", 0x014EBB5B, 2),
            ("reader_1ba1860_b1", 0x01BA18B2, 6),
            ("reader_1ba1860_b2", 0x01BA18BF, 6),
            ("reader_210a9c0_b1", 0x0210A9F6, 2),
            ("reader_210a9c0_b2", 0x0210A9FF, 2),
            ("reader_2838000_b1", 0x02838032, 2),
            ("reader_2838000_b2", 0x0283803B, 2),
        ];
        for (i, (name, rva, len)) in expected.iter().enumerate() {
            let spec = &PATCHES[3 + i];
            assert_eq!(spec.name, *name);
            assert_eq!(spec.rva, *rva);
            assert_eq!(spec.patch.len(), *len);
            assert!(spec.patch.iter().all(|&b| b == 0x90));
            if *len == 2 {
                assert_eq!(spec.sig[0], 0x75);
            } else {
                assert_eq!(&spec.sig[..2], &[0x0F, 0x85]);
            }
        }
        let mut seen = std::collections::BTreeSet::new();
        for spec in PATCHES {
            assert!(seen.insert(spec.rva), "duplicate patch rva 0x{:X}", spec.rva);
            assert!(!spec.patch.is_empty() && spec.patch.len() <= 16);
            assert!(spec.patch.len() <= spec.sig.len());
        }
        assert_eq!(seen.len(), PATCH_COUNT);
    }

    #[test]
    fn unarmed_guard_entry_jump_targets_cave_start() {
        let entry = &PATCHES[24];
        assert_eq!(entry.name, "unarmed_guard_entry");
        assert_eq!(entry.rva, 0x04AA_2E68);
        assert_eq!(entry.patch.len(), 6);
        assert_eq!(entry.patch[0], 0xE9);
        assert_eq!(entry.patch[5], 0x90);
        let rel32 = i32::from_le_bytes([
            entry.patch[1],
            entry.patch[2],
            entry.patch[3],
            entry.patch[4],
        ]);
        assert_eq!(rel32, 0x00B4_53DF);
        let target = (entry.rva as isize + 5 + rel32 as isize) as usize;
        assert_eq!(target, 0x055E_824C);
        assert_eq!(target, PATCHES[21].rva);
        // Cave is applied before entry and restored after it (reverse order).
        assert_eq!(PATCHES[21].name, "unarmed_guard_cave_1");
        assert!(21 < 24);
        // Decode the cave's own branches from the same stub bytes.
        let stub: Vec<u8> = PATCHES[21..24]
            .iter()
            .flat_map(|spec| spec.patch.iter().copied())
            .collect();
        assert_eq!(stub.len(), 35);
        let cave = PATCHES[21].rva as isize;
        let jne_target = cave + 8 + i8::from_le_bytes([stub[7]]) as isize;
        assert_eq!(jne_target as usize, 0x055E_8264);
        let je_rel = i32::from_le_bytes([stub[20], stub[21], stub[22], stub[23]]) as isize;
        assert_eq!((cave + 24 + je_rel) as usize, 0x04AA_2EFE);
        let jmp_rel = i32::from_le_bytes([stub[31], stub[32], stub[33], stub[34]]) as isize;
        assert_eq!((cave + 35 + jmp_rel) as usize, 0x04AA_2E6E);
    }

    #[test]
    fn local_player_stow_guard_caves_and_entries_are_consistent() {
        // Entry A redirects 0x4AA2F10 -> cave A; entry B redirects 0x4A99907 -> cave B.
        for (entry_idx, cave_idx, expected_target) in [
            (34usize, 27usize, 0x05F4_0966usize),
            (35, 32, 0x05F4_09C0),
        ] {
            let entry = &PATCHES[entry_idx];
            assert_eq!(entry.patch[0], 0xE9);
            assert_eq!(entry.patch[5], 0x90);
            let rel32 = i32::from_le_bytes([
                entry.patch[1],
                entry.patch[2],
                entry.patch[3],
                entry.patch[4],
            ]);
            let target = (entry.rva as isize + 5 + rel32 as isize) as usize;
            assert_eq!(target, expected_target);
            assert_eq!(target, PATCHES[cave_idx].rva);
            assert!(cave_idx < entry_idx);
        }
        // Cave A: 5 chunks, 73 bytes; check local-player global and jump back.
        let cave_a: Vec<u8> = PATCHES[27..32]
            .iter()
            .flat_map(|spec| spec.patch.iter().copied())
            .collect();
        assert_eq!(cave_a.len(), 73);
        assert_eq!(&cave_a[..3], &[0x4C, 0x8B, 0x15]);
        let disp = i32::from_le_bytes([cave_a[3], cave_a[4], cave_a[5], cave_a[6]]);
        assert_eq!((0x05F4_0966isize + 7 + disp as isize) as usize, 0x0AB5_6E38);
        assert_eq!(cave_a[72], 0xC3);
        let jmp = i32::from_le_bytes([cave_a[68], cave_a[69], cave_a[70], cave_a[71]]);
        assert_eq!((0x05F4_0966isize + 72 + jmp as isize) as usize, 0x04AA_2F16);
        // Cave B: 2 chunks, 28 bytes; check global, replay, and epilogue jumps.
        let cave_b: Vec<u8> = PATCHES[32..34]
            .iter()
            .flat_map(|spec| spec.patch.iter().copied())
            .collect();
        assert_eq!(cave_b.len(), 28);
        assert_eq!(&cave_b[..3], &[0x4C, 0x8B, 0x15]);
        let disp_b = i32::from_le_bytes([cave_b[3], cave_b[4], cave_b[5], cave_b[6]]);
        assert_eq!((0x05F4_09C0isize + 7 + disp_b as isize) as usize, 0x0AB5_6E38);
        assert_eq!(&cave_b[12..18], &[0x8B, 0x88, 0x9C, 0x00, 0x00, 0x00]);
        let replay = i32::from_le_bytes([cave_b[19], cave_b[20], cave_b[21], cave_b[22]]);
        assert_eq!((0x05F4_09C0isize + 23 + replay as isize) as usize, 0x04A9_990D);
        let skip = i32::from_le_bytes([cave_b[24], cave_b[25], cave_b[26], cave_b[27]]);
        assert_eq!((0x05F4_09C0isize + 28 + skip as isize) as usize, 0x04A9_9A8E);
    }

    #[test]
    fn store_interior_condition_and_hide_guards_are_consistent() {
        for (entry_idx, cave_idx, expected_target) in [
            (40usize, 36usize, 0x055F_F284usize),
            (41, 38, 0x055F_FD07),
        ] {
            let entry = &PATCHES[entry_idx];
            assert_eq!(entry.patch.len(), 5);
            assert_eq!(entry.patch[0], 0xE9);
            let rel32 = i32::from_le_bytes([
                entry.patch[1],
                entry.patch[2],
                entry.patch[3],
                entry.patch[4],
            ]);
            let target = (entry.rva as isize + 5 + rel32 as isize) as usize;
            assert_eq!(target, expected_target);
            assert_eq!(target, PATCHES[cave_idx].rva);
            assert!(cave_idx < entry_idx);
        }
        // Condition-filter stub: 25 bytes, calls 0x544730, checks local player
        // global, forces al=1 only on false for local player, rejoins 0x54414B.
        let cond: Vec<u8> = PATCHES[36..38]
            .iter()
            .flat_map(|spec| spec.patch.iter().copied())
            .collect();
        assert_eq!(cond.len(), 25);
        let call = i32::from_le_bytes([cond[1], cond[2], cond[3], cond[4]]);
        assert_eq!((0x055F_F284isize + 5 + call as isize) as usize, 0x0054_4730);
        assert_eq!(&cond[5..9], &[0x84, 0xC0, 0x75, 0x0B]);
        let disp = i32::from_le_bytes([cond[12], cond[13], cond[14], cond[15]]);
        assert_eq!((0x055F_F284isize + 16 + disp as isize) as usize, 0x0AB5_6E38);
        assert_eq!(&cond[16..20], &[0x75, 0x02, 0xB0, 0x01]);
        assert_eq!(cond[20], 0xE9);
        let back = i32::from_le_bytes([cond[21], cond[22], cond[23], cond[24]]);
        assert_eq!((0x055F_F284isize + 25 + back as isize) as usize, 0x0054_414B);
        // Hide-guard stub: 19 bytes, skips 0x1A899A0 for local player only.
        let hide: Vec<u8> = PATCHES[38..40]
            .iter()
            .flat_map(|spec| spec.patch.iter().copied())
            .collect();
        assert_eq!(hide.len(), 19);
        let disp_b = i32::from_le_bytes([hide[3], hide[4], hide[5], hide[6]]);
        assert_eq!((0x055F_FD07isize + 7 + disp_b as isize) as usize, 0x0AB5_6E38);
        assert_eq!(&hide[7..9], &[0x74, 0x05]);
        let call_b = i32::from_le_bytes([hide[10], hide[11], hide[12], hide[13]]);
        assert_eq!((0x055F_FD07isize + 14 + call_b as isize) as usize, 0x01A8_99A0);
        let skip_b = i32::from_le_bytes([hide[15], hide[16], hide[17], hide[18]]);
        assert_eq!((0x055F_FD07isize + 19 + skip_b as isize) as usize, 0x036C_1FA9);
    }

    #[test]
    fn patch_status_list_names_all_sites() {
        let mut patches = [PatchSlot::default(); PATCH_COUNT];
        let status = patch_status_list(&patches);
        assert!(status.contains("disable_selection_impl:0x4AB6BB0:unverified"));
        assert!(status.contains("hide_weapons_impl:0x5E8BCA0:unverified"));
        assert!(status.contains("conceal_weapon_impl:0x4ABB5D0:unverified"));
        assert!(status.contains("reader_11bc390_b1:0x11BC3B4:unverified"));
        assert!(status.contains("reader_94f2c0_b1:0x94F2EF:unverified"));
        assert!(status.contains("reader_a398d0_b1:0xA398FF:unverified"));
        assert!(status.contains("reader_2838000_b2:0x283803B:unverified"));
        assert!(status.contains("unarmed_guard_cave_1:0x55E824C:unverified"));
        assert!(status.contains("unarmed_guard_entry:0x4AA2E68:unverified"));
        assert!(status.contains("equip_gate_c12_bit:0x1138F50:unverified"));
        assert!(status.contains("equip_gate_request_validator:0x1138760:unverified"));
        assert!(status.contains("unarmed_route_cave_a1:0x5F40966:unverified"));
        assert!(status.contains("unarmed_route_cave_a5:0x5F409A6:unverified"));
        assert!(status.contains("toggle_guid_guard_cave_b1:0x5F409C0:unverified"));
        assert!(status.contains("toggle_guid_guard_cave_b2:0x5F409D0:unverified"));
        assert!(status.contains("local_equip_unarmed_guard_entry:0x4AA2F10:unverified"));
        assert!(status.contains("local_toggle_by_guid_guard_entry:0x4A99907:unverified"));
        assert!(status.contains("cond_filter_cave_1:0x55FF284:unverified"));
        assert!(status.contains("cond_filter_cave_2:0x55FF294:unverified"));
        assert!(status.contains("hide_guard_cave_1:0x55FFD07:unverified"));
        assert!(status.contains("hide_guard_cave_2:0x55FFD17:unverified"));
        assert!(status.contains("local_condition_filter_entry:0x544146:unverified"));
        assert!(status.contains("local_hide_request_guard_entry:0x36C1FA4:unverified"));
        patches[0] = PatchSlot { verified: true, applied: true, failed: false };
        patches[1] = PatchSlot { verified: true, applied: false, failed: false };
        let status = patch_status_list(&patches);
        assert!(status.contains("disable_selection_impl:0x4AB6BB0:applied"));
        assert!(status.contains("hide_weapons_impl:0x5E8BCA0:verified"));
    }

    #[test]
    fn redraw_outcome_requires_target_hash_and_ready() {
        assert_eq!(redraw_outcome(false, GUN, Some((GUN, true))), Outcome::CallFailed);
        assert_eq!(redraw_outcome(true, GUN, None), Outcome::ReadbackFailed);
        // ready=1 on the unarmed/invalid spec must never count as drawn.
        assert_eq!(
            redraw_outcome(true, GUN, Some((UNARMED_SPEC, true))),
            Outcome::Pending
        );
        // Matched hash but holstered (ready=0) is Held: no draw needed, stop
        // retrying, respect manual holster.
        assert_eq!(redraw_outcome(true, GUN, Some((GUN, false))), Outcome::Held);
        assert_eq!(redraw_outcome(true, GUN, Some((GUN, true))), Outcome::Drawn);
        // An unarmed target can never be confirmed even if readback matches.
        assert_eq!(
            redraw_outcome(true, UNARMED_SPEC, Some((UNARMED_SPEC, true))),
            Outcome::Pending
        );
        assert_eq!(
            redraw_outcome(true, UNARMED, Some((UNARMED, true))),
            Outcome::Pending
        );
    }

    #[test]
    fn unarmed_ready_readback_does_not_confirm_and_retries_without_spam() {
        const K17: u32 = 0x5875_B5DC;
        let mut e = Entry::default();
        // Exact live sequence: current stays on the unarmed spec while
        // ready_to_shoot reports 1 and the owned scan reports Klose K17.
        let s = Sample {
            interior: 0,
            owned_armed: K17,
            ..sample(false, false, false, UNARMED_SPEC, false, true)
        };
        let plan = e.plan(PED, s);
        assert_eq!(plan.redraw, K17);
        e.note_draw(true);
        let outcome = redraw_outcome(true, plan.redraw, Some((UNARMED_SPEC, true)));
        assert_eq!(outcome, Outcome::Pending);
        e.note_redraw_outcome(outcome);
        assert_eq!(e.pending_redraw, K17);
        assert_eq!(e.owned_used, 0);
        // Pending attempt does not spam SET_CURRENT_PED_WEAPON.
        for _ in 0..PENDING_CONFIRM_TICKS - 1 {
            let p = e.plan(PED, s);
            assert_eq!(p.redraw, 0);
            assert_eq!(p.confirmed, 0);
            assert_eq!(e.pending_redraw, K17);
        }
        // Timeout drops the unconfirmed attempt and starts the cooldown.
        let p = e.plan(PED, s);
        assert_eq!(p.redraw, 0);
        assert_eq!(e.pending_redraw, 0);
        assert_eq!(e.owned_used, 0);
        assert_eq!(e.retry_cooldown, RETRY_COOLDOWN_TICKS);
        for _ in 0..RETRY_COOLDOWN_TICKS - 1 {
            assert_eq!(e.plan(PED, s).redraw, 0);
        }
        // Retry after cooldown.
        let p = e.plan(PED, s);
        assert_eq!(p.redraw, K17);
        e.note_draw(true);
        let outcome = redraw_outcome(true, p.redraw, Some((UNARMED_SPEC, true)));
        assert_eq!(outcome, Outcome::Pending);
        e.note_redraw_outcome(outcome);
        // Engine finally reports the real target hash + ready -> confirmed.
        let drawn = Sample {
            interior: 0,
            owned_armed: 0,
            ..sample(false, false, false, K17, true, true)
        };
        let p = e.plan(PED, drawn);
        assert_eq!(p.confirmed, K17);
        assert_eq!(p.redraw, 0);
        assert_eq!(e.pending_redraw, 0);
        assert_eq!(e.owned_used, K17);
        assert_eq!(e.last_drawn, K17);
        for _ in 0..20 {
            let p = e.plan(PED, drawn);
            assert_eq!(p.redraw, 0);
            assert_eq!(p.confirmed, 0);
        }
    }

    #[test]
    fn redraw_prefers_last_drawn_weapon_over_owned_scan_first() {
        const DRX: u32 = 0x9FCA_D864;
        const K17: u32 = 0x5875_B5DC;
        assert!(WEAPONS.iter().any(|w| w.hash == DRX));
        assert!(WEAPONS.iter().any(|w| w.hash == K17));
        let drawn = Sample {
            interior: 0,
            ..sample(false, false, false, DRX, true, true)
        };
        let mut e = Entry::default();
        assert_eq!(e.plan(PED, drawn).redraw, 0);
        assert_eq!(e.last_drawn, DRX);
        // Current became unarmed; owned scan returns Klose K17 first, but the
        // last drawn Schlamm DRX is still valid/owned -> target DRX.
        let stowed = Sample {
            interior: 0,
            owned_armed: K17,
            last_drawn_owned: true,
            ..sample(false, false, false, UNARMED_SPEC, false, true)
        };
        let plan = e.plan(PED, stowed);
        assert_eq!(plan.redraw, DRX);
        assert!(e.pending_owned);
        // If last_drawn is no longer owned/valid, fall back to owned scan.
        let mut e2 = Entry::default();
        e2.plan(PED, drawn);
        let fallback = Sample {
            interior: 0,
            owned_armed: K17,
            last_drawn_owned: false,
            ..sample(false, false, false, UNARMED_SPEC, false, false)
        };
        assert_eq!(e2.plan(PED, fallback).redraw, K17);
    }

    #[test]
    fn interior_transition_after_drawn_weapon_redraws_last_drawn() {
        const DRX: u32 = 0x9FCA_D864;
        const K17: u32 = 0x5875_B5DC;
        let outside = Sample {
            interior: 0,
            ..sample(false, false, false, DRX, true, true)
        };
        let mut e = Entry::default();
        assert_eq!(e.plan(PED, outside).redraw, 0);
        // 0 -> 0x6EC01 while still drawn: no redraw, last_drawn stays DRX.
        let in_club = Sample {
            interior: 0x0006_EC01,
            ..sample(false, false, false, DRX, true, true)
        };
        assert_eq!(e.plan(PED, in_club).redraw, 0);
        assert_eq!(e.last_drawn, DRX);
        // 0x6EC01 -> 0: game force-stowed to unarmed spec, owned scan K17.
        let back = Sample {
            interior: 0,
            owned_armed: K17,
            last_drawn_owned: true,
            ..sample(false, false, false, UNARMED_SPEC, false, true)
        };
        let plan = e.plan(PED, back);
        assert_eq!(plan.redraw, DRX);
        assert!(e.pending_owned);
        // Entering 0x6EC01 from 0 while the game immediately strips the drawn
        // weapon also issues the one redraw for the last drawn target.
        let mut e2 = Entry::default();
        e2.plan(PED, outside);
        let stripped = Sample {
            interior: 0x0006_EC01,
            owned_armed: K17,
            last_drawn_owned: true,
            ..sample(false, false, false, UNARMED_SPEC, false, false)
        };
        assert_eq!(e2.plan(PED, stripped).redraw, DRX);
    }

    #[test]
    fn unarmed_last_drawn_falls_back_and_is_never_targeted() {
        const K17: u32 = 0x5875_B5DC;
        for forged in [UNARMED_SPEC, UNARMED] {
            let mut e = Entry::default();
            e.ped = PED;
            e.last_drawn = forged;
            let s = Sample {
                interior: 1,
                owned_armed: K17,
                last_drawn_owned: true,
                ..sample(false, false, false, UNARMED_SPEC, false, true)
            };
            let plan = e.plan(PED, s);
            assert_eq!(plan.redraw, K17);
            assert!(!is_unarmed_hash(plan.redraw));
            assert_eq!(e.last_drawn, 0);
        }
    }

    #[test]
    fn ped_change_resets_last_drawn_preference() {
        const DRX: u32 = 0x9FCA_D864;
        const K17: u32 = 0x5875_B5DC;
        let mut e = Entry::default();
        e.plan(
            PED,
            Sample {
                interior: 0,
                ..sample(false, false, false, DRX, true, true)
            },
        );
        assert_eq!(e.last_drawn, DRX);
        let new_ped = [11, 21];
        let s = Sample {
            interior: 0,
            owned_armed: K17,
            last_drawn_owned: true,
            ..sample(false, false, false, UNARMED_SPEC, false, false)
        };
        let plan = e.plan(new_ped, s);
        // New ped resets Entry (last_drawn=0), so the old ped's DRX is not
        // targeted; the fresh owned scan fallback K17 is used.
        assert_eq!(e.last_drawn, 0);
        assert_eq!(plan.redraw, K17);
    }

    #[test]
    fn failed_same_target_holstered_does_not_retry_after_cooldown() {
        let mut e = Entry::default();
        let s = sample(true, false, false, GUN, true, false);
        let plan = e.plan(PED, s);
        assert_eq!(plan.redraw, GUN);
        e.note_draw(false);
        assert_eq!(e.pending_redraw, 0);
        assert!(e.retry_pending);
        // Target hash is already current but holstered: never keep retrying
        // SET_CURRENT_PED_WEAPON for it.
        for _ in 0..RETRY_COOLDOWN_TICKS + 5 {
            let plan = e.plan(PED, s);
            assert_eq!(plan.redraw, 0);
            assert_eq!(plan.confirmed, 0);
        }
        assert!(!e.retry_pending);
        assert_eq!(e.retry_cooldown, 0);
    }

    #[test]
    fn same_target_holstered_outside_interior_clears_pending_without_retry() {
        let mut e = Entry::default();
        let unarmed = Sample {
            interior: 0,
            owned_armed: GUN,
            ..sample(false, false, false, UNARMED_SPEC, false, true)
        };
        let plan = e.plan(PED, unarmed);
        assert_eq!(plan.redraw, GUN);
        e.note_draw(true);
        let outcome = redraw_outcome(true, plan.redraw, Some((UNARMED_SPEC, true)));
        assert_eq!(outcome, Outcome::Pending);
        e.note_redraw_outcome(outcome);
        assert_eq!(e.pending_redraw, GUN);
        // Before timeout, engine reports current == target but holstered.
        let holstered = Sample {
            interior: 0,
            owned_armed: 0,
            ..sample(false, false, false, GUN, true, false)
        };
        for _ in 0..120 {
            let plan = e.plan(PED, holstered);
            assert_eq!(plan.redraw, 0);
            assert_eq!(plan.confirmed, 0);
            assert_eq!(e.pending_redraw, 0);
            assert!(!e.retry_pending);
        }
        assert_eq!(e.owned_used, GUN);
        // Manual holster later is left alone.
        let still_holstered = Sample {
            interior: 0,
            owned_armed: GUN,
            ..sample(false, false, false, GUN, true, false)
        };
        for _ in 0..60 {
            let plan = e.plan(PED, still_holstered);
            assert_eq!(plan.redraw, 0);
            assert_eq!(plan.confirmed, 0);
        }
    }

    #[test]
    fn same_target_holstered_inside_interior_stops_after_first_classic_attempt() {
        let mut e = Entry::default();
        let holstered = Sample {
            interior: 0x0006_EC01,
            ..sample(true, false, false, GUN, true, false)
        };
        let plan = e.plan(PED, holstered);
        assert_eq!(plan.redraw, GUN);
        e.note_draw(true);
        let outcome = redraw_outcome(true, plan.redraw, Some((GUN, false)));
        assert_eq!(outcome, Outcome::Held);
        e.note_redraw_outcome(outcome);
        assert_eq!(e.pending_redraw, 0);
        assert!(!e.retry_pending);
        assert_eq!(e.attempt_step, 0);
        for _ in 0..120 {
            let plan = e.plan(PED, holstered);
            assert_eq!(plan.redraw, 0);
            assert_eq!(plan.confirmed, 0);
        }
    }

    #[test]
    fn same_target_holstered_inside_interior_clears_existing_pending() {
        let mut e = Entry::default();
        let unarmed = Sample {
            interior: 0x0006_EC01,
            owned_armed: GUN,
            ..sample(false, false, false, UNARMED_SPEC, false, true)
        };
        let plan = e.plan(PED, unarmed);
        assert_eq!(plan.redraw, GUN);
        e.note_draw(true);
        e.note_redraw_outcome(Outcome::Pending);
        let holstered = Sample {
            interior: 0x0006_EC01,
            owned_armed: 0,
            ..sample(false, false, false, GUN, true, false)
        };
        for _ in 0..120 {
            let plan = e.plan(PED, holstered);
            assert_eq!(plan.redraw, 0);
            assert_eq!(plan.confirmed, 0);
        }
        assert_eq!(e.pending_redraw, 0);
        assert!(!e.retry_pending);
    }

    #[test]
    fn pause_preserves_last_drawn_for_next_redraw() {
        const DRX: u32 = 0x9FCA_D864;
        let mut e = Entry::default();
        e.plan(
            PED,
            Sample {
                interior: 0,
                ..sample(false, false, false, DRX, true, true)
            },
        );
        assert_eq!(e.last_drawn, DRX);
        e.pause(
            PED,
            Sample {
                interior: 0,
                ..sample(false, false, false, UNARMED_SPEC, false, true)
            },
        );
        assert_eq!(e.last_drawn, DRX);
        assert_eq!(e.prev_drawn, 0);
    }

}
