//! Persistent vehicle ownership ("Inspect Garage" and "Make It Mine") for GTA VI 1.0.2.1.
//!
//! All RVAs, struct offsets, and native hashes were verified statically against
//! `game_scarlett_master.exe` (build 1.0.2.1, PE timestamp 1794606036) and the local
//! ViceHook native metadata. Every direct routine is checked at init with a 64-byte
//! FNV-1a code fingerprint; any mismatch keeps the corresponding row "Not Available"
//! and logs which routine failed.
//!
//! Safety design ("never lose a car"):
//! - When no active personal car record exists for the character, no drop is issued:
//!   a new vehicle record is created directly in the character's personal slot.
//! - When an old active car already exists under personal storage, moving it into a
//!   `garage_<n>` container is required so the old car remains retrievable in a garage
//!   while the new car occupies the character's active personal slot. To eliminate the
//!   car-loss window, we FIRST create the parked copy (plus all its child parts and
//!   0x38-byte metadata) in a verified free garage spot and READ IT BACK from the
//!   inventory item table. Only after full readback succeeds do we drop the old active
//!   record (parts first, then vehicle). If no free garage spot exists, we refuse
//!   before writing anything. If any step after the first write fails, we stop and log
//!   all keys/handles without issuing any drop.

use std::collections::HashSet;
use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::super::{
    CAP_BASE, CAP_MASK, NAT_DOES_ENTITY_EXIST, NAT_GET_VEHICLE_PED_IS_USING,
    NAT_IS_PED_IN_ANY_VEHICLE, NAT_PLAYER_PED_ID, call_native, current_vehicle, entity_exists,
    native_exists,
};
use crate::log;

// ---------------------------------------------------------------------------
// Win32 guarded memory helpers (same pattern as vehicle_components.rs)
// ---------------------------------------------------------------------------

#[link(name = "kernel32")]
unsafe extern "system" {
    fn ReadProcessMemory(
        process: *mut c_void,
        address: *const c_void,
        out: *mut c_void,
        size: usize,
        read: *mut usize,
    ) -> i32;
    #[allow(clashing_extern_declarations)]
    fn VirtualQuery(at: *const c_void, out: *mut Page, len: usize) -> usize;
    fn WriteProcessMemory(
        process: isize,
        address: usize,
        data: *const u8,
        size: usize,
        written: *mut usize,
    ) -> i32;
}

#[repr(C)]
#[derive(Default)]
struct Page {
    base: usize,
    allocation: usize,
    initial: u32,
    partition: u16,
    size: usize,
    state: u32,
    protection: u32,
    kind: u32,
}

fn writable(p: usize, n: usize) -> bool {
    let mut page = Page::default();
    let size = std::mem::size_of::<Page>();
    let got = unsafe { VirtualQuery(p as _, &mut page, size) };
    got == size
        && page.state == 0x1000
        && page.protection == 4 // PAGE_READWRITE
        && page.kind == 0x20000 // MEM_PRIVATE
        && p >= page.base
        && p - page.base <= page.size.saturating_sub(n)
}

fn read_bytes<const N: usize>(at: usize) -> Option<[u8; N]> {
    if !(0x10000..0x7fff_ffff_0000).contains(&at) {
        return None;
    }
    let mut bytes = [0u8; N];
    let mut n = 0;
    let ok = unsafe {
        ReadProcessMemory(
            (-1isize) as _,
            at as _,
            bytes.as_mut_ptr().cast(),
            N,
            &mut n,
        )
    };
    (ok != 0 && n == N).then_some(bytes)
}

fn read_ptr(at: usize) -> Option<usize> {
    let p = usize::from_le_bytes(read_bytes(at)?);
    (p >= 0x10000 && p % 8 == 0 && read_bytes::<8>(p).is_some()).then_some(p)
}

fn read_u64(at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(read_bytes(at)?))
}

fn read_u32(at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(read_bytes(at)?))
}

fn read_u16(at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(read_bytes(at)?))
}

fn read_u8(at: usize) -> Option<u8> {
    Some(read_bytes::<1>(at)?[0])
}

fn write_bytes_checked(at: usize, data: &[u8]) -> bool {
    if !(0x10000..0x7fff_ffff_0000).contains(&at) || !writable(at, data.len()) {
        return false;
    }
    let mut n = 0;
    let ok = unsafe { WriteProcessMemory(-1, at, data.as_ptr(), data.len(), &mut n) };
    ok != 0 && n == data.len()
}

// ---------------------------------------------------------------------------
// 64-byte FNV-1a routine fingerprints (sampled from game_scarlett_master.exe 1.0.2.1)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub struct Routine {
    pub name: &'static str,
    pub rva: usize,
    pub fingerprint: u64,
}

