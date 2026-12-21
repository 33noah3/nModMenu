//! Held-object finish. Only follow the primary current-slot branch.
use super::*;

const SLOT: usize = 0x5097680;
const HELD: usize = 0x1D89D0;
const WEAPON: usize = 0x4EAA5A0;
const REFERENCE: usize = 0x512AEA0;
const RESOLVE: usize = 0x133BBD0;
const COMPONENT: usize = 0x50705D0;
const RENDER: usize = 0x4672F0;
const COLOR_COUNT: usize = 0x8F235DC;

pub(super) unsafe fn supported(base: usize, size: usize) -> bool {
    let functions = [
        (
            SLOT,
            [
                0x83, 0xFA, 0x11, 0x77, 0x1B, 0x89, 0xD0, 0x0F, 0xB6, 0x84, 0x01, 0x88, 0x00, 0x00,
                0x00, 0x48,
            ],
        ),
        (
            HELD,
            [
                0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83,
                0xEC, 0x38,
            ],
        ),
        (
            WEAPON,
            [
                0x48, 0x83, 0xEC, 0x28, 0xE8, 0x17, 0x00, 0x00, 0x00, 0x48, 0x85, 0xC0, 0x74, 0x09,
                0x48, 0x8B,
            ],
        ),
        (
            REFERENCE,
            [
                0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x89, 0xD6, 0x40, 0xB7, 0x01, 0x41,
                0x83, 0xF8,
            ],
        ),
        (
            RESOLVE,
            [
                0x56, 0x48, 0x83, 0xEC, 0x20, 0xE8, 0xF6, 0xB6, 0x0F, 0xFF, 0x48, 0x85, 0xC0, 0x74,
                0x1E, 0x48,
            ],
        ),
        (
            COMPONENT,
            [
                0x48, 0x8B, 0x41, 0x10, 0x41, 0xB8, 0x01, 0x00, 0x00, 0x00, 0xC4, 0x42, 0xE9, 0xF7,
                0xC0, 0x48,
            ],
        ),
        (
            RENDER,
            [
                0x48, 0x83, 0xC1, 0x18, 0x31, 0xD2, 0xE9, 0xD5, 0x92, 0xC0, 0x04, 0xCC, 0xCC, 0xCC,
                0xCC, 0xCC,
            ],
        ),
    ];
    size >= COLOR_COUNT + 4
        && functions
            .iter()
            .all(|(rva, bytes)| check_prologue(base, size, *rva, bytes) != 0)
}

type Checked<T> = Result<T, &'static str>;

unsafe fn pointer(addr: usize) -> Checked<usize> {
    read_ptr(addr)
        .filter(|&p| plausible_ptr(p) && read_u32(p).is_some())
        .ok_or("invalid_pointer")
}

#[derive(Clone, Copy, PartialEq)]
struct Held {
    id: u32,
    weapon: usize,
    hash: u32,
    entity: usize,
}

unsafe fn held(base: usize) -> Checked<Held> {
    let (_, id) = local_ped(base).ok_or("no_ped")?;
    let manager: unsafe extern "C-unwind" fn(u32) -> usize =
        core::mem::transmute(FN_WEAPON_MANAGER.load(Ordering::Acquire));
    let mgr = manager(id);
    if !plausible_ptr(mgr) {
        return Err("manager");
    }
    let slot = mgr + OFF_WEAPON_MANAGER_CURRENT;
    let mut index = [0u8];
    if !safe_read_bytes(slot + 0x88, &mut index)
        || index[0] == 0xff
        || index[0] as u16 >= read_u16(mgr + OFF_MANAGER_SLOT_COUNT).ok_or("slot_count")?
    {
        return Err("empty_slot");
    }
    let slots = pointer(slot + 0x78)?;
    let entry = pointer(slots + index[0] as usize * 8)?;
    let get_slot: unsafe extern "C-unwind" fn(usize, u32) -> usize =
        core::mem::transmute(base + SLOT);
    if get_slot(slot, 0) != entry {
        return Err("slot_changed");
    }
    let owner = pointer(entry)?;
    if read_u32(owner + OFF_ENTITY_ID).is_none() || read_ptr(entry + 0x80).is_none() {
        return Err("owner");
    }
    let entity_fn: unsafe extern "C-unwind" fn(usize, usize) -> usize =
        core::mem::transmute(base + HELD);
    let entity = entity_fn(entry + 0x80, owner);
    if !plausible_ptr(entity) {
        return Err("no_held_entity");
    }
    let eid = read_u32(entity + OFF_ENTITY_ID).ok_or("entity_id")?;
    if eid & 0x3E0000 != 0x80000 || eid & 0x1ffff == 0x1ffff {
        return Err("entity_type");
    }
    let lookup: unsafe extern "C-unwind" fn(u32) -> usize = core::mem::transmute(base + WEAPON);
    let weapon = lookup(eid);
    if !plausible_ptr(weapon) || current_weapon(id) != weapon {
        return Err("not_current");
    }
    let hash = read_u32(weapon + 0x10).ok_or("weapon_hash")?;
    if !WEAPONS
        .iter()
        .enumerate()
        .any(|(i, w)| w.hash == hash && weapon_valid(i))
    {
        return Err("unknown_or_unarmed");
    }
    Ok(Held {
        id,
        weapon,
        hash,
        entity,
    })
}

