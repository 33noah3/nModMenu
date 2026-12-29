//! Build 1.0.2.1 vehicle component calls. RVAs and field offsets are
//! research facts. Signatures sampled from the installed executable.

use std::collections::HashSet;
use std::ffi::c_void;
#[link(name = "kernel32")]
unsafe extern "system" {
    fn ReadProcessMemory(
        process: *mut c_void,
        address: *const c_void,
        out: *mut c_void,
        size: usize,
        read: *mut usize,
    ) -> i32;
    // Same x64 MEMORY_BASIC_INFORMATION layout as the other services.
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

const MEM_COMMIT: u32 = 0x1000;
const MEM_PRIVATE: u32 = 0x20000;
const MEM_MAPPED: u32 = 0x40000;
const PAGE_GUARD: u32 = 0x100;
const PAGE_READWRITE: u32 = 0x04;
const PAGE_WRITECOPY: u32 = 0x08;
const PAGE_EXECUTE_READWRITE: u32 = 0x40;
const PAGE_EXECUTE_WRITECOPY: u32 = 0x80;
const LIVERY_READY_BIT: u32 = 1 << 24;

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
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

fn page_writable(page: &Page, p: usize, n: usize) -> Result<(), String> {
    let base_prot = page.protection & 0xFF;
    let prot_ok = (page.protection & PAGE_GUARD) == 0
        && matches!(
            base_prot,
            PAGE_READWRITE | PAGE_WRITECOPY | PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY
        );
    let kind_ok = matches!(page.kind, MEM_PRIVATE | MEM_MAPPED);
    let bounds_ok = p >= page.base && p - page.base <= page.size.saturating_sub(n);
    if page.state == MEM_COMMIT && prot_ok && kind_ok && bounds_ok {
        Ok(())
    } else {
        Err(format!(
            "step=writable addr=0x{p:x} len={n} state=0x{:x} prot=0x{:x} kind=0x{:x} base=0x{:x} size=0x{:x}",
            page.state, page.protection, page.kind, page.base, page.size
        ))
    }
}

/// Checks every page covering `[p, p+n)`. Game heap regions can be
/// MEM_MAPPED or carry PAGE_WRITECOMBINE/EXECUTE_* modifiers on top of the
/// base PAGE_READWRITE protection.
fn writable_check(p: usize, n: usize) -> Result<(), String> {
    if n == 0 {
        return Ok(());
    }
    let end = p
        .checked_add(n)
        .ok_or_else(|| format!("step=writable addr=0x{p:x} len={n} overflow"))?;
    let mut cur = p;
    while cur < end {
        let mut page = Page::default();
        let size = std::mem::size_of::<Page>();
        let got = unsafe { VirtualQuery(cur as _, &mut page, size) };
        if got != size {
            return Err(format!(
                "step=virtual_query addr=0x{cur:x} len={n} got={got}"
            ));
        }
        if page.base == 0 || page.size == 0 || cur < page.base || cur - page.base >= page.size {
            return Err(format!(
                "step=writable addr=0x{cur:x} len={n} state=0x{:x} prot=0x{:x} kind=0x{:x} base=0x{:x} size=0x{:x}",
                page.state, page.protection, page.kind, page.base, page.size
            ));
        }
        let page_end = page.base.saturating_add(page.size);
        let chunk_end = end.min(page_end);
        page_writable(&page, cur, chunk_end - cur)?;
        cur = chunk_end;
    }
    Ok(())
}

fn writable(p: usize, n: usize) -> bool {
    writable_check(p, n).is_ok()
}

fn read<const N: usize>(at: usize) -> Option<[u8; N]> {
    if !(0x10000..0x7fff_ffff_0000).contains(&at) {
        return None;
    }
    let mut bytes = [0; N];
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

fn read_usize(at: usize) -> Option<usize> {
    Some(usize::from_le_bytes(read(at)?))
}

fn ptr(at: usize) -> Option<usize> {
    let p = read_usize(at)?;
    (p != 0 && read::<8>(p).is_some()).then_some(p)
}

fn word(at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(read(at)?))
}

fn read_f32(at: usize) -> Option<f32> {
    Some(f32::from_bits(word(at)?))
}

// Include the body because multiple component lookups share a prologue.
struct Routine(usize, u64);
fn fingerprint(bytes: [u8; 64]) -> u64 {
    bytes.into_iter().fold(0xcbf29ce484222325u64, |acc, b| {
        (acc ^ b as u64).wrapping_mul(0x100000001b3)
    })
}
impl Routine {
    fn checked(&self) -> Option<usize> {
        let base = crate::sound::game_base();
        if base == 0 {
            return None;
        }
        let p = base.checked_add(self.0)?;
        (fingerprint(read(p)?) == self.1).then_some(p)
    }
    fn require(&self, name: &str) -> Result<usize, String> {
        self.checked()
            .ok_or_else(|| format!("step=routine_{name} rva=0x{:x}", self.0))
    }
}

// 0x44DA7D0 is the internal TASK_VEHICLE_DRIVE_TO_COORD implementation called
// by native 0x9A6288581D5D55D0 (handler 0x44C9120).
const DRIVE: Routine = Routine(0x44da7d0, 0xc77f74fbca1029aa);
const RESOLVE: Routine = Routine(0xd35050, 0x977f142493ba8b01);
const FINISH: Routine = Routine(0x4f56f90, 0xe71773c0383d4fa5);
const CONTROLLER: Routine = Routine(0x4ec8c40, 0xe3dbd53b2f6b3ab9);
const SET_PRIMARY: Routine = Routine(0x967400, 0x34df216cb4bcff33);
const SET_SECONDARY: Routine = Routine(0x9674c0, 0xd332c3c97311f433);
const DIRTY: Routine = Routine(0x50b6bd0, 0x8b3ad2b5748f384f);
const ENGINE: Routine = Routine(0x4db7a10, 0x92d8ad3964d71e3b);
const FLAGS: Routine = Routine(0xfb00b0, 0x1e040bbb9222faba);
const RGB: Routine = Routine(0x4aa19c0, 0x4e222173580d02a8);
const FUEL: Routine = Routine(0x50572a0, 0x99ace7822704dce8);
const FILL: Routine = Routine(0x3d31940, 0x7ce4a8432e5b061a);
const VARIANT: Routine = Routine(0x1155000, 0x5e89310e69a91f36);
const REFRESH: Routine = Routine(0x114d590, 0xf8721b3f73b57afd);
const SET_DESIGN: Routine = Routine(0x4aa3bb0, 0x62e209d50d7edcee);
const DESIGN: Routine = Routine(0x4ab43e0, 0x3ddd01b8287280c8);
const PARTS: Routine = Routine(0x1755d40, 0x7abaa9a589359b70);
const ENABLE: Routine = Routine(0x1755cc0, 0xab51738380825bbe);
const DISABLE: Routine = Routine(0x4abbb20, 0x660b149db1e19e1e);
// Game handlers for this build (1.0.2.1), fingerprinted before use.
const COMPONENT: Routine = Routine(0x4e68150, 0x1cf9dc10161beb3e);
const SLOT_LIST: Routine = Routine(0x3816db0, 0xac688559848d3029);
const SLOT_PARTS: Routine = Routine(0x3817190, 0xac49e86db51d91b7);
const LIST_FREE: Routine = Routine(0x4d9c130, 0x9679fd1d3436063c);
// 0x3D40780 rebuilds the visible look from CVehicleModComponent (+0x304
// installed item list -> 0x5362830 per part plus a final refresh);
// 0x3D40690 removes one item definition's visual entry. Both take the
// CVehicleModComponent pointer from COMPONENT (0x4E68150), NOT the
// CVehicleECS_C1C lights component from 0x4E9DBE0.
const REBUILD_LOOK: Routine = Routine(0x3d40780, 0xba71e50be9cb60f3);
const REMOVE_LOOK: Routine = Routine(0x3d40690, 0xb7886f90975da92b);
// Expands a recipe record's part list (sets become their single parts) into a
// game list of part definition pointers.
const PRESET_PARTS: Routine = Routine(0x1698260, 0xef74c5081a663448);
// Loaded recipes: catalogue pointer (+0x14 count, +0x18 heap offsets) and heap base.
const PRESET_CATALOG: usize = 0xa922f18;
const PRESET_HEAP: usize = 0xab83ec0;
// Behind the create-vehicle native 0xE964952958DEF7B3 (handler 0x4A80260), its
// only caller: (request, cancel token, task type) -> task. With the request's
// +0x46 set, +0x00 names a recipe instead of a model (0x4AB91F0) and the car is
// built from it (0x4AB8920 params+0x120, 0x3303F0, 0x3815BE0).
const CREATE: Routine = Routine(0x4ab82c0, 0xb03111f2314dd28b);
const DIRT_COMP: Routine = Routine(0x4ec8c40, 0xe3dbd53b2f6b3ab9);
// CVehicleECS_C1C (0x4E9DBE0): light-group / event state bits (+0x20/+0x28).
const LIGHT_COMP: Routine = Routine(0x4e9dbe0, 0x6558a30beb5756f4);
// Vehicle model entries with extra indices (+0x24 count, +0x30 array, stride
// 0xC0, index at +0x60): 0x4F1BF10 returns the model entry list and
// 0x51F88F0 finds an extra index in it (as IS_VEHICLE_EXTRA_TURNED_ON does).
const MODEL_COMP: Routine = Routine(0x4f1bf10, 0x64e8ca7478528a02);
const FIND_EXTRA: Routine = Routine(0x51f88f0, 0x89bfc195b96e2532);
// SET_VEHICLE_CHEAT_POWER_INCREASE writes its pending command into
// component 0x4EC2D10 + 0x78 (+0x40 float value, +0x61 pending byte).
const POWER_COMP: Routine = Routine(0x4ec2d10, 0x9266db8fe5c799bd);
// Maps a visual event hash's low dword to its 0..63 state bit (0x6BEE0).
const EVENT_INDEX: Routine = Routine(0x6bee0, 0xa326b99ec3b0ae6d);

use crate::vehicle_tools::garage::{paint_entry, Tool};
use crate::vehicle_tools::garage::Tool::*;
type Ref = [u64; 2];
type Lookup = unsafe extern "C" fn(u32) -> usize;
type Setter = unsafe extern "C" fn(&Ref, u32);

/// Add-a-part native: 0xF8D9720AB9633C40(vehicle, part_id, false) (VISE
/// confirms the explicit bool; Kerosene passes the same 0).
pub(super) const ADD_PART: u64 = 0xF8D9720AB9633C40;
/// GET_MOD_SLOT: 0x5F92584040AFFA8B(vehicle, slot) -> item in slot.
pub(super) const GET_MOD_SLOT: u64 = 0x5F92584040AFFA8B;
/// IS_MOD_INSTALLED_ON_VEHICLE: 0x2A3EF9B7C56C783A(vehicle, hash) -> bool.
const IS_MOD_INSTALLED_ON_VEHICLE: u64 = 0x2A3E_F9B7_C56C_783A;
/// GET_VEHICLE_MOD_ITEM_SLOT: 0xAC7E989CA0303B7A(hash) -> slot (UINT32_MAX: not a mod item).
const GET_VEHICLE_MOD_ITEM_SLOT: u64 = 0xAC7E_989C_A030_3B7A;
/// _GET_POSSIBLE_PRESETS_FOR_VEHICLE: 0xC16C62D9131B10A7(vehicle, out scrArray**).
const NAT_GET_POSSIBLE_PRESETS: u64 = 0xC16C_62D9_131B_10A7;

/// Remove-a-part native: 0xBAF45734DD937C4E(vehicle, part_id).
pub(super) const REMOVE_PART: u64 = 0xBAF45734DD937C4E;

pub(super) fn supported(tool: Tool) -> bool {
    // Body/accent paint is applied through the recipe part native with the
    // game's part catalogue ids. Rainbow cycling stays off until a repeat
    // part swap is confirmed safe; the old controller colour slots are gone.
    if tool == Rainbow || matches!(tool, Strip1 | Strip2 | Strip3 | Strip4) {
        return false;
    }
    // Approach per Kerosene (MIT): liveries, underglow and extras are parts /
    // state on the game's vehicle mod component, not engine or palette bytes.
    let routines: &[Routine] = match tool {
        Route => &[DRIVE],
        Primary | Secondary | Glow => &[COMPONENT, REMOVE_LOOK, REBUILD_LOOK],
        Tank | Endless => &[RESOLVE, FUEL, FILL],
        Livery => &[SLOT_PARTS, LIST_FREE, COMPONENT, REMOVE_LOOK, REBUILD_LOOK],
        Extras => &[RESOLVE, MODEL_COMP, FIND_EXTRA, COMPONENT, REBUILD_LOOK],
        // Max Performance is native-only (no unguarded slot/visual routines).
        Max => &[],
        Power => &[POWER_COMP],
        Cabin => &[LIGHT_COMP, EVENT_INDEX, COMPONENT, REBUILD_LOOK],
        _ => return true,
    };
    routines.iter().all(|f| f.checked().is_some())
}

fn valid_id(id: u32) -> bool {
    id & 0x3e0000 == 0x40000 && id & 0x1ffff != 0x1ffff
}

fn channel(addr: usize) -> Option<f32> {
    let v = read_f32(addr)?;
    (0.0..=1.0).contains(&v).then_some(v)
}

fn validate_paint_before(before: [f32; 3], addr: usize) -> Result<(), String> {
    if before.iter().all(|v| v.is_finite()) {
        Ok(())
    } else {
        Err(format!("step=paint_before addr=0x{addr:x} before={before:?}"))
    }
}

fn paint_matches(wrote: [f32; 3], got: [f32; 3]) -> bool {
    wrote
        .iter()
        .zip(got.iter())
        .all(|(a, b)| (a - b).abs() <= 1e-5)
}

fn validate_tank(i: usize, count: u32, capacity: f32, level: f32, frac: f32) -> Result<(), String> {
    // FILL only requires a sane positive capacity. Existing level/fraction can
    // be slightly outside [0, capacity] (rounding, empty/reserved tanks), and
    // FILL itself clamps the fraction and lifts the level to full.
    let ok = capacity.is_finite()
        && (0.001..=1e7).contains(&capacity)
        && level.is_finite()
        && frac.is_finite();
    if ok {
        Ok(())
    } else {
        Err(format!(
            "step=tank_values i={i}/{count} cap={capacity:?} lvl={level:?} frac={frac:?}"
        ))
    }
}

fn livery_gate(flags: u32, obj: usize) -> Result<(), String> {
    if flags & LIVERY_READY_BIT != 0 && obj != 0 {
        Ok(())
    } else {
        Err(format!("step=livery_gate flags=0x{flags:x} obj=0x{obj:x}"))
    }
}

fn livery_available_gate(flags: u32, obj: usize) -> Result<(), String> {
    livery_gate(flags, obj)
        .map_err(|e| format!("no liveries on this model ({e})"))
}

/// Applies neon state bytes. The engine state block at +0x278 has two
/// single-byte enables at +0/+1 (set by separate game natives) and four strip
/// booleans at +8..+11 (set by the four-bool game native).
fn set_neon_state(state: &mut [u8], tool: Tool, on: bool) {
    let v = on as u8;
    match tool {
        Strip1 => state[8] = v,
        Strip2 => state[9] = v,
        Strip3 => state[10] = v,
        Strip4 => state[11] = v,
        Glow => {
            state[8..12].fill(v);
            state[0] = v;
            state[1] = v;
            return;
        }
        _ => return,
    }
    if on {
        // Individual strips share the two global neon enables.
        state[0] = 1;
        state[1] = 1;
    } else if state[8..12].iter().all(|&b| b == 0) {
        state[0] = 0;
        state[1] = 0;
    }
}

unsafe fn resolve_car(v: Ref) -> Result<(usize, u32), String> {
    let resolve: unsafe extern "C" fn(&Ref) -> usize =
        std::mem::transmute(RESOLVE.require("resolve")?);
    let car = resolve(&v);
    if car == 0 {
        return Err("step=resolve_null".into());
    }
    read::<8>(car).ok_or_else(|| format!("step=car_read car=0x{car:x}"))?;
    let id = word(car + 0x9c).ok_or_else(|| format!("step=id_read car=0x{car:x}"))?;
    if !valid_id(id) {
        return Err(format!("step=id_invalid id=0x{id:x}"));
    }
    Ok((car, id))
}

/// Resolves the script reference and returns the vehicle entity id.
pub(super) unsafe fn entity_id(v: Ref) -> Option<u32> {
    resolve_car(v).ok().map(|(_, id)| id)
}

/// Read-only helper for `VEHICLE::SET_VEHICLE_FRICTION_OVERRIDE` (`[engine + 0x444]`).
pub(super) unsafe fn read_friction(v: Ref) -> Result<f32, String> {
    let (_, id) = resolve_car(v)?;
    let engine: Lookup = std::mem::transmute(ENGINE.require("engine")?);
    let e = engine(id);
    if e == 0 {
        return Err(format!("step=engine_null id=0x{id:x}"));
    }
    let val = read_f32(e + 0x444).ok_or_else(|| format!("step=friction_read e=0x{e:x}"))?;
    if !val.is_finite() {
        return Err(format!("step=friction_nonfinite val={val:?}"));
    }
    Ok(val)
}

/// Calls the internal TASK_VEHICLE_DRIVE_TO_COORD function (0x44DA7D0) with
/// the same arguments as native 0x9A6288581D5D55D0: ped, vehicle, point[4],
/// speed, mode=1, base-vehicle hash=0 (ignored by the internal function's
/// caller path is not exposed here), driving style 786603, stop range 6,
/// straight-line distance 12.
pub(super) unsafe fn drive(
    ped: Ref,
    vehicle: Ref,
    point: [f32; 3],
    speed: f32,
) -> Result<String, String> {
    // The routine loads the point with vmovaps: it must be 16-byte aligned.
    #[repr(C, align(16))]
    struct Vec4([f32; 4]);
    let task: unsafe extern "C" fn(&Ref, &Ref, &Vec4, f32, i32, i32, f32, f32) =
        std::mem::transmute(DRIVE.require("drive_to_coord")?);
    let [x, y, z] = point;
    let p = Vec4([x, y, z, 0.]);
    // Mode=1, driving style=786603 (`C` in lane/speed flags), stop range 6,
    // straight-line distance 12, identical to the old mission-style route.
    task(&ped, &vehicle, &p, speed, 1, 786603, 6., 12.);
    Ok(format!(
        "task=drive_to_coord ped=0x{:x}:0x{:x} vehicle=0x{:x}:0x{:x} point=[{x:.2},{y:.2},{z:.2}] speed={speed:.1}",
        ped[0], ped[1], vehicle[0], vehicle[1]
    ))
}

unsafe fn paint_recipe(v: Ref, car: usize, tool: Tool, index: usize) -> Result<String, String> {
    let (name, part, slot) = paint_entry(tool, index)
        .ok_or_else(|| format!("step=paint_index tool={tool:?} index={index}"))?;
    let model = ptr(car + 0x20).unwrap_or(0);
    let kind = if model != 0 {
        read::<1>(model + 0x1dc).map_or(-1, |b| b[0] as i32)
    } else {
        -1
    };
    let native_ok = super::call_native(ADD_PART, &[v[0], v[1], u64::from(part), 0]).is_some();
    let readback = if super::native_exists(GET_MOD_SLOT) {
        super::call_native(GET_MOD_SLOT, &[v[0], v[1], u64::from(slot)]).map(|r| r[0] as u32)
    } else {
        None
    };
    let readback_text = match readback {
        Some(got) => format!("readback=0x{got:08x} readback_match={}", got == part),
        None => "readback=n/a".into(),
    };
    Ok(format!(
        "model=0x{model:x} kind={kind} tool={tool:?} slot=0x{slot:08x} part=0x{part:08x} name=\"{name}\" native={} {readback_text}",
        if native_ok { "ok" } else { "failed" }
    ))
}

pub(super) unsafe fn apply(
    tool: Tool,
    v: Ref,
    value: usize,
    rgb: [u8; 3],
) -> Result<String, String> {
    let (car, id) = resolve_car(v)?;
    match tool {
        Tank | Endless => {
            let fuel: Lookup = std::mem::transmute(FUEL.require("fuel")?);
            let fill: unsafe extern "C" fn(u32, usize, f32) =
                std::mem::transmute(FILL.require("fill")?);
            let c = fuel(id);
            if c == 0 {
                return Err(format!("step=fuel_null id=0x{id:x}"));
            }
            read::<8>(c).ok_or_else(|| format!("step=fuel_read c=0x{c:x}"))?;
            let count = word(c + 0xc4).ok_or_else(|| format!("step=tank_count_read c=0x{c:x}"))?;
            if !(1..=16).contains(&count) {
                return Err(format!("step=tank_count count={count} c=0x{c:x}"));
            }
            let tanks = ptr(c + 0xc8).ok_or_else(|| format!("step=tanks_ptr c=0x{c:x}"))?;
            writable_check(tanks, 20 * count as usize)?;
            for i in 0..count as usize {
                let t = tanks + 20 * i;
                read::<20>(t).ok_or_else(|| format!("step=tank_read i={i} t=0x{t:x}"))?;
                let capacity =
                    read_f32(t).ok_or_else(|| format!("step=tank_cap_read i={i} t=0x{t:x}"))?;
                let level =
                    read_f32(t + 4).ok_or_else(|| format!("step=tank_lvl_read i={i} t=0x{t:x}"))?;
                let frac =
                    read_f32(t + 8).ok_or_else(|| format!("step=tank_frac_read i={i} t=0x{t:x}"))?;
                validate_tank(i, count, capacity, level, frac)?;
            }
            let cap0 = read_f32(tanks).unwrap_or(f32::NAN);
            let lvl0_before = read_f32(tanks + 4).unwrap_or(f32::NAN);
            let frac0_before = read_f32(tanks + 8).unwrap_or(f32::NAN);
            fill(count, tanks, 1.0);
            for i in 0..count as usize {
                let f = read_f32(tanks + 20 * i + 8).unwrap_or(f32::NAN);
                if !(f >= 0.999) {
                    return Err(format!(
                        "step=tank_readback i={i}/{count} frac={f} expected>=0.999"
                    ));
                }
            }
            let lvl0_after = read_f32(tanks + 4).unwrap_or(f32::NAN);
            let frac0_after = read_f32(tanks + 8).unwrap_or(f32::NAN);
            Ok(format!(
                "tanks={count} full=true cap0={cap0:.3} lvl0={lvl0_before:.3}->{lvl0_after:.3} frac0={frac0_before:.3}->{frac0_after:.3}"
            ))
        }
        Livery | Extras => {
            let variant: unsafe extern "C" fn(usize) -> usize =
                std::mem::transmute(VARIANT.require("variant")?);
            let refresh: unsafe extern "C" fn(usize, u8) =
                std::mem::transmute(REFRESH.require("refresh")?);
            let part = variant(car);
            if part == 0 {
                return Err(format!("step=variant_null car=0x{car:x}"));
            }
            read::<8>(part).ok_or_else(|| format!("step=variant_read part=0x{part:x}"))?;
            ptr(part + 0x700).ok_or_else(|| format!("step=variant_700 part=0x{part:x}"))?;
            if tool == Livery {
                let set: Setter = std::mem::transmute(SET_DESIGN.require("set_design")?);
                let get: unsafe extern "C" fn(&Ref) -> u8 =
                    std::mem::transmute(DESIGN.require("design")?);
                let before = get(&v);
                // Rebuild the variation tables first, then write the design
                // byte. A post-write flag=1 refresh used to reset the byte.
                refresh(part, 1);
                let flags = word(part + 0x130)
                    .ok_or_else(|| format!("step=livery_flags_read part=0x{part:x}"))?;
                let obj = read_usize(part + 0x200)
                    .ok_or_else(|| format!("step=livery_obj_read part=0x{part:x}"))?;
                livery_available_gate(flags, obj)?;
                set(&v, value as u32);
                let mid = get(&v);
                if mid != value as u8 {
                    return Err(format!(
                        "step=livery_readback before={before} wrote={value} got={mid} flags=0x{flags:x} obj=0x{obj:x}"
                    ));
                }
                refresh(part, 0);
                let after = get(&v);
                Ok(format!(
                    "design={before}->{after} flags=0x{flags:x} obj=0x{obj:x}"
                ))
            } else {
                let parts: Lookup = std::mem::transmute(PARTS.require("parts")?);
                let bits = parts(id);
                if bits == 0 {
                    return Err(format!("step=parts_null id=0x{id:x}"));
                }
                read::<8>(bits).ok_or_else(|| format!("step=parts_read bits=0x{bits:x}"))?;
                let before =
                    word(bits + 4).ok_or_else(|| format!("step=parts_word bits=0x{bits:x}"))?;
                let enable: Setter = std::mem::transmute(ENABLE.require("enable")?);
                let disable: Setter = std::mem::transmute(DISABLE.require("disable")?);
                for slot in 1..=13 {
                    if value == slot || value == 0 || value == 14 {
                        let on = value == 0 || (value == slot && before & (1 << slot) == 0);
                        (if on { enable } else { disable })(&v, slot as u32);
                    }
                }
                refresh(part, 1);
                let after =
                    word(bits + 4).ok_or_else(|| format!("step=parts_readback bits=0x{bits:x}"))?;
                Ok(format!("extras=0x{before:x}->0x{after:x}"))
            }
        }
        Primary | Secondary => {
            return paint_recipe(v, car, tool, value);
        }
        Rainbow => return Err("step=rainbow_disabled".into()),
        Glow | Strip1 | Strip2 | Strip3 | Strip4 => {
            let finish: unsafe extern "C" fn(usize) -> usize =
                std::mem::transmute(FINISH.require("finish")?);
            let body = ptr(car + 0x28).ok_or_else(|| format!("step=body_ptr car=0x{car:x}"))?;
            let p = finish(body);
            if p == 0 {
                return Err(format!("step=finish_null body=0x{body:x}"));
            }
            read::<8>(p).ok_or_else(|| format!("step=finish_read p=0x{p:x}"))?;
            let model = ptr(car + 0x20).ok_or_else(|| format!("step=model_ptr car=0x{car:x}"))?;
            let kind = read::<1>(model + 0x1dc)
                .ok_or_else(|| format!("step=model_kind_read model=0x{model:x}"))?[0];
            if !matches!(kind, 0 | 2 | 7) {
                return Err(format!("step=model_kind kind={kind}"));
            }
            let engine: Lookup = std::mem::transmute(ENGINE.require("engine")?);
            let set: unsafe extern "C" fn(usize, *const u8) =
                std::mem::transmute(FLAGS.require("flags")?);
            let color: unsafe extern "C" fn(&Ref, u32, u32, u32) =
                std::mem::transmute(RGB.require("rgb")?);
            let e = engine(id);
            if e == 0 {
                return Err(format!("step=engine_null id=0x{id:x}"));
            }
            read::<8>(e).ok_or_else(|| format!("step=engine_read e=0x{e:x}"))?;
            let mut state =
                read::<36>(e + 0x278).ok_or_else(|| format!("step=state_read e=0x{e:x}"))?;
            let before0 = state[0];
            let before1 = state[1];
            let before2 = state[2];
            let f284 = f32::from_le_bytes([state[12], state[13], state[14], state[15]]);
            set_neon_state(&mut state, tool, value != 0);
            let expected = [state[8], state[9], state[10], state[11]];
            set(e, state.as_ptr());
            if tool == Glow && value != 0 {
                let [r, g, b] = rgb.map(u32::from);
                color(&v, r, g, b);
            }
            let flags = read::<4>(e + 0x280)
                .ok_or_else(|| format!("step=flags_readback e=0x{e:x}"))?;
            if flags != expected {
                return Err(format!(
                    "step=flags_readback e=0x{e:x} expected={expected:?} got={flags:?}"
                ));
            }
            let s0 = read::<1>(e + 0x278).map_or(before0, |b| b[0]);
            let s1 = read::<1>(e + 0x279).map_or(before1, |b| b[0]);
            let s2 = read::<1>(e + 0x27a).map_or(before2, |b| b[0]);
            let nr = read_f32(p + 0x154).unwrap_or(f32::NAN);
            let ng = read_f32(p + 0x158).unwrap_or(f32::NAN);
            let nb = read_f32(p + 0x15c).unwrap_or(f32::NAN);
            Ok(format!(
                "kind={kind} slot=neon_component15 flags={flags:?} rgb=[{nr:.3},{ng:.3},{nb:.3}] state0={before0}->{s0} state1={before1}->{s1} state2={s2} f284={f284:.3} hint=neon_kit_part_required (game neon is a recipe kit with Underglow Front/Back/Side parts; flags alone may not light a car without it)"
            ))
        }
        _ => Err(format!("step=unsupported_tool tool={tool:?}")),
    }
}

fn fmt_slot_item(v: Option<u32>) -> String {
    match v {
        Some(x) => format!("0x{x:08x}"),
        None => "none".into(),
    }
}

/// Fits a mod item into its slot the way the shop does: removes the item
/// currently in the slot first, then adds the requested part. Reads the slot
/// back through the game's own slot getter. Approach per Kerosene (MIT).
pub(super) unsafe fn apply_slot_item(v: Ref, slot: u32, item: u32) -> Result<String, String> {
    let before = slot_item(v, slot);
    if let Some(cur) = before {
        if !super::call_native(REMOVE_PART, &[v[0], v[1], u64::from(cur)]).is_some() {
            return Err(format!(
                "step=slot_remove slot=0x{slot:08x} current=0x{cur:08x} native=failed"
            ));
        }
    }
    let fit = super::call_native(ADD_PART, &[v[0], v[1], u64::from(item), 0]).is_some();
    let after = slot_item(v, slot);
    let matched = after == Some(item);
    if !fit || !matched {
        return Err(format!(
            "step=slot_readback slot=0x{slot:08x} before={} item=0x{item:08x} native={} readback={} match={matched}",
            fmt_slot_item(before),
            if fit { "ok" } else { "failed" },
            fmt_slot_item(after),
        ));
    }
    Ok(format!(
        "slot=0x{slot:08x} before={} item=0x{item:08x} readback=0x{item:08x} match=true",
        fmt_slot_item(before)
    ))
}

pub(super) unsafe fn clear_slot_item(v: Ref, slot: u32) -> Result<String, String> {
    let before = slot_item(v, slot);
    if let Some(cur) = before {
        if super::call_native(REMOVE_PART, &[v[0], v[1], u64::from(cur)]).is_none() {
            return Err(format!(
                "step=slot_remove slot=0x{slot:08x} current=0x{cur:08x} native=failed"
            ));
        }
    }
    let after = slot_item(v, slot);
    if after == before && before.is_some() {
        return Err(format!(
            "step=slot_clear_readback slot=0x{slot:08x} before={} readback={} match=false",
            fmt_slot_item(before),
            fmt_slot_item(after)
        ));
    }
    Ok(format!(
        "slot=0x{slot:08x} before={} readback={} cleared={}",
        fmt_slot_item(before),
        fmt_slot_item(after),
        before.is_none() || after.is_none()
    ))
}

#[repr(C)]
#[derive(Default)]
struct GameList {
    capacity: u32,
    count: u32,
    data: u64,
    spare: [u64; 2],
}

unsafe fn read_game_list(
    fill: impl FnOnce(*mut GameList),
) -> Result<Vec<u32>, String> {
    let free = LIST_FREE.require("list_free")?;
    let mut list = GameList::default();
    fill(&mut list);
    let count = list.count.min(4096) as usize;
    let mut out = Vec::new();
    if count > 0 {
        if list.data == 0 {
            return Err("step=slot_list_data_null".into());
        }
        out.reserve(count);
        for i in 0..count {
            let at = list.data as usize + 4 * i;
            let raw = read::<4>(at)
                .ok_or_else(|| format!("step=slot_list_read i={i} data=0x{:x}", list.data))?;
            out.push(u32::from_le_bytes(raw));
        }
    }
    if list.data != 0 {
        let free_fn: unsafe extern "C" fn(u64) = std::mem::transmute(free);
        free_fn(list.data);
    }
    Ok(out)
}

/// Address and first bytes of the create routine, for a checked detour.
pub(super) fn create_routine() -> Option<(usize, [u8; 64])> {
    let at = CREATE.checked()?;
    Some((at, read(at)?))
}

/// The loaded record of recipe `preset`, only if it belongs to `model`.
pub(super) fn preset_record(preset: u32, model: u64) -> Result<usize, String> {
    let base = crate::sound::game_base();
    let catalog = ptr(base + PRESET_CATALOG).ok_or("step=preset_catalog")?;
    let heap = read_usize(base + PRESET_HEAP).ok_or("step=preset_heap")?;
    let count = word(catalog + 0x14).ok_or("step=preset_count")?;
    let offsets = ptr(catalog + 0x18).ok_or("step=preset_offsets")?;
    if count > 0x10000 {
        return Err(format!("step=preset_count_bad count={count}"));
    }
    let count = count as usize;
    let mut range = 0..count;
    // Both flags set: sorted by hash, the game searches it in halves too.
    if read::<2>(catalog + 0x20) == Some([1, 1]) {
        let mut end = count;
        while range.start < end {
            let mid = (range.start + end) / 2;
            let hash = word(offsets + 4 * mid)
                .and_then(|o| word(heap.checked_add(o as usize + 0x20)?))
                .ok_or("step=preset_search")?;
            if hash < preset {
                range.start = mid + 1;
            } else {
                end = mid;
            }
        }
        range.end = count.min(range.start + 1);
    }
    range
        .into_iter()
        .find_map(|i| {
            let offset = word(offsets + 4 * i).filter(|&o| o != 0)?;
            let entry = heap.checked_add(offset as usize)?;
            let bytes = read::<0x30>(entry)?;
            let hash = u32::from_le_bytes(bytes[0x20..0x24].try_into().ok()?);
            let key = u64::from_le_bytes(bytes[0x28..0x30].try_into().ok()?);
            (bytes[0x19] == 1 && hash == preset && key == model)
                .then(|| ptr(entry + 0x10))
                .flatten()
        })
        .ok_or_else(|| format!("step=preset_missing count={count}"))
}

/// Part hashes of one of the game's own recipes for `model`, read live so parts
/// replaced by other mods are the ones the game really uses.
pub(super) unsafe fn preset_parts(preset: u32, model: u64) -> Result<Vec<u32>, String> {
    let expand = PRESET_PARTS.require("preset_parts")?;
    let free = LIST_FREE.require("list_free")?;
    let record = preset_record(preset, model)?;
    let listed = word(record + 0x24).ok_or("step=preset_record")?;
    if word(record + 8) != Some(preset) || !(1..=1024).contains(&listed) {
        return Err(format!("step=preset_record_bad listed={listed}"));
    }
    let mut list = GameList::default();
    let expand: unsafe extern "C" fn(usize, *mut GameList) = std::mem::transmute(expand);
    expand(record, &mut list);
    let parts: Option<Vec<u32>> = (0..list.count.min(4096) as usize)
        .map(|i| word(ptr(list.data as usize + 8 * i)?.checked_add(0x20)?))
        .collect();
    if list.data != 0 {
        let free: unsafe extern "C" fn(u64) = std::mem::transmute(free);
        free(list.data);
    }
    parts
        .filter(|p| !p.is_empty())
        .ok_or_else(|| "step=preset_parts_read".into())
}

pub(super) unsafe fn slot_parts(v: Ref, slot: u32) -> Result<Vec<u32>, String> {
    let (_, id) = resolve_car(v)?;
    let f: unsafe extern "C" fn(u32, u32, *mut GameList) =
        std::mem::transmute(SLOT_PARTS.require("slot_parts")?);
    read_game_list(|out| f(id, slot, out))
}

pub(super) unsafe fn slot_list(v: Ref) -> Result<Vec<u32>, String> {
    let (_, id) = resolve_car(v)?;
    let f: unsafe extern "C" fn(u32, *mut GameList) =
        std::mem::transmute(SLOT_LIST.require("slot_list")?);
    read_game_list(|out| f(id, out))
}

pub(super) unsafe fn dirt_readback(v: Ref) -> Result<f32, String> {
    let (_, id) = resolve_car(v)?;
    let comp_of: Lookup = std::mem::transmute(DIRT_COMP.require("dirt_comp")?);
    let c = comp_of(id);
    if c == 0 {
        return Err(format!("step=dirt_comp_null id=0x{id:x}"));
    }
    read_f32(c + 0xa4).ok_or_else(|| format!("step=dirt_readback c=0x{c:x}"))
}

/// CVehicleECS_C1C (lights/event state) pointer, for interior-light readback.
fn light_comp(v: Ref) -> Result<(u32, usize), String> {
    unsafe {
        let (_, id) = resolve_car(v)?;
        let comp_of: Lookup = std::mem::transmute(LIGHT_COMP.require("light_comp")?);
        let comp = comp_of(id);
        if comp == 0 {
            return Err(format!("step=no_light_component id=0x{id:x}"));
        }
        Ok((id, comp))
    }
}

/// CVehicleModComponent pointer for the visual rebuild/remove routines, with a
/// sanity check of the +0x304 installed-item array they walk.
fn visual_comp(v: Ref) -> Result<(u32, usize), String> {
    unsafe {
        let (_, id) = resolve_car(v)?;
        let comp_of: Lookup = std::mem::transmute(COMPONENT.require("visual_mod_component")?);
        let comp = comp_of(id);
        if comp == 0 {
            return Err(format!("step=no_mod_component id=0x{id:x}"));
        }
        let count = word(comp + 0x304)
            .ok_or_else(|| format!("step=visual_parts_count comp=0x{comp:x}"))?;
        if count > 1024 {
            return Err(format!("step=visual_parts_count_bad count={count}"));
        }
        if count > 0 {
            let arr = read_usize(comp + 0x308)
                .ok_or_else(|| format!("step=visual_parts_array comp=0x{comp:x}"))?;
            if !pointer_like(arr) || read::<8>(arr).is_none() {
                return Err(format!("step=visual_parts_array_bad arr=0x{arr:x}"));
            }
        }
        Ok((id, comp))
    }
}

/// Applies the current fitted-part list to the visible vehicle appearance.
pub(super) unsafe fn visual_rebuild(v: Ref) -> Result<String, String> {
    let (id, comp) = visual_comp(v)?;
    let rebuild: unsafe extern "C" fn(usize) =
        std::mem::transmute(REBUILD_LOOK.require("visual_rebuild")?);
    rebuild(comp);
    Ok(format!("visual=rebuild_ok id=0x{id:x} component=0x{comp:x}"))
}

/// Removes one item definition from the visible appearance without rebuilding;
/// call `visual_rebuild` afterwards.
pub(super) unsafe fn visual_remove(v: Ref, def: usize) -> Result<(), String> {
    if def == 0 {
        return Ok(());
    }
    let (_, comp) = visual_comp(v)?;
    let remove: unsafe extern "C" fn(usize, usize, u8) =
        std::mem::transmute(REMOVE_LOOK.require("visual_remove")?);
    remove(comp, def, 0);
    Ok(())
}

/// Finds the fitted item definition pointer (or 0) with this item hash.
pub(super) unsafe fn fitted_part_def(v: Ref, item_hash: u32) -> Result<usize, String> {
    let (_, id) = resolve_car(v)?;
    let comp_of: Lookup = std::mem::transmute(COMPONENT.require("mod_component")?);
    let comp = comp_of(id);
    if comp == 0 {
        return Err(format!("step=mod_component_null id=0x{id:x}"));
    }
    let count = word(comp + 0x304).ok_or_else(|| format!("step=parts_count comp=0x{comp:x}"))?;
    if count == 0 {
        return Ok(0);
    }
    if count > 4096 {
        return Err(format!("step=parts_count_bad count={count}"));
    }
    let arr = read_usize(comp + 0x308)
        .ok_or_else(|| format!("step=parts_array comp=0x{comp:x}"))?;
    if arr == 0 {
        return Ok(0);
    }
    for i in 0..count as usize {
        let Some(def) = read_usize(arr + i * 8) else {
            continue;
        };
        if def != 0 && word(def + 0x20) == Some(item_hash) {
            return Ok(def);
        }
    }
    Ok(0)
}

/// Current item in a slot, via the game's GET_MOD_SLOT native.
pub(super) unsafe fn slot_item(v: Ref, slot: u32) -> Option<u32> {
    let r = super::call_native(GET_MOD_SLOT, &[v[0], v[1], u64::from(slot)])?;
    let got = r[0] as u32;
    (got != 0 && got != slot && got != u32::MAX).then_some(got)
}

/// Slot read for Saved Vehicles: `Some(0)` is a known empty slot, `None` is
/// unknown (native missing or the slot hash echoed back), matching Kerosene's
/// readSlot (0 empty, -1 unknown).
pub(super) unsafe fn slot_read(v: Ref, slot: u32) -> Option<u32> {
    if !super::native_exists(GET_MOD_SLOT) {
        return None;
    }
    let r = super::call_native(GET_MOD_SLOT, &[v[0], v[1], u64::from(slot)])?;
    let got = r[0] as u32;
    (got != slot && got != u32::MAX).then_some(got)
}

fn pointer_like(p: usize) -> bool {
    (0x10000..0x7fff_ffff_0000).contains(&p)
}

/// The mod kit the vehicle currently wears (CVehicleModComponent +0x2E0).
pub(super) unsafe fn kit(v: Ref) -> Option<u32> {
    mod_word(v, 0x2e0)
}

/// The recipe the vehicle was last built from (+0x2E4, written by 0x3D45450).
pub(super) unsafe fn recipe(v: Ref) -> Option<u32> {
    mod_word(v, 0x2e4)
}

unsafe fn mod_word(v: Ref, offset: usize) -> Option<u32> {
    let (_, id) = resolve_car(v).ok()?;
    let comp_of: Lookup = std::mem::transmute(COMPONENT.require("mod_component").ok()?);
    let comp = comp_of(id);
    if comp == 0 {
        return None;
    }
    word(comp.checked_add(offset)?)
}

/// Every fitted mod item on the vehicle: (item definition pointer, item hash),
/// from CVehicleModComponent +0x304 count / +0x308 array.
pub(super) unsafe fn fitted_parts(v: Ref) -> Result<Vec<(usize, u32)>, String> {
    let (_, id) = resolve_car(v)?;
    let comp_of: Lookup = std::mem::transmute(COMPONENT.require("mod_component")?);
    let comp = comp_of(id);
    if comp == 0 {
        return Err(format!("step=mod_component_null id=0x{id:x}"));
    }
    let count = word(comp + 0x304).ok_or_else(|| format!("step=parts_count comp=0x{comp:x}"))?;
    if count > 4096 {
        return Err(format!("step=parts_count_bad count={count}"));
    }
    if count == 0 {
        return Ok(Vec::new());
    }
    let arr = read_usize(comp + 0x308)
        .ok_or_else(|| format!("step=parts_array comp=0x{comp:x}"))?;
    if arr == 0 {
        return Ok(Vec::new());
    }
    let mut out = Vec::with_capacity(count as usize);
    for i in 0..count as usize {
        let Some(def) = read_usize(arr + i * 8) else {
            continue;
        };
        if def == 0 {
            continue;
        }
        let Some(hash_addr) = def.checked_add(0x20) else {
            continue;
        };
        let Some(hash) = word(hash_addr) else {
            continue;
        };
        if hash != 0 {
            out.push((def, hash));
        }
    }
    Ok(out)
}

/// Adds mod item hashes via the VISE-verified script native
/// SET_VEHICLE_MOD_ADD(vehicle, hash, false). Returns (calls_made, refused) so
/// restore logs can report both. Deliberately does NOT call the game's internal
/// add-part routine `0x03D1E560`: our Rust call has no SEH guard around it, and
/// a fault there terminates the ViceHook script fiber (VISE itself restores
/// only through this native).
pub(super) unsafe fn add_parts_by_hash(v: Ref, hashes: &[u32]) -> (usize, usize) {
    if hashes.is_empty() {
        return (0, 0);
    }
    if !super::native_exists(ADD_PART) {
        return (0, hashes.len());
    }
    let mut added = 0usize;
    let mut refused = 0usize;
    for &hash in hashes {
        if hash == 0
            || super::call_native(ADD_PART, &[v[0], v[1], u64::from(hash), 0]).is_none()
        {
            refused += 1;
        } else {
            added += 1;
        }
    }
    (added, refused)
}

pub(super) unsafe fn add_part_hash(v: Ref, hash: u32) -> bool {
    add_parts_by_hash(v, &[hash]).0 > 0
}

/// VISE-confirmed installed check (used to verify removals and optional loose
/// part readback). None when the native is missing on this build.
pub(super) unsafe fn is_mod_installed(v: Ref, hash: u32) -> Option<bool> {
    if !super::native_exists(IS_MOD_INSTALLED_ON_VEHICLE) {
        return None;
    }
    super::call_native(
        IS_MOD_INSTALLED_ON_VEHICLE,
        &[v[0], v[1], u64::from(hash)],
    )
    .map(|r| r[0] != 0)
}

/// VISE-confirmed item->slot native: UINT32_MAX means not a mod item.
pub(super) unsafe fn mod_item_slot(hash: u32) -> Option<u32> {
    if !super::native_exists(GET_VEHICLE_MOD_ITEM_SLOT) {
        return None;
    }
    super::call_native(GET_VEHICLE_MOD_ITEM_SLOT, &[u64::from(hash)]).map(|r| r[0] as u32)
}

/// Removes a mod item hash with SET_VEHICLE_MOD_REMOVE (Vehicle, u32).
pub(super) unsafe fn remove_part_hash(v: Ref, hash: u32) -> bool {
    if !super::native_exists(REMOVE_PART) {
        return false;
    }
    super::call_native(REMOVE_PART, &[v[0], v[1], u64::from(hash)]).is_some()
}

/// Reads the current kit's presets with _GET_POSSIBLE_PRESETS_FOR_VEHICLE
/// (0xC16C62D9131B10A7). Uses VISE's live-verified scrArray layout: u32 count
/// at +0x08, u32 capacity at +0x0C, u32 element size at +0x10 (must be 4),
/// data pointer at +0x28. Returns empty when unavailable or malformed.
pub(super) unsafe fn possible_presets(v: Ref) -> Vec<u32> {
    if !super::native_exists(NAT_GET_POSSIBLE_PRESETS) {
        return Vec::new();
    }
    let mut buf = [0u64; 8];
    let out_ptr = buf.as_mut_ptr() as u64;
    if super::call_native(
        NAT_GET_POSSIBLE_PRESETS,
        &[v[0], v[1], out_ptr],
    )
    .is_none()
    {
        return Vec::new();
    }
    let arr = buf[0] as usize;
    if !pointer_like(arr) {
        return Vec::new();
    }
    let count = word(arr + 0x08).unwrap_or(0) as usize;
    let stride = word(arr + 0x10).unwrap_or(0) as usize;
    if count == 0 || count > 512 || stride != 4 {
        return Vec::new();
    }
    let Some(data) = read_usize(arr + 0x28).filter(|&p| pointer_like(p)) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for i in 0..count {
        let Some(raw) = read::<4>(data + i * 4) else {
            break;
        };
        let hash = u32::from_le_bytes(raw);
        if hash != 0 && seen.insert(hash) {
            out.push(hash);
        }
    }
    out
}

/// Replaces/clears a slot through the mod-item natives, without an immediate
/// readback (the mod component settles on the next game frame; the caller
/// polls). VISE live research confirms SET_VEHICLE_MOD_ADD(vehicle, hash,
/// false) replaces whatever sits in its slot, so fitting a replacement does
/// not need a same-tick remove of the old item; clearing a slot still uses
/// SET_VEHICLE_MOD_REMOVE.
pub(super) unsafe fn mutate_slot(
    v: Ref,
    slot: u32,
    item: Option<u32>,
) -> Result<Option<u32>, String> {
    let before = slot_item(v, slot);
    match item {
        Some(new) => {
            if before != Some(new)
                && super::call_native(ADD_PART, &[v[0], v[1], u64::from(new), 0]).is_none()
            {
                return Err(format!(
                    "step=slot_add slot=0x{slot:08x} item=0x{new:08x} native=missing"
                ));
            }
        }
        None => {
            if let Some(cur) = before
                && super::call_native(REMOVE_PART, &[v[0], v[1], u64::from(cur)]).is_none()
            {
                return Err(format!(
                    "step=slot_remove slot=0x{slot:08x} current=0x{cur:08x} native=missing"
                ));
            }
        }
    }
    Ok(before)
}

fn write_byte(at: usize, value: u8) -> bool {
    if !writable(at, 1) {
        return false;
    }
    let mut n = 0usize;
    let ok = unsafe {
        WriteProcessMemory((-1isize) as _, at, &value, 1, &mut n)
    };
    ok != 0 && n == 1
}

/// Resolves the vehicle model's extra entry table (count at +0x24, array at
/// +0x30). Returns (0, 0) when the model has no extra list.
unsafe fn extra_list(v: Ref) -> Result<(u32, usize), String> {
    let (_, id) = resolve_car(v)?;
    let model_of: Lookup = std::mem::transmute(MODEL_COMP.require("model_comp")?);
    let model = model_of(id);
    if model == 0 {
        return Ok((0, 0));
    }
    let count =
        word(model + 0x24).ok_or_else(|| format!("step=model_count model=0x{model:x}"))?;
    if count == 0 {
        return Ok((0, 0));
    }
    if count > 512 {
        return Err(format!("step=model_count_bad count={count}"));
    }
    let arr =
        read_usize(model + 0x30).ok_or_else(|| format!("step=model_array model=0x{model:x}"))?;
    if arr == 0 {
        return Ok((0, 0));
    }
    read::<8>(arr).ok_or_else(|| format!("step=model_array_read arr=0x{arr:x}"))?;
    Ok((count, arr))
}

unsafe fn find_extra(count: u32, arr: usize, index: u32) -> Result<usize, String> {
    let find: unsafe extern "C" fn(i32, usize, i32) -> usize =
        std::mem::transmute(FIND_EXTRA.require("find_extra")?);
    Ok(find(count as i32, arr, index as i32))
}

/// Bitmask of extra indices 0..=12 that this vehicle model actually carries.
pub(super) unsafe fn extras_available_mask(v: Ref) -> Result<u32, String> {
    let (count, arr) = extra_list(v)?;
    if count == 0 || arr == 0 {
        return Ok(0);
    }
    let mut mask = 0u32;
    for i in 0..=12u32 {
        if find_extra(count, arr, i)? != 0 {
            mask |= 1 << i;
        }
    }
    Ok(mask)
}

/// Actual enabled-extra bitmask: each model extra entry has its state in byte
/// +0x5A bit 1 (what IS_VEHICLE_EXTRA_TURNED_ON reads and the renderer uses).
pub(super) unsafe fn read_extra_mask(v: Ref) -> Result<u32, String> {
    let (count, arr) = extra_list(v)?;
    if count == 0 || arr == 0 {
        return Ok(0);
    }
    let mut mask = 0u32;
    for i in 0..=12u32 {
        let entry = find_extra(count, arr, i)?;
        if entry == 0 {
            continue;
        }
        let state = read::<1>(entry + 0x5a)
            .ok_or_else(|| format!("step=extra_state_read entry=0x{entry:x}"))?[0];
        if state & 2 != 0 {
            mask |= 1 << i;
        }
    }
    Ok(mask)
}

pub(super) unsafe fn set_extra_bit(v: Ref, index: u32, on: bool) -> Result<(), String> {
    if index > 12 {
        return Err(format!("step=extra_index value={index} max=12"));
    }
    let (count, arr) = extra_list(v)?;
    if count == 0 || arr == 0 {
        return Err(format!("step=extra_not_on_model bit={index} available=0x0000"));
    }
    let entry = find_extra(count, arr, index)?;
    if entry == 0 {
        return Err(format!("step=extra_not_on_model bit={index} available=0x0000"));
    }
    let state = read::<1>(entry + 0x5a)
        .ok_or_else(|| format!("step=extra_state_read entry=0x{entry:x}"))?[0];
    let next = if on { state | 2 } else { state & !2 };
    if next != state && !write_byte(entry + 0x5a, next) {
        return Err(format!(
            "step=extra_state_write entry=0x{entry:x} bit={index} state=0x{state:02x}->0x{next:02x}"
        ));
    }
    let got = read::<1>(entry + 0x5a)
        .ok_or_else(|| format!("step=extra_state_readback entry=0x{entry:x}"))?[0];
    if (got & 2 != 0) != on {
        return Err(format!(
            "step=extra_state_readback entry=0x{entry:x} bit={index} expected_on={on} state=0x{got:02x}"
        ));
    }
    Ok(())
}

/// Pending command value written by SET_VEHICLE_CHEAT_POWER_INCREASE.
pub(super) unsafe fn power_readback(v: Ref) -> Result<f32, String> {
    let (_, id) = resolve_car(v)?;
    let comp_of: Lookup = std::mem::transmute(POWER_COMP.require("power_comp")?);
    let c = comp_of(id);
    if c == 0 {
        return Err(format!("step=power_component_null id=0x{id:x}"));
    }
    read_f32(c + 0x78 + 0x40).ok_or_else(|| format!("step=power_readback c=0x{c:x}"))
}

/// Readback of the game's visual-event state bit for SET_VEHICLE_INTERIORLIGHT.
pub(super) unsafe fn interior_light_state(v: Ref) -> Result<bool, String> {
    let (_, comp) = light_comp(v)?;
    let index_of: unsafe extern "C" fn(u32) -> i32 =
        std::mem::transmute(EVENT_INDEX.require("event_index")?);
    // Low dword of the first visual event id hash at 0x6700B78.
    let idx = index_of(0xbd3f844b);
    if !(0..64).contains(&idx) {
        return Err(format!("step=interior_event_index idx={idx}"));
    }
    // CVehicleVisualAppearance active 64-bit event mask at +0x20 (the
    // dispatch path 0x6C4F0 sets/clears this bit synchronously; +0x28 is the
    // secondary/synced mask, not the one SET_VEHICLE_INTERIORLIGHT updates).
    let bits = read_usize(comp + 0x20).ok_or_else(|| format!("step=interior_bits comp=0x{comp:x}"))?;
    Ok(bits & (1usize << idx as usize) != 0)
}

/// Real underglow parts from the game's vehicle part data: one part per
/// slot (front/back/side) for each of the 11 kit styles. The slots are the
/// game's playable underglow slots; fitting through the mod-item natives
/// replaces the part in its slot. Approach per Kerosene (MIT).
pub(super) const UNDERGLOW_SLOTS: [u32; 3] = [0x52B492A1, 0x15CEB2AA, 0xD0A6F538];
pub(super) const UNDERGLOW_PARTS: [[u32; 11]; 3] = [
    [
        0x2A18A730, 0x43AB09B5, 0x785F13E4, 0xD5457B3F, 0xC2AE7761, 0xAB153B59,
        0xFEBAD218, 0xC93E3450, 0x3526364F, 0x4B582EF5, 0xEAB7C4E7,
    ],
    [
        0x36AB438A, 0xE33799D5, 0x6CA7E944, 0x175266E7, 0xD680A1A0, 0xA1B65BC9,
        0x592E305F, 0x81764A1E, 0x2EC0E71F, 0x3FF528DF, 0xADF26B77,
    ],
    [
        0x469FDD01, 0x7EA2CFD7, 0xE811A2DF, 0x7DE955B9, 0x0E175337, 0x7DA1FD65,
        0xC95F128B, 0x0E648F6F, 0x924557AF, 0x7F011FA7, 0x677C080C,
    ],
];

#[test]
fn paint_rows_use_recipe_parts_and_rainbow_stays_disabled() {
    use crate::vehicle_tools::garage::{PAINTS, PAINT_SLOT_PRIMARY, PAINT_SLOT_SECONDARY};
    assert!(!supported(Rainbow));
    assert!(!supported(Strip1));
    assert!(!supported(Strip2));
    let mut names = std::collections::HashSet::new();
    let mut primaries = std::collections::HashSet::new();
    let mut secondaries = std::collections::HashSet::new();
    for (i, c) in PAINTS.iter().enumerate() {
        assert!(names.insert(c.name), "duplicate name {}", c.name);
        assert!(primaries.insert(c.primary), "duplicate primary {}", c.name);
        assert!(secondaries.insert(c.secondary), "duplicate secondary {}", c.name);
        assert_eq!(
            paint_entry(Primary, i),
            Some((c.name, c.primary, PAINT_SLOT_PRIMARY))
        );
        assert_eq!(
            paint_entry(Secondary, i),
            Some((c.name, c.secondary, PAINT_SLOT_SECONDARY))
        );
    }
    assert_eq!(paint_entry(Primary, PAINTS.len()), None);
    assert_eq!(paint_entry(Glow, 0), None);
}

#[test]
fn rejects_stale_or_wrong_entity() {
    assert!(valid_id(0x40001));
    assert!(!valid_id(0x5ffff));
    assert!(!valid_id(1));
    assert_eq!(read::<4>(0), None);
}

#[test]
fn color_validation_rejects_non_normalized_and_unreadable_data() {
    let values = [0.0f32, 1., -0.01, 1.1, f32::NAN, f32::INFINITY];
    let base = values.as_ptr() as usize;
    assert_eq!(channel(base), Some(0.0));
    assert_eq!(channel(base + 4), Some(1.0));
    for i in 2..values.len() {
        assert_eq!(channel(base + i * 4), None)
    }
    assert!(!writable(0, 12));
    assert!(!writable(fingerprint as *const () as usize, 12));
}

#[test]
fn page_writable_accepts_private_and_mapped_writable_pages_and_reports_rejects() {
    let base = 0x2000_0000usize;
    let mk = |state, protection, kind, size| Page {
        base,
        size,
        state,
        protection,
        kind,
        ..Page::default()
    };
    // MEM_PRIVATE and MEM_MAPPED with RW / WC / ERW / EWC are accepted.
    for kind in [MEM_PRIVATE, MEM_MAPPED] {
        for prot in [
            PAGE_READWRITE,
            PAGE_WRITECOPY,
            PAGE_EXECUTE_READWRITE,
            PAGE_EXECUTE_WRITECOPY,
            PAGE_READWRITE | 0x400, // PAGE_WRITECOMBINE modifier
        ] {
            assert!(page_writable(&mk(MEM_COMMIT, prot, kind, 0x1000), base + 0x10, 12).is_ok());
        }
    }
    // Guard page, read-only, uncommitted, MEM_IMAGE, and out-of-bounds are rejected.
    for (p, addr, len) in [
        (mk(MEM_COMMIT, PAGE_READWRITE | PAGE_GUARD, MEM_PRIVATE, 0x1000), base, 12),
        (mk(MEM_COMMIT, 0x02, MEM_PRIVATE, 0x1000), base, 12), // PAGE_READONLY
        (mk(0x2000, PAGE_READWRITE, MEM_PRIVATE, 0x1000), base, 12), // MEM_RESERVE
        (mk(MEM_COMMIT, PAGE_READWRITE, 0x1000000, 0x1000), base, 12), // MEM_IMAGE
        (mk(MEM_COMMIT, PAGE_READWRITE, MEM_PRIVATE, 0x10), base + 8, 12), // overflow
    ] {
        let err = page_writable(&p, addr, len).unwrap_err();
        assert!(err.starts_with("step=writable "), "{err}");
    }
}

#[test]
fn paint_and_tank_validators_emit_step_diagnostics() {
    // Paint allows finite HDR/sentinel values but rejects NaN/Inf.
    assert!(validate_paint_before([0.0, 0.5, 1.0], 0x1000).is_ok());
    assert!(validate_paint_before([-1.0, 1.5, 0.0], 0x1000).is_ok());
    let pe = validate_paint_before([f32::NAN, 0.0, 0.0], 0x1000).unwrap_err();
    assert!(pe.starts_with("step=paint_before "), "{pe}");
    assert!(paint_matches([0.1, 0.2, 0.3], [0.1, 0.2, 0.3]));
    assert!(!paint_matches([0.1, 0.2, 0.3], [0.1, 0.2, 0.4]));

    // Tank only rejects invalid capacities and non-finite fields; odd existing
    // levels/fractions are tolerated because FILL clamps/lifts them.
    assert!(validate_tank(0, 1, 65.0, 65.0, 1.0).is_ok());
    assert!(validate_tank(0, 1, 65.0, 100.0, 1.5).is_ok());
    assert!(validate_tank(0, 1, 65.0, -0.01, -0.01).is_ok());
    for bad in [
        (0.0, 0.0, 0.0),
        (f32::NAN, 0.0, 0.0),
        (65.0, f32::NAN, 0.5),
        (65.0, 10.0, f32::INFINITY),
    ] {
        let err = validate_tank(0, 1, bad.0, bad.1, bad.2).unwrap_err();
        assert!(err.starts_with("step=tank_values "), "{err}");
    }
}

#[test]
fn livery_gate_and_neon_state_helpers_are_checked_by_step() {
    assert!(livery_gate(LIVERY_READY_BIT, 0x1000).is_ok());
    for (flags, obj) in [(0u32, 0x1000usize), (LIVERY_READY_BIT, 0)] {
        let err = livery_gate(flags, obj).unwrap_err();
        assert!(err.starts_with("step=livery_gate "), "{err}");
        let err = livery_available_gate(flags, obj).unwrap_err();
        assert!(err.starts_with("no liveries on this model "), "{err}");
    }
    assert!(livery_available_gate(LIVERY_READY_BIT, 0x1000).is_ok());

    let mut state = [0u8; 32];
    set_neon_state(&mut state, Glow, true);
    assert_eq!(state[0], 1);
    assert_eq!(state[1], 1);
    assert_eq!(&state[8..12], &[1, 1, 1, 1]);
    set_neon_state(&mut state, Strip2, false);
    assert_eq!(&state[8..12], &[1, 0, 1, 1]);
    assert_eq!((state[0], state[1]), (1, 1));
    set_neon_state(&mut state, Glow, false);
    assert_eq!(state[0], 0);
    assert_eq!(state[1], 0);
    assert_eq!(&state[8..12], &[0, 0, 0, 0]);

    let mut strip = [0u8; 32];
    for (tool, index) in [(Strip1, 8), (Strip2, 9), (Strip3, 10), (Strip4, 11)] {
        strip.fill(0);
        set_neon_state(&mut strip, tool, true);
        assert_eq!((strip[0], strip[1]), (1, 1));
        assert_eq!(strip[index], 1);
        assert_eq!(strip.iter().filter(|&&b| b == 1).count(), 3);
    }
    // Turning off one strip keeps the shared enables while another is on,
    // and clears them once the last strip is off.
    strip.fill(0);
    set_neon_state(&mut strip, Strip1, true);
    set_neon_state(&mut strip, Strip2, true);
    set_neon_state(&mut strip, Strip1, false);
    assert_eq!((strip[0], strip[1], strip[8], strip[9]), (1, 1, 0, 1));
    set_neon_state(&mut strip, Strip2, false);
    assert_eq!((strip[0], strip[1]), (0, 0));
}
