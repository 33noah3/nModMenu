//! Shared script-task create helper for the World Spawner and Model Changer.
//!
//! ViceHook's `spawnPed`/`spawnObject` exports use a task-type token from the
//! calling script program. A running game thread can be in a script program
//! whose type table lacks the ped/object create type; ViceHook then refuses
//! immediately ("no ped/object task type in this script program"). This module
//! implements the documented async-task path itself (ViceHook `docs/SPAWNING.md`,
//! MIT; Kerosene's program-lending approach, MIT) using only ViceHook's native
//! table and read-only inspection of program metadata, except for a temporary
//! one-field program swap that is restored immediately after the create call.
//!
//! `_CREATE_PED_OUTFIT_VARIANT` (VISE alias `VI_CREATE_PED_ASYNC`) is the
//! 14-cell ped create task used by Model Changer and the World Spawner; the
//! object create uses the 11-cell `CREATE_OBJECT` task. Both are pinned before
//! returning and polled by the owning fiber on following frames. A task is
//! never unpinned while it is still running.

use crate::player::{call_native, native_exists};
use std::ffi::c_void;
use std::sync::Mutex;

const NAT_PED_TASK: u64 = 0x50C4_00F3_3D4A_0D55;
const NAT_OBJECT_TASK: u64 = 0x5A67_CA80_1EB4_3EC7;

const CREATE_PED: u64 = 0x84FA_C91E_D5FE_7B56;
const CREATE_OBJECT: u64 = 0xB5D9_3148_0F97_5EE7;

const RVA_TASK_PIN: usize = 0x0381_A110;
const RVA_TASK_UNPIN: usize = 0x0205_D410;
const RVA_TLS_INDEX: usize = 0x06E0_8B2C;
const PIN_TLS_LOAD_OFFSET: usize = 0xDC;
const RECORD_STRIDE: usize = 136;
const MAX_RANGES: usize = 64;
const MAX_PROGRAM_RANGES: u32 = 512;
const MAX_IMPORT_PROGRAMS: usize = 64;
const SHARED_PROGRAM_BASES: [usize; 2] = [0x5_5000_0000, 0x5_4800_0000];

const PROLOGUE_TASK_PIN: [u8; 16] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x38, 0x48, 0x89, 0xD7,
];
const PROLOGUE_TASK_UNPIN: [u8; 16] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x83, 0x39, 0x00,
];

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> *mut c_void;
    fn ReadProcessMemory(
        process: *mut c_void,
        base: *const c_void,
        out: *mut c_void,
        size: usize,
        read: *mut usize,
    ) -> i32;
    fn WriteProcessMemory(
        process: *mut c_void,
        base: *mut c_void,
        data: *const c_void,
        size: usize,
        written: *mut usize,
    ) -> i32;
}

#[derive(Clone, Copy)]
pub(crate) struct TaskHolder([u64; 4]);

pub(crate) struct PendingTask {
    holder: TaskHolder,
    strong: u32,
    tls_slot: i32,
    token: u32,
    cached_lender: bool,
    borrowed: bool,
    program: usize,
}

impl PendingTask {
    pub(crate) fn token(&self) -> u32 {
        self.token
    }
    pub(crate) fn borrowed(&self) -> bool {
        self.borrowed
    }
    pub(crate) fn via(&self) -> &'static str {
        if self.borrowed { "script_task_lend" } else { "script_task" }
    }
    pub(crate) fn program(&self) -> usize {
        self.program
    }
    pub(crate) fn summary(&self) -> String {
        format!(
            "spawn_via={} borrowed={} token={} program=0x{:x} cached_lender={}",
            self.via(),
            self.borrowed,
            self.token,
            self.program, self.cached_lender
        )
    }
}