#[derive(Clone, Copy, PartialEq)]
struct Palette {
    max: u32,
    row_max: u8,
    rows: u32,
    render: Option<usize>,
}

fn render_max(rows: &[u8]) -> u32 {
    rows.chunks_exact(4)
        .map(|row| row[1].saturating_sub(1).min(127))
        .max()
        .unwrap_or(0) as u32
}

unsafe fn palette(base: usize, entity: usize) -> Checked<Palette> {
    let ext = pointer(entity + 0x28)?;
    // Both component lookups traverse this array and dereference every entry.
    let count = read_u32(ext + 0x1c)
        .filter(|n| (1..=256).contains(n))
        .ok_or("component_count")?;
    let list = pointer(ext + 0x20)?;
    read_ptr(ext + 0x28).ok_or("extension")?;
    for i in 0..count as usize {
        let c = pointer(list + i * 8)?;
        read_u32(c + 0x10).ok_or("component_id")?;
    }
    let component: unsafe extern "C-unwind" fn(usize, u32) -> usize =
        core::mem::transmute(base + COMPONENT);
    let c = component(ext + 0x18, 0x11);
    if c != 0 {
        if !plausible_ptr(c)
            || !read_f32(c + 0x128).is_some_and(f32::is_finite)
            || !read_f32(c + 0x12c).is_some_and(f32::is_finite)
            || read_u32(c + 0x228).is_none()
        {
            return Err("component");
        }
        let count = read_u32(base + COLOR_COUNT).ok_or("color_count")?;
        return Ok(Palette {
            max: count.saturating_sub(1),
            row_max: 0,
            rows: 0,
            render: None,
        });
    }
    let lookup: unsafe extern "C-unwind" fn(usize) -> usize = core::mem::transmute(base + RENDER);
    let render = lookup(ext);
    if !plausible_ptr(render)
        || read_u32(entity + 0xb4).is_none()
        || !read_f32(render + 0x30).is_some_and(f32::is_finite)
    {
        return Err("renderer");
    }
    let data = pointer(render + 0x28)?;
    let n = read_u32(data + 4)
        .filter(|n| (1..=4096).contains(n))
        .ok_or("row_count")?;
    let mut rows = vec![0u8; n as usize * 4];
    if !safe_read_bytes(pointer(data + 8)?, &mut rows) {
        return Err("rows");
    }
    let row_max = rows.chunks_exact(4).map(|row| row[1]).max().unwrap_or(0);
    Ok(Palette {
        max: render_max(&rows),
        row_max,
        rows: n,
        render: Some(render),
    })
}

#[repr(align(16))]
struct Reference([u64; 2]);

