//! Only the KitLookup entry is modified. The relay has no callback into the DLL.
//! All game instructions, including the bytes used for restoration, come from disk.
use super::*;
use std::ffi::c_void;
use std::io::{Read, Seek, SeekFrom};
use std::sync::atomic::AtomicUsize;
const SITE: usize = 0x65fb0;
const PREFIX: [u8; 17] = [
    0x0f, 0xb6, 0xc1, 0x48, 0x8d, 0x0c, 0x40, 0xc1, 0xe1, 0x04, 0x48, 0x03, 0x0d, 0xff, 0x06, 0xaf,
    0x0a,
];
const HEAD: usize = 4096;
#[link(name = "kernel32")]
unsafe extern "system" {
    fn VirtualAlloc(addr: *mut c_void, len: usize, flags: u32, protection: u32) -> *mut c_void;
    fn VirtualProtect(addr: *mut c_void, len: usize, protection: u32, old: *mut u32) -> i32;
    fn FlushInstructionCache(process: *mut c_void, addr: *const c_void, len: usize) -> i32;
}
fn image() -> Result<[u8; 17], &'static str> {
    let mut file =
        std::fs::File::open(r"G:\GTA VI\game_scarlett_master.exe").map_err(|_| "file-open")?;
    let mut read = |rva: usize, buf: &mut [u8]| {
        file.seek(SeekFrom::Start((rva - 0xc00) as u64))
            .and_then(|_| file.read_exact(buf))
            .map_err(|_| "file-read")
    };
    let mut bytes = [0; 17];
    read(SITE, &mut bytes)?;
    if bytes != PREFIX {
        return Err("file-mismatch");
    }
    for (rva, expected) in [
        (0x694620, [0x41, 0x57, 0x41, 0x56, 0x56]),
        (0x257fe90, [0x48, 0x89, 0xd0, 0x89, 0xca]),
    ] {
        let mut check = [0; 5];
        read(rva, &mut check)?;
        if check != expected {
            return Err("asset-api");
        }
    }
    Ok(bytes)
}
fn rel(end: usize, to: usize) -> [u8; 4] {
    ((to as isize - end as isize) as i32).to_le_bytes()
}
fn relay(base: usize, addr: usize, original: [u8; 17]) -> Vec<u8> {
    // Store zero only. Walk immutable nodes with ID at +0 and next at +58.
    let mut code = vec![
        0x84, 0xc9, 0x75, 23, // test cl,cl; jnz stock
        0x48, 0x8b, 0x05,
    ];
    code.extend(rel(addr + 11, addr + HEAD));
    code.extend([
        0x48, 0x85, 0xc0, 0x74, 11, // test rax,rax; jz stock
        0x39, 0x10, 0x74, 6, // cmp [rax],edx; je found
        0x48, 0x8b, 0x40, 0x58, 0xeb, 0xf1, 0xc3,
    ]); // next; loop; found: ret
    code.extend(&original[..13]);
    code.extend(rel(addr + 27 + 17, base + 0xab566c0));
    code.push(0xe9);
    code.extend(rel(addr + 49, base + SITE + 17));
    code
}
pub(super) struct Hook {
    site: usize,
    mem: usize,
    original: [u8; 17],
    pub installed: bool,
}
impl Hook {
    unsafe fn new(base: usize, original: [u8; 17]) -> Result<Self, &'static str> {
        let site = base + SITE;
        let mut mem = 0;
        for delta in (0x10000..0x60000000usize).step_by(0x10000) {
            for candidate in [base.checked_sub(delta), base.checked_add(delta)]
                .into_iter()
                .flatten()
            {
                if candidate < 0x10000 {
                    continue;
                }
                mem = VirtualAlloc(candidate as *mut _, HEAD * 2, 0x3000, 4) as usize;
                if mem != 0 {
                    break;
                }
            }
            if mem != 0 {
                break;
            }
        }
        if mem == 0 {
            return Err("relay-allocation");
        }
        let code = relay(base, mem, original);
        std::ptr::copy_nonoverlapping(code.as_ptr(), mem as *mut u8, code.len());
        if VirtualProtect(mem as *mut _, HEAD, 0x20, &mut 0) == 0
            || FlushInstructionCache(-1isize as *mut _, mem as *const _, code.len()) == 0
        {
            return Err("relay-protection");
        }
        Ok(Self {
            site,
            mem,
            original,
            installed: false,
        })
    }
    // Publish the aligned entry word first on install and last on restore.
    // Keep relay and records alive for readers already executing during removal.
    unsafe fn patch(&mut self, install: bool) -> Result<(), &'static str> {
        let mut bytes = self.original;
        if install {
            bytes.fill(0x90);
            bytes[0] = 0xe9;
            bytes[1..5].copy_from_slice(&rel(self.site + 5, self.mem));
        }
        let mut old = 0;
        if VirtualProtect(self.site as *mut _, 17, 0x40, &mut old) == 0 {
            return Err("site-protection");
        }
        let entry = || {
            std::ptr::write_volatile(
                self.site as *mut u64,
                u64::from_le_bytes(bytes[..8].try_into().unwrap()),
            )
        };
        if install {
            entry();
            FlushInstructionCache(-1isize as *mut _, self.site as *const _, 8);
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr().add(8), (self.site + 8) as *mut u8, 9);
        if !install {
            entry();
        }
        self.installed = install;
        let flushed = FlushInstructionCache(-1isize as *mut _, self.site as *const _, 17);
        if VirtualProtect(self.site as *mut _, 17, old, &mut 0) == 0 {
            return Err("restore-protection");
        }
        if flushed == 0 {
            return Err("flush");
        }
        Ok(())
    }
    pub unsafe fn remove(&mut self) {
        if self.installed {
            let result = self.patch(false);
            log(format!("hair hook remove rva=0x65FB0 result={result:?}"));
        }
    }
    unsafe fn head(&self) -> &AtomicUsize {
        &*((self.mem + HEAD) as *const AtomicUsize)
    }
}
type Lookup = unsafe extern "system" fn(u32, u32) -> usize;
// Component layout and inheritance adapted from HairStudio (MIT).
#[repr(C, align(16))]
struct Node {
    record: [u8; 88],
    next: usize,
}
unsafe fn clone_kit(lookup: Lookup, template: u32, style: &Style, next: usize) -> Option<usize> {
    let mut id = template;
    let mut components: Vec<[u64; 23]> = Vec::new();
    let mut node = Box::new(Node {
        record: [0; 88],
        next,
    });
    for depth in 0..16 {
        let record = lookup(0, id);
        if !plausible_ptr(record) {
            return None;
        }
        if depth == 0 && !safe_read_bytes(record, &mut node.record) {
            return None;
        }
        let count = safe_read::<u32>(record + 12)?;
        if count > 64 {
            return None;
        }
        let data = safe_read::<usize>(record + 16)?;
        for i in 0..count as usize {
            let c = safe_read::<[u64; 23]>(data.checked_add(i * 184)?)?;
            if !components.iter().any(|a| a[0] as u32 == c[0] as u32) {
                components.push(c)
            }
        }
        let parent = safe_read::<u32>(record + 4)?;
        if parent == 0 || parent == id {
            break;
        }
        id = parent;
    }
    components.iter_mut().find(|c| c[0] as u32 == 0x44e21c90)?[1] = style.drawable;
    node.record[..4].copy_from_slice(&style.id.to_le_bytes());
    node.record[12..16].copy_from_slice(&(components.len() as u32).to_le_bytes());
    let ptr = components.leak().as_ptr() as usize;
    node.record[16..24].copy_from_slice(&ptr.to_le_bytes());
    Some(Box::into_raw(node) as usize)
}
pub(super) unsafe fn prepare(
    slot: &mut Option<Hook>,
    base: usize,
    character: u32,
    s: &Style,
) -> Result<(&'static str, u32), &'static str> {
    if crate::is_module_loaded(windows::core::w!("HairStudioAddon.asi")) {
        return Err("addon-loaded");
    }
    let original = image()?;
    if !plausible_ptr(safe_read::<usize>(base + 0xab566c0).unwrap_or_default()) {
        return Err("kit-store");
    }
    let registry = safe_read::<usize>(base + 0x9dc62c8)
        .filter(|p| plausible_ptr(*p))
        .ok_or("registry")?;
    let cap = safe_read::<u32>(registry)
        .filter(|&n| n > 0)
        .ok_or("capacity")?;
    let table = safe_read::<usize>(registry + 8)
        .filter(|p| plausible_ptr(*p))
        .ok_or("table")?;
    let model: unsafe extern "system" fn(u64, u32) -> usize = std::mem::transmute(base + 0x694620);
    let asset: unsafe extern "system" fn(u32, usize, u64) -> usize =
        std::mem::transmute(base + 0x257fe90);
    if model(s.drawable, 1) == 0 || asset(cap, table, s.drawable) == 0 {
        return Err("drawable");
    }
    let lookup: Lookup = std::mem::transmute(base + SITE);
    if slot.is_none() {
        *slot = Some(Hook::new(base, original)?)
    }
    let h = slot.as_mut().unwrap();
    let head = h.head();
    if head_record(h, s.id) == 0 {
        if lookup(0, s.id) != 0 {
            return Err("id-collision");
        }
        let stock = if character == CHAR_HASH_JASON {
            0xb54c9127
        } else {
            0x359a836e
        };
        let ids = std::iter::once(stock).chain(
            clothing_items(character, ClothingType::Hair)
                .iter()
                .map(|item| equipped_id(character, item.id)),
        );
        let record = ids
            .filter(|&id| id != 0)
            .find_map(|id| clone_kit(lookup, id, s, head.load(Ordering::Acquire)))
            .ok_or("template")?;
        head.store(record, Ordering::Release);
    }
    let status = if h.installed {
        "reused"
    } else {
        h.patch(true)?;
        log("hair hook install rva=0x65FB0 result=ok");
        "installed"
    };
    let record = lookup(0, s.id);
    if record == 0 || record != head_record(h, s.id) {
        return Err("lookup");
    }
    let count = safe_read::<u32>(record + 12).ok_or("component-count")?;
    let data = safe_read::<usize>(record + 16).ok_or("components")?;
    if !(0..count.min(1024)).any(|i| {
        let addr = data + i as usize * 184;
        safe_read::<u32>(addr) == Some(0x44e21c90) && safe_read::<u64>(addr + 8) == Some(s.drawable)
    }) {
        return Err("drawable-readback");
    }
    Ok((status, 0x44e21c90))
}
unsafe fn head_record(h: &Hook, id: u32) -> usize {
    let mut ptr = h.head().load(Ordering::Acquire);
    while ptr != 0 {
        let node = &*(ptr as *const Node);
        if node.record[..4] == id.to_le_bytes() {
            return ptr;
        }
        ptr = node.next;
    }
    0
}
#[test]
fn relay_routes_misses_back_after_original_span() {
    let code = relay(0x140000000, 0x141000000, PREFIX);
    assert_eq!(code.len(), 49);
    assert_eq!(code[26], 0xc3);
    for (end, offset, target) in [(4, 3, 27), (16, 15, 27), (20, 19, 26), (26, 25, 11)] {
        assert_eq!(end + code[offset] as i8 as i32, target)
    }
    for (end, target) in [(11, 0x141001000i64), (44, 0x14ab566c0), (49, 0x140065fc1)] {
        let disp = i32::from_le_bytes(code[end - 4..end].try_into().unwrap());
        assert_eq!(0x141000000i64 + end as i64 + disp as i64, target);
    }
}