pub(crate) enum StartOutcome {
    Started(PendingTask),
    Retry(&'static str),
    Failed(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PollOutcome {
    Running,
    Done([u64; 2]),
    Failed(&'static str),
}

fn task_type(kind: &str) -> u64 {
    if kind == "Objects" { NAT_OBJECT_TASK } else { NAT_PED_TASK }
}

// --- process memory -------------------------------------------------------

trait Reader {
    fn read(&self, addr: usize, out: &mut [u8]) -> bool;
}

struct ProcessReader;

impl Reader for ProcessReader {
    fn read(&self, addr: usize, out: &mut [u8]) -> bool {
        unsafe { read_bytes(addr, out) }
    }
}

unsafe fn read_bytes(addr: usize, out: &mut [u8]) -> bool {
    if addr < 0x10000 || addr.checked_add(out.len()).is_none() {
        return false;
    }
    let mut got = 0usize;
    unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            addr as *const c_void,
            out.as_mut_ptr().cast(),
            out.len(),
            &mut got,
        ) != 0
            && got == out.len()
    }
}

unsafe fn write_u64(addr: usize, value: u64) -> bool {
    if addr < 0x10000 {
        return false;
    }
    let mut wrote = 0usize;
    unsafe {
        WriteProcessMemory(
            GetCurrentProcess(),
            addr as *mut c_void,
            (&value as *const u64).cast(),
            8,
            &mut wrote,
        ) != 0
            && wrote == 8
    }
}

fn read_u32_mem(r: &dyn Reader, addr: usize) -> Option<u32> {
    let mut b = [0u8; 4];
    r.read(addr, &mut b).then(|| u32::from_le_bytes(b))
}

fn read_u64_mem(r: &dyn Reader, addr: usize) -> Option<u64> {
    let mut b = [0u8; 8];
    r.read(addr, &mut b).then(|| u64::from_le_bytes(b))
}

fn read_ptr_mem(r: &dyn Reader, addr: usize) -> Option<usize> {
    read_u64_mem(r, addr).map(|v| v as usize)
}

unsafe fn read_ptr_runtime(addr: usize) -> Option<usize> {
    read_u64_mem(&ProcessReader, addr).map(|v| v as usize)
}

unsafe fn read_u32_runtime(addr: usize) -> Option<u32> {
    read_u32_mem(&ProcessReader, addr)
}

unsafe fn read_u64_runtime(addr: usize) -> Option<u64> {
    read_u64_mem(&ProcessReader, addr)
}

// --- script thread / program discovery -----------------------------------

unsafe fn tls_array() -> usize {
    let value: usize;
    unsafe {
        core::arch::asm!("mov {}, gs:[0x58]", out(reg) value, options(nostack, readonly));
    }
    value
}

unsafe fn tls_block(slot: i32) -> Option<usize> {
    if !(0..128).contains(&slot) {
        return None;
    }
    let tls = unsafe { tls_array() };
    if tls < 0x10000 || (tls & 7) != 0 {
        return None;
    }
    unsafe { read_ptr_runtime(tls + slot as usize * 8) }.filter(|&b| b >= 0x10000)
}

/// Reads the host's game TLS slot from the pin helper's rewritten `gs:[0x58]`
/// load. VODKA/larp map the title as a DLL and rewrite that load to call a
/// thunk; plain builds keep the literal load and use PE `_tls_index`.
unsafe fn pin_slot(base: usize, offset: usize) -> Option<i32> {
    let at = base.checked_add(RVA_TASK_PIN)?.checked_add(offset)?;
    let mut load = [0u8; 9];
    if !unsafe { read_bytes(at, &mut load) } {
        return unsafe { read_u32_runtime(base + RVA_TLS_INDEX) }
            .filter(|&slot| slot < 128)
            .map(|slot| slot as i32);
    }
    const ORIGINAL: [u8; 9] = [0x65, 0x48, 0x8B, 0x04, 0x25, 0x58, 0x00, 0x00, 0x00];
    if load == ORIGINAL {
        return Some(0);
    }
    if load[0] == 0xE8
        && load[5] == 0x0F
        && load[6] == 0x1F
        && load[7] == 0x40
        && load[8] == 0x00
    {
        let rel = i32::from_le_bytes(load[1..5].try_into().unwrap()) as isize;
        let thunk = (at as isize).wrapping_add(5).wrapping_add(rel) as usize;
        let mut code = [0u8; 17];
        if thunk >= 0x10000 && unsafe { read_bytes(thunk, &mut code) } {
            const HEAD: [u8; 12] = [
                0x65, 0x48, 0x8B, 0x04, 0x25, 0x58, 0x00, 0x00, 0x00, 0x48, 0x8D, 0x80,
            ];
            if code[..12] == HEAD && code[16] == 0xC3 {
                let disp = u32::from_le_bytes(code[12..16].try_into().unwrap());
                if disp % 8 == 0 && disp / 8 < 128 {
                    return Some((disp / 8) as i32);
                }
            }
        }
        return None;
    }
    unsafe { read_u32_runtime(base + RVA_TLS_INDEX) }
        .filter(|&slot| slot < 128)
        .map(|slot| slot as i32)
}

unsafe fn in_image(p: usize, base: usize, image_size: usize) -> bool {
    p >= base && p < base.saturating_add(image_size)
}

unsafe fn program_via_slot(
    base: usize,
    image_size: usize,
    slot: i32,
) -> Option<usize> {
    let block = unsafe { tls_block(slot) }?;
    let ctx = unsafe { read_ptr_runtime(block + 0x1478) }?;
    if ctx < 0x10000 {
        return None;
    }
    let vt = unsafe { read_ptr_runtime(ctx) }?;
    if !unsafe { in_image(vt, base, image_size) } {
        return None;
    }
    let getter = unsafe { read_ptr_runtime(vt + 0x20) }?;
    if !unsafe { in_image(getter, base, image_size) } {
        return None;
    }
    let fn_get: unsafe extern "C-unwind" fn(usize) -> usize =
        unsafe { core::mem::transmute(getter) };
    let prog = unsafe { fn_get(ctx) };
    if prog < 0x10000 {
        return None;
    }
    let count = unsafe { read_u32_runtime(prog + 0x144) }?;
    let tab = unsafe { read_ptr_runtime(prog + 0x148) }?;
    if count == 0 || count > MAX_RANGES as u32 || tab < 0x10000 {
        return None;
    }
    let mut first = [0u8; 24];
    unsafe { read_bytes(tab, &mut first) }.then_some(prog)
}

#[derive(Clone, Copy)]
struct ProgramInfo {
    slot: i32,
    prog: usize,
}

static PROGRAM_SLOT: Mutex<i32> = Mutex::new(-1);

fn find_program(base: usize, image_size: usize) -> Option<ProgramInfo> {
    if let Some(slot) = unsafe { pin_slot(base, PIN_TLS_LOAD_OFFSET) } {
        if let Some(prog) = unsafe { program_via_slot(base, image_size, slot) } {
            return Some(ProgramInfo { slot, prog });
        }
    }
    let cached = *PROGRAM_SLOT.lock().unwrap_or_else(|e| e.into_inner());
    if cached >= 0 {
        if let Some(prog) = unsafe { program_via_slot(base, image_size, cached) } {
            return Some(ProgramInfo { slot: cached, prog });
        }
        *PROGRAM_SLOT.lock().unwrap_or_else(|e| e.into_inner()) = -1;
    }
    for slot in 0..128i32 {
        if let Some(prog) = unsafe { program_via_slot(base, image_size, slot) } {
            *PROGRAM_SLOT.lock().unwrap_or_else(|e| e.into_inner()) = slot;
            return Some(ProgramInfo { slot, prog });
        }
    }
    None
}

// --- token lookup and program lending ------------------------------------

fn scan_token_in(prog: usize, type_hash: u64, r: &dyn Reader) -> u32 {
    let Some(count) = read_u32_mem(r, prog.wrapping_add(0x144)) else {
        return 0;
    };
    let Some(tab) = read_ptr_mem(r, prog.wrapping_add(0x148)) else {
        return 0;
    };
    if count == 0 || tab < 0x10000 {
        return 0;
    }
    let mut records = [0u8; 64 * RECORD_STRIDE];
    for i in 0..(count.min(MAX_RANGES as u32) as usize) {
        let entry = tab.wrapping_add(i * 24);
        let mut raw = [0u8; 24];
        if !r.read(entry, &mut raw) {
            break;
        }
        let module = u64::from_le_bytes(raw[0..8].try_into().unwrap()) as usize;
        let base_token = u32::from_le_bytes(raw[16..20].try_into().unwrap());
        let end_token = u32::from_le_bytes(raw[20..24].try_into().unwrap());
        if module < 0x10000 || end_token <= base_token || end_token - base_token > 200_000 {
            continue;
        }
        let Some(recs) = read_ptr_mem(r, module.wrapping_add(0x30)).filter(|&p| p >= 0x10000)
        else {
            continue;
        };
        let mut first = base_token;
        while first < end_token {
            let n = 64usize.min((end_token - first) as usize);
            let block = recs.wrapping_add((first - base_token) as usize * RECORD_STRIDE);
            if !r.read(block, &mut records[..n * RECORD_STRIDE]) {
                break;
            }
            for t in 0..n {
                let at = t * RECORD_STRIDE + 0x10;
                let hash = u64::from_le_bytes(records[at..at + 8].try_into().unwrap());
                if hash == type_hash {
                    return first + t as u32;
                }
            }
            first += n as u32;
        }
    }
    0
}

static TOKEN_CACHE: Mutex<Vec<(usize, u64, u32)>> = Mutex::new(Vec::new());

// A script address can be reused. Re-read the specific type record instead
// of trusting a previous lookup or scanning thousands of records again.
fn valid_token(r: &dyn Reader, prog: usize, hash: u64, token: u32) -> bool {
    let check = || -> Option<bool> {
        let n = read_u32_mem(r, prog.checked_add(0x144)?)?;
        let table = read_ptr_mem(r, prog.checked_add(0x148)?)?;
        if token == 0 || table < 0x10000 || n > MAX_PROGRAM_RANGES {
            return None;
        }
        for i in 0..n as usize {
            let at = table.checked_add(i * 24)?;
            let first = read_u32_mem(r, at.checked_add(16)?)?;
            let end = read_u32_mem(r, at.checked_add(20)?)?;
            if !(first..end).contains(&token) || end - first > 200_000 {
                continue;
            }
            let module = read_ptr_mem(r, at)?.checked_add(0x30)?;
            let records = read_ptr_mem(r, module)?;
            if module < 0x10030 || records < 0x10000 {
                return None;
            }
            let addr = records.checked_add((token - first) as usize * RECORD_STRIDE + 16)?;
            return Some(read_u64_mem(r, addr)? == hash);
        }
        None
    };
    check() == Some(true)
}

#[derive(Clone, Copy)]
struct PedSource {
    heap: usize,
    slot: i32,
    program: usize,
    table: usize,
    token: u32,
}

impl PedSource {
    fn matches(self, r: &dyn Reader, slot: i32, heap: usize) -> bool {
        self.heap == heap && heap >= 0x10000 && self.slot == slot
            && read_ptr_mem(r, self.program.wrapping_add(0x148)) == Some(self.table)
            && valid_token(r, self.program, NAT_PED_TASK, self.token)
    }
}

thread_local! {
    static PED_SOURCE: std::cell::Cell<Option<PedSource>> = const { std::cell::Cell::new(None) };
}

// The pin helper reads the script context at +0x34, separately from
// the strong-handle heap at +0xdc. A cached lender cannot replace either.
fn ped_context(base: usize, size: usize) -> Result<(ProgramInfo, usize), &'static str> {
    unsafe {
        let slot = pin_slot(base, 0x34).ok_or("no_script_program")?;
        let block = tls_block(slot).ok_or("missing_script_tls")?;
        let ptr = |a| read_ptr_runtime(a).filter(|&p| p >= 0x10000);
        let ctx = ptr(block + 0x1478).ok_or("missing_script_context")?;
        let vt = ptr(ctx).filter(|&p| in_image(p, base, size)).ok_or("invalid_script_context")?;
        let getter = ptr(vt + 0x20).filter(|&p| in_image(p, base, size)).ok_or("invalid_script_getter")?;
        let prog = ask_program(getter, ctx);
        if prog < 0x10000 {
            return Err("no_script_program");
        }
        let count = read_u32_runtime(prog.wrapping_add(0x144)).ok_or("missing_program_table")?;
        if count == 0 {
            // Only lend into a real running frame with a non-null program.
            if read_u32_runtime(ctx + 0x10).map(|v| v as u8) != Some(1)
                || ptr(ctx + 0x48).is_none() || in_image(prog, base, size)
            {
                return Err("empty_program_table");
            }
        } else if !looks_like_program(&ProcessReader, prog, base, size) {
            return Err("invalid_program_table");
        }
        let heap_slot = pin_slot(base, PIN_TLS_LOAD_OFFSET).ok_or("missing_script_heap")?;
        let heap = ptr(tls_block(heap_slot).ok_or("missing_script_heap")? + 0x1470)
            .ok_or("missing_script_heap")?;
        Ok((ProgramInfo { slot, prog }, heap))
    }
}

fn token_for(prog: usize, type_hash: u64) -> u32 {
    {
        let mut cache = TOKEN_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(&(_, _, token)) = cache
            .iter()
            .find(|&&(p, h, t)| p == prog && h == type_hash && t != 0)
        {
            if valid_token(&ProcessReader, prog, type_hash, token) {
                return token;
            }
            cache.retain(|&(p, h, _)| p != prog || h != type_hash);
        }
    }
    let token = scan_token_in(prog, type_hash, &ProcessReader);
    if token == 0 {
        // A program can be temporarily unreadable while scripts transition;
        // never cache the zero result or recovery would need a restart.
        return 0;
    }
    let mut cache = TOKEN_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if cache.len() >= 256 {
        cache.clear();
    }
    cache.push((prog, type_hash, token));
    token
}

fn looks_like_program(r: &dyn Reader, p: usize, base: usize, image_size: usize) -> bool {
    if p < 0x10000 || (p >= base && p < base.saturating_add(image_size)) {
        return false;
    }
    let Some(count) = read_u32_mem(r, p.wrapping_add(0x144)) else {
        return false;
    };
    if count == 0 || count > MAX_PROGRAM_RANGES {
        return false;
    }
    let Some(tab) = read_ptr_mem(r, p.wrapping_add(0x148)) else {
        return false;
    };
    if tab < 0x10000 {
        return false;
    }
    let mut probe = [0u8; 24];
    r.read(tab, &mut probe)
}

fn find_lender_in(
    r: &dyn Reader,
    prog: usize,
    type_hash: u64,
    base: usize,
    image_size: usize,
) -> Option<usize> {
    let mut seen = Vec::with_capacity(16);
    seen.push(prog);
    let mut queue = Vec::with_capacity(16);
    queue.push(prog);
    let mut qi = 0usize;
    while qi < queue.len() && seen.len() < MAX_IMPORT_PROGRAMS {
        let at = queue[qi];
        qi += 1;
        let Some(tab) = read_ptr_mem(r, at.wrapping_add(0x148)) else {
            continue;
        };
        let Some(count) = read_u32_mem(r, at.wrapping_add(0x144)) else {
            continue;
        };
        if tab < 0x10000 {
            continue;
        }
        for i in 0..(count.min(512) as usize) {
            let mut raw = [0u8; 8];
            if !r.read(tab.wrapping_add(i * 24), &mut raw) {
                break;
            }
            let imported = u64::from_le_bytes(raw) as usize;
            if imported < 0x10000
                || seen.contains(&imported)
                || !looks_like_program(r, imported, base, image_size)
            {
                continue;
            }
            seen.push(imported);
            if scan_token_in(imported, type_hash, r) != 0 {
                return Some(imported);
            }
            queue.push(imported);
        }
    }
    for &known in &SHARED_PROGRAM_BASES {
        if !seen.contains(&known)
            && looks_like_program(r, known, base, image_size)
            && scan_token_in(known, type_hash, r) != 0
        {
            return Some(known);
        }
    }
    None
}

fn find_lender(prog: usize, type_hash: u64, base: usize, image_size: usize) -> Option<usize> {
    find_lender_in(&ProcessReader, prog, type_hash, base, image_size)
}

// --- temporary program lending ------------------------------------------

struct Lend {
    field: usize,
    previous: u64,
}

impl Drop for Lend {
    fn drop(&mut self) {
        if self.field != 0 {
            let _ = unsafe { write_u64(self.field, self.previous) };
        }
    }
}

static LEND_PATH: Mutex<Option<(i32, i32)>> = Mutex::new(None);

unsafe fn ask_program(getter: usize, ctx: usize) -> usize {
    let f: unsafe extern "C-unwind" fn(usize) -> usize = unsafe { core::mem::transmute(getter) };
    unsafe { f(ctx) }
}

fn begin_lend(
    base: usize,
    image_size: usize,
    info: ProgramInfo,
    lender: usize,
) -> Result<Lend, &'static str> {
    let slot = info.slot;
    let Some(block) = (unsafe { tls_block(slot) }) else {
        return Err("lend_no_tls_block");
    };
    let Some(ctx) = (unsafe { read_ptr_runtime(block + 0x1478) }) else {
        return Err("lend_no_context");
    };
    if ctx < 0x10000 {
        return Err("lend_no_context");
    }
    let Some(vt) = (unsafe { read_ptr_runtime(ctx) }) else {
        return Err("lend_no_vtable");
    };
    if !unsafe { in_image(vt, base, image_size) } {
        return Err("lend_vtable_outside_image");
    }
    let Some(getter) = (unsafe { read_ptr_runtime(vt + 0x20) }) else {
        return Err("lend_no_getter");
    };
    if !unsafe { in_image(getter, base, image_size) } {
        return Err("lend_getter_outside_image");
    }
    let own = unsafe { ask_program(getter, ctx) };
    if own < 0x10000 || own != info.prog {
        return Err("lend_program_changed");
    }
    if lender == own {
        return Err("lend_same_program");
    }
    let reader = ProcessReader;
    let try_at = |addr: usize| -> bool {
        if unsafe { read_u64_runtime(addr) } != Some(own as u64) {
            return false;
        }
        if !unsafe { write_u64(addr, lender as u64) } {
            return false;
        }
        if unsafe { ask_program(getter, ctx) } == lender {
            return true;
        }
        let _ = unsafe { write_u64(addr, own as u64) };
        false
    };
    let cached = *LEND_PATH.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((first, second)) = cached {
        let addr = if first < 0 {
            None
        } else if second < 0 {
            Some(ctx.wrapping_add(first as usize))
        } else {
            match unsafe { read_ptr_runtime(ctx.wrapping_add(first as usize)) } {
                Some(p)
                    if p >= 0x10000
                        && p != ctx
                        && p != own
                        && !unsafe { in_image(p, base, image_size) }
                        && !looks_like_program(&reader, p, base, image_size) =>
                {
                    Some(p.wrapping_add(second as usize))
                }
                _ => None,
            }
        };
        if let Some(addr) = addr
            && try_at(addr)
        {
            return Ok(Lend {
                field: addr,
                previous: own as u64,
            });
        }
    }
    let mut firsts = Vec::with_capacity(33);
    firsts.push(0x48i32);
    for off in (8..0x100).step_by(8) {
        if off != 0x48 {
            firsts.push(off as i32);
        }
    }
    for first in firsts {
        let Some(p) = (unsafe { read_ptr_runtime(ctx.wrapping_add(first as usize)) }) else {
            continue;
        };
        if p < 0x10000
            || p == ctx
            || p == own
            || unsafe { in_image(p, base, image_size) }
            || looks_like_program(&reader, p, base, image_size)
        {
            continue;
        }
        let mut probe = [0u8; 0x100];
        if !unsafe { read_bytes(p, &mut probe) } {
            continue;
        }
        for second in (0..0x100).step_by(8) {
            let addr = p.wrapping_add(second);
            if try_at(addr) {
                *LEND_PATH.lock().unwrap_or_else(|e| e.into_inner()) =
                    Some((first, second as i32));
                return Ok(Lend {
                    field: addr,
                    previous: own as u64,
                });
            }
        }
    }
    for off in (8..0x400).step_by(8) {
        let addr = ctx.wrapping_add(off);
        if try_at(addr) {
            *LEND_PATH.lock().unwrap_or_else(|e| e.into_inner()) = Some((off as i32, -1));
            return Ok(Lend {
                field: addr,
                previous: own as u64,
            });
        }
    }
    Err("lend_field_not_found")
}