unsafe fn apply(
    base: usize,
    index: u32,
    expected: Option<Held>,
    detail: &mut String,
) -> Checked<Held> {
    use std::fmt::Write;
    if flags() & F_TINT == 0 {
        return Err("unavailable");
    }
    let h = held(base)?;
    if expected.is_some_and(|old| old != h) {
        return Err("transition");
    }
    if !crate::weapons::finish_meta::has_finishes(h.hash) {
        return Err("no_finish");
    }
    let mut carried = [0usize; 33];
    let carried_before = carried_weapons(h.id, &mut carried).unwrap_or(0);
    let mut reference = Reference([0; 2]);
    let convert: unsafe extern "C-unwind" fn(usize, *mut Reference, u32) =
        core::mem::transmute(base + REFERENCE);
    let resolve: unsafe extern "C-unwind" fn(*const Reference) -> usize =
        core::mem::transmute(base + RESOLVE);
    convert(h.entity, &mut reference, 2);
    if reference.0[0] == 0 || resolve(&reference) != h.entity {
        return Err("reference");
    }
    let p = palette(base, h.entity)?;
    let get = || {
        call_native4(NAT_OBJECT_TINT_GET, &reference.0)
            .map(|v| v[0] as i32)
            .ok_or("readback")
    };
    let before = get()?;
    let _ = write!(
        detail,
        " hash=0x{:08X} bound={} rows={} row_max={} carried_before={carried_before} before={before} branch={}",
        h.hash,
        p.max,
        p.rows,
        p.row_max,
        if p.render.is_some() {
            "render"
        } else {
            "component"
        }
    );
    if p.max == 0 {
        // The held model's render rows have no alternate entry and it has no
        // tint component, so the object tint field cannot change its look.
        return Err("no_palette");
    }
    if index > p.max || before < 0 || before as u32 > p.max {
        return Err("out_of_range");
    }
    if held(base)? != h || resolve(&reference) != h.entity || palette(base, h.entity)? != p {
        return Err("changed_before");
    }
    let [lo, hi] = reference.0;
    call_native4(NAT_OBJECT_TINT_SET, &[lo, hi, index as u64]).ok_or("dispatch")?;
    if held(base)? != h || resolve(&reference) != h.entity || palette(base, h.entity)? != p {
        return Err("changed_after");
    }
    let after = get()?;
    let carried_after = carried_weapons(h.id, &mut carried).unwrap_or(0);
    let _ = write!(detail, " after={after} carried_after={carried_after}");
    if let Some(render) = p.render {
        let effective = read_f32(render + 0x30).ok_or("effective")?;
        let _ = write!(detail, " effective={effective}");
        if effective != index as f32 {
            return Err("render_mismatch");
        }
    }
    if after != index as i32 {
        return Err("readback_mismatch");
    }
    if carried_after != carried_before {
        return Err("carried_changed");
    }
    Ok(h)
}

// Remember only the most recent verified choice for the same ped and model.
// Recheck once on a held-weapon transition, never write continuously.
static CHOICE: AtomicU64 = AtomicU64::new(0);
static PED: AtomicU32 = AtomicU32::new(0);
static LAST: AtomicUsize = AtomicUsize::new(0);

pub(super) unsafe fn tick(base: usize, request: i32) {
    let choice = CHOICE.load(Ordering::Acquire);
    let mut expected = None;
    let index = if request >= 0 {
        CHOICE.store(0, Ordering::Release);
        request as u32
    } else {
        if choice == 0 {
            return;
        }
        let Some((_, id)) = local_ped(base) else {
            return;
        };
        if id != PED.load(Ordering::Acquire) {
            CHOICE.store(0, Ordering::Release);
            return;
        }
        let weapon = current_weapon(id);
        if LAST.swap(weapon, Ordering::AcqRel) == weapon || weapon == 0 {
            return;
        }
        if read_u32(weapon + 0x10) != Some((choice >> 32) as u32) {
            return;
        }
        match held(base) {
            Ok(h) if h.weapon == weapon && h.hash == (choice >> 32) as u32 => expected = Some(h),
            _ => {
                log("weapons: action=finish path=reequip result=unstable");
                return;
            }
        }
        choice as u32
    };
    let mut detail = String::new();
    let result = match apply(base, index, expected, &mut detail) {
        Ok(h) => {
            PED.store(h.id, Ordering::Release);
            LAST.store(h.weapon, Ordering::Release);
            CHOICE.store(((h.hash as u64) << 32) | index as u64, Ordering::Release);
            "matched"
        }
        Err(reason) => reason,
    };
    log(format!(
        "weapons: action=finish path=held+SET_OBJECT_TINT_INDEX index={index} reapply={}{} result={result}",
        request < 0,
        detail
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn model_palette_bounds_are_inclusive() {
        assert_eq!(render_max(&[]), 0);
        assert_eq!(render_max(&[0, 0, 0, 0, 0, 1, 0, 0]), 0);
        assert_eq!(render_max(&[0, 8, 0, 0, 0, 3, 0, 0]), 7);
        assert_eq!(render_max(&[0, 255, 0, 0]), 127);
    }
}