pub fn fingerprint_bytes(bytes: [u8; 64]) -> u64 {
    bytes.into_iter().fold(0xcbf2_9ce4_8422_2325u64, |acc, b| {
        (acc ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

impl Routine {
    pub fn check_with(
        &self,
        base: usize,
        read_fn: impl Fn(usize) -> Option<[u8; 64]>,
    ) -> Result<usize, &'static str> {
        if base == 0 {
            return Err(self.name);
        }
        let addr = base.checked_add(self.rva).ok_or(self.name)?;
        let bytes = read_fn(addr).ok_or(self.name)?;
        if fingerprint_bytes(bytes) == self.fingerprint {
            Ok(addr)
        } else {
            Err(self.name)
        }
    }

    fn checked(&self) -> Option<usize> {
        self.check_with(crate::sound::game_base(), read_bytes::<64>).ok()
    }
}

pub fn verify_routines(
    routines: &[Routine],
    base: usize,
    read_fn: impl Fn(usize) -> Option<[u8; 64]>,
) -> Vec<&'static str> {
    routines
        .iter()
        .filter_map(|r| r.check_with(base, &read_fn).err())
        .collect()
}

const RESOLVE_ENTITY: Routine = Routine {
    name: "RESOLVE_ENTITY",
    rva: 0x0043_72d0,
    fingerprint: 0x3e2d_4ffc_5c75_6ceb,
};
const RESOLVE_VEHICLE: Routine = Routine {
    name: "RESOLVE_VEHICLE",
    rva: 0x00d3_5050,
    fingerprint: 0x977f_1424_93ba_8b01,
};
const ENTITY_TO_REF: Routine = Routine {
    name: "ENTITY_TO_REF",
    rva: 0x002a_6520,
    fingerprint: 0x1842_6d5e_e0b8_450d,
};
const INV_OWNER: Routine = Routine {
    name: "INV_OWNER",
    rva: 0x050a_b0d0,
    fingerprint: 0x20e1_dca7_bb0c_ffbe,
};
const ITEM_TYPE_LOOKUP: Routine = Routine {
    name: "ITEM_TYPE_LOOKUP",
    rva: 0x00b1_ed80,
    fingerprint: 0xc06f_bc4a_713e_e147,
};
// Verifies the global RVA_ITEM_DB (0xABB75A0) load inside the transaction request helper.
const REQ_FILL_TAIL: Routine = Routine {
    name: "REQ_FILL_TAIL",
    rva: 0x02eb_9fb0,
    fingerprint: 0x5f8a_adc5_082b_744d,
};
// Verifies the global RVA_VEHICLE_POOL (0xABBE8C8) and pool mask/flags layout.
const VEH_POOL_REF: Routine = Routine {
    name: "VEH_POOL_REF",
    rva: 0x0000_8c36,
    fingerprint: 0x4286_726f_9375_9846,
};
const TX_BEGIN: Routine = Routine {
    name: "TX_BEGIN",
    rva: 0x02ec_2410,
    fingerprint: 0x39d0_f511_b07f_dcbd,
};
const TX_REQ_FILL: Routine = Routine {
    name: "TX_REQ_FILL",
    rva: 0x02eb_a520,
    fingerprint: 0xb8fc_8a3a_af87_b560,
};
const TX_ADD_ITEM: Routine = Routine {
    name: "TX_ADD_ITEM",
    rva: 0x015a_4f20,
    fingerprint: 0xa8bd_72e2_f769_c26c,
};
const TX_REQ_END: Routine = Routine {
    name: "TX_REQ_END",
    rva: 0x00bf_e920,
    fingerprint: 0x8af1_97c1_45ee_13f2,
};
const TX_COMMIT: Routine = Routine {
    name: "TX_COMMIT",
    rva: 0x00da_aba0,
    fingerprint: 0xdeb2_ae3a_7fe2_234d,
};
const TX_DROP_OP: Routine = Routine {
    name: "TX_DROP_OP",
    rva: 0x01d8_2990,
    fingerprint: 0xf16e_f82f_7dd5_2c97,
};

const INSPECT_ROUTINES: &[Routine] = &[RESOLVE_ENTITY, INV_OWNER];
const SAVE_ROUTINES: &[Routine] = &[
    RESOLVE_ENTITY,
    RESOLVE_VEHICLE,
    ENTITY_TO_REF,
    INV_OWNER,
    ITEM_TYPE_LOOKUP,
    REQ_FILL_TAIL,
    VEH_POOL_REF,
    TX_BEGIN,
    TX_REQ_FILL,
    TX_ADD_ITEM,
    TX_REQ_END,
    TX_COMMIT,
    TX_DROP_OP,
];

// Global data RVAs (verified indirectly via TX_COMMIT, REQ_FILL_TAIL, and VEH_POOL_REF).
const RVA_NO_TX_SENTINEL: usize = 0x0ab3_cd80;
const RVA_ITEM_DB: usize = 0x0abb_75a0;
const RVA_VEHICLE_POOL: usize = 0x0abb_e8c8;
const RVA_VEHICLE_META_VTABLE: usize = 0x0655_d0b0;

// ---------------------------------------------------------------------------
// Script natives (verified in natives-1794606036.json and game_scarlett_master.exe)
// ---------------------------------------------------------------------------

const NAT_VI_GET_PLAYER_CHARACTER_HASH: u64 = 0x6BB6_83FC_651C_CE47; // (int 0) -> i32
const NAT_GET_PED_IN_VEHICLE_SEAT: u64 = 0x8F49_AC99_44BF_22DD; // (veh, seat) -> ped
const NAT_IS_ENTITY_A_MISSION_ENTITY: u64 = 0xB24B_442E_EC7E_6F09; // (ent) -> bool
const NAT_GET_ENTITY_MODEL: u64 = 0x6DEF_2C9A_2589_560C; // (ent) -> u64
const NAT_DECOR_EXIST_ON: u64 = 0xCB9B_2320_262E_3240; // (ent, hash) -> bool
const NAT_DECOR_GET_INT: u64 = 0x889D_0264_BB24_9D8D; // (ent, hash) -> i32
const NAT_DECOR_SET_INT: u64 = 0xAD59_F6F0_1770_B280; // (ent, hash, i32) -> bool
const NAT_DECOR_SET_BOOL: u64 = 0x64E3_C88D_01D9_1B9F; // (ent, hash, bool) -> bool
const NAT_GET_VEHICLE_RECORD: u64 = 0xB06B_500D_CD93_7238; // (veh, bool) -> u32
const NAT_SET_PERSONAL_VEHICLE: u64 = 0x65F4_5909_812A_5248; // (char_nat, veh) -> void
const NAT_REFRESH_PERSONAL_VEHICLE: u64 = 0xC663_AE0D_5D96_8A80; // (char_nat, i32) -> void
const NAT_ENABLE_PERSONAL_VEHICLE: u64 = 0x4800_14E5_4CD3_3903; // (char_nat, bool) -> void
const NAT_DELETE_VEHICLE: u64 = 0x73B5_8F07_1DF5_6F62; // (*mut [u64; 2]) -> void

const INSPECT_NATIVES: &[(&str, u64)] = &[
    ("PLAYER_PED_ID", NAT_PLAYER_PED_ID),
    (
        "VI_GET_PLAYER_CHARACTER_HASH",
        NAT_VI_GET_PLAYER_CHARACTER_HASH,
    ),
];

const SAVE_NATIVES: &[(&str, u64)] = &[
    ("PLAYER_PED_ID", NAT_PLAYER_PED_ID),
    ("DOES_ENTITY_EXIST", NAT_DOES_ENTITY_EXIST),
    ("IS_PED_IN_ANY_VEHICLE", NAT_IS_PED_IN_ANY_VEHICLE),
    ("GET_VEHICLE_PED_IS_USING", NAT_GET_VEHICLE_PED_IS_USING),
    ("GET_PED_IN_VEHICLE_SEAT", NAT_GET_PED_IN_VEHICLE_SEAT),
    (
        "IS_ENTITY_A_MISSION_ENTITY",
        NAT_IS_ENTITY_A_MISSION_ENTITY,
    ),
    ("GET_ENTITY_MODEL", NAT_GET_ENTITY_MODEL),
    (
        "VI_GET_PLAYER_CHARACTER_HASH",
        NAT_VI_GET_PLAYER_CHARACTER_HASH,
    ),
    ("DECOR_EXIST_ON", NAT_DECOR_EXIST_ON),
    ("DECOR_GET_INT", NAT_DECOR_GET_INT),
    ("DECOR_SET_INT", NAT_DECOR_SET_INT),
    ("DECOR_SET_BOOL", NAT_DECOR_SET_BOOL),
    ("NAT_GET_VEHICLE_RECORD", NAT_GET_VEHICLE_RECORD),
    ("NAT_SET_PERSONAL_VEHICLE", NAT_SET_PERSONAL_VEHICLE),
    ("NAT_REFRESH_PERSONAL_VEHICLE", NAT_REFRESH_PERSONAL_VEHICLE),
    ("NAT_ENABLE_PERSONAL_VEHICLE", NAT_ENABLE_PERSONAL_VEHICLE),
    ("DELETE_VEHICLE", NAT_DELETE_VEHICLE),
];

// ---------------------------------------------------------------------------
// Domain constants & hashes
// ---------------------------------------------------------------------------

pub const CHAR_JASON: u32 = 0x072B_3FF4;
pub const CHAR_LUCIA: u32 = 0xD058_819F;
pub const CHAR_NAT_JASON: u32 = 0x0D37_D8C8;
pub const CHAR_NAT_LUCIA: u32 = 0xD283_E361;

pub const PERSONAL_STORAGE_TYPE: u32 = 0x9D96_6C16;
pub const VEHICLE_META_TYPE: u32 = 0xDD24_5B9C;
pub const DECOR_CAR_ID: u32 = 0x45EE_BD7D;
pub const DECOR_OWNED: u32 = 0x05C8_8851;
pub const REASON_ADD: u32 = 0xBC94_03C8;
pub const REASON_DROP: u32 = 0x3B8F_078A;

const MAX_VEHICLE_SLOTS: usize = 40;
const MAX_GARAGES: usize = 64;
const TX_POLL_TIMEOUT: Duration = Duration::from_secs(3);

pub fn joaat(s: &str) -> u32 {
    let mut h: u32 = 0;
    for b in s.bytes() {
        h = h.wrapping_add(b.to_ascii_lowercase() as u32);
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}

pub fn slot_vehicle_hash(n: usize) -> u32 {
    joaat(&format!("slotid_vehicle_{n}"))
}

pub fn slot_vehicle_index(hash: u32) -> Option<usize> {
    (0..MAX_VEHICLE_SLOTS).find(|&n| slot_vehicle_hash(n) == hash)
}

pub fn garage_type_hash(n: usize) -> u32 {
    joaat(&format!("garage_{n}"))
}

pub fn garage_index(type_hash: u32) -> Option<usize> {
    (0..MAX_GARAGES).find(|&n| garage_type_hash(n) == type_hash)
}

pub fn vehicle_spec_hash(model_name: &str) -> u32 {
    joaat(&format!("vehiclespec_{model_name}_base_spec_item"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Character {
    Jason,
    Lucia,
}

impl Character {
    pub fn from_hash(h: u32) -> Option<Self> {
        match h {
            CHAR_JASON => Some(Self::Jason),
            CHAR_LUCIA => Some(Self::Lucia),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Jason => "Jason",
            Self::Lucia => "Lucia",
        }
    }

    pub fn char_hash(self) -> u32 {
        match self {
            Self::Jason => CHAR_JASON,
            Self::Lucia => CHAR_LUCIA,
        }
    }

    pub fn native_hash(self) -> u32 {
        match self {
            Self::Jason => CHAR_NAT_JASON,
            Self::Lucia => CHAR_NAT_LUCIA,
        }
    }

    pub fn default_slot_index(self) -> usize {
        match self {
            Self::Jason => 1,
            Self::Lucia => 2,
        }
    }
}

type CatalogEntry = (usize, &'static str, &'static str, Option<u64>);
const CATALOG: &[CatalogEntry] = include!("tabs/vehicles/catalog.in");

fn catalog_hash(entry: &CatalogEntry) -> u64 {
    entry
        .3
        .unwrap_or_else(|| crate::vehicle_preview::model_hash(entry.1))
}

pub fn lookup_model_by_hash(model_hash: u64) -> Option<(&'static str, &'static str, u32)> {
    CATALOG.iter().find_map(|entry| {
        (catalog_hash(entry) == model_hash).then(|| (entry.1, entry.2, vehicle_spec_hash(entry.1)))
    })
}

pub fn lookup_model_by_spec(spec_hash: u32) -> Option<(&'static str, &'static str)> {
    CATALOG
        .iter()
        .find_map(|entry| (vehicle_spec_hash(entry.1) == spec_hash).then_some((entry.1, entry.2)))
}

pub fn fmt_key(k: [u8; 16]) -> String {
    let lo = u64::from_le_bytes(k[0..8].try_into().unwrap());
    let hi = u64::from_le_bytes(k[8..16].try_into().unwrap());
    format!("{lo:016x}:{hi:016x}")
}

// ---------------------------------------------------------------------------
// Inventory snapshot & garage inspection
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InventoryItem {
    pub ptr: usize,
    pub key: [u8; 16],
    pub parent_ptr: usize,
    pub parent_key: Option<[u8; 16]>,
    pub item_type: u32,
    pub slot: u32,
    pub quantity: u64,
    pub flags: u8,
    pub is_vehicle_record: bool,
    pub meta: [u8; 0x38],
    /// Vehicle slot hashes (`slotid_vehicle_*`) permitted by this container's ItemSpec.
    pub allowed_vehicle_slots: Vec<u32>,
}

impl InventoryItem {
    pub fn active(&self) -> bool {
        self.flags & 1 != 0
    }

    pub fn meta_u32(&self, off: usize) -> u32 {
        u32::from_le_bytes(self.meta[off..off + 4].try_into().unwrap())
    }

    pub fn set_meta_u32(&mut self, off: usize, val: u32) {
        self.meta[off..off + 4].copy_from_slice(&val.to_le_bytes());
    }

    pub fn meta_char(&self) -> u32 {
        self.meta_u32(0x08)
    }

    pub fn meta_car_id(&self) -> u32 {
        self.meta_u32(0x0c)
    }

    pub fn meta_record(&self) -> u32 {
        self.meta_u32(0x18)
    }

    pub fn meta_loc_owner(&self) -> u32 {
        self.meta_u32(0x20)
    }

    pub fn model_label(&self) -> String {
        if let Some((model, title)) = lookup_model_by_spec(self.item_type) {
            format!("{title} ({model})")
        } else {
            format!("0x{:08x}", self.item_type)
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct InventorySnapshot {
    pub owner_ptr: usize,
    pub items: Vec<InventoryItem>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GarageSpot {
    pub garage_index: usize,
    pub garage_key: [u8; 16],
    pub slot: u32,
    pub slot_index: usize,
}

impl InventorySnapshot {
    pub fn personal_storage(&self) -> Option<&InventoryItem> {
        self.items
            .iter()
            .find(|it| it.item_type == PERSONAL_STORAGE_TYPE)
    }

    pub fn garages(&self) -> Vec<(usize, &InventoryItem)> {
        let mut out: Vec<_> = self
            .items
            .iter()
            .filter_map(|it| garage_index(it.item_type).map(|idx| (idx, it)))
            .collect();
        out.sort_by_key(|(idx, _)| *idx);
        out
    }

    pub fn children_of(&self, parent_key: [u8; 16]) -> Vec<&InventoryItem> {
        self.items
            .iter()
            .filter(|it| it.parent_key == Some(parent_key))
            .collect()
    }

    pub fn find_by_key(&self, key: [u8; 16]) -> Option<&InventoryItem> {
        self.items.iter().find(|it| it.key == key)
    }

    pub fn find_in_slot(&self, parent_key: [u8; 16], slot: u32) -> Option<&InventoryItem> {
        self.items
            .iter()
            .find(|it| it.parent_key == Some(parent_key) && it.slot == slot)
    }

    /// Active car record for `character` under personal storage.
    pub fn active_car_for(&self, character: Character) -> Option<&InventoryItem> {
        let storage = self.personal_storage()?;
        let children = self.children_of(storage.key);
        let ch = character.char_hash();
        // Prefer an active vehicle record whose metadata character matches.
        if let Some(it) = children
            .iter()
            .copied()
            .find(|it| it.is_vehicle_record && it.active() && it.meta_char() == ch)
        {
            return Some(it);
        }
        // Fallback: active vehicle record in the character's default personal slot.
        let default_slot = slot_vehicle_hash(character.default_slot_index());
        children
            .into_iter()
            .find(|it| it.is_vehicle_record && it.active() && it.slot == default_slot)
    }

    /// Usable parked slots of a garage container: spot 0 for a 1-spot garage,
    /// spots 1..n-1 for multi-spot garages (matching GTA VI 1.0.2.1 garage layout).
    pub fn usable_garage_slots(garage: &InventoryItem) -> Vec<(usize, u32)> {
        let mut indices: Vec<usize> = garage
            .allowed_vehicle_slots
            .iter()
            .filter_map(|&h| slot_vehicle_index(h))
            .collect();
        indices.sort_unstable();
        indices.dedup();
        if indices.len() <= 1 {
            indices
                .into_iter()
                .map(|idx| (idx, slot_vehicle_hash(idx)))
                .collect()
        } else {
            // Multi-car garages use spots 1..n-1 (spot 0 is reserved).
            indices
                .into_iter()
                .filter(|&idx| idx > 0)
                .map(|idx| (idx, slot_vehicle_hash(idx)))
                .collect()
        }
    }

    pub fn free_garage_spots(&self) -> Vec<GarageSpot> {
        let mut spots = Vec::new();
        for (g_idx, garage) in self.garages() {
            let occupied: HashSet<u32> = self
                .children_of(garage.key)
                .into_iter()
                .map(|c| c.slot)
                .collect();
            for (s_idx, s_hash) in Self::usable_garage_slots(garage) {
                if !occupied.contains(&s_hash) {
                    spots.push(GarageSpot {
                        garage_index: g_idx,
                        garage_key: garage.key,
                        slot: s_hash,
                        slot_index: s_idx,
                    });
                }
            }
        }
        spots
    }

    /// Pick the personal storage slot for a new active car when none exists yet:
    /// character's default slot (1 Jason / 2 Lucia) if free, else first free `slotid_vehicle_<n>`.
    pub fn pick_free_personal_slot(&self, character: Character) -> Option<(usize, u32)> {
        let storage = self.personal_storage()?;
        let occupied: HashSet<u32> = self
            .children_of(storage.key)
            .into_iter()
            .map(|c| c.slot)
            .collect();
        let preferred = character.default_slot_index();
        let pref_hash = slot_vehicle_hash(preferred);
        let allowed_ok = |h: u32| {
            storage.allowed_vehicle_slots.is_empty() || storage.allowed_vehicle_slots.contains(&h)
        };
        if !occupied.contains(&pref_hash) && allowed_ok(pref_hash) {
            return Some((preferred, pref_hash));
        }
        for idx in 0..MAX_VEHICLE_SLOTS {
            let h = slot_vehicle_hash(idx);
            if !occupied.contains(&h) && allowed_ok(h) {
                return Some((idx, h));
            }
        }
        None
    }

    pub fn all_used_car_ids(&self) -> Vec<u32> {
        self.items
            .iter()
            .filter(|it| it.is_vehicle_record)
            .map(|it| it.meta_car_id())
            .filter(|&id| id != 0)
            .collect()
    }
}

pub fn format_inspect_lines(char_hash: u32, snap: &InventorySnapshot) -> Vec<String> {
    let mut lines = Vec::new();
    let ch = Character::from_hash(char_hash);
    let ch_name = ch.map_or("Unknown", Character::name);
    let free_spots = snap.free_garage_spots();
    let garages = snap.garages();
    lines.push(format!(
        "Vehicles/Ownership inspect character={ch_name}(0x{char_hash:08x}) owner=0x{:x} items={} garages={} free_garage_spots={}",
        snap.owner_ptr,
        snap.items.len(),
        garages.len(),
        free_spots.len()
    ));

    if let Some(storage) = snap.personal_storage() {
        let active = ch.and_then(|c| snap.active_car_for(c));
        match active {
            Some(car) => {
                let parts = snap.children_of(car.key).len();
                lines.push(format!(
                    "Vehicles/Ownership inspect active_car slot={} type=0x{:08x} model={} active={} car_id=0x{:08x} char=0x{:08x} record=0x{:08x} loc=0x{:08x} parts={} key={}",
                    fmt_slot(car.slot),
                    car.item_type,
                    car.model_label(),
                    car.active(),
                    car.meta_car_id(),
                    car.meta_char(),
                    car.meta_record(),
                    car.meta_loc_owner(),
                    parts,
                    fmt_key(car.key),
                ));
            }
            None => lines.push("Vehicles/Ownership inspect active_car=none".into()),
        }
        for child in snap.children_of(storage.key) {
            if child.is_vehicle_record || slot_vehicle_index(child.slot).is_some() {
                lines.push(format!(
                    "Vehicles/Ownership inspect container=personal_storage slot={} type=0x{:08x} model={} active={} car_id=0x{:08x} char=0x{:08x} record=0x{:08x} flags=0x{:02x} key={}",
                    fmt_slot(child.slot),
                    child.item_type,
                    child.model_label(),
                    child.active(),
                    child.meta_car_id(),
                    child.meta_char(),
                    child.meta_record(),
                    child.flags,
                    fmt_key(child.key),
                ));
            }
        }
    } else {
        lines.push("Vehicles/Ownership inspect personal_storage=missing".into());
    }

    for (g_idx, garage) in garages {
        let usable = InventorySnapshot::usable_garage_slots(garage);
        let children = snap.children_of(garage.key);
        let occupied: HashSet<u32> = children.iter().map(|c| c.slot).collect();
        let g_free = usable
            .iter()
            .filter(|(_, h)| !occupied.contains(h))
            .count();
        lines.push(format!(
            "Vehicles/Ownership inspect garage=garage_{g_idx} spec_slots={} usable_spots={} occupied={} free={} key={}",
            garage.allowed_vehicle_slots.len(),
            usable.len(),
            children.len(),
            g_free,
            fmt_key(garage.key),
        ));
        for child in children {
            lines.push(format!(
                "Vehicles/Ownership inspect container=garage_{g_idx} slot={} type=0x{:08x} model={} active={} car_id=0x{:08x} char=0x{:08x} record=0x{:08x} flags=0x{:02x} parts={} key={}",
                fmt_slot(child.slot),
                child.item_type,
                child.model_label(),
                child.active(),
                child.meta_car_id(),
                child.meta_char(),
                child.meta_record(),
                child.flags,
                snap.children_of(child.key).len(),
                fmt_key(child.key),
            ));
        }
    }

    lines
}

fn fmt_slot(slot: u32) -> String {
    if let Some(i) = slot_vehicle_index(slot) {
        format!("slotid_vehicle_{i}(0x{slot:08x})")
    } else {
        format!("0x{slot:08x}")
    }
}

pub fn pick_unique_car_id(existing: Option<u32>, used_ids: &[u32]) -> u32 {
    if let Some(id) = existing
        && id != 0
        && !used_ids.contains(&id)
    {
        return id;
    }
    let mut candidate: u32 = 0x1000_0001;
    while candidate == 0 || used_ids.contains(&candidate) {
        candidate = candidate.wrapping_add(1);
    }
    candidate
}

// ---------------------------------------------------------------------------
// Mockable game backend trait & safe multi-step "Make It Mine" state machine
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct DrivenContext {
    pub veh: [u64; 2],
    pub character: Character,
    pub model_name: &'static str,
    pub model_title: &'static str,
    pub spec_type: u32,
    pub veh_record: u32,
    pub current_decor_car_id: Option<u32>,
    pub snapshot: InventorySnapshot,
}

pub trait OwnerBackend {
    fn read_driven_context(&mut self) -> Result<DrivenContext, String>;
    fn read_snapshot(&mut self) -> Result<InventorySnapshot, String>;
    fn begin_tx(&mut self, reason: u32) -> Result<usize, String>;
    fn add_item(
        &mut self,
        tx: usize,
        item_type: u32,
        parent_key: [u8; 16],
        slot: u32,
        reason: u32,
    ) -> Result<(), String>;
    fn drop_item(
        &mut self,
        tx: usize,
        item_key: [u8; 16],
        quantity: u64,
        item_type: u32,
        reason: u32,
    ) -> Result<(), String>;
    fn commit_tx(&mut self, tx: usize) -> Result<u32, String>;
    fn write_vehicle_meta(
        &mut self,
        item_ptr: usize,
        meta: &[u8; 0x38],
        active: bool,
    ) -> Result<(), String>;
    fn set_car_id_decor(&mut self, veh: [u64; 2], car_id: u32) -> Result<u32, String>;
    fn delete_street_copy(&mut self, current_veh: [u64; 2], old_car_id: u32) -> Result<usize, String>;
    fn finalize_vehicle(&mut self, char_nat: u32, veh: [u64; 2]) -> Result<(), String>;
    fn log_line(&mut self, line: String);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JobOutcome {
    InProgress,
    Succeeded(String),
    Failed(String),
}

#[derive(Clone, Debug)]
struct OldCarPlan {
    old_item: InventoryItem,
    old_parts: Vec<InventoryItem>,
    spot: GarageSpot,
}

#[derive(Clone, Debug)]
enum JobPhase {
    Init,
    WaitParkedCopy {
        ctx: DrivenContext,
        storage_key: [u8; 16],
        target_slot: u32,
        old: OldCarPlan,
        started: Instant,
    },
    WaitParkedParts {
        ctx: DrivenContext,
        storage_key: [u8; 16],
        target_slot: u32,
        old: OldCarPlan,
        parked_key: [u8; 16],
        started: Instant,
    },
    VerifyParkedAndDrop {
        ctx: DrivenContext,
        storage_key: [u8; 16],
        target_slot: u32,
        old: OldCarPlan,
        parked_key: [u8; 16],
    },
    WaitOldDropped {
        ctx: DrivenContext,
        storage_key: [u8; 16],
        target_slot: u32,
        old_key: [u8; 16],
        old_car_id: u32,
        started: Instant,
    },
    CreateNewActive {
        ctx: DrivenContext,
        storage_key: [u8; 16],
        target_slot: u32,
        old_car_id: u32,
    },
    WaitNewActive {
        ctx: DrivenContext,
        storage_key: [u8; 16],
        target_slot: u32,
        old_car_id: u32,
        new_car_id: u32,
        pre_existing_keys: HashSet<[u8; 16]>,
        started: Instant,
    },
    Done,
}

pub struct MakeItMineJob {
    phase: JobPhase,
}

impl MakeItMineJob {
    pub fn new() -> Self {
        Self {
            phase: JobPhase::Init,
        }
    }

    pub fn is_done(&self) -> bool {
        matches!(self.phase, JobPhase::Done)
    }

    pub fn step(&mut self, backend: &mut dyn OwnerBackend, now: Instant) -> JobOutcome {
        let phase = std::mem::replace(&mut self.phase, JobPhase::Done);
        match phase {
            JobPhase::Init => self.step_init(backend, now),
            JobPhase::WaitParkedCopy {
                ctx,
                storage_key,
                target_slot,
                old,
                started,
            } => self.step_wait_parked_copy(backend, now, ctx, storage_key, target_slot, old, started),
            JobPhase::WaitParkedParts {
                ctx,
                storage_key,
                target_slot,
                old,
                parked_key,
                started,
            } => self.step_wait_parked_parts(
                backend,
                now,
                ctx,
                storage_key,
                target_slot,
                old,
                parked_key,
                started,
            ),
            JobPhase::VerifyParkedAndDrop {
                ctx,
                storage_key,
                target_slot,
                old,
                parked_key,
            } => self.step_verify_and_drop(
                backend,
                now,
                ctx,
                storage_key,
                target_slot,
                old,
                parked_key,
            ),
            JobPhase::WaitOldDropped {
                ctx,
                storage_key,
                target_slot,
                old_key,
                old_car_id,
                started,
            } => self.step_wait_old_dropped(
                backend,
                now,
                ctx,
                storage_key,
                target_slot,
                old_key,
                old_car_id,
                started,
            ),
            JobPhase::CreateNewActive {
                ctx,
                storage_key,
                target_slot,
                old_car_id,
            } => self.step_create_new_active(backend, now, ctx, storage_key, target_slot, old_car_id),
            JobPhase::WaitNewActive {
                ctx,
                storage_key,
                target_slot,
                old_car_id,
                new_car_id,
                pre_existing_keys,
                started,
            } => self.step_wait_new_active(
                backend,
                now,
                ctx,
                storage_key,
                target_slot,
                old_car_id,
                new_car_id,
                pre_existing_keys,
                started,
            ),
            JobPhase::Done => JobOutcome::Failed("job already completed".into()),
        }
    }

    fn fail(&mut self, backend: &mut dyn OwnerBackend, step: &str, msg: String) -> JobOutcome {
        backend.log_line(format!("Vehicles/Ownership step={step} result=failed ({msg})"));
        self.phase = JobPhase::Done;
        JobOutcome::Failed(msg)
    }

    fn step_init(&mut self, backend: &mut dyn OwnerBackend, now: Instant) -> JobOutcome {
        let ctx = match backend.read_driven_context() {
            Ok(c) => c,
            Err(e) => return self.fail(backend, "preflight", e),
        };
        let Some(storage) = ctx.snapshot.personal_storage().cloned() else {
            return self.fail(
                backend,
                "preflight",
                "personal storage container (0x9D966C16) not found".into(),
            );
        };
        let old_active = ctx.snapshot.active_car_for(ctx.character).cloned();

        if let Some(old_item) = old_active {
            if let Some(cur_id) = ctx.current_decor_car_id
                && cur_id != 0
                && cur_id == old_item.meta_car_id()
            {
                return self.fail(
                    backend,
                    "preflight",
                    format!("vehicle is already active personal car (car_id=0x{cur_id:08x})"),
                );
            }
            let free_spots = ctx.snapshot.free_garage_spots();
            let Some(spot) = free_spots.into_iter().next() else {
                return self.fail(
                    backend,
                    "preflight",
                    "no free garage spot to park existing active car; nothing changed (hint: Make It Mine needs a free garage slot to park the current active personal car)".into(),
                );
            };
            let old_parts: Vec<InventoryItem> = ctx
                .snapshot
                .children_of(old_item.key)
                .into_iter()
                .cloned()
                .collect();
            let target_slot = old_item.slot;
            backend.log_line(format!(
                "Vehicles/Ownership step=preflight character={} veh=0x{:x}:0x{:x} model={} spec=0x{:08x} record=0x{:08x} old_active={} old_parts={} park_target=garage_{}/slot_{}",
                ctx.character.name(),
                ctx.veh[0],
                ctx.veh[1],
                ctx.model_name,
                ctx.spec_type,
                ctx.veh_record,
                fmt_key(old_item.key),
                old_parts.len(),
                spot.garage_index,
                spot.slot_index,
            ));

            // Phase 1: create parked copy FIRST before dropping anything.
            let tx = match backend.begin_tx(REASON_ADD) {
                Ok(t) => t,
                Err(e) => return self.fail(backend, "park_copy_begin", e),
            };
            if let Err(e) = backend.add_item(
                tx,
                old_item.item_type,
                spot.garage_key,
                spot.slot,
                REASON_ADD,
            ) {
                return self.fail(
                    backend,
                    "park_copy_add",
                    format!("{e} (tx=0x{tx:x}, old_key={})", fmt_key(old_item.key)),
                );
            }
            let tx_id = match backend.commit_tx(tx) {
                Ok(id) => id,
                Err(e) => {
                    return self.fail(
                        backend,
                        "park_copy_commit",
                        format!("{e} (old_key={})", fmt_key(old_item.key)),
                    );
                }
            };
            backend.log_line(format!(
                "Vehicles/Ownership step=park_copy_commit tx_id=0x{tx_id:08x} garage=garage_{} slot=slotid_vehicle_{} type=0x{:08x} old_key={}",
                spot.garage_index,
                spot.slot_index,
                old_item.item_type,
                fmt_key(old_item.key),
            ));

            self.phase = JobPhase::WaitParkedCopy {
                ctx,
                storage_key: storage.key,
                target_slot,
                old: OldCarPlan {
                    old_item,
                    old_parts,
                    spot,
                },
                started: now,
            };
            JobOutcome::InProgress
        } else {
            // No active car exists -> no drop needed at all!
            let Some((slot_idx, target_slot)) = ctx.snapshot.pick_free_personal_slot(ctx.character)
            else {
                return self.fail(
                    backend,
                    "preflight",
                    "no free personal vehicle slot under personal storage; nothing changed".into(),
                );
            };
            backend.log_line(format!(
                "Vehicles/Ownership step=preflight character={} veh=0x{:x}:0x{:x} model={} spec=0x{:08x} record=0x{:08x} old_active=none target_slot=slotid_vehicle_{slot_idx} path=no_drop",
                ctx.character.name(),
                ctx.veh[0],
                ctx.veh[1],
                ctx.model_name,
                ctx.spec_type,
                ctx.veh_record,
            ));
            self.step_create_new_active(backend, now, ctx, storage.key, target_slot, 0)
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn step_wait_parked_copy(
        &mut self,
        backend: &mut dyn OwnerBackend,
        now: Instant,
        ctx: DrivenContext,
        storage_key: [u8; 16],
        target_slot: u32,
        old: OldCarPlan,
        started: Instant,
    ) -> JobOutcome {
        let snap = match backend.read_snapshot() {
            Ok(s) => s,
            Err(e) => return self.fail(backend, "park_copy_readback", e),
        };
        let found = snap
            .find_in_slot(old.spot.garage_key, old.spot.slot)
            .filter(|it| it.item_type == old.old_item.item_type && it.key != old.old_item.key)
            .cloned();

        let Some(parked) = found else {
            if now.saturating_duration_since(started) >= TX_POLL_TIMEOUT {
                return self.fail(
                    backend,
                    "park_copy_readback",
                    format!(
                        "timed out waiting for parked copy in garage_{}/slot_{}; old car {} was NOT dropped",
                        old.spot.garage_index,
                        old.spot.slot_index,
                        fmt_key(old.old_item.key)
                    ),
                );
            }
            self.phase = JobPhase::WaitParkedCopy {
                ctx,
                storage_key,
                target_slot,
                old,
                started,
            };
            return JobOutcome::InProgress;
        };

        if let Err(e) = backend.write_vehicle_meta(parked.ptr, &old.old_item.meta, false) {
            return self.fail(
                backend,
                "park_copy_meta",
                format!(
                    "{e} (parked_key={}, old_key={} NOT dropped)",
                    fmt_key(parked.key),
                    fmt_key(old.old_item.key)
                ),
            );
        }
        backend.log_line(format!(
            "Vehicles/Ownership step=park_copy_meta parked_key={} ptr=0x{:x} active=false car_id=0x{:08x}",
            fmt_key(parked.key),
            parked.ptr,
            old.old_item.meta_car_id(),
        ));

        if old.old_parts.is_empty() {
            return self.step_verify_and_drop(
                backend,
                now,
                ctx,
                storage_key,
                target_slot,
                old,
                parked.key,
            );
        }

        let tx = match backend.begin_tx(REASON_ADD) {
            Ok(t) => t,
            Err(e) => {
                return self.fail(
                    backend,
                    "park_parts_begin",
                    format!(
                        "{e} (parked_key={}, old_key={} NOT dropped)",
                        fmt_key(parked.key),
                        fmt_key(old.old_item.key)
                    ),
                );
            }
        };
        for part in &old.old_parts {
            if let Err(e) =
                backend.add_item(tx, part.item_type, parked.key, part.slot, REASON_ADD)
            {
                return self.fail(
                    backend,
                    "park_parts_add",
                    format!(
                        "{e} (part_type=0x{:08x} slot=0x{:08x}, old_key={} NOT dropped)",
                        part.item_type,
                        part.slot,
                        fmt_key(old.old_item.key)
                    ),
                );
            }
        }
        let tx_id = match backend.commit_tx(tx) {
            Ok(id) => id,
            Err(e) => {
                return self.fail(
                    backend,
                    "park_parts_commit",
                    format!(
                        "{e} (parked_key={}, old_key={} NOT dropped)",
                        fmt_key(parked.key),
                        fmt_key(old.old_item.key)
                    ),
                );
            }
        };
        backend.log_line(format!(
            "Vehicles/Ownership step=park_parts_commit tx_id=0x{tx_id:08x} parked_key={} parts={}",
            fmt_key(parked.key),
            old.old_parts.len(),
        ));

        self.phase = JobPhase::WaitParkedParts {
            ctx,
            storage_key,
            target_slot,
            old,
            parked_key: parked.key,
            started: now,
        };
        JobOutcome::InProgress
    }

    #[allow(clippy::too_many_arguments)]
    fn step_wait_parked_parts(
        &mut self,
        backend: &mut dyn OwnerBackend,
        now: Instant,
        ctx: DrivenContext,
        storage_key: [u8; 16],
        target_slot: u32,
        old: OldCarPlan,
        parked_key: [u8; 16],
        started: Instant,
    ) -> JobOutcome {
        let snap = match backend.read_snapshot() {
            Ok(s) => s,
            Err(e) => return self.fail(backend, "park_parts_readback", e),
        };
        let copied_parts = snap.children_of(parked_key);
        let all_present = old.old_parts.iter().all(|orig| {
            copied_parts
                .iter()
                .any(|c| c.item_type == orig.item_type && c.slot == orig.slot)
        });
        if !all_present {
            if now.saturating_duration_since(started) >= TX_POLL_TIMEOUT {
                return self.fail(
                    backend,
                    "park_parts_readback",
                    format!(
                        "timed out waiting for {}/{} copied parts under {}; old car {} was NOT dropped",
                        copied_parts.len(),
                        old.old_parts.len(),
                        fmt_key(parked_key),
                        fmt_key(old.old_item.key)
                    ),
                );
            }
            self.phase = JobPhase::WaitParkedParts {
                ctx,
                storage_key,
                target_slot,
                old,
                parked_key,
                started,
            };
            return JobOutcome::InProgress;
        }
        self.step_verify_and_drop(
            backend,
            now,
            ctx,
            storage_key,
            target_slot,
            old,
            parked_key,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn step_verify_and_drop(
        &mut self,
        backend: &mut dyn OwnerBackend,
        now: Instant,
        ctx: DrivenContext,
        storage_key: [u8; 16],
        target_slot: u32,
        old: OldCarPlan,
        parked_key: [u8; 16],
    ) -> JobOutcome {
        // Mandatory full readback verification BEFORE any drop is ever issued.
        let snap = match backend.read_snapshot() {
            Ok(s) => s,
            Err(e) => return self.fail(backend, "park_verify_readback", e),
        };
        let Some(parked) = snap.find_by_key(parked_key) else {
            return self.fail(
                backend,
                "park_verify_readback",
                format!(
                    "parked copy {} missing on readback; old car {} NOT dropped",
                    fmt_key(parked_key),
                    fmt_key(old.old_item.key)
                ),
            );
        };
        let copied_parts = snap.children_of(parked_key);
        let parts_ok = old.old_parts.iter().all(|orig| {
            copied_parts
                .iter()
                .any(|c| c.item_type == orig.item_type && c.slot == orig.slot)
        });
        let meta_ok = parked.parent_key == Some(old.spot.garage_key)
            && parked.slot == old.spot.slot
            && parked.item_type == old.old_item.item_type
            && parked.meta == old.old_item.meta
            && !parked.active();

        if !meta_ok || !parts_ok {
            return self.fail(
                backend,
                "park_verify_readback",
                format!(
                    "parked copy {} failed verification (meta_ok={meta_ok} parts_ok={parts_ok}); old car {} NOT dropped",
                    fmt_key(parked_key),
                    fmt_key(old.old_item.key)
                ),
            );
        }
        backend.log_line(format!(
            "Vehicles/Ownership step=park_verify_readback ok=true parked_key={} garage=garage_{} slot=slotid_vehicle_{} parts={}/{}",
            fmt_key(parked_key),
            old.spot.garage_index,
            old.spot.slot_index,
            copied_parts.len(),
            old.old_parts.len(),
        ));

        // Phase 2: Drop old active car's parts first, then old active car record.
        let tx = match backend.begin_tx(REASON_DROP) {
            Ok(t) => t,
            Err(e) => {
                return self.fail(
                    backend,
                    "drop_old_begin",
                    format!("{e} (parked_copy={} is safe)", fmt_key(parked_key)),
                );
            }
        };
        for part in &old.old_parts {
            if let Err(e) = backend.drop_item(
                tx,
                part.key,
                part.quantity.max(1),
                part.item_type,
                REASON_DROP,
            ) {
                return self.fail(
                    backend,
                    "drop_old_part",
                    format!(
                        "{e} (part_key={}, parked_copy={} is safe)",
                        fmt_key(part.key),
                        fmt_key(parked_key)
                    ),
                );
            }
        }
        if let Err(e) = backend.drop_item(
            tx,
            old.old_item.key,
            old.old_item.quantity.max(1),
            old.old_item.item_type,
            REASON_DROP,
        ) {
            return self.fail(
                backend,
                "drop_old_car",
                format!(
                    "{e} (old_key={}, parked_copy={} is safe)",
                    fmt_key(old.old_item.key),
                    fmt_key(parked_key)
                ),
            );
        }
        let tx_id = match backend.commit_tx(tx) {
            Ok(id) => id,
            Err(e) => {
                return self.fail(
                    backend,
                    "drop_old_commit",
                    format!(
                        "{e} (old_key={}, parked_copy={} is safe)",
                        fmt_key(old.old_item.key),
                        fmt_key(parked_key)
                    ),
                );
            }
        };
        backend.log_line(format!(
            "Vehicles/Ownership step=drop_old_commit tx_id=0x{tx_id:08x} old_key={} parts_dropped={} parked_backup={}",
            fmt_key(old.old_item.key),
            old.old_parts.len(),
            fmt_key(parked_key),
        ));

        self.phase = JobPhase::WaitOldDropped {
            ctx,
            storage_key,
            target_slot,
            old_key: old.old_item.key,
            old_car_id: old.old_item.meta_car_id(),
            started: now,
        };
        JobOutcome::InProgress
    }

    #[allow(clippy::too_many_arguments)]
    fn step_wait_old_dropped(
        &mut self,
        backend: &mut dyn OwnerBackend,
        now: Instant,
        ctx: DrivenContext,
        storage_key: [u8; 16],
        target_slot: u32,
        old_key: [u8; 16],
        old_car_id: u32,
        started: Instant,
    ) -> JobOutcome {
        let snap = match backend.read_snapshot() {
            Ok(s) => s,
            Err(e) => return self.fail(backend, "drop_old_readback", e),
        };
        if snap.find_by_key(old_key).is_some() {
            if now.saturating_duration_since(started) >= TX_POLL_TIMEOUT {
                return self.fail(
                    backend,
                    "drop_old_readback",
                    format!(
                        "timed out waiting for old_key={} to clear; parked copy remains in garage",
                        fmt_key(old_key)
                    ),
                );
            }
            self.phase = JobPhase::WaitOldDropped {
                ctx,
                storage_key,
                target_slot,
                old_key,
                old_car_id,
                started,
            };
            return JobOutcome::InProgress;
        }
        backend.log_line(format!(
            "Vehicles/Ownership step=drop_old_readback cleared=true old_key={}",
            fmt_key(old_key)
        ));
        self.step_create_new_active(backend, now, ctx, storage_key, target_slot, old_car_id)
    }

    fn step_create_new_active(
        &mut self,
        backend: &mut dyn OwnerBackend,
        now: Instant,
        ctx: DrivenContext,
        storage_key: [u8; 16],
        target_slot: u32,
        old_car_id: u32,
    ) -> JobOutcome {
        let snap = match backend.read_snapshot() {
            Ok(s) => s,
            Err(e) => return self.fail(backend, "new_active_snapshot", e),
        };
        let pre_existing_keys: HashSet<[u8; 16]> = snap.items.iter().map(|it| it.key).collect();
        let used_ids = snap.all_used_car_ids();
        let desired_id = pick_unique_car_id(ctx.current_decor_car_id, &used_ids);
        let new_car_id = match backend.set_car_id_decor(ctx.veh, desired_id) {
            Ok(id) => id,
            Err(e) => return self.fail(backend, "decor_car_id", e),
        };
        backend.log_line(format!(
            "Vehicles/Ownership step=decor_car_id veh=0x{:x}:0x{:x} car_id=0x{new_car_id:08x}",
            ctx.veh[0], ctx.veh[1]
        ));

        let tx = match backend.begin_tx(REASON_ADD) {
            Ok(t) => t,
            Err(e) => return self.fail(backend, "new_active_begin", e),
        };
        if let Err(e) =
            backend.add_item(tx, ctx.spec_type, storage_key, target_slot, REASON_ADD)
        {
            return self.fail(backend, "new_active_add", e);
        }
        let tx_id = match backend.commit_tx(tx) {
            Ok(id) => id,
            Err(e) => return self.fail(backend, "new_active_commit", e),
        };
        backend.log_line(format!(
            "Vehicles/Ownership step=new_active_commit tx_id=0x{tx_id:08x} slot={} spec=0x{:08x} model={}",
            fmt_slot(target_slot),
            ctx.spec_type,
            ctx.model_name,
        ));

        self.phase = JobPhase::WaitNewActive {
            ctx,
            storage_key,
            target_slot,
            old_car_id,
            new_car_id,
            pre_existing_keys,
            started: now,
        };
        JobOutcome::InProgress
    }

    #[allow(clippy::too_many_arguments)]
    fn step_wait_new_active(
        &mut self,
        backend: &mut dyn OwnerBackend,
        now: Instant,
        ctx: DrivenContext,
        storage_key: [u8; 16],
        target_slot: u32,
        old_car_id: u32,
        new_car_id: u32,
        pre_existing_keys: HashSet<[u8; 16]>,
        started: Instant,
    ) -> JobOutcome {
        let snap = match backend.read_snapshot() {
            Ok(s) => s,
            Err(e) => return self.fail(backend, "new_active_readback", e),
        };
        let found = snap
            .find_in_slot(storage_key, target_slot)
            .filter(|it| it.item_type == ctx.spec_type && !pre_existing_keys.contains(&it.key))
            .cloned();

        let Some(mut new_item) = found else {
            if now.saturating_duration_since(started) >= TX_POLL_TIMEOUT {
                return self.fail(
                    backend,
                    "new_active_readback",
                    format!(
                        "timed out waiting for new active record in {}",
                        fmt_slot(target_slot)
                    ),
                );
            }
            self.phase = JobPhase::WaitNewActive {
                ctx,
                storage_key,
                target_slot,
                old_car_id,
                new_car_id,
                pre_existing_keys,
                started,
            };
            return JobOutcome::InProgress;
        };

        new_item.set_meta_u32(0x08, ctx.character.char_hash());
        new_item.set_meta_u32(0x0c, new_car_id);
        new_item.set_meta_u32(0x18, ctx.veh_record);

        if let Err(e) = backend.write_vehicle_meta(new_item.ptr, &new_item.meta, true) {
            return self.fail(
                backend,
                "new_active_meta",
                format!("{e} (new_key={})", fmt_key(new_item.key)),
            );
        }

        // Read back the written record to verify persistence fields before finalizing natives.
        let verify = match backend.read_snapshot() {
            Ok(s) => s,
            Err(e) => return self.fail(backend, "new_active_verify", e),
        };
        let verified = verify.find_by_key(new_item.key).is_some_and(|it| {
            it.active()
                && it.meta_char() == ctx.character.char_hash()
                && it.meta_car_id() == new_car_id
                && it.meta_record() == ctx.veh_record
        });
        if !verified {
            return self.fail(
                backend,
                "new_active_verify",
                format!(
                    "readback mismatch on new active record {}",
                    fmt_key(new_item.key)
                ),
            );
        }
        backend.log_line(format!(
            "Vehicles/Ownership step=new_active_verify ok=true new_key={} active=true char=0x{:08x} car_id=0x{new_car_id:08x} record=0x{:08x}",
            fmt_key(new_item.key),
            ctx.character.char_hash(),
            ctx.veh_record,
        ));

        if old_car_id != 0 {
            match backend.delete_street_copy(ctx.veh, old_car_id) {
                Ok(n) => backend.log_line(format!(
                    "Vehicles/Ownership step=cleanup_street old_car_id=0x{old_car_id:08x} deleted={n}"
                )),
                Err(e) => backend.log_line(format!(
                    "Vehicles/Ownership step=cleanup_street old_car_id=0x{old_car_id:08x} skipped ({e})"
                )),
            }
        }

        if let Err(e) = backend.finalize_vehicle(ctx.character.native_hash(), ctx.veh) {
            return self.fail(backend, "finalize_natives", e);
        }
        backend.log_line(format!(
            "Vehicles/Ownership step=finalize_natives ok=true character={} veh=0x{:x}:0x{:x} model={} new_key={}",
            ctx.character.name(),
            ctx.veh[0],
            ctx.veh[1],
            ctx.model_title,
            fmt_key(new_item.key),
        ));

        self.phase = JobPhase::Done;
        JobOutcome::Succeeded(format!(
            "{} owned by {} (key={})",
            ctx.model_title,
            ctx.character.name(),
            fmt_key(new_item.key)
        ))
    }
}

// ---------------------------------------------------------------------------
// Live game backend (runs only on the ViceHook script fiber)
// ---------------------------------------------------------------------------

#[repr(C, align(16))]
struct TxRequest([u8; 0x240]);

#[repr(C, align(16))]
struct DropOp([u8; 0x40]);

struct LiveBackend;

impl LiveBackend {
    unsafe fn resolve_player_inventory_owner() -> Result<usize, String> {
        let ped = call_native(NAT_PLAYER_PED_ID, &[])
            .filter(|p| p[0] != 0 || p[1] != 0)
            .ok_or_else(|| "PLAYER_PED_ID failed".to_string())?;
        let resolve: unsafe extern "C" fn(&[u64; 2]) -> usize = std::mem::transmute(
            RESOLVE_ENTITY
                .checked()
                .ok_or_else(|| "RESOLVE_ENTITY fingerprint mismatch".to_string())?,
        );
        let ped_ptr = resolve(&ped);
        if read_bytes::<8>(ped_ptr).is_none() {
            return Err("player ped pointer unreadable".into());
        }
        let ped_id = read_u32(ped_ptr + 0x9c).ok_or_else(|| "ped internal id unreadable".to_string())?;
        if ped_id & 0x1_ffff == 0x1_ffff {
            return Err(format!("invalid ped internal id 0x{ped_id:08x}"));
        }
        let inv_fn: unsafe extern "C" fn(u32) -> usize = std::mem::transmute(
            INV_OWNER
                .checked()
                .ok_or_else(|| "INV_OWNER fingerprint mismatch".to_string())?,
        );
        let owner = inv_fn(ped_id);
        if read_bytes::<0x18>(owner).is_none() {
            return Err(format!("inventory owner unreadable for ped_id=0x{ped_id:08x}"));
        }
        Ok(owner)
    }

    unsafe fn read_inventory_snapshot_live() -> Result<InventorySnapshot, String> {
        let owner = Self::resolve_player_inventory_owner()?;
        let table = read_ptr(owner + 0x10).ok_or_else(|| "inventory table pointer null/unreadable".to_string())?;
        let group_count = read_u32(table + 0x60).ok_or_else(|| "table group_count unreadable".to_string())?;
        let groups_ptr = read_ptr(table + 0x68).ok_or_else(|| "table groups_ptr null/unreadable".to_string())?;
        if group_count == 0 || group_count > 4096 {
            return Err(format!("unexpected inventory group_count={group_count}"));
        }

        let base = crate::sound::game_base();
        let meta_vtable_va = base.wrapping_add(RVA_VEHICLE_META_VTABLE);
        let mut items = Vec::new();
        let mut seen = HashSet::new();

        for g in 0..group_count as usize {
            let group_addr = groups_ptr + g * 0x190;
            let Some(ctrl) = read_bytes::<16>(group_addr) else {
                continue;
            };
            for slot_i in 0..16 {
                if ctrl[slot_i] & 0x80 != 0 {
                    continue;
                }
                let entry_addr = group_addr + 0x10 + slot_i * 0x18;
                let Some(item_ptr) = read_ptr(entry_addr + 0x10) else {
                    continue;
                };
                if !seen.insert(item_ptr) {
                    continue;
                }
                let Some(key) = read_bytes::<16>(item_ptr + 0x20) else {
                    continue;
                };
                if key == [0u8; 16] {
                    continue;
                }
                let quantity = read_u64(item_ptr + 0x18).unwrap_or(0);
                let parent_ptr = read_ptr(item_ptr + 0x30).unwrap_or(0);
                let parent_key = if parent_ptr != 0 {
                    read_bytes::<16>(parent_ptr + 0x20).filter(|&k| k != [0u8; 16])
                } else {
                    None
                };
                let item_def = read_ptr(item_ptr + 0x38).unwrap_or(0);
                let item_type = if item_def != 0 {
                    read_u32(item_def + 0x08).unwrap_or(0)
                } else {
                    0
                };
                let slot = read_u32(item_ptr + 0x40).unwrap_or(0);
                let flags = read_u8(item_ptr + 0x44).unwrap_or(0);

                // Verify embedded VehicleMeta vtable at +0x48 before reading +0x50..+0x88.
                let has_veh_meta = read_u64(item_ptr + 0x48)
                    .is_some_and(|vt| vt as usize == meta_vtable_va)
                    || (item_def != 0
                        && read_u32(item_def + 0x10) == Some(VEHICLE_META_TYPE));
                let meta = if has_veh_meta {
                    read_bytes::<0x38>(item_ptr + 0x50).unwrap_or([0u8; 0x38])
                } else {
                    [0u8; 0x38]
                };

                // For personal storage and garage containers, read allowed slotid_vehicle_* hashes
                // from ItemSpec (item_def + 0x00 -> count u16 at +0x30, u32 array at +0x28).
                let mut allowed_vehicle_slots = Vec::new();
                if item_def != 0
                    && (item_type == PERSONAL_STORAGE_TYPE || garage_index(item_type).is_some())
                    && let Some(item_spec) = read_ptr(item_def)
                    && let Some(slot_count) = read_u16(item_spec + 0x30)
                    && slot_count > 0
                    && slot_count <= 256
                    && let Some(slots_ptr) = read_ptr(item_spec + 0x28)
                {
                    for idx in 0..slot_count as usize {
                        if let Some(h) = read_u32(slots_ptr + idx * 4)
                            && slot_vehicle_index(h).is_some()
                        {
                            allowed_vehicle_slots.push(h);
                        }
                    }
                }

                items.push(InventoryItem {
                    ptr: item_ptr,
                    key,
                    parent_ptr,
                    parent_key,
                    item_type,
                    slot,
                    quantity,
                    flags,
                    is_vehicle_record: has_veh_meta,
                    meta,
                    allowed_vehicle_slots,
                });
            }
        }

        Ok(InventorySnapshot {
            owner_ptr: owner,
            items,
        })
    }

    unsafe fn verify_spec_type_in_item_db(spec_type: u32) -> Result<(), String> {
        let base = crate::sound::game_base();
        REQ_FILL_TAIL
            .checked()
            .ok_or_else(|| "REQ_FILL_TAIL fingerprint mismatch".to_string())?;
        let lookup: unsafe extern "C" fn(usize, u32) -> usize = std::mem::transmute(
            ITEM_TYPE_LOOKUP
                .checked()
                .ok_or_else(|| "ITEM_TYPE_LOOKUP fingerprint mismatch".to_string())?,
        );
        let item_db = read_ptr(base + RVA_ITEM_DB)
            .ok_or_else(|| "item DB pointer null/unreadable".to_string())?;
        let def = lookup(item_db, spec_type);
        if def == 0 || read_bytes::<0x18>(def).is_none() {
            return Err(format!(
                "vehiclespec item 0x{spec_type:08x} not found in game item catalog"
            ));
        }
        let meta_type = read_u32(def + 0x10).unwrap_or(0);
        if meta_type != VEHICLE_META_TYPE {
            return Err(format!(
                "item 0x{spec_type:08x} is not a vehicle record type (meta=0x{meta_type:08x})"
            ));
        }
        Ok(())
    }
}

impl OwnerBackend for LiveBackend {
    fn read_driven_context(&mut self) -> Result<DrivenContext, String> {
        unsafe {
            let ped = call_native(NAT_PLAYER_PED_ID, &[])
                .filter(|p| p[0] != 0 || p[1] != 0)
                .ok_or_else(|| "player ped unavailable".to_string())?;
            let Some(veh) = current_vehicle() else {
                return Err("player is on foot; enter a vehicle as driver first".into());
            };
            let driver = call_native(NAT_GET_PED_IN_VEHICLE_SEAT, &[veh[0], veh[1], u64::MAX])
                .ok_or_else(|| "GET_PED_IN_VEHICLE_SEAT failed".to_string())?;
            if driver != ped {
                return Err("must be in the driver seat".into());
            }
            let is_mission = call_native(NAT_IS_ENTITY_A_MISSION_ENTITY, &[veh[0], veh[1]])
                .ok_or_else(|| "IS_ENTITY_A_MISSION_ENTITY failed".to_string())?;
            if super::mission_vehicle_blocked(&veh, is_mission[0] as u8 != 0) {
                return Err("mission vehicle refused".into());
            }

            let char_raw = call_native(NAT_VI_GET_PLAYER_CHARACTER_HASH, &[0])
                .ok_or_else(|| "VI_GET_PLAYER_CHARACTER_HASH failed".to_string())?[0]
                as u32;
            let character = Character::from_hash(char_raw)
                .ok_or_else(|| format!("unsupported character hash 0x{char_raw:08x}"))?;

            let model_hash = call_native(NAT_GET_ENTITY_MODEL, &[veh[0], veh[1]])
                .ok_or_else(|| "GET_ENTITY_MODEL failed".to_string())?[0];
            let (model_name, model_title, spec_type) = lookup_model_by_hash(model_hash)
                .ok_or_else(|| format!("vehicle model 0x{model_hash:016x} not in catalog"))?;

            Self::verify_spec_type_in_item_db(spec_type)?;

            let veh_record = call_native(NAT_GET_VEHICLE_RECORD, &[veh[0], veh[1], 1])
                .ok_or_else(|| "NAT_GET_VEHICLE_RECORD failed".to_string())?[0]
                as u32;
            if veh_record == 0 {
                return Err("game returned empty vehicle record (0)".into());
            }

            let has_decor = call_native(NAT_DECOR_EXIST_ON, &[veh[0], veh[1], DECOR_CAR_ID as u64])
                .is_some_and(|r| r[0] as u8 != 0);
            let current_decor_car_id = if has_decor {
                call_native(NAT_DECOR_GET_INT, &[veh[0], veh[1], DECOR_CAR_ID as u64])
                    .map(|r| r[0] as u32)
                    .filter(|&id| id != 0)
            } else {
                None
            };

            let snapshot = Self::read_inventory_snapshot_live()?;
            Ok(DrivenContext {
                veh,
                character,
                model_name,
                model_title,
                spec_type,
                veh_record,
                current_decor_car_id,
                snapshot,
            })
        }
    }

    fn read_snapshot(&mut self) -> Result<InventorySnapshot, String> {
        unsafe { Self::read_inventory_snapshot_live() }
    }

    fn begin_tx(&mut self, reason: u32) -> Result<usize, String> {
        unsafe {
            let owner = Self::resolve_player_inventory_owner()?;
            let begin: unsafe extern "C" fn(usize, u32, u8, u32) -> usize = std::mem::transmute(
                TX_BEGIN
                    .checked()
                    .ok_or_else(|| "TX_BEGIN fingerprint mismatch".to_string())?,
            );
            let tx = begin(owner, reason, 0, 0);
            if tx == 0 {
                return Err(format!("TX_BEGIN returned null (reason=0x{reason:08x})"));
            }
            Ok(tx)
        }
    }

    fn add_item(
        &mut self,
        tx: usize,
        item_type: u32,
        parent_key: [u8; 16],
        slot: u32,
        reason: u32,
    ) -> Result<(), String> {
        unsafe {
            let fill: unsafe extern "C" fn(
                *mut u8,
                u32,
                u64,
                *const [u8; 16],
                u32,
                u8,
                u32,
                *mut [u8; 16],
                u64,
                u8,
            ) -> usize = std::mem::transmute(
                TX_REQ_FILL
                    .checked()
                    .ok_or_else(|| "TX_REQ_FILL fingerprint mismatch".to_string())?,
            );
            let add: unsafe extern "C" fn(usize, *const u8, u8) -> u8 = std::mem::transmute(
                TX_ADD_ITEM
                    .checked()
                    .ok_or_else(|| "TX_ADD_ITEM fingerprint mismatch".to_string())?,
            );
            let end: unsafe extern "C" fn(*mut u8) = std::mem::transmute(
                TX_REQ_END
                    .checked()
                    .ok_or_else(|| "TX_REQ_END fingerprint mismatch".to_string())?,
            );

            let mut req = TxRequest([0u8; 0x240]);
            let mut out_guid = [0u8; 16];
            fill(
                req.0.as_mut_ptr(),
                item_type,
                1,
                &parent_key,
                slot,
                0,
                reason,
                &mut out_guid,
                0,
                1,
            );
            let ok = add(tx, req.0.as_ptr(), 0);
            end(req.0.as_mut_ptr());
            if ok == 0 {
                return Err(format!(
                    "TX_ADD_ITEM rejected type=0x{item_type:08x} slot=0x{slot:08x}"
                ));
            }
            Ok(())
        }
    }

    fn drop_item(
        &mut self,
        tx: usize,
        item_key: [u8; 16],
        quantity: u64,
        item_type: u32,
        reason: u32,
    ) -> Result<(), String> {
        unsafe {
            let drop_fn: unsafe extern "C" fn(usize, *const u8, u8) -> u8 = std::mem::transmute(
                TX_DROP_OP
                    .checked()
                    .ok_or_else(|| "TX_DROP_OP fingerprint mismatch".to_string())?,
            );
            let mut op = DropOp([0u8; 0x40]);
            op.0[0x10..0x14].copy_from_slice(&reason.to_le_bytes());
            op.0[0x18..0x28].copy_from_slice(&item_key);
            op.0[0x28..0x30].copy_from_slice(&quantity.to_le_bytes());
            op.0[0x30..0x34].copy_from_slice(&item_type.to_le_bytes());
            let ok = drop_fn(tx, op.0.as_ptr(), 0);
            if ok == 0 {
                return Err(format!(
                    "TX_DROP_OP rejected key={} type=0x{item_type:08x}",
                    fmt_key(item_key)
                ));
            }
            Ok(())
        }
    }

    fn commit_tx(&mut self, mut tx: usize) -> Result<u32, String> {
        unsafe {
            let owner = Self::resolve_player_inventory_owner()?;
            let commit: unsafe extern "C" fn(usize, *mut u32, *mut usize) = std::mem::transmute(
                TX_COMMIT
                    .checked()
                    .ok_or_else(|| "TX_COMMIT fingerprint mismatch".to_string())?,
            );
            let base = crate::sound::game_base();
            let sentinel = read_u32(base + RVA_NO_TX_SENTINEL).unwrap_or(0);
            let mut out_id: u32 = sentinel;
            commit(owner, &mut out_id, &mut tx);
            if out_id == sentinel || tx == 0 {
                return Err(format!(
                    "TX_COMMIT failed (out_id=0x{out_id:08x} sentinel=0x{sentinel:08x})"
                ));
            }
            Ok(out_id)
        }
    }

    fn write_vehicle_meta(
        &mut self,
        item_ptr: usize,
        meta: &[u8; 0x38],
        active: bool,
    ) -> Result<(), String> {
        let base = crate::sound::game_base();
        let expected_vt = base.wrapping_add(RVA_VEHICLE_META_VTABLE);
        let actual_vt =
            read_u64(item_ptr + 0x48).ok_or_else(|| "item+0x48 unreadable".to_string())? as usize;
        if actual_vt != expected_vt {
            return Err(format!(
                "refusing metadata write: item+0x48 vtable 0x{actual_vt:x} != 0x{expected_vt:x}"
            ));
        }

        if !write_bytes_checked(item_ptr + 0x50, meta) {
            return Err(format!("WriteProcessMemory failed at item+0x50 (0x{item_ptr:x})"));
        }
        let readback_meta = read_bytes::<0x38>(item_ptr + 0x50)
            .ok_or_else(|| "metadata readback unreadable".to_string())?;
        if &readback_meta != meta {
            return Err("metadata readback mismatch".into());
        }

        let old_flags =
            read_u8(item_ptr + 0x44).ok_or_else(|| "item+0x44 flags unreadable".to_string())?;
        let new_flags = (old_flags & !1) | u8::from(active);
        if !write_bytes_checked(item_ptr + 0x44, &[new_flags]) {
            return Err(format!("WriteProcessMemory failed at item+0x44 (0x{item_ptr:x})"));
        }
        let readback_flags =
            read_u8(item_ptr + 0x44).ok_or_else(|| "flags readback unreadable".to_string())?;
        if readback_flags != new_flags {
            return Err(format!(
                "flags readback mismatch: got 0x{readback_flags:02x} expected 0x{new_flags:02x}"
            ));
        }
        Ok(())
    }

    fn set_car_id_decor(&mut self, veh: [u64; 2], car_id: u32) -> Result<u32, String> {
        unsafe {
            let ok = call_native(
                NAT_DECOR_SET_INT,
                &[veh[0], veh[1], DECOR_CAR_ID as u64, car_id as u64],
            )
            .is_some_and(|r| r[0] as u8 != 0);
            if !ok {
                return Err(format!("DECOR_SET_INT(0x{DECOR_CAR_ID:08x}, 0x{car_id:08x}) returned false"));
            }
            let readback = call_native(NAT_DECOR_GET_INT, &[veh[0], veh[1], DECOR_CAR_ID as u64])
                .map(|r| r[0] as u32)
                .ok_or_else(|| "DECOR_GET_INT readback failed".to_string())?;
            if readback != car_id {
                return Err(format!(
                    "DECOR_GET_INT mismatch: got 0x{readback:08x} expected 0x{car_id:08x}"
                ));
            }
            Ok(readback)
        }
    }

    fn delete_street_copy(&mut self, current_veh: [u64; 2], old_car_id: u32) -> Result<usize, String> {
        unsafe {
            VEH_POOL_REF
                .checked()
                .ok_or_else(|| "VEH_POOL_REF fingerprint mismatch".to_string())?;
            let to_ref: unsafe extern "C" fn(usize, *mut [u64; 2], u32) = std::mem::transmute(
                ENTITY_TO_REF
                    .checked()
                    .ok_or_else(|| "ENTITY_TO_REF fingerprint mismatch".to_string())?,
            );
            let base = crate::sound::game_base();
            let pool = read_ptr(base + RVA_VEHICLE_POOL)
                .ok_or_else(|| "vehicle pool pointer unreadable".to_string())?;
            let storage = read_ptr(pool).ok_or_else(|| "pool storage unreadable".to_string())?;
            let slot_size = read_u32(pool + 0x08).ok_or_else(|| "pool slot_size unreadable".to_string())? as usize;
            let slot_count = read_u32(pool + 0x0c).ok_or_else(|| "pool slot_count unreadable".to_string())? as usize;
            let flags_ptr = read_ptr(pool + 0x28).ok_or_else(|| "pool flags unreadable".to_string())?;
            let mask = read_u32(pool + 0x30).ok_or_else(|| "pool mask unreadable".to_string())?;
            if slot_size == 0 || slot_size > 0x10000 || slot_count == 0 || slot_count > 16384 {
                return Err(format!("invalid pool geometry size={slot_size} count={slot_count}"));
            }

            let mut deleted = 0usize;
            for idx in 0..slot_count {
                let Some(flag) = read_u32(flags_ptr + idx * 4) else {
                    continue;
                };
                let used = if mask == 0 {
                    flag != 0
                } else {
                    (flag & mask) == mask
                };
                if !used {
                    continue;
                }
                let ent_ptr = storage + idx * slot_size;
                if read_bytes::<8>(ent_ptr).is_none() {
                    continue;
                }
                let mut r = [0u64; 2];
                to_ref(ent_ptr, &mut r, 2);
                if (r[0] == 0 && r[1] == 0) || r == current_veh || !entity_exists(r) {
                    continue;
                }
                if call_native(NAT_DECOR_EXIST_ON, &[r[0], r[1], DECOR_CAR_ID as u64])
                    .is_none_or(|v| v[0] as u8 == 0)
                {
                    continue;
                }
                let Some(decor_id) =
                    call_native(NAT_DECOR_GET_INT, &[r[0], r[1], DECOR_CAR_ID as u64])
                        .map(|v| v[0] as u32)
                else {
                    continue;
                };
                if decor_id != old_car_id {
                    continue;
                }
                let is_mission = call_native(NAT_IS_ENTITY_A_MISSION_ENTITY, &[r[0], r[1]])
                    .is_some_and(|v| v[0] as u8 != 0);
                if super::mission_vehicle_blocked(&r, is_mission) {
                    continue;
                }
                let mut target = r;
                let _ = call_native(NAT_DELETE_VEHICLE, &[(&mut target as *mut [u64; 2]) as u64]);
                deleted += 1;
            }
            Ok(deleted)
        }
    }

    fn finalize_vehicle(&mut self, char_nat: u32, veh: [u64; 2]) -> Result<(), String> {
        unsafe {
            let owned_ok = call_native(
                NAT_DECOR_SET_BOOL,
                &[veh[0], veh[1], DECOR_OWNED as u64, 1],
            )
            .is_some_and(|r| r[0] as u8 != 0);
            if !owned_ok {
                return Err(format!("DECOR_SET_BOOL(0x{DECOR_OWNED:08x}, true) failed"));
            }
            call_native(NAT_SET_PERSONAL_VEHICLE, &[char_nat as u64, veh[0], veh[1]])
                .ok_or_else(|| "NAT_SET_PERSONAL_VEHICLE failed".to_string())?;
            for mode in [9u64, 7, 8] {
                call_native(NAT_REFRESH_PERSONAL_VEHICLE, &[char_nat as u64, mode])
                    .ok_or_else(|| format!("NAT_REFRESH_PERSONAL_VEHICLE({mode}) failed"))?;
            }
            call_native(NAT_ENABLE_PERSONAL_VEHICLE, &[char_nat as u64, 1])
                .ok_or_else(|| "NAT_ENABLE_PERSONAL_VEHICLE failed".to_string())?;
            Ok(())
        }
    }

    fn log_line(&mut self, line: String) {
        log(line);
    }
}

// ---------------------------------------------------------------------------
// Module lifecycle & fiber integration (called from vehicle_garage.rs)
// ---------------------------------------------------------------------------

static INSPECT_OK: AtomicBool = AtomicBool::new(false);
static SAVE_OK: AtomicBool = AtomicBool::new(false);
static INSPECT_REQ: AtomicBool = AtomicBool::new(false);
static SAVE_REQ: AtomicBool = AtomicBool::new(false);
static ACTIVE_JOB: Mutex<Option<MakeItMineJob>> = Mutex::new(None);
static LAST_STATUS: Mutex<Option<&'static str>> = Mutex::new(None);

/// Maps a preflight/step failure message to the short in-menu status line.
pub fn failure_status(msg: &str) -> &'static str {
    if msg.contains("no free garage spot") || msg.contains("no free personal vehicle slot") {
        "Garage full: free a garage spot first"
    } else if msg.contains("on foot") || msg.contains("enter a vehicle") {
        "Get in a vehicle as driver first"
    } else if msg.contains("driver seat") {
        "Must be in the driver seat"
    } else if msg.contains("mission vehicle") {
        "Mission vehicle cannot be changed"
    } else if msg.contains("already active") {
        "Vehicle is already your active personal car"
    } else {
        "Make It Mine failed: see ModMenu.log"
    }
}

pub fn take_status() -> Option<&'static str> {
    LAST_STATUS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
}

pub fn inspect_available() -> bool {
    INSPECT_OK.load(Ordering::Acquire)
}

pub fn save_available() -> bool {
    SAVE_OK.load(Ordering::Acquire)
}

pub fn request_inspect() {
    if !inspect_available() {
        log("Vehicles/Ownership action=inspect result=unavailable");
        return;
    }
    log("Vehicles/Ownership action=inspect request=queued");
    INSPECT_REQ.store(true, Ordering::Release);
}

pub fn request_save() {
    if !save_available() {
        log("Vehicles/Ownership action=make_it_mine result=unavailable");
        return;
    }
    log("Vehicles/Ownership action=make_it_mine request=queued");
    SAVE_REQ.store(true, Ordering::Release);
}

pub(super) unsafe fn init() {
    if CAP_MASK.load(Ordering::Acquire) & CAP_BASE == 0 {
        INSPECT_OK.store(false, Ordering::Release);
        SAVE_OK.store(false, Ordering::Release);
        log("Vehicles/Ownership init inspect=false save=false reason=base_caps_missing");
        return;
    }

    let base = crate::sound::game_base();
    let inspect_bad_r = verify_routines(INSPECT_ROUTINES, base, read_bytes::<64>);
    let inspect_bad_n: Vec<&str> = INSPECT_NATIVES
        .iter()
        .filter(|(_, h)| !native_exists(*h))
        .map(|(n, _)| *n)
        .collect();
    let inspect_ok = inspect_bad_r.is_empty() && inspect_bad_n.is_empty();
    INSPECT_OK.store(inspect_ok, Ordering::Release);

    let save_bad_r = verify_routines(SAVE_ROUTINES, base, read_bytes::<64>);
    let save_bad_n: Vec<&str> = SAVE_NATIVES
        .iter()
        .filter(|(_, h)| !native_exists(*h))
        .map(|(n, _)| *n)
        .collect();
    let save_ok = save_bad_r.is_empty() && save_bad_n.is_empty();
    SAVE_OK.store(save_ok, Ordering::Release);

    if inspect_ok && save_ok {
        log(format!(
            "Vehicles/Ownership init inspect=true save=true routines={}/{} natives={}/{}",
            SAVE_ROUTINES.len(),
            SAVE_ROUTINES.len(),
            SAVE_NATIVES.len(),
            SAVE_NATIVES.len()
        ));
    } else {
        log(format!(
            "Vehicles/Ownership init inspect={inspect_ok} save={save_ok} failed_routines={save_bad_r:?} missing_natives={save_bad_n:?}"
        ));
    }
}

unsafe fn run_inspect_now() {
    let char_hash = call_native(NAT_VI_GET_PLAYER_CHARACTER_HASH, &[0])
        .map(|r| r[0] as u32)
        .unwrap_or(0);
    match LiveBackend::read_inventory_snapshot_live() {
        Ok(snap) => {
            for line in format_inspect_lines(char_hash, &snap) {
                log(line);
            }
        }
        Err(e) => {
            log(format!(
                "Vehicles/Ownership inspect character=0x{char_hash:08x} result=failed ({e})"
            ));
        }
    }
}

pub(super) unsafe fn tick() {
    if INSPECT_REQ.swap(false, Ordering::AcqRel) {
        run_inspect_now();
    }

    let mut job_guard = ACTIVE_JOB.lock().unwrap_or_else(|e| e.into_inner());
    if SAVE_REQ.swap(false, Ordering::AcqRel) {
        if job_guard.is_some() {
            log("Vehicles/Ownership step=queue result=ignored (transaction already in progress)");
        } else {
            *job_guard = Some(MakeItMineJob::new());
        }
    }

    if let Some(job) = job_guard.as_mut() {
        let mut backend = LiveBackend;
        match job.step(&mut backend, Instant::now()) {
            JobOutcome::InProgress => {}
            JobOutcome::Succeeded(msg) => {
                log(format!("Vehicles/Ownership result=succeeded ({msg})"));
                *LAST_STATUS.lock().unwrap_or_else(|e| e.into_inner()) = None;
                *job_guard = None;
            }
            JobOutcome::Failed(msg) => {
                log(format!("Vehicles/Ownership result=aborted ({msg})"));
                *LAST_STATUS.lock().unwrap_or_else(|e| e.into_inner()) =
                    Some(failure_status(&msg));
                *job_guard = None;
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Debug, PartialEq, Eq)]
    enum Op {
        Begin(u32),
        Add {
            item_type: u32,
            parent_key: [u8; 16],
            slot: u32,
        },
        Drop {
            key: [u8; 16],
            item_type: u32,
        },
        Commit(u32),
        WriteMeta {
            ptr: usize,
            active: bool,
        },
        SetDecor(u32),
        DeleteStreet(u32),
        Finalize(u32),
    }

    struct MockBackend {
        ctx_err: Option<String>,
        character: Character,
        new_model_name: &'static str,
        new_model_title: &'static str,
        new_spec: u32,
        veh_record: u32,
        current_decor: Option<u32>,
        snapshot: InventorySnapshot,
        ops: Vec<Op>,
        logs: Vec<String>,
        next_key: u64,
        next_ptr: usize,
        next_tx: usize,
        pending_adds: Vec<(usize, u32, [u8; 16], u32)>,
        pending_drops: Vec<(usize, [u8; 16])>,
        /// If true, committed adds never appear in the item table (simulates timeout/failure).
        suppress_add_visibility: bool,
        /// If true, write_vehicle_meta fails on the parked copy.
        fail_write_meta: bool,
        /// If true, parked parts never appear on readback.
        suppress_part_visibility: bool,
    }

    impl MockBackend {
        fn new(snapshot: InventorySnapshot) -> Self {
            Self {
                ctx_err: None,
                character: Character::Jason,
                new_model_name: "emerus",
                new_model_title: "Emerus",
                new_spec: vehicle_spec_hash("emerus"),
                veh_record: 0xDEAD_BEEF,
                current_decor: None,
                snapshot,
                ops: Vec::new(),
                logs: Vec::new(),
                next_key: 100,
                next_ptr: 0x1000_0000,
                next_tx: 1,
                pending_adds: Vec::new(),
                pending_drops: Vec::new(),
                suppress_add_visibility: false,
                fail_write_meta: false,
                suppress_part_visibility: false,
            }
        }

        fn make_key(id: u64) -> [u8; 16] {
            let mut k = [0u8; 16];
            k[0..8].copy_from_slice(&id.to_le_bytes());
            k[8..16].copy_from_slice(&0xCAFE_u64.to_le_bytes());
            k
        }

        fn base_snapshot(garage_spots: usize, with_old_active: bool, with_part: bool) -> InventorySnapshot {
            let storage_key = Self::make_key(1);
            let garage_key = Self::make_key(2);
            let allowed_garage: Vec<u32> = (0..garage_spots).map(slot_vehicle_hash).collect();
            let mut items = vec![
                InventoryItem {
                    ptr: 0x100,
                    key: storage_key,
                    parent_ptr: 0,
                    parent_key: None,
                    item_type: PERSONAL_STORAGE_TYPE,
                    slot: 0,
                    quantity: 1,
                    flags: 0,
                    is_vehicle_record: false,
                    meta: [0; 0x38],
                    allowed_vehicle_slots: (0..4).map(slot_vehicle_hash).collect(),
                },
                InventoryItem {
                    ptr: 0x200,
                    key: garage_key,
                    parent_ptr: 0x100,
                    parent_key: Some(storage_key),
                    item_type: garage_type_hash(0),
                    slot: 0,
                    quantity: 1,
                    flags: 0,
                    is_vehicle_record: false,
                    meta: [0; 0x38],
                    allowed_vehicle_slots: allowed_garage,
                },
            ];
            if with_old_active {
                let old_key = Self::make_key(10);
                let mut old_meta = [0u8; 0x38];
                old_meta[0x08..0x0c].copy_from_slice(&CHAR_JASON.to_le_bytes());
                old_meta[0x0c..0x10].copy_from_slice(&0x5555_1234u32.to_le_bytes());
                old_meta[0x18..0x1c].copy_from_slice(&0xAAAA_0001u32.to_le_bytes());
                items.push(InventoryItem {
                    ptr: 0x300,
                    key: old_key,
                    parent_ptr: 0x100,
                    parent_key: Some(storage_key),
                    item_type: vehicle_spec_hash("furia"),
                    slot: slot_vehicle_hash(1),
                    quantity: 1,
                    flags: 1, // active
                    is_vehicle_record: true,
                    meta: old_meta,
                    allowed_vehicle_slots: Vec::new(),
                });
                if with_part {
                    items.push(InventoryItem {
                        ptr: 0x301,
                        key: Self::make_key(11),
                        parent_ptr: 0x300,
                        parent_key: Some(old_key),
                        item_type: 0x1234_5678,
                        slot: 0x8765_4321,
                        quantity: 1,
                        flags: 0,
                        is_vehicle_record: false,
                        meta: [0; 0x38],
                        allowed_vehicle_slots: Vec::new(),
                    });
                }
            }
            InventorySnapshot {
                owner_ptr: 0x5000,
                items,
            }
        }
    }

    impl OwnerBackend for MockBackend {
        fn read_driven_context(&mut self) -> Result<DrivenContext, String> {
            if let Some(e) = &self.ctx_err {
                return Err(e.clone());
            }
            Ok(DrivenContext {
                veh: [0x1111, 0x2222],
                character: self.character,
                model_name: self.new_model_name,
                model_title: self.new_model_title,
                spec_type: self.new_spec,
                veh_record: self.veh_record,
                current_decor_car_id: self.current_decor,
                snapshot: self.snapshot.clone(),
            })
        }

        fn read_snapshot(&mut self) -> Result<InventorySnapshot, String> {
            Ok(self.snapshot.clone())
        }

        fn begin_tx(&mut self, reason: u32) -> Result<usize, String> {
            self.ops.push(Op::Begin(reason));
            let tx = self.next_tx;
            self.next_tx += 1;
            Ok(tx)
        }

        fn add_item(
            &mut self,
            tx: usize,
            item_type: u32,
            parent_key: [u8; 16],
            slot: u32,
            _reason: u32,
        ) -> Result<(), String> {
            self.ops.push(Op::Add {
                item_type,
                parent_key,
                slot,
            });
            self.pending_adds.push((tx, item_type, parent_key, slot));
            Ok(())
        }

        fn drop_item(
            &mut self,
            tx: usize,
            item_key: [u8; 16],
            _quantity: u64,
            item_type: u32,
            _reason: u32,
        ) -> Result<(), String> {
            self.ops.push(Op::Drop {
                key: item_key,
                item_type,
            });
            self.pending_drops.push((tx, item_key));
            Ok(())
        }

        fn commit_tx(&mut self, tx: usize) -> Result<u32, String> {
            let tx_id = 0x7000 + tx as u32;
            self.ops.push(Op::Commit(tx_id));
            let adds: Vec<_> = self
                .pending_adds
                .iter()
                .filter(|(t, _, _, _)| *t == tx)
                .cloned()
                .collect();
            self.pending_adds.retain(|(t, _, _, _)| *t != tx);
            for (_, item_type, parent_key, slot) in adds {
                let is_part = item_type == 0x1234_5678;
                if self.suppress_add_visibility || (self.suppress_part_visibility && is_part) {
                    continue;
                }
                let key = Self::make_key(self.next_key);
                self.next_key += 1;
                let ptr = self.next_ptr;
                self.next_ptr += 0x100;
                self.snapshot.items.push(InventoryItem {
                    ptr,
                    key,
                    parent_ptr: 0,
                    parent_key: Some(parent_key),
                    item_type,
                    slot,
                    quantity: 1,
                    flags: 0,
                    is_vehicle_record: !is_part,
                    meta: [0; 0x38],
                    allowed_vehicle_slots: Vec::new(),
                });
            }
            let drops: Vec<_> = self
                .pending_drops
                .iter()
                .filter(|(t, _)| *t == tx)
                .map(|(_, k)| *k)
                .collect();
            self.pending_drops.retain(|(t, _)| *t != tx);
            for dk in drops {
                self.snapshot.items.retain(|it| it.key != dk);
            }
            Ok(tx_id)
        }

        fn write_vehicle_meta(
            &mut self,
            item_ptr: usize,
            meta: &[u8; 0x38],
            active: bool,
        ) -> Result<(), String> {
            self.ops.push(Op::WriteMeta {
                ptr: item_ptr,
                active,
            });
            if self.fail_write_meta {
                return Err("injected metadata write failure".into());
            }
            let it = self
                .snapshot
                .items
                .iter_mut()
                .find(|i| i.ptr == item_ptr)
                .ok_or_else(|| "item ptr not found".to_string())?;
            it.meta = *meta;
            it.flags = (it.flags & !1) | u8::from(active);
            Ok(())
        }

        fn set_car_id_decor(&mut self, _veh: [u64; 2], car_id: u32) -> Result<u32, String> {
            self.ops.push(Op::SetDecor(car_id));
            Ok(car_id)
        }

        fn delete_street_copy(&mut self, _current_veh: [u64; 2], old_car_id: u32) -> Result<usize, String> {
            self.ops.push(Op::DeleteStreet(old_car_id));
            Ok(1)
        }

        fn finalize_vehicle(&mut self, char_nat: u32, _veh: [u64; 2]) -> Result<(), String> {
            self.ops.push(Op::Finalize(char_nat));
            Ok(())
        }

        fn log_line(&mut self, line: String) {
            self.logs.push(line);
        }
    }

    #[test]
    fn fingerprint_mismatch_marks_routines_unavailable() {
        let mut fake = [0x90u8; 64];
        let good_fp = fingerprint_bytes(fake);
        let r_ok = Routine {
            name: "GOOD",
            rva: 0x100,
            fingerprint: good_fp,
        };
        let r_bad = Routine {
            name: "BAD",
            rva: 0x200,
            fingerprint: good_fp ^ 1,
        };
        let failed = verify_routines(&[r_ok, r_bad], 0x14000_0000, |_| Some(fake));
        assert_eq!(failed, vec!["BAD"]);

        // Mutating a single code byte causes GOOD to fail too.
        fake[63] ^= 0xff;
        let failed2 = verify_routines(&[r_ok], 0x14000_0000, |_| Some(fake));
        assert_eq!(failed2, vec!["GOOD"]);

        // Zero base fails every routine cleanly.
        let failed_zero = verify_routines(SAVE_ROUTINES, 0, |_| Some(fake));
        assert_eq!(failed_zero.len(), SAVE_ROUTINES.len());
    }

    #[test]
    fn no_free_garage_spot_refuses_and_changes_nothing() {
        // 1-spot garage whose single spot (slot 0) is already occupied.
        let mut snap = MockBackend::base_snapshot(1, true, false);
        let garage_key = MockBackend::make_key(2);
        snap.items.push(InventoryItem {
            ptr: 0x400,
            key: MockBackend::make_key(20),
            parent_ptr: 0x200,
            parent_key: Some(garage_key),
            item_type: vehicle_spec_hash("thrax"),
            slot: slot_vehicle_hash(0),
            quantity: 1,
            flags: 0,
            is_vehicle_record: true,
            meta: [0; 0x38],
            allowed_vehicle_slots: Vec::new(),
        });
        assert!(snap.free_garage_spots().is_empty());

        let mut backend = MockBackend::new(snap);
        let mut job = MakeItMineJob::new();
        let outcome = job.step(&mut backend, Instant::now());
        assert!(matches!(outcome, JobOutcome::Failed(ref s) if s.contains("no free garage spot")));
        assert!(backend.ops.is_empty(), "must not perform any writes when no spot is free");
    }

    #[test]
    fn drop_is_never_issued_when_parked_copy_readback_fails() {
        // Case 1: parked copy never appears in item table -> times out, NEVER drops.
        let snap = MockBackend::base_snapshot(2, true, true);
        let mut backend = MockBackend::new(snap);
        backend.suppress_add_visibility = true;
        let mut job = MakeItMineJob::new();
        let t0 = Instant::now();
        assert_eq!(job.step(&mut backend, t0), JobOutcome::InProgress);
        let outcome = job.step(&mut backend, t0 + Duration::from_secs(4));
        assert!(matches!(outcome, JobOutcome::Failed(ref s) if s.contains("NOT dropped")));
        assert!(
            !backend.ops.iter().any(|op| matches!(op, Op::Drop { .. })),
            "drop must never be issued if parked copy readback timed out"
        );

        // Case 2: parked copy appears, metadata write fails -> NEVER drops.
        let snap2 = MockBackend::base_snapshot(2, true, true);
        let mut backend2 = MockBackend::new(snap2);
        backend2.fail_write_meta = true;
        let mut job2 = MakeItMineJob::new();
        assert_eq!(job2.step(&mut backend2, t0), JobOutcome::InProgress);
        let outcome2 = job2.step(&mut backend2, t0 + Duration::from_millis(50));
        assert!(matches!(outcome2, JobOutcome::Failed(ref s) if s.contains("NOT dropped")));
        assert!(
            !backend2.ops.iter().any(|op| matches!(op, Op::Drop { .. })),
            "drop must never be issued if metadata write failed"
        );

        // Case 3: parked copy appears, child parts fail readback -> NEVER drops.
        let snap3 = MockBackend::base_snapshot(2, true, true);
        let mut backend3 = MockBackend::new(snap3);
        backend3.suppress_part_visibility = true;
        let mut job3 = MakeItMineJob::new();
        assert_eq!(job3.step(&mut backend3, t0), JobOutcome::InProgress);
        assert_eq!(
            job3.step(&mut backend3, t0 + Duration::from_millis(50)),
            JobOutcome::InProgress
        );
        let outcome3 = job3.step(&mut backend3, t0 + Duration::from_secs(5));
        assert!(matches!(outcome3, JobOutcome::Failed(ref s) if s.contains("NOT dropped")));
        assert!(
            !backend3.ops.iter().any(|op| matches!(op, Op::Drop { .. })),
            "drop must never be issued if copied parts readback failed"
        );
    }

    #[test]
    fn happy_path_copies_parts_and_verifies_before_dropping_old_car() {
        let snap = MockBackend::base_snapshot(3, true, true);
        let old_key = MockBackend::make_key(10);
        let old_part_key = MockBackend::make_key(11);
        let mut backend = MockBackend::new(snap);
        let mut job = MakeItMineJob::new();
        let t0 = Instant::now();

        let mut outcome = JobOutcome::InProgress;
        for step_i in 0..10 {
            outcome = job.step(&mut backend, t0 + Duration::from_millis(step_i * 50));
            if outcome != JobOutcome::InProgress {
                break;
            }
        }
        assert!(matches!(outcome, JobOutcome::Succeeded(_)), "{outcome:?}");

        // Verify strict ordering: parked copy Add + WriteMeta + part Add all happen BEFORE any Drop.
        let first_drop = backend
            .ops
            .iter()
            .position(|op| matches!(op, Op::Drop { .. }))
            .expect("expected old active car to be dropped after backup verification");
        let park_meta = backend
            .ops
            .iter()
            .position(|op| matches!(op, Op::WriteMeta { active: false, .. }))
            .expect("expected parked copy metadata write");
        let part_add = backend
            .ops
            .iter()
            .position(|op| matches!(op, Op::Add { item_type: 0x1234_5678, .. }))
            .expect("expected part copy add");
        assert!(park_meta < first_drop);
        assert!(part_add < first_drop);

        // Old parts are dropped BEFORE the old car itself.
        let drop_part_pos = backend
            .ops
            .iter()
            .position(|op| matches!(op, Op::Drop { key, .. } if *key == old_part_key))
            .unwrap();
        let drop_car_pos = backend
            .ops
            .iter()
            .position(|op| matches!(op, Op::Drop { key, .. } if *key == old_key))
            .unwrap();
        assert!(drop_part_pos < drop_car_pos);

        // Resulting inventory has the new Emerus active in personal storage AND the old Furia parked in garage_0 slot 1!
        let active = backend
            .snapshot
            .active_car_for(Character::Jason)
            .expect("new active car");
        assert_eq!(active.item_type, vehicle_spec_hash("emerus"));
        assert!(active.active());
        assert_eq!(active.meta_record(), 0xDEAD_BEEF);

        let garage_key = MockBackend::make_key(2);
        let parked = backend
            .snapshot
            .find_in_slot(garage_key, slot_vehicle_hash(1))
            .expect("old car parked in garage_0 slot 1 (multi-car garage skips slot 0)");
        assert_eq!(parked.item_type, vehicle_spec_hash("furia"));
        assert!(!parked.active());
        assert_eq!(parked.meta_car_id(), 0x5555_1234);
        assert_eq!(backend.snapshot.children_of(parked.key).len(), 1);
    }

    #[test]
    fn no_old_active_car_needs_zero_drops() {
        // Garage is completely full (0 free spots), but character has NO old active car -> succeeds with ZERO drops!
        let snap = MockBackend::base_snapshot(0, false, false);
        let mut backend = MockBackend::new(snap);
        let mut job = MakeItMineJob::new();
        let t0 = Instant::now();
        let mut outcome = JobOutcome::InProgress;
        for step_i in 0..6 {
            outcome = job.step(&mut backend, t0 + Duration::from_millis(step_i * 50));
            if outcome != JobOutcome::InProgress {
                break;
            }
        }
        assert!(matches!(outcome, JobOutcome::Succeeded(_)), "{outcome:?}");
        assert!(
            !backend.ops.iter().any(|op| matches!(op, Op::Drop { .. })),
            "no drop should be issued when there is no existing active car"
        );
        let active = backend
            .snapshot
            .active_car_for(Character::Jason)
            .expect("new active car");
        assert_eq!(active.item_type, vehicle_spec_hash("emerus"));
        assert_eq!(active.slot, slot_vehicle_hash(1));
    }

    #[test]
    fn inspect_report_lists_character_active_car_and_free_spots() {
        let snap = MockBackend::base_snapshot(3, true, true);
        let lines = format_inspect_lines(CHAR_JASON, &snap);
        let joined = lines.join("\n");
        assert!(joined.contains("character=Jason"));
        assert!(joined.contains("free_garage_spots=2")); // 3-spot garage uses spots 1..2 -> 2 free
        assert!(joined.contains("Furia (furia)"));
        assert!(joined.contains("active=true"));
    }

    #[test]
    fn refuses_on_foot_mission_entity_and_already_active_car_with_zero_writes() {
        // On foot / passenger / mission entity error from backend preflight.
        let snap = MockBackend::base_snapshot(3, true, false);
        let mut backend = MockBackend::new(snap.clone());
        backend.ctx_err = Some("player is on foot; enter a vehicle as driver first".into());
        let mut job = MakeItMineJob::new();
        let outcome = job.step(&mut backend, Instant::now());
        assert!(matches!(outcome, JobOutcome::Failed(ref s) if s.contains("on foot")));
        assert!(backend.ops.is_empty());

        // Mission vehicle error.
        let mut backend2 = MockBackend::new(snap.clone());
        backend2.ctx_err = Some("mission vehicle refused".into());
        let mut job2 = MakeItMineJob::new();
        let outcome2 = job2.step(&mut backend2, Instant::now());
        assert!(matches!(outcome2, JobOutcome::Failed(ref s) if s.contains("mission vehicle")));
        assert!(backend2.ops.is_empty());

        // Already driving the active personal car (decorator car_id matches active record).
        let mut backend3 = MockBackend::new(snap);
        backend3.current_decor = Some(0x5555_1234);
        let mut job3 = MakeItMineJob::new();
        let outcome3 = job3.step(&mut backend3, Instant::now());
        assert!(matches!(outcome3, JobOutcome::Failed(ref s) if s.contains("already active")));
        assert!(backend3.ops.is_empty());
    }

    #[test]
    fn hashes_and_catalog_lookup_work() {
        assert_eq!(garage_type_hash(0), 0x60C0_9E32);
        assert_eq!(slot_vehicle_hash(0), 0x2255_FA35);
        assert_eq!(slot_vehicle_hash(1), 0x1142_580E);
        assert_eq!(slot_vehicle_hash(2), 0xA772_847C);
        assert_eq!(vehicle_spec_hash("emerus"), 0x92ED_7092);
        let (model, title, spec) =
            lookup_model_by_hash(crate::vehicle_preview::model_hash("emerus")).unwrap();
        assert_eq!(model, "emerus");
        assert_eq!(title, "Emerus");
        assert_eq!(spec, 0x92ED_7092);
        assert_eq!(lookup_model_by_spec(spec), Some(("emerus", "Emerus")));
    }
}