// --- task cells / task lifecycle ----------------------------------------

fn pack_xy(x: f32, y: f32) -> u64 {
    (x.to_bits() as u64) | ((y.to_bits() as u64) << 32)
}

fn ped_cells(model: u64, pos: [f32; 3], heading: f32, token: u32) -> [u64; 14] {
    let mut cells = [0u64; 14];
    cells[0] = model;
    cells[1] = pack_xy(pos[0], pos[1]);
    cells[2] = pos[2].to_bits() as u64;
    cells[3] = heading.to_bits() as u64;
    cells[4] = 1;
    cells[6] = 1;
    cells[9] = 0xFF0F_0403;
    cells[10] = 1;
    cells[13] = token as u64;
    cells
}

fn object_cells(model: u64, pos: [f32; 3], token: u32) -> [u64; 11] {
    let mut cells = [0u64; 11];
    cells[0] = model;
    cells[1] = pack_xy(pos[0], pos[1]);
    cells[2] = pos[2].to_bits() as u64;
    cells[4] = 1;
    cells[10] = token as u64;
    cells
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TaskFields {
    status: u8,
    error: u64,
    entity: [u64; 2],
}

fn task_fields(buf: &[u8; 0x38]) -> TaskFields {
    TaskFields {
        status: buf[0x12],
        error: u64::from_le_bytes(buf[0x20..0x28].try_into().unwrap()),
        entity: [
            u64::from_le_bytes(buf[0x28..0x30].try_into().unwrap()),
            u64::from_le_bytes(buf[0x30..0x38].try_into().unwrap()),
        ],
    }
}

unsafe fn resolve_task_handle(heap: usize, handle: u32) -> Option<usize> {
    let kind = handle & 0xf;
    if heap < 0x10000 || handle == 0 || !matches!(kind, 0 | 2) {
        return None;
    }
    let table = heap.checked_add(0x1590 + kind as usize * 0x40)?;
    let slots = unsafe { read_ptr_runtime(table) }?;
    let stride = unsafe { read_u32_runtime(table.checked_add(0xc)?) }? as usize;
    if slots < 0x10000 || !(8..=0x1000).contains(&stride) {
        return None;
    }
    let entry = slots.checked_add(((handle >> 4) & 0xffff) as usize * stride)?;
    let tagged = unsafe { read_u64_runtime(entry) }?;
    let object = (tagged & 0x00ff_ffff_ffff_ffff) as usize;
    (object >= 0x10000).then_some(object)
}

unsafe fn resolve_strong(tls_slot: i32, handle: u32) -> Option<usize> {
    if handle == 0 || !(0..128).contains(&tls_slot) {
        return None;
    }
    let block = unsafe { tls_block(tls_slot) }?;
    let heap = unsafe { read_ptr_runtime(block.checked_add(0x1470)?) }?;
    unsafe { resolve_task_handle(heap, handle) }
}

unsafe fn discover_strong_slot(strong: u32, task: usize) -> i32 {
    if strong == 0 || task < 0x10000 {
        return -1;
    }
    for slot in 0..128i32 {
        if unsafe { resolve_strong(slot, strong) } == Some(task) {
            return slot;
        }
    }
    -1
}

fn helpers_ok(base: usize) -> bool {
    let mut pin = [0u8; 16];
    let mut unpin = [0u8; 16];
    let Some(pin_addr) = base.checked_add(RVA_TASK_PIN) else {
        return false;
    };
    let Some(unpin_addr) = base.checked_add(RVA_TASK_UNPIN) else {
        return false;
    };
    let pin_ok = unsafe { read_bytes(pin_addr, &mut pin) } && pin == PROLOGUE_TASK_PIN;
    let unpin_ok =
        unsafe { read_bytes(unpin_addr, &mut unpin) } && unpin == PROLOGUE_TASK_UNPIN;
    pin_ok && unpin_ok
}

pub(crate) fn helpers_ready(base: usize) -> bool {
    helpers_ok(base)
}

/// Lending failures that happen before any write or with a changing script
/// context are worth retrying on the next fiber tick. Structural failures
/// (no writable field found, lender == own program) are final.
fn lend_error_outcome(reason: &'static str) -> StartOutcome {
    match reason {
        "lend_no_tls_block"
        | "lend_no_context"
        | "lend_no_vtable"
        | "lend_vtable_outside_image"
        | "lend_no_getter"
        | "lend_getter_outside_image"
        | "lend_program_changed" => StartOutcome::Retry(reason),
        _ => StartOutcome::Failed(reason),
    }
}

pub(crate) fn start_ped(
    model: u64,
    pos: [f32; 3],
    heading: f32,
    base: usize,
    image_size: usize,
) -> StartOutcome {
    if !helpers_ok(base) {
        return StartOutcome::Failed("task_helpers_unverified");
    }
    let (info, heap) = match ped_context(base, image_size) {
        Ok(pair) => pair,
        Err(reason) => return StartOutcome::Retry(reason),
    };
    start_in("People", model, pos, heading, base, image_size, Some((info, heap)))
}

pub(crate) fn start(
    kind: &str,
    model: u64,
    pos: [f32; 3],
    heading: f32,
    base: usize,
    image_size: usize,
) -> StartOutcome {
    start_in(kind, model, pos, heading, base, image_size, None)
}

fn start_in(
    kind: &str, model: u64, pos: [f32; 3], heading: f32, base: usize,
    image_size: usize, ped: Option<(ProgramInfo, usize)>,
) -> StartOutcome {
    if ped.is_none() && !helpers_ok(base) {
        return StartOutcome::Failed("task_helpers_unverified");
    }
    let Some(info) = ped.map(|p| p.0).or_else(|| find_program(base, image_size)) else {
        return StartOutcome::Retry("no_script_program");
    };
    let hash = task_type(kind);
    let own_token = token_for(info.prog, hash);
    let cached = ped.and_then(|(_, heap)| {
        if own_token != 0 {
            return None;
        }
        let c = PED_SOURCE.get()?;
        if c.program == info.prog || !c.matches(&ProcessReader, info.slot, heap) {
            PED_SOURCE.set(None);
            return None;
        }
        Some(c)
    });
    let (program, token, borrowed) = if own_token != 0 {
        (info.prog, own_token, false)
    } else if let Some(source) = cached {
        (source.program, source.token, true)
    } else {
        let Some(lender) = find_lender(info.prog, hash, base, image_size) else {
            return StartOutcome::Retry("no_task_token_or_lender");
        };
        let token = token_for(lender, hash);
        if token == 0 {
            return StartOutcome::Retry("lender_token_missing");
        }
        (lender, token, true)
    };
    let is_object = kind == "Objects";
    let create_hash = if is_object { CREATE_OBJECT } else { CREATE_PED };
    if !unsafe { native_exists(create_hash) } {
        return StartOutcome::Failed("create_native_missing");
    }
    let run = |cells: &[u64]| unsafe { call_native(create_hash, cells) };
    let result = if borrowed {
        let lend = match begin_lend(base, image_size, info, program) {
            Ok(lend) => lend,
            Err(reason) => return lend_error_outcome(reason),
        };
        let out = if is_object {
            let cells = object_cells(model, pos, token);
            run(&cells)
        } else {
            let cells = ped_cells(model, pos, heading, token);
            run(&cells)
        };
        drop(lend);
        out
    } else if is_object {
        let cells = object_cells(model, pos, token);
        run(&cells)
    } else {
        let cells = ped_cells(model, pos, heading, token);
        run(&cells)
    };
    let Some(out) = result else {
        return StartOutcome::Failed("create_native_failed");
    };
    let task = out[0] as usize;
    if task < 0x10000 {
        return StartOutcome::Failed("create_returned_no_task");
    }
    let mut probe = [0u8; 0x40];
    if !unsafe { read_bytes(task, &mut probe) } {
        return StartOutcome::Failed("task_unreadable");
    }
    let pin: unsafe extern "C-unwind" fn(*mut TaskHolder, *mut c_void) =
        unsafe { core::mem::transmute(base + RVA_TASK_PIN) };
    let mut holder = TaskHolder([0; 4]);
    unsafe { pin(&mut holder, task as *mut c_void) };
    let strong = holder.0[0] as u32;
    if strong == 0 {
        return StartOutcome::Failed("pin_no_handle");
    }
    let slot = unsafe { discover_strong_slot(strong, task) };
    let tls_slot = if slot >= 0 { slot } else { info.slot };
    if let Some((_, heap)) = ped {
        if let Some(table) = unsafe { read_ptr_runtime(program + 0x148) } {
            PED_SOURCE.set(Some(PedSource { heap, slot: info.slot, program, table, token }));
        }
    }
    StartOutcome::Started(PendingTask {
        cached_lender: cached.is_some(),
        holder,
        strong,
        tls_slot,
        token,
        borrowed,
        program,
    })
}

pub(crate) fn poll_task(task: &mut PendingTask, base: usize) -> PollOutcome {
    let Some(at) = (unsafe { resolve_strong(task.tls_slot, task.strong) }) else {
        return PollOutcome::Running;
    };
    let mut buf = [0u8; 0x38];
    if !unsafe { read_bytes(at, &mut buf) } {
        return PollOutcome::Running;
    }
    let fields = task_fields(&buf);
    if fields.status < 5 {
        return PollOutcome::Running;
    }
    let unpin: unsafe extern "C-unwind" fn(*mut TaskHolder, *mut c_void) =
        unsafe { core::mem::transmute(base + RVA_TASK_UNPIN) };
    unsafe { unpin(&mut task.holder, core::ptr::null_mut()) };
    task.holder = TaskHolder([0; 4]);
    if fields.status != 5 {
        return PollOutcome::Failed("task_status");
    }
    if fields.error != 0 {
        return PollOutcome::Failed("task_refused");
    }
    if fields.entity == [0, 0] {
        return PollOutcome::Failed("task_no_entity");
    }
    PollOutcome::Done(fields.entity)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeMem {
        base: usize,
        data: Vec<u8>,
    }

    impl FakeMem {
        fn new(base: usize, size: usize) -> Self {
            Self {
                base,
                data: vec![0u8; size],
            }
        }
        fn offset(&self, addr: usize) -> usize {
            addr - self.base
        }
        fn put_u32(&mut self, addr: usize, value: u32) {
            let o = self.offset(addr);
            self.data[o..o + 4].copy_from_slice(&value.to_le_bytes());
        }
        fn put_u64(&mut self, addr: usize, value: u64) {
            let o = self.offset(addr);
            self.data[o..o + 8].copy_from_slice(&value.to_le_bytes());
        }
    }

    impl Reader for FakeMem {
        fn read(&self, addr: usize, out: &mut [u8]) -> bool {
            if addr < self.base {
                return false;
            }
            let Some(o) = addr.checked_sub(self.base) else {
                return false;
            };
            let Some(end) = o.checked_add(out.len()) else {
                return false;
            };
            if end > self.data.len() {
                return false;
            }
            out.copy_from_slice(&self.data[o..end]);
            true
        }
    }

    #[test]
    fn ped_and_object_task_cells_match_the_game_layout() {
        let pos = [12.5f32, -3.25f32, 9.0f32];
        let ped = ped_cells(0x1122_3344_5566_7788, pos, 1.25f32, 30751);
        assert_eq!(ped.len(), 14);
        assert_eq!(ped[0], 0x1122_3344_5566_7788);
        assert_eq!(ped[1], (12.5f32.to_bits() as u64) | ((pos[1].to_bits() as u64) << 32));
        assert_eq!(ped[2], 9.0f32.to_bits() as u64);
        assert_eq!(ped[3], 1.25f32.to_bits() as u64);
        assert_eq!([ped[4], ped[5], ped[6], ped[7], ped[8]], [1, 0, 1, 0, 0]);
        assert_eq!(ped[9], 0xFF0F_0403);
        assert_eq!([ped[10], ped[11], ped[12]], [1, 0, 0]);
        assert_eq!(ped[13], 30751);

        let obj = object_cells(0xABCD, pos, 1443);
        assert_eq!(obj.len(), 11);
        assert_eq!(obj[0], 0xABCD);
        assert_eq!(obj[1], ped[1]);
        assert_eq!(obj[2], 9.0f32.to_bits() as u64);
        assert_eq!([obj[3], obj[4], obj[5]], [0, 1, 0]);
        assert_eq!(obj[10], 1443);
    }

    #[test]
    fn task_status_byte_error_and_entity_are_read_from_documented_offsets() {
        let mut buf = [0u8; 0x38];
        buf[0x12] = 3;
        assert_eq!(
            task_fields(&buf),
            TaskFields { status: 3, error: 0, entity: [0, 0] }
        );
        buf[0x12] = 5;
        buf[0x28..0x30].copy_from_slice(&0x11u64.to_le_bytes());
        buf[0x30..0x38].copy_from_slice(&0x22u64.to_le_bytes());
        assert_eq!(
            task_fields(&buf),
            TaskFields { status: 5, error: 0, entity: [0x11, 0x22] }
        );
        buf[0x20..0x28].copy_from_slice(&0xDEADu64.to_le_bytes());
        assert_eq!(task_fields(&buf).error, 0xDEAD);
    }

    #[test]
    fn token_scan_finds_type_hash_and_reports_absent_program() {
        let base = 0x1000_0000usize;
        let mut mem = FakeMem::new(base, 0x4000);
        // Program at +0x0000, its range table at +0x0100, imported module at
        // +0x1000, and the 136-byte type records at +0x2000.
        let prog = base;
        let tab = base + 0x100;
        let module = base + 0x1000;
        let recs = base + 0x2000;
        mem.put_u32(prog + 0x144, 1);
        mem.put_u64(prog + 0x148, tab as u64);
        mem.put_u64(tab, module as u64);
        mem.put_u32(tab + 0x10, 100);
        mem.put_u32(tab + 0x14, 104);
        mem.put_u64(module + 0x30, recs as u64);
        let type_hash = 0x50C4_00F3_3D4A_0D55u64;
        mem.put_u64(recs + 2 * RECORD_STRIDE + 0x10, type_hash);
        assert_eq!(scan_token_in(prog, type_hash, &mem), 102);
        assert_eq!(scan_token_in(prog, 0x1234, &mem), 0);
    }

    #[test]
    fn ped_source_rechecks_heap_slot_table_and_token_after_program_reuse() {
        let base = 0x1000_0000usize;
        let mut mem = FakeMem::new(base, 0x4000);
        let (prog, tab, module, recs) = (base, base + 0x200, base + 0x1000, base + 0x2000);
        mem.put_u32(prog + 0x144, 1);
        mem.put_u64(prog + 0x148, tab as u64);
        mem.put_u64(tab, module as u64);
        mem.put_u32(tab + 16, 100);
        mem.put_u32(tab + 20, 104);
        mem.put_u64(module + 0x30, recs as u64);
        mem.put_u64(recs + 2 * RECORD_STRIDE + 16, NAT_PED_TASK);
        let source = PedSource { heap: base, slot: 19, program: prog, table: tab, token: 102 };
        assert!(source.matches(&mem, 19, base));
        assert!(!source.matches(&mem, 20, base));
        assert!(!source.matches(&mem, 19, base + 8));
        assert!(!valid_token(&mem, prog, NAT_OBJECT_TASK, 102));
        assert!(!valid_token(&mem, prog, NAT_PED_TASK, 104));
        mem.put_u64(prog + 0x148, 0);
        assert!(!source.matches(&mem, 19, base));
        mem.put_u64(prog + 0x148, tab as u64);
        mem.put_u64(recs + 2 * RECORD_STRIDE + 0x10, 0);
        assert!(!source.matches(&mem, 19, base));
    }

    #[test]
    fn lender_search_follows_imported_program_with_the_task_type() {
        let base = 0x1000_0000usize;
        let image_size = 0x1000;
        let mut mem = FakeMem::new(base, 0x10000);
        let current = base + 0x2000;
        let current_tab = base + 0x2100;
        let lender = base + 0x4000;
        let lender_tab = base + 0x4100;
        let module = base + 0x6000;
        let recs = base + 0x7000;
        let other = base + 0x8000;
        let type_hash = 0x1234_5678_9ABC_DEF0u64;
        // current imports [lender, other], neither current nor other has the type.
        for (p, tab, first_import) in [(current, current_tab, lender), (lender, lender_tab, module), (other, base + 0x8100, 0)] {
            mem.put_u32(p + 0x144, 1);
            mem.put_u64(p + 0x148, tab as u64);
            mem.put_u64(tab, first_import as u64);
        }
        mem.put_u64(base + 0x8100, 0);
        // current's own record is something else; lender's record carries hash.
        mem.put_u64(current + 0x30, (base + 0x9000) as u64);
        mem.put_u32(current_tab + 0x10, 10);
        mem.put_u32(current_tab + 0x14, 11);
        mem.put_u64(base + 0x9000 + 0x10, 0xAAAA);
        mem.put_u64(module + 0x30, recs as u64);
        mem.put_u32(lender_tab + 0x10, 50);
        mem.put_u32(lender_tab + 0x14, 52);
        mem.put_u64(recs + RECORD_STRIDE + 0x10, type_hash);
        assert_eq!(find_lender_in(&mem, current, type_hash, base, image_size), Some(lender));
        mem.put_u64(recs + RECORD_STRIDE + 0x10, 0x1111);
        assert_eq!(find_lender_in(&mem, current, type_hash, base, image_size), None);
    }

    #[test]
    fn transient_lending_failures_retry_and_structural_ones_fail() {
        for reason in [
            "lend_no_tls_block",
            "lend_no_context",
            "lend_no_vtable",
            "lend_vtable_outside_image",
            "lend_no_getter",
            "lend_getter_outside_image",
            "lend_program_changed",
        ] {
            assert!(matches!(
                lend_error_outcome(reason),
                StartOutcome::Retry(r) if r == reason
            ));
        }
        for reason in ["lend_field_not_found", "lend_same_program"] {
            assert!(matches!(
                lend_error_outcome(reason),
                StartOutcome::Failed(r) if r == reason
            ));
        }
    }

    #[test]
    fn failed_token_scan_is_not_cached() {
        TOKEN_CACHE.lock().unwrap_or_else(|e| e.into_inner()).clear();
        let prog = 0x7FFF_FFFF_0000usize;
        assert_eq!(token_for(prog, NAT_PED_TASK), 0);
        assert!(TOKEN_CACHE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty());
    }
}
