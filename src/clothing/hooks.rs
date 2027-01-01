use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize,Ordering::*};
use super::{log::log_info, win32::*};
include!("sites.rs");
const RVA_LOCAL_PLAYER: usize = 0xab56e38;
pub struct GameModule {
    pub base: usize,
    pub size_of_image: u32,
    pub timestamp: u32,
}

#[inline]
fn ptr_ok(p: usize) -> bool {
    p >= 0x1_0000 && (p >> 47) == 0 && (p & 3) == 0
}

#[inline]
unsafe fn read_local_player(base: usize) -> usize {
    if base == 0 {
        return 0;
    }
    let ped = unsafe { ((base + RVA_LOCAL_PLAYER) as *const usize).read_volatile() };
    if ptr_ok(ped) { ped } else { 0 }
}

pub(crate) fn safe_read(addr: usize, out: &mut [u8]) -> bool {
    let mut read = 0usize;
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            addr as *const c_void,
            out.as_mut_ptr() as *mut c_void,
            out.len(),
            &mut read,
        )
    };
    ok != 0 && read == out.len()
}

fn check_pe64_game(base: usize) -> Option<GameModule> {
    let mut dos = [0u8; 0x40];
    if !safe_read(base, &mut dos) || dos[0] != b'M' || dos[1] != b'Z' {
        return None;
    }
    let e_lfanew = u32::from_le_bytes([dos[0x3c], dos[0x3d], dos[0x3e], dos[0x3f]]) as usize;
    if !(0x40..=0x1000).contains(&e_lfanew) {
        return None;
    }
    let mut nt = [0u8; 0x60];
    if !safe_read(base + e_lfanew, &mut nt) || &nt[0..4] != b"PE\0\0" {
        return None;
    }
    let machine = u16::from_le_bytes([nt[4], nt[5]]);
    let timestamp = u32::from_le_bytes([nt[8], nt[9], nt[10], nt[11]]);
    let magic = u16::from_le_bytes([nt[0x18], nt[0x19]]);
    let size_of_image = crate::title_image_size(u32::from_le_bytes([nt[0x50], nt[0x51], nt[0x52], nt[0x53]]));
    if machine == 0x8664 && magic == 0x020B && size_of_image == MIN_GAME_IMAGE_SIZE && timestamp == STAMP {
        Some(GameModule { base, size_of_image, timestamp })
    } else {
        None
    }
}

pub fn find_game_module() -> Option<GameModule> {
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, 0) };
    if snap == INVALID_HANDLE_VALUE || snap.is_null() {
        return None;
    }
    let mut me: MODULEENTRY32W = unsafe { std::mem::zeroed() };
    me.dwSize = std::mem::size_of::<MODULEENTRY32W>() as u32;
    let mut found = None;
    if unsafe { Module32FirstW(snap, &mut me) } != 0 {
        loop {
            let base = me.modBaseAddr as usize;
            if base != 0 && me.modBaseSize >= MIN_GAME_IMAGE_SIZE {
                if let Some(gm) = check_pe64_game(base) {
                    found=Some(gm);
                    break;
                }
            }
            if unsafe {Module32NextW(snap,&mut me)}==0 {break}
        }
    }
    unsafe {CloseHandle(snap)};
    found
}

#[link(name="kernel32")]
unsafe extern "system" {
    fn GetModuleHandleExW(flags:u32,address:*const u16,module:*mut HMODULE)->BOOL;
}

fn digest(bytes:&[u8])->u64{
    bytes.iter().fold(0xcbf29ce484222325,|h,&v|(h^v as u64).wrapping_mul(0x100000001b3))
}

fn alloc_near_page(near_base: usize, image_size: usize) -> Option<*mut u8> {
    const GRANULARITY: usize = 0x10000;
    const MAX_DIST: usize = 0x7000_0000;

    let try_range = |start: usize, end: usize| -> Option<*mut u8> {
        let mut cur = (start + GRANULARITY - 1) & !(GRANULARITY - 1);
        while cur < end {
            let mut mbi: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
            let got = unsafe {
                VirtualQuery(
                    cur as *const c_void,
                    &mut mbi,
                    std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
                )
            };
            if got == 0 || mbi.RegionSize == 0 {
                break;
            }
            let region_end = (mbi.BaseAddress as usize).saturating_add(mbi.RegionSize);
            if mbi.State == MEM_FREE {
                let candidate = (cur + GRANULARITY - 1) & !(GRANULARITY - 1);
                if candidate + 0x1000 <= region_end && candidate < end {
                    let p = unsafe {
                        VirtualAlloc(
                            candidate as *mut c_void,
                            0x1000,
                            MEM_COMMIT | MEM_RESERVE,
                            PAGE_READWRITE,
                        )
                    };
                    if !p.is_null() {
                        return Some(p as *mut u8);
                    }
                }
            }
            cur = (region_end + GRANULARITY - 1) & !(GRANULARITY - 1);
        }
        None
    };

    let above_start = near_base.saturating_add(image_size);
    let above_end = near_base.saturating_add(MAX_DIST);
    if let Some(p) = try_range(above_start, above_end) {
        return Some(p);
    }
    let below_start = near_base.saturating_sub(MAX_DIST).max(0x1000_0000);
    let below_end = near_base.saturating_sub(GRANULARITY);
    try_range(below_start, below_end)
}

fn rel32(from_end: usize, to: usize) -> Result<[u8; 4], String> {
    let diff = to as i64 - from_end as i64;
    i32::try_from(diff)
        .map(i32::to_le_bytes)
        .map_err(|_| format!("rel32 out of range: from {from_end:#x} to {to:#x}"))
}

fn emit_abs_jmp(prefix: &[u8], target: usize) -> Vec<u8> {
    let mut c = Vec::with_capacity(prefix.len() + 14);
    c.extend_from_slice(prefix);
    c.extend([0xFF, 0x25, 0x00, 0x00, 0x00, 0x00]);
    c.extend((target as u64).to_le_bytes());
    c
}


use std::sync::{Mutex,MutexGuard,atomic::{AtomicBool,AtomicU32,AtomicU64}};
use super::metadata;

use super::config;
use super::details;
use std::cell::{Cell,RefCell};
use metadata::Snapshot;
static BASE:AtomicUsize = AtomicUsize::new(0);
static TABLE:Table=Table::new();

// Ped draw-gather hook output: a fixed lock-free ring of recently drawn ped
// pointers. The render hook only writes one atomic; the worker drains it.
const OBSERVED_CAP:usize=8192;
static OBSERVED:[AtomicUsize;OBSERVED_CAP]=[const {AtomicUsize::new(0)};OBSERVED_CAP];
static OBS_HEAD:AtomicUsize=AtomicUsize::new(0);

#[inline]
unsafe fn record_observed(owner:usize) {
    let head=OBS_HEAD.load(Relaxed);
    OBSERVED[head&(OBSERVED_CAP-1)].store(owner,Relaxed);
    OBS_HEAD.store(head.wrapping_add(1),Release);
}

// Single publisher. Every cell is atomic, including the owner and sequence.
// NPC readers retry briefly if publication overlaps a lookup, then draw normally.
// The cap covers a full busy street (log52 saw 52-72 unique draw owners per 10 s,
// only ~18 upload calls per frame). Unseen slots are recycled with hysteresis, so a
// visible ped is never evicted to make room for a newly arriving one.
// shortcut: up to NPC_CAP recently drawn human peds, without a 30 m distance test
// because the ped position offset is not verified. Upgrade to a verified nearby filter
// when one is established, or raise the cap if the summary shows steady rejected_cap.
const NPC_CAP:usize=64;
const _:()=assert!(NPC_CAP<=64,"scan bitmask is u64");
#[derive(Clone,PartialEq,Eq,Debug)]
struct NpcEntry {
    ped:usize,
    owner:usize,
    gfx:usize,
    uncovered:u64,
    rows:Decisions,
    detail:u8,
    skip:u8,
    src:u8,
    trigger:usize,
}

// Loaded player detail components (rows/descs copied from the player's gfx rows)
// that an undressed NPC of the same gender takes over on the draw path.
#[derive(Clone,PartialEq,Eq)]
struct DetailTemplate {
    kind:u8,
    count:usize,
    rows:[[u8;0x60];details::MAX_DETAILS],
    descs:[[u8;0x10];details::MAX_DETAILS],
}
impl Default for DetailTemplate {
    fn default()->Self {
        Self{kind:0,count:0,rows:[[0;0x60];details::MAX_DETAILS],descs:[[0;0x10];details::MAX_DETAILS]}
    }
}
fn pack12(bytes:&[u8;0x60])->[u64;12] {
    std::array::from_fn(|i|u64::from_le_bytes(bytes[i*8..i*8+8].try_into().unwrap()))
}
fn unpack12(words:&[u64;12])->[u8;0x60] {
    let mut out=[0u8;0x60];
    for (i,w) in words.iter().enumerate() {out[i*8..i*8+8].copy_from_slice(&w.to_le_bytes());}
    out
}
fn pack2(bytes:&[u8;0x10])->[u64;2] {
    std::array::from_fn(|i|u64::from_le_bytes(bytes[i*8..i*8+8].try_into().unwrap()))
}
fn unpack2(words:&[u64;2])->[u8;0x10] {
    let mut out=[0u8;0x10];
    for (i,w) in words.iter().enumerate() {out[i*8..i*8+8].copy_from_slice(&w.to_le_bytes());}
    out
}
fn read_usize(addr:usize)->Option<usize> {
    let mut buf=[0u8;8];
    safe_read(addr,&mut buf).then(||usize::from_le_bytes(buf))
}

const STUB_OWNER_CAP:usize=32;
const STUB_OBJ_CAP:usize=16;

struct Table {
    seq:AtomicUsize,
    player:AtomicUsize,
    owner:AtomicUsize,
    player_gfx:AtomicUsize,
    uncovered:AtomicU64,
    objects:[[AtomicUsize;3];64],
    npc_count:AtomicUsize,
    npc_ped:[AtomicUsize;NPC_CAP],
    npc_owner:[AtomicUsize;NPC_CAP],
    npc_gfx:[AtomicUsize;NPC_CAP],
    npc_uncovered:[AtomicU64;NPC_CAP],
    npc_hide:[AtomicU64;NPC_CAP],
    npc_detail:[AtomicUsize;NPC_CAP],
    npc_trigger:[AtomicUsize;NPC_CAP],
    npc_objects:[[[AtomicUsize;3];64];NPC_CAP],
    // Unstubbed groin components on non-player owners (wardrobe previews,
    // cutscene copies, dressed NPCs) and their drawable pointers. Hidden by
    // `forward` on every owner that is not actively undressed.
    stub_owner_count:AtomicUsize,
    stub_owner:[AtomicUsize;STUB_OWNER_CAP],
    stub_mask:[AtomicU64;STUB_OWNER_CAP],
    stub_obj_count:AtomicUsize,
    stub_objs:[AtomicUsize;STUB_OBJ_CAP],
    // Direct-mapped owner -> (detail kind, trigger component index) cache for
    // the per-component draw hook. Written under `seq` in publish.
    detail_cache_owner:[AtomicUsize;512],
    detail_cache_kind:[AtomicUsize;512],
    detail_cache_trigger:[AtomicUsize;512],
    detail_kind:AtomicUsize,
    detail_count:AtomicUsize,
    detail_rows:[[AtomicU64;12];details::MAX_DETAILS],
    detail_descs:[[AtomicU64;2];details::MAX_DETAILS],
}

type Decisions=[[usize;3];64];

// Read-only match for a secondary draw path that identifies the render data
// header (`gfx`) instead of the owner pointer.
#[derive(Clone,Copy,Default,Debug,PartialEq,Eq)]
struct GfxState {
    is_player:bool,
    player_hidden:bool,
    is_npc:bool,
    npc_hidden:bool,
    npc_uncovered:bool,
}

fn path2_should_hide(enabled:bool,include_npcs:bool,g:GfxState,stub_hit:bool)->bool {
    if g.player_hidden || g.npc_hidden {return true}
    if !stub_hit {return false}
    if g.is_player {return !enabled}
    if g.is_npc {return !(include_npcs && g.npc_uncovered)}
    // Wardrobe previews, cutscene copies and unobserved non-player owners.
    true
}

/// Player always; a human NPC only while the Nearby NPCs switch
/// (`include_npcs`) is on, independently of the player's Undress (`enabled`)
/// switch. Unknown or non-human peds never take part.
pub(crate) fn ped_included(is_player:bool,human:Option<bool>,_enabled:bool,include_npcs:bool)->bool {
    is_player || (include_npcs && human==Some(true))
}

impl Table {
    const fn new()->Self {
        Self {
            seq:AtomicUsize::new(0),player:AtomicUsize::new(0),owner:AtomicUsize::new(0),
            player_gfx:AtomicUsize::new(0),
            uncovered:AtomicU64::new(0),
            objects:[const {[const {AtomicUsize::new(0)};3]};64],
            npc_count:AtomicUsize::new(0),
            npc_ped:[const {AtomicUsize::new(0)};NPC_CAP],
            npc_owner:[const {AtomicUsize::new(0)};NPC_CAP],
            npc_gfx:[const {AtomicUsize::new(0)};NPC_CAP],
            npc_uncovered:[const {AtomicU64::new(0)};NPC_CAP],
            npc_hide:[const {AtomicU64::new(0)};NPC_CAP],
            npc_detail:[const {AtomicUsize::new(0)};NPC_CAP],
            npc_trigger:[const {AtomicUsize::new(0)};NPC_CAP],
            npc_objects:[const {[const {[const {AtomicUsize::new(0)};3]};64]};NPC_CAP],
            stub_owner_count:AtomicUsize::new(0),
            stub_owner:[const {AtomicUsize::new(0)};STUB_OWNER_CAP],
            stub_mask:[const {AtomicU64::new(0)};STUB_OWNER_CAP],
            stub_obj_count:AtomicUsize::new(0),
            stub_objs:[const {AtomicUsize::new(0)};STUB_OBJ_CAP],
            detail_cache_owner:[const {AtomicUsize::new(0)};512],
            detail_cache_kind:[const {AtomicUsize::new(0)};512],
            detail_cache_trigger:[const {AtomicUsize::new(0)};512],
            detail_kind:AtomicUsize::new(0),
            detail_count:AtomicUsize::new(0),
            detail_rows:[const {[const {AtomicU64::new(0)};12]};details::MAX_DETAILS],
            detail_descs:[const {[const {AtomicU64::new(0)};2]};details::MAX_DETAILS],
        }
    }

    #[cfg(test)]
    fn publish(&self,player:usize,owner:usize,uncovered:u64,rows:&Decisions,npcs:&[NpcEntry],detail:&DetailTemplate) {
        self.publish_all(player,owner,uncovered,rows,npcs,detail,&[],&[],0);
    }

    fn publish_all(&self,player:usize,owner:usize,uncovered:u64,rows:&Decisions,npcs:&[NpcEntry],
                   detail:&DetailTemplate,stub_owners:&[(usize,u64)],stub_objs:&[usize],player_gfx:usize) {
        // Seqlock: the final SeqCst store releases all preceding Relaxed cell stores.
        // Readers validate the sequence with Acquire, so no per-cell lock instructions.
        self.seq.fetch_add(1,SeqCst);
        self.player.store(player,Relaxed);
        self.owner.store(owner,Relaxed);
        self.player_gfx.store(player_gfx,Relaxed);
        self.uncovered.store(uncovered,Relaxed);
        for (dest,src) in self.objects.iter().zip(rows) {
            for (p,&v) in dest.iter().zip(src) {p.store(v,Relaxed)}
        }
        let count=npcs.len().min(NPC_CAP);
        for i in 0..512 {self.detail_cache_owner[i].store(0,Relaxed);}
        for (slot,src) in npcs.iter().take(count).enumerate() {
            self.npc_ped[slot].store(src.ped,Relaxed);
            self.npc_owner[slot].store(src.owner,Relaxed);
            self.npc_gfx[slot].store(src.gfx,Relaxed);
            self.npc_uncovered[slot].store(src.uncovered,Relaxed);
            self.npc_detail[slot].store(src.detail as usize,Relaxed);
            self.npc_trigger[slot].store(src.trigger,Relaxed);
            if src.owner!=0 {
                let h=((src.owner.wrapping_mul(0x9E37_79B9_7F4A_7C15))>>55) as usize&511;
                for p in 0..4 {
                    let at=(h+p)&511;
                    if self.detail_cache_owner[at].load(Relaxed)==0 {
                        self.detail_cache_trigger[at].store(src.trigger,Relaxed);
                        self.detail_cache_kind[at].store(src.detail as usize,Relaxed);
                        self.detail_cache_owner[at].store(src.owner,Relaxed);
                        break;
                    }
                }
            }
            let mut hide=0u64;
            for (dest,row) in self.npc_objects[slot].iter().zip(&src.rows) {
                for (p,&v) in dest.iter().zip(row) {p.store(v,Relaxed)}
            }
            for (i,row) in src.rows.iter().take(64).enumerate() {
                if *row!=[0;3] {hide|=1u64<<i;}
            }
            self.npc_hide[slot].store(hide,Relaxed);
        }
        let sc=stub_owners.len().min(STUB_OWNER_CAP);
        for (slot,&(o,m)) in stub_owners.iter().take(sc).enumerate() {
            self.stub_owner[slot].store(o,Relaxed);
            self.stub_mask[slot].store(m,Relaxed);
        }
        self.stub_owner_count.store(sc,Relaxed);
        let jc=stub_objs.len().min(STUB_OBJ_CAP);
        for (slot,&o) in stub_objs.iter().take(jc).enumerate() {
            self.stub_objs[slot].store(o,Relaxed);
        }
        self.stub_obj_count.store(jc,Relaxed);
        let n=detail.count.min(details::MAX_DETAILS);
        self.detail_kind.store(if n==0 {0} else {detail.kind as usize},Relaxed);
        self.detail_count.store(n,Relaxed);
        for i in 0..details::MAX_DETAILS {
            let words=if i<n {pack12(&detail.rows[i])} else {[0;12]};
            for (dest,&v) in self.detail_rows[i].iter().zip(&words) {dest.store(v,Relaxed)}
            let dw=if i<n {pack2(&detail.descs[i])} else {[0;2]};
            for (dest,&v) in self.detail_descs[i].iter().zip(&dw) {dest.store(v,Relaxed)}
        }
        self.npc_count.store(count,Relaxed);
        self.seq.fetch_add(1,SeqCst);
    }

    #[inline]
    fn stub_object_matches(&self,obj:usize)->bool {
        if obj==0 || self.stub_obj_count.load(Relaxed)==0 {return false}
        for _ in 0..16 {
            let before=self.seq.load(Acquire);
            if before&1!=0 {std::hint::spin_loop(); continue}
            let n=self.stub_obj_count.load(Relaxed).min(STUB_OBJ_CAP);
            let mut hit=false;
            for slot in 0..n {
                if self.stub_objs[slot].load(Relaxed)==obj {hit=true; break}
            }
            std::sync::atomic::fence(Acquire);
            if self.seq.load(Acquire)==before {return hit}
            std::hint::spin_loop();
        }
        false
    }

    #[inline]
    fn stub_matches(&self,owner:usize,index:usize,obj:usize)->bool {
        if owner==0 || (obj==0 && index>=64) {return false}
        if self.stub_owner_count.load(Relaxed)==0 && self.stub_obj_count.load(Relaxed)==0 {
            return false;
        }
        for _ in 0..16 {
            let before=self.seq.load(Acquire);
            if before&1!=0 {std::hint::spin_loop(); continue}
            let mut hit=false;
            if index<64 {
                let n=self.stub_owner_count.load(Relaxed).min(STUB_OWNER_CAP);
                for slot in 0..n {
                    if self.stub_owner[slot].load(Relaxed)==owner {
                        if (self.stub_mask[slot].load(Relaxed)>>index)&1!=0 {hit=true;}
                        break;
                    }
                }
            }
            if !hit && obj!=0 {
                let n=self.stub_obj_count.load(Relaxed).min(STUB_OBJ_CAP);
                for slot in 0..n {
                    if self.stub_objs[slot].load(Relaxed)==obj {hit=true; break}
                }
            }
            std::sync::atomic::fence(Acquire);
            if self.seq.load(Acquire)==before {return hit}
            std::hint::spin_loop();
        }
        false
    }

    #[inline]
    fn matches(&self,player:usize,owner:usize,index:usize,obj:usize)->bool {
        if index>=64 || player==0 || owner==0 || obj==0 {return false}
        let before=self.seq.load(SeqCst);
        before&1==0 && self.owner.load(Relaxed)==owner &&
            self.player.load(Relaxed)==player &&
            self.objects[index].iter().any(|slot|slot.load(Relaxed)==obj) &&
            self.seq.load(SeqCst)==before
    }

    #[inline]
    fn npc_matches(&self,owner:usize,index:usize,obj:usize)->bool {
        if index>=64 || owner==0 || obj==0 {return false}
        for _ in 0..16 {
            let before=self.seq.load(SeqCst);
            if before&1!=0 {std::hint::spin_loop(); continue}
            let count=self.npc_count.load(Relaxed).min(NPC_CAP);
            let mut hit=false;
            for slot in 0..count {
                if self.npc_owner[slot].load(Relaxed)==owner &&
                   (self.npc_hide[slot].load(Relaxed)>>index&1!=0 ||
                    self.npc_objects[slot][index].iter().any(|s|s.load(Relaxed)==obj)) {
                    hit=true;
                    break;
                }
            }
            if self.seq.load(SeqCst)==before {return hit}
            std::hint::spin_loop();
        }
        false
    }

    #[inline]
    fn gfx_state(&self,gfx:usize,index:usize,obj:usize)->GfxState {
        if gfx==0 {return GfxState::default()}
        for _ in 0..16 {
            let before=self.seq.load(SeqCst);
            if before&1!=0 {std::hint::spin_loop(); continue}
            let mut out=GfxState::default();
            if self.player_gfx.load(Relaxed)==gfx {
                out.is_player=true;
                if index<64 && obj!=0 {
                    out.player_hidden=self.objects[index].iter().any(|slot|slot.load(Relaxed)==obj);
                }
            }
            let count=self.npc_count.load(Relaxed).min(NPC_CAP);
            for slot in 0..count {
                if self.npc_gfx[slot].load(Relaxed)==gfx {
                    out.is_npc=true;
                    out.npc_uncovered=self.npc_uncovered[slot].load(Relaxed)!=0;
                    if index<64 && obj!=0 {
                        out.npc_hidden=(self.npc_hide[slot].load(Relaxed)>>index&1!=0) ||
                            self.npc_objects[slot][index].iter().any(|s|s.load(Relaxed)==obj);
                    }
                    break;
                }
            }
            if self.seq.load(SeqCst)==before {return out}
            std::hint::spin_loop();
        }
        GfxState::default()
    }

    // All hidden component indices of one figure's render data in a single lookup.
    fn gfx_hidden(&self,gfx:usize)->(GfxState,u64) {
        let state=self.gfx_state(gfx,usize::MAX,0);
        if !state.is_player && !state.is_npc {return (state,0)}
        for _ in 0..16 {
            let before=self.seq.load(SeqCst);
            if before&1!=0 {std::hint::spin_loop(); continue}
            let mut hidden=0;
            if state.is_player {
                for (i,objects) in self.objects.iter().enumerate() {
                    if objects.iter().any(|o|o.load(Relaxed)!=0) {hidden|=1<<i;}
                }
            }
            let count=self.npc_count.load(Relaxed).min(NPC_CAP);
            if let Some(slot)=(0..count).find(|&s|self.npc_gfx[s].load(Relaxed)==gfx) {
                hidden|=self.npc_hide[slot].load(Relaxed);
            }
            if self.seq.load(SeqCst)==before {return (state,hidden)}
            std::hint::spin_loop();
        }
        (state,0)
    }

    #[inline]
    fn uncovered(&self,player:usize,owner:usize)->u64 {
        if player==0 || owner==0 {return 0}
        let before=self.seq.load(SeqCst);
        let bits=self.uncovered.load(Relaxed);
        if before&1==0 && self.owner.load(Relaxed)==owner &&
            self.player.load(Relaxed)==player &&
            self.seq.load(SeqCst)==before {bits} else {0}
    }

    #[inline]
    fn npc_uncovered(&self,owner:usize)->u64 {
        if owner==0 {return 0}
        for _ in 0..16 {
            let before=self.seq.load(SeqCst);
            if before&1!=0 {std::hint::spin_loop(); continue}
            let count=self.npc_count.load(Relaxed).min(NPC_CAP);
            let mut bits=0;
            for slot in 0..count {
                if self.npc_owner[slot].load(Relaxed)==owner {
                    bits=self.npc_uncovered[slot].load(Relaxed);
                    break;
                }
            }
            if self.seq.load(SeqCst)==before {return bits}
            std::hint::spin_loop();
        }
        0
    }

    #[inline]
    fn npc_gfx_target(&self,gfx:usize)->Option<(usize,usize)> {
        if gfx==0 {return None}
        for _ in 0..16 {
            let before=self.seq.load(SeqCst);
            if before&1!=0 {std::hint::spin_loop(); continue}
            let count=self.npc_count.load(Relaxed).min(NPC_CAP);
            let mut found=None;
            for slot in 0..count {
                if self.npc_gfx[slot].load(Relaxed)==gfx &&
                   self.npc_uncovered[slot].load(Relaxed)!=0 {
                    let ped=self.npc_ped[slot].load(Relaxed);
                    let owner=self.npc_owner[slot].load(Relaxed);
                    if ped!=0 && owner!=0 {found=Some((ped,owner)); break}
                }
            }
            if self.seq.load(SeqCst)==before {return found}
            std::hint::spin_loop();
        }
        None
    }

    // Published detail kind for an NPC owner; the current gfx is passed separately
    // to the proxy builder, so a render-data rebuild (new gfx pointer) does not
    // drop the detail path.
    #[inline]
    fn npc_detail_slow(&self,owner:usize)->u8 {
        if owner==0 {return 0}
        for _ in 0..16 {
            let before=self.seq.load(SeqCst);
            if before&1!=0 {std::hint::spin_loop(); continue}
            let count=self.npc_count.load(Relaxed).min(NPC_CAP);
            let mut kind=0u8;
            for slot in 0..count {
                if self.npc_owner[slot].load(Relaxed)==owner {
                    kind=self.npc_detail[slot].load(Relaxed) as u8;
                    break;
                }
            }
            if self.seq.load(SeqCst)==before {return kind}
            std::hint::spin_loop();
        }
        0
    }

    #[inline]
    fn npc_detail(&self,owner:usize)->u8 {
        self.npc_detail_slow(owner)
    }

    #[inline]
    fn npc_detail_trigger(&self,owner:usize)->Option<(u8,usize)> {
        if owner==0 {return None}
        let before=self.seq.load(SeqCst);
        if before&1==0 {
            let h=((owner.wrapping_mul(0x9E37_79B9_7F4A_7C15))>>55) as usize&511;
            for p in 0..4 {
                let at=(h+p)&511;
                let o=self.detail_cache_owner[at].load(Relaxed);
                if o==owner {
                    let kind=self.detail_cache_kind[at].load(Relaxed) as u8;
                    let trigger=self.detail_cache_trigger[at].load(Relaxed);
                    if self.seq.load(SeqCst)==before {
                        return if kind!=0 && trigger!=usize::MAX {Some((kind,trigger))} else {None};
                    }
                    break;
                }
                if o==0 {
                    if self.seq.load(SeqCst)==before {return None}
                    break;
                }
            }
        }
        None
    }

    // Copy the player's published detail component rows/descs for `kind`.
    fn copy_detail(&self,kind:u8,rows:&mut [[u8;0x60];details::MAX_DETAILS],
        descs:&mut [[u8;0x10];details::MAX_DETAILS])->Option<usize> {
        if kind!=details::KIND_FEMALE && kind!=details::KIND_MALE {return None}
        for _ in 0..64 {
            let before=self.seq.load(SeqCst);
            if before&1!=0 {std::hint::spin_loop(); continue}
            if self.detail_kind.load(Relaxed)!=kind as usize {
                if self.seq.load(SeqCst)==before {return None}
                std::hint::spin_loop();
                continue;
            }
            let count=self.detail_count.load(Relaxed).min(details::MAX_DETAILS);
            if count==0 {
                if self.seq.load(SeqCst)==before {return None}
                std::hint::spin_loop();
                continue;
            }
            for i in 0..count {
                let w:[u64;12]=std::array::from_fn(|j|self.detail_rows[i][j].load(Relaxed));
                rows[i]=unpack12(&w);
                let d:[u64;2]=std::array::from_fn(|j|self.detail_descs[i][j].load(Relaxed));
                descs[i]=unpack2(&d);
            }
            if self.seq.load(SeqCst)==before {return Some(count)}
            std::hint::spin_loop();
        }
        None
    }
}

// Draw-hook counters for the NPC detail path, reset every 10 s summary.
static DETAIL_DRAWN:AtomicU64=AtomicU64::new(0);
static DETAIL_EXTRA_SELECTED:AtomicU64=AtomicU64::new(0);
static DETAIL_EXTRA_MODEL:AtomicU64=AtomicU64::new(0);
static DETAIL_EXTRA_CALLS:AtomicU64=AtomicU64::new(0);
static DETAIL_SKIP_UNSAFE:AtomicU64=AtomicU64::new(0);
// Per-reason early-return counters mirroring 0x27a5b30's pre-selector guards.
static DETAIL_REJECT_LOD:AtomicU64=AtomicU64::new(0);
static DETAIL_REJECT_ROW:AtomicU64=AtomicU64::new(0);
static DETAIL_REJECT_ARG11:AtomicU64=AtomicU64::new(0);
static DETAIL_REJECT_SOFT:AtomicU64=AtomicU64::new(0);
static DETAIL_REJECT_ARG12:AtomicU64=AtomicU64::new(0);
static DETAIL_REJECT_MASK:AtomicU64=AtomicU64::new(0);
static DETAIL_REJECT_ARG14:AtomicU64=AtomicU64::new(0);
static DETAIL_FAIL_GFX:AtomicU64=AtomicU64::new(0);
static DETAIL_FAIL_HEADER:AtomicU64=AtomicU64::new(0);
static DETAIL_FAIL_COUNT:AtomicU64=AtomicU64::new(0);
static DETAIL_FAIL_ROWS:AtomicU64=AtomicU64::new(0);
static DETAIL_FAIL_DESC:AtomicU64=AtomicU64::new(0);
static DETAIL_FAIL_TEMPLATE:AtomicU64=AtomicU64::new(0);
static DETAIL_FAIL_MODEL:AtomicU64=AtomicU64::new(0);

// Components that stay visible and must not be cut to fit under clothing.
// With any garment switch off, that garment still needs the cut, so keep the game's value.
// Gated by `enabled` here so the published bits are zero in every all-off state.
fn uncovered(prev:&Snapshot,now:&Snapshot,cfg:&config::Config,enabled:bool)->u64 {
    if !enabled || !cfg.hides_everything() || prev.player!=now.player || prev.owner!=now.owner ||
       prev.handle!=now.handle || prev.items.len()!=now.items.len() {return 0}
    now.items.iter().zip(&prev.items).take(64).enumerate()
        .filter(|(_,(a,b))|a==b && a.asset!=0 && !cfg.hides(a.category))
        .fold(0,|bits,(i,_)|bits|1<<i)
}

// The menu's two quick switches: hide only their own categories, in either mode and
// independently of `Enabled`, so the body path is never triggered by them.
fn extra_hide(category:u32)->bool {
    (config::hide_hat() && config::HAT_CATEGORIES.contains(&category)) ||
    (config::hide_glasses() && config::GLASSES_CATEGORIES.contains(&category))
}

fn decisions(prev:&Snapshot,now:&Snapshot,hide:&dyn Fn(u32)->bool)->Decisions {
    let mut result=[[0;3];64];
    if prev.player!=now.player || prev.owner!=now.owner || prev.handle!=now.handle ||
       prev.items.len()!=now.items.len() {return result}
    for (i,item) in now.items.iter().take(64).enumerate() {
        if prev.items[i]!=*item || item.asset==0 || !hide(item.category) {continue}
        for (j,&obj) in item.objects.iter().enumerate() {
            if obj!=0 && !now.items.iter().enumerate().any(|(k,other)|k!=i && other.objects.contains(&obj)) {
                result[i][j]=obj;
            }
        }
    }
    result
}

// NPC variant: the snapshot is self-consistent (metadata::scan revalidates all
// pointers), so a single scan is enough. Waiting for two identical scans turned
// every LOD/outfit pointer change into a visible hide/unhide gap.
fn decisions_now(now:&Snapshot,hide:&dyn Fn(u32)->bool)->Decisions {
    let mut result=[[0;3];64];
    for (i,item) in now.items.iter().take(64).enumerate() {
        if item.asset==0 || !hide(item.category) {continue}
        for (j,&obj) in item.objects.iter().enumerate() {
            if obj!=0 && !now.items.iter().enumerate().any(|(k,other)|k!=i && other.objects.contains(&obj)) {
                result[i][j]=obj;
            }
        }
    }
    result
}

fn uncovered_now(now:&Snapshot,cfg:&config::Config,enabled:bool)->u64 {
    if !enabled || !cfg.hides_everything() {return 0}
    now.items.iter().take(64).enumerate()
        .filter(|(_,a)|a.asset!=0 && !cfg.hides(a.category))
        .fold(0,|bits,(i,_)|bits|1<<i)
}

const NPC_SCAN_PER_TICK:usize=16;
const NPC_STALE_TICKS:u64=60; // about 4.8 s at the 80 ms worker cadence
const NPC_EVICT_GRACE_TICKS:u64=8; // about 0.64 s unseen before a full table recycles a slot

#[derive(Default)]
struct NpcTrack {
    ped:usize,
    owner:usize,
    last_seen:u64,
    detail_log:DetailLog,
    previous:Snapshot,
    published:Option<NpcEntry>,
    alive:bool,
    urgent:bool,
    fail_streak:u8,
    ever_published:bool,
    last_gfx:usize,
    /// Publish/unpublish flips in the current 10 s window (flicker counter).
    window_changes:u32,
}

#[derive(Default)]
struct NpcStats {
    seen_owners:Vec<usize>,
    rejected_owners:Vec<usize>,
    seen:u64,
    unmapped:u64,
    nonhuman:u64,
    unknown:u64,
    cap_full:u64,
    evicted:u64,
    reapplied:u64,
    unpublished:u64,
    state_changes:u64,
    max_ped_changes:u32,
    snap_changes:u64,
    gfx_changes:u64,
    scan_fail:u64,
    // First non-detailed affected NPC of the current 10 s window (diagnostic only).
    sample_reason:u8,
    sample_src:u8,
    sample_lower:u32,
    sample_upper:u32,
    sample_cats:[u32;8],
    sample_n:usize,
}
impl NpcStats {
    fn note_seen(&mut self,owner:usize) {
        if !self.seen_owners.contains(&owner) {
            if self.seen_owners.len()<2048 {self.seen_owners.push(owner);}
            self.seen+=1;
        }
    }
    fn note_reject(&mut self,owner:usize,reason:u8) {
        if self.rejected_owners.contains(&owner) {return}
        if self.rejected_owners.len()<2048 {self.rejected_owners.push(owner);}
        match reason {
            0=>self.unmapped+=1,
            1=>self.nonhuman+=1,
            2=>self.unknown+=1,
            _=>self.cap_full+=1,
        }
    }
    fn reset(&mut self) {*self=NpcStats::default();}
}

// A published->unpublished->published flip is what the player sees as flicker.
// Count only transitions after the first successful hide; a newly admitted ped
// going from visible to hidden is the intended start, not a flip.
fn pick_eviction(tracks:&[NpcTrack],tick:u64)->Option<usize> {
    tracks.iter().enumerate()
        .filter(|(_,t)|t.last_seen<tick &&
            tick.saturating_sub(t.last_seen)>=NPC_EVICT_GRACE_TICKS)
        .min_by_key(|(_,t)|(t.published.is_some(),t.last_seen))
        .map(|(i,_)|i)
}

fn apply_published(track:&mut NpcTrack,stats:&mut NpcStats,next:Option<NpcEntry>) {
    let was=track.published.is_some();
    let now=next.is_some();
    if was!=now && track.ever_published {
        if now {stats.reapplied+=1;} else {stats.unpublished+=1;}
        stats.state_changes+=1;
        track.window_changes=track.window_changes.saturating_add(1);
        stats.max_ped_changes=stats.max_ped_changes.max(track.window_changes);
    }
    if now {track.ever_published=true;}
    track.published=next;
}

#[derive(Default)]
struct DetailLog {
    last:Option<(u32,usize,details::Status)>,
}

impl DetailLog {
    fn record(&mut self,now:&Snapshot,status:details::Status,player:bool) {
        let key=(now.handle,now.outfit,status);
        if self.last==Some(key) {return}
        self.last=Some(key);
        let states=if status.components>0 {metadata::detail_states(now)} else {None};
        let gender=match status.gender {
            details::KIND_MALE=>"male",details::KIND_FEMALE=>"female",_=>"unknown",
        };
        let skip=if status.skip=="none" && states.as_ref().is_some_and(|rows|
            rows.iter().any(|r|r.2==details::STUB_STATE)) {"resolved_stub"} else {status.skip};
        log_info!("clothing: npc_details gender={} source={} skip={} role={} handle={:#x} components={} asset_own_resolved={:08x?}",
            gender,status.source,skip,if player {"player"} else {"npc"},
            now.handle,status.components,states);
    }
}

fn scan_npc_track(track:&mut NpcTrack,stats:&mut NpcStats,base:usize,cfg:&config::Config,player_detail_kind:u8) {
    if !track.alive {return}
    if !metadata::is_human_ped(track.ped).unwrap_or(false) {
        track.alive=false;
        track.published=None;
        track.previous=Snapshot::default();
        track.urgent=false;
        return;
    }
    match metadata::scan(base,track.ped) {
        Some(now) if now.player==track.ped && now.owner!=0 => {
            track.fail_streak=0;
            if track.previous.player==track.ped && track.previous!=now {
                stats.snap_changes+=1;
            }
            if track.owner!=now.owner {
                track.owner=now.owner;
                track.last_gfx=0;
            }
            let rows=decisions_now(&now,&|c|cfg.hides(c)||extra_hide(c));
            let unc=uncovered_now(&now,cfg,true);
            let hide=|c:u32|cfg.hides(c)||extra_hide(c);
            let (mut detail,skip,src)=details::npc_detail_decision(&now,&hide,player_detail_kind);
            let status=details::status(&now,&hide,false,player_detail_kind,unc);
            let trigger=details::detail_trigger_index(&now);
            if detail!=0 && trigger==usize::MAX {detail=0;}
            if skip!=0 && stats.sample_reason==0 && (unc!=0 || rows.iter().any(|r|*r!=[0;3])) {
                stats.sample_reason=skip;
                stats.sample_src=src;
                for item in now.items.iter().take(64) {
                    if item.asset==0 {continue}
                    if item.category==details::BODYLOWERS && stats.sample_lower==0 {stats.sample_lower=item.asset;}
                    if item.category==details::BODYUPPERS && stats.sample_upper==0 {stats.sample_upper=item.asset;}
                    if stats.sample_n<8 {
                        stats.sample_cats[stats.sample_n]=item.category;
                        stats.sample_n+=1;
                    }
                }
            }
            let gfx=metadata::pointer(now.owner+0x158).unwrap_or(0);
            if gfx!=0 && gfx!=track.last_gfx && track.last_gfx!=0 {
                stats.gfx_changes+=1;
            }
            // Owner+0x158 is cleared transiently while 0x3adf90 rebuilds render data.
            // Keep the last published hide entry through that gap instead of flashing.
            let next=if gfx==0 {
                track.urgent=true;
                track.published.clone()
            } else if unc!=0 || rows.iter().any(|r|*r!=[0;3]) {
                track.detail_log.record(&now,status,false);
                Some(NpcEntry{ped:track.ped,owner:now.owner,gfx,uncovered:unc,rows,detail,skip,src,trigger})
            } else {
                None
            };
            apply_published(track,stats,next);
            track.previous=now;
            track.last_gfx=gfx;
            if gfx!=0 {track.urgent=false;}
        }
        _ => {
            stats.scan_fail+=1;
            track.fail_streak=track.fail_streak.saturating_add(1);
            if track.fail_streak<4 {
                track.urgent=true; // keep the last hidden state through transient read races
            } else {
                track.previous=Snapshot::default();
                apply_published(track,stats,None);
                track.urgent=false;
            }
        }
    }
}

#[derive(Default)]
struct StubOwnerTrack {
    owner:usize,
    mask:u64,
    objs:Vec<usize>,
    last_seen:u64,
}

#[derive(Default)]
pub struct Worker {
    previous:Snapshot,
    published:Option<(usize,usize,u64,Decisions,Vec<NpcEntry>,DetailTemplate,Vec<(usize,u64)>,Vec<usize>,usize)>,
    detail_log:DetailLog,
    last_log:Option<(usize,u32,bool,Vec<(u32,u32,bool,u32)>)>,
    emptied:bool,
    npc_emptied_logged:bool,
    tick:u64,
    stub_tick:u64,
    tracks:Vec<NpcTrack>,
    stub_tracks:Vec<StubOwnerTrack>,
    scan_cursor:usize,
    observed:Vec<usize>,
    mapped:Vec<usize>,
    new_candidates:Vec<(usize,usize)>,
    unmapped_logged:bool,
    last_observed_head:usize,
    last_include_npcs:Option<bool>,
    last_enabled:Option<bool>,
    last_summary:i64,
    npc_stats:NpcStats,
}
impl Worker {
    fn drain_observed(&mut self) {
        let head=OBS_HEAD.load(Acquire);
        let start=if head.saturating_sub(self.last_observed_head)>OBSERVED_CAP {
            head-OBSERVED_CAP
        } else {
            self.last_observed_head.min(head)
        };
        self.observed.clear();
        for i in start..head {
            let owner=OBSERVED[i&(OBSERVED_CAP-1)].load(Relaxed);
            if owner!=0 {self.observed.push(owner)}
        }
        self.last_observed_head=head;
        self.observed.sort_unstable();
        self.observed.dedup();
    }

    fn refresh_stub_guard(&mut self,current:&Snapshot,stubbed_snap:&[StubbedCtx])->(Vec<(usize,u64)>,Vec<usize>) {
        if stubbed_snap.is_empty() {
            self.stub_tracks.clear();
            return (Vec::new(),Vec::new());
        }
        self.stub_tick=self.stub_tick.wrapping_add(1);
        let tick=self.stub_tick;
        let stub_assets:Vec<(usize,[u32;4],usize)>=stubbed_snap.iter()
            .map(|e|(e.ctx,e.assets,e.n_assets)).collect();
        for &owner in &self.observed {
            if owner==0 || owner==current.owner {continue}
            if let Some(track)=self.stub_tracks.iter_mut().find(|t|t.owner==owner) {
                track.last_seen=tick;
                if let Some((mask,objs))=metadata::scan_owner_stub(owner,&stub_assets) {
                    track.mask=mask;
                    track.objs=objs;
                } else {
                    track.mask=0;
                    track.objs.clear();
                }
                continue;
            }
            if let Some((mask,objs))=metadata::scan_owner_stub(owner,&stub_assets) {
                if self.stub_tracks.len()>=STUB_OWNER_CAP {
                    if let Some((ev,_))=self.stub_tracks.iter().enumerate()
                        .min_by_key(|(_,t)|t.last_seen) {
                        self.stub_tracks.remove(ev);
                    }
                }
                self.stub_tracks.push(StubOwnerTrack{owner,mask,objs,last_seen:tick});
            }
        }
        self.stub_tracks.retain(|t|
            t.mask!=0 && t.owner!=current.owner && tick.saturating_sub(t.last_seen)<=NPC_STALE_TICKS);
        let mut stub_owners:Vec<(usize,u64)>=self.stub_tracks.iter()
            .map(|t|(t.owner,t.mask)).collect();
        stub_owners.sort_unstable_by_key(|&(o,_)|o);

        let mut stub_objs:Vec<usize>=Vec::new();
        if let Some(entry)=stubbed_snap.iter().find(|e|e.ctx==current.outfit) {
            let bits=entry.bits;
            for item in current.items.iter().take(64) {
                if item.asset==0 || (bits & groin_bit(item.category))==0 {continue}
                for obj in item.objects {
                    if obj!=0 && !stub_objs.contains(&obj) && stub_objs.len()<STUB_OBJ_CAP &&
                       !current.items.iter().any(|other|
                           (bits & groin_bit(other.category))==0 && other.objects.contains(&obj)) {
                        stub_objs.push(obj);
                    }
                }
            }
        }
        for track in &self.stub_tracks {
            for &obj in &track.objs {
                if obj!=0 && !stub_objs.contains(&obj) && stub_objs.len()<STUB_OBJ_CAP {
                    stub_objs.push(obj);
                }
            }
        }
        stub_objs.sort_unstable();
        (stub_owners,stub_objs)
    }

    fn refresh_npcs(&mut self,base:usize,player:usize,cfg:&config::Config,enabled:bool,include_npcs:bool,player_detail_kind:u8)->Vec<NpcEntry> {
        self.tick=self.tick.wrapping_add(1);
        let tick=self.tick;

        let pool=metadata::pointer(base+metadata::PED_POOL).unwrap_or(0);
        metadata::map_owners(pool,&self.observed,&mut self.mapped);

        let mut candidates=std::mem::take(&mut self.new_candidates);
        candidates.clear();
        for oi in 0..self.observed.len() {
            let owner=self.observed[oi];
            if owner==TABLE.owner.load(Relaxed) {continue}
            self.npc_stats.note_seen(owner);
            let ped=self.mapped[oi];
            if ped==0 {
                if !self.unmapped_logged {
                    log_info!("NPC clothing: rejected_unmapped sample owner={owner:#x} pool={pool:#x} fields[0,8,10,150,158]={:x?}",
                        metadata::owner_fields(owner));
                    self.unmapped_logged=true;
                }
                self.npc_stats.note_reject(owner,0);
                continue;
            };
            if ped==player {continue}
            if let Some(track)=self.tracks.iter_mut().find(|t|t.ped==ped) {
                track.last_seen=tick;
                track.alive=true;
                if track.owner!=owner {
                    // Keep the old entry until the next scan replaces owner/gfx/rows;
                    // never blank it just because the render owner moved.
                    track.owner=owner;
                    track.previous=Snapshot::default();
                    track.urgent=true;
                    track.fail_streak=0;
                    track.last_gfx=0;
                }
                continue;
            }
            let human=metadata::is_human_ped(ped);
            if !ped_included(false,human,enabled,include_npcs) {
                let reason=if human==Some(false) {1} else {2};
                self.npc_stats.note_reject(owner,reason);
                continue;
            }
            if !candidates.iter().any(|&(p,_)|p==ped) {candidates.push((ped,owner));}
        }

        // Drop peds that have not been drawn for a while before admitting new ones.
        let before=self.tracks.len();
        self.tracks.retain(|t|t.alive && tick.saturating_sub(t.last_seen)<=NPC_STALE_TICKS);
        self.npc_stats.evicted+=(before-self.tracks.len()) as u64;

        // Prefer a free slot. If full, recycle only a slot unseen for a grace period,
        // preferring already-dormant peds and the oldest, so visible NPCs never churn.
        for &(ped,owner) in &candidates {
            let slot=if self.tracks.len()<NPC_CAP {
                None
            } else {
                pick_eviction(&self.tracks,tick)
            };
            if self.tracks.len()>=NPC_CAP {
                match slot {
                    Some(i)=>{
                        self.tracks.remove(i);
                        self.npc_stats.evicted+=1;
                    }
                    None=>{
                        self.npc_stats.note_reject(owner,3);
                        continue;
                    }
                }
            }
            self.tracks.push(NpcTrack{
                ped,owner,last_seen:tick,detail_log:DetailLog::default(),previous:Snapshot::default(),published:None,
                alive:true,urgent:true,fail_streak:0,ever_published:false,
                last_gfx:0,window_changes:0,
            });
        }
        self.new_candidates=candidates;

        // Cheap probe between full scans: owner/gfx changes are scanned next tick
        // instead of waiting a full round-robin sweep.
        for track in self.tracks.iter_mut() {
            if !track.alive {continue}
            if metadata::pointer(track.ped+0x28)!=Some(track.owner) ||
               metadata::pointer(track.owner+0x158).unwrap_or(0)!=track.last_gfx {
                track.urgent=true;
            }
        }

        let n=self.tracks.len();
        if n>0 {
            let mut scanned_mask:u64=0;
            let mut scanned=0usize;
            // New, owner-changed, gfx-changed and transiently failing peds first.
            for i in 0..n {
                if scanned>=NPC_SCAN_PER_TICK {break}
                if !self.tracks[i].alive || !self.tracks[i].urgent {continue}
                scan_npc_track(&mut self.tracks[i],&mut self.npc_stats,base,cfg,player_detail_kind);
                scanned_mask|=1u64<<i;
                scanned+=1;
            }
            let pos=self.scan_cursor%n;
            let mut k=0usize;
            let mut round_robin=0usize;
            while scanned<NPC_SCAN_PER_TICK && k<n {
                let i=(pos+k)%n;
                k+=1;
                if scanned_mask&(1u64<<i)!=0 || !self.tracks[i].alive {continue}
                scan_npc_track(&mut self.tracks[i],&mut self.npc_stats,base,cfg,player_detail_kind);
                scanned_mask|=1u64<<i;
                scanned+=1;
                round_robin+=1;
            }
            self.scan_cursor=(pos+round_robin)%n;
        }
        let before=self.tracks.len();
        self.tracks.retain(|t|t.alive);
        self.npc_stats.evicted+=(before-self.tracks.len()) as u64;
        self.scan_cursor=if self.tracks.is_empty() {0} else {self.scan_cursor%self.tracks.len()};
        let mut out=Vec::with_capacity(self.tracks.len());
        for track in &self.tracks {
            if let Some(entry)=&track.published {out.push(entry.clone())}
        }
        out
    }

    // Snapshot the loaded player outfit's detail component rows/descs. The draw
    // hook copies these bytes into the NPC's proxy render data; nothing is written
    // into any outfit/kit structure.
    fn build_detail(&self,current:&Snapshot)->DetailTemplate {
        let mut t=DetailTemplate::default();
        let kind=details::player_kind(current);
        if kind!=details::KIND_FEMALE && kind!=details::KIND_MALE {return t}
        let Some(gfx)=metadata::pointer(current.owner+0x158) else {return t};
        let mut count_buf=[0u8;4];
        if !safe_read(gfx+0x1c,&mut count_buf) {return t}
        if u32::from_le_bytes(count_buf) as usize != current.items.len() {return t}
        let (Some(rows),Some(descs))=(read_usize(gfx+0x48),read_usize(gfx+0x10)) else {return t};
        if !ptr_ok(rows) || !ptr_ok(descs) {return t}
        let idxs=details::detail_indices(current,kind);
        for idx in idxs.into_iter().flatten() {
            if t.count>=details::MAX_DETAILS {break}
            let mut row=[0u8;0x60];
            let mut desc=[0u8;0x10];
            if !safe_read(rows+idx*0x60,&mut row) || !safe_read(descs+idx*0x10,&mut desc) {continue}
            let ptr=|off:usize|usize::from_le_bytes(row[off..off+8].try_into().unwrap());
            if !ptr_ok(ptr(0)) && !ptr_ok(ptr(0x18)) && !ptr_ok(ptr(0x30)) {continue}
            t.rows[t.count]=row;
            t.descs[t.count]=desc;
            t.count+=1;
        }
        if t.count>0 {t.kind=kind;}
        t
    }

    pub fn refresh(&mut self,cfg:&config::Config) {
        let base=BASE.load(Acquire);
        let player=unsafe {read_local_player(base)};
        let current=metadata::scan(base,player)
            .filter(|_|unsafe {read_local_player(base)}==player).unwrap_or_default();
        let enabled=config::is_enabled();
        let include=config::include_npcs();
        let toggled=self.last_include_npcs.is_some() && self.last_enabled.is_some() &&
            (self.last_include_npcs!=Some(include) || self.last_enabled!=Some(enabled));
        if self.last_include_npcs.is_none() || self.last_enabled.is_none() {
            self.last_include_npcs=Some(include);
            self.last_enabled=Some(enabled);
            self.last_summary=qpc_now();
        } else if toggled {
            self.last_include_npcs=Some(include);
            self.last_enabled=Some(enabled);
            self.last_summary=qpc_now();
        }

        let stubbed_snap:Vec<StubbedCtx>=stubbed().clone();
        // Switched off, the player still must look like the unmodified game: hide the piece
        // that only `resolve` made real. The menu's hat/glasses switches apply in both modes.
        let rows=if enabled {decisions(&self.previous,&current,&|c|cfg.hides(c)||extra_hide(c))}
            else {
                let changed=stubbed_snap.iter().find(|e|e.ctx==current.outfit).map_or(0,|e|e.bits);
                decisions(&self.previous,&current,&|c|changed & groin_bit(c)!=0 || extra_hide(c))
            };
        let player_uncovered=uncovered(&self.previous,&current,cfg,enabled);

        let npc_active=include;
        let detail=self.build_detail(&current);
        let player_detail_kind=if detail.count>0 {detail.kind} else {0};
        if !enabled {
            self.detail_log.last=None;
        } else if current.player!=0 && self.previous==current {
            let status=details::status(&current,&|c|cfg.hides(c)||extra_hide(c),true,player_detail_kind,player_uncovered);
            self.detail_log.record(&current,status,true);
        }
        if npc_active || !stubbed_snap.is_empty() {
            self.drain_observed();
            if crate::runtime()==crate::Runtime::Cnf {
                let pool=metadata::pointer(base+metadata::PED_POOL).unwrap_or(0);
                metadata::owners_of_gfx(pool,&mut self.observed,&mut self.mapped);
            }
        } else {
            self.observed.clear();
            self.last_observed_head=OBS_HEAD.load(Acquire);
        }
        let (stub_owners,stub_objs)=self.refresh_stub_guard(&current,&stubbed_snap);
        if toggled {
            log_info!("NPC clothing: IncludeNpcs={} Enabled={} stub_guard_owners={} stub_guard_objs={}",
                if include {1} else {0}, if enabled {1} else {0}, stub_owners.len(), stub_objs.len());
        }
        let npcs=if npc_active {
            self.refresh_npcs(base,player,cfg,enabled,include,player_detail_kind)
        } else {
            self.tracks.clear();
            self.npc_stats.reset();
            self.scan_cursor=0;
            Vec::new()
        };

        // Readers draw normally during a publish, so republishing unchanged data would flicker.
        let player_gfx=if current.owner!=0 {metadata::pointer(current.owner.wrapping_add(0x158)).unwrap_or(0)} else {0};
        let table=(current.player,current.owner,player_uncovered,rows,npcs,detail,stub_owners,stub_objs,player_gfx);
        if self.published.as_ref()!=Some(&table) {
            TABLE.publish_all(table.0,table.1,table.2,&table.3,&table.4,&table.5,&table.6,&table.7,table.8);
            self.published=Some(table);
        }
        // Debounce transient changes. Pointer-only LOD changes do not spam the log.
        if self.previous==current {
            let entries=current.items.iter().enumerate().map(|(i,item)|{
                (item.asset,item.category,rows[i]!=[0;3],item.cover)
            }).collect::<Vec<_>>();
            let signature=(current.player,current.handle,enabled,entries);
            if self.last_log.as_ref()!=Some(&signature) {
                use std::fmt::Write;
                let mut line=format!("Components [index asset category name hidden cover] uncovered={:#x}",player_uncovered);
                if signature.3.is_empty() {line.push_str(" unavailable")}
                for (i,&(asset,hash,hidden,cover)) in signature.3.iter().enumerate() {
                    let _=write!(line," | {i} {asset:08x} {hash:08x} {} {} {cover:08x}",
                        config::name(hash),if hidden {"yes"} else {"no"});
                }
                log_info!("{line}");
                self.last_log=Some(signature);
            }
        }
        let seen=HIDE_SEEN.load(Relaxed);
        if seen!=HIDE_LOGGED.load(Relaxed) {
            let new=seen & !HIDE_LOGGED.fetch_or(seen,Relaxed);
            for (i,label) in ["secondary player","secondary NPC","geometry player","geometry NPC"].iter().enumerate() {
                if new & (1<<i)!=0 {log_info!("Hidden component skipped: {label}");}
            }
        }
        if !self.emptied && EMPTIED.load(Relaxed)!=0 {
            log_info!("Garment masks emptied for the player");
            self.emptied=true;
        }
        if npc_active {
            if !self.npc_emptied_logged && NPC_EMPTIED.load(Relaxed)!=0 {
                log_info!("Garment masks emptied for NPCs");
                self.npc_emptied_logged=true;
            }
            let now=qpc_now();
            let elapsed=(now-self.last_summary) as f64/qpc_freq();
            if elapsed>=10.0 {
                let affected=self.tracks.iter().filter(|t|t.published.is_some()).count();
                let detail_npcs=self.tracks.iter().filter(|t|t.published.as_ref().is_some_and(|e|e.detail!=0)).count();
                let mut skips=[0usize;8];
                let mut srcs=[0usize;6];
                for t in &self.tracks {
                    if let Some(e)=&t.published {
                        if e.detail==0 && (e.skip as usize)<skips.len() {skips[e.skip as usize]+=1;}
                        if (e.src as usize)<srcs.len() {srcs[e.src as usize]+=1;}
                    }
                }
                let skip_not_naked=skips[details::SKIP_NO_BASE_BODY as usize]+skips[details::SKIP_VISIBLE_COVER as usize]
                    +skips[details::SKIP_NOT_NAKED as usize];
                let (detail_kind,detail_components)=self.published.as_ref().map_or((0,0),|t|(t.5.kind,t.5.count));
                let s=&self.npc_stats;
                log_info!("NPC clothing: npcs_affected={} npcs_tracked={} seen={} rejected_unmapped={} rejected_nonhuman={} rejected_unknown={} rejected_cap={} evicted={} reapplied={} scan_fail={} mask_empty_calls={} unpublished={} state_changes={} max_ped_changes={} snap_changes={} gfx_changes={} detail_kind={} detail_components={} detail_npcs={} detail_draws={} detail_extra_model={} detail_extra_selected={} detail_extra_calls={} detail_skip_unsafe={} detail_reject_lod={} detail_reject_row={} detail_reject_arg11={} detail_reject_soft={} detail_reject_arg12={} detail_reject_arg14={} detail_reject_mask={} detail_skip_no_player={} detail_skip_not_naked={} detail_skip_no_body={} detail_skip_visible_cover={} detail_skip_gender_unknown={} detail_skip_gender_other={} detail_gender_src_none={} detail_gender_src_body_male={} detail_gender_src_body_female={} detail_gender_src_cat_female={} detail_gender_src_asset_male={} detail_gender_src_asset_female={} detail_fail_gfx={} detail_fail_header={} detail_fail_count={} detail_fail_rows={} detail_fail_desc={} detail_fail_template={} detail_fail_model={}",
                    affected,self.tracks.len(),s.seen,s.unmapped,s.nonhuman,s.unknown,s.cap_full,
                    s.evicted,s.reapplied,s.scan_fail,NPC_EMPTIED.load(Relaxed),
                    s.unpublished,s.state_changes,s.max_ped_changes,s.snap_changes,s.gfx_changes,
                    detail_kind,detail_components,
                    detail_npcs,DETAIL_DRAWN.swap(0,Relaxed),DETAIL_EXTRA_MODEL.swap(0,Relaxed),DETAIL_EXTRA_SELECTED.swap(0,Relaxed),
                    DETAIL_EXTRA_CALLS.swap(0,Relaxed),DETAIL_SKIP_UNSAFE.swap(0,Relaxed),
                    DETAIL_REJECT_LOD.swap(0,Relaxed),DETAIL_REJECT_ROW.swap(0,Relaxed),
                    DETAIL_REJECT_ARG11.swap(0,Relaxed),DETAIL_REJECT_SOFT.swap(0,Relaxed),
                    DETAIL_REJECT_ARG12.swap(0,Relaxed),DETAIL_REJECT_ARG14.swap(0,Relaxed),
                    DETAIL_REJECT_MASK.swap(0,Relaxed),
                    skips[details::SKIP_NO_PLAYER as usize],skip_not_naked,
                    skips[details::SKIP_NO_BASE_BODY as usize],skips[details::SKIP_VISIBLE_COVER as usize],
                    skips[details::SKIP_GENDER_UNKNOWN as usize],skips[details::SKIP_GENDER_OTHER as usize],
                    srcs[details::SRC_NONE as usize],srcs[details::SRC_BODY_MALE as usize],
                    srcs[details::SRC_BODY_FEMALE as usize],srcs[details::SRC_CAT_FEMALE as usize],
                    srcs[details::SRC_ASSET_MALE as usize],srcs[details::SRC_ASSET_FEMALE as usize],
                    DETAIL_FAIL_GFX.swap(0,Relaxed),
                    DETAIL_FAIL_HEADER.swap(0,Relaxed),DETAIL_FAIL_COUNT.swap(0,Relaxed),
                    DETAIL_FAIL_ROWS.swap(0,Relaxed),DETAIL_FAIL_DESC.swap(0,Relaxed),
                    DETAIL_FAIL_TEMPLATE.swap(0,Relaxed),DETAIL_FAIL_MODEL.swap(0,Relaxed));
                if s.sample_reason!=0 {
                    log_info!("NPC clothing detail skip sample: reason={} source={} lower={:#010x} upper={:#010x} cats={:08x?}",
                        s.sample_reason,s.sample_src,s.sample_lower,s.sample_upper,&s.sample_cats[..s.sample_n]);
                }
                self.npc_stats.reset();
                for track in self.tracks.iter_mut() {track.window_changes=0;}
                self.last_summary=now;
            }
        }
        self.previous=current;
    }
}
type Selector = unsafe extern "win64" fn(usize,usize,usize,usize,usize,usize)->usize;

// Only called from the verified direct call. R8 points into the caller's
// live stack frame, not into a persistent game object.
unsafe extern "win64" fn select(row:usize,level:usize,out:usize,aux:usize,lod:usize,high:usize)->usize {
    let base=BASE.load(Acquire);
    let original:Selector=unsafe {std::mem::transmute(base+METHOD)};
    unsafe {forward(base,original,row,level,out,aux,lod,high)}
}

// Secondary component draw path (0x27a63a0 call site 0x27a6443). It draws the
// same gfx rows through the same selector into a secondary/prepass target;
// without hiding the garment model here, clothes already removed from the
// main draw still contribute shadows/AO outlines on the body.
unsafe extern "win64" fn select2(row:usize,level:usize,out:usize,aux:usize,lod:usize,high:usize)->usize {
    let base=BASE.load(Acquire);
    let original:Selector=unsafe {std::mem::transmute(base+METHOD)};
    unsafe {forward2(base,original,row,level,out,aux,lod,high)}
}

unsafe fn forward2(base:usize,original:Selector,row:usize,level:usize,out:usize,aux:usize,lod:usize,high:usize)->usize {
    let ret=unsafe {original(row,level,out,aux,lod,high)};
    let obj=unsafe {(out as *const usize).read_unaligned()};
    if obj==0 {return ret}
    // 0x27a63a0 frame: out = rsp+0xa0, index at rsp+0x44, gfx at rsp+0x120.
    let frame=out.wrapping_sub(0xa0);
    let index=unsafe {((frame+0x44) as *const u32).read_unaligned()} as usize;
    let gfx=unsafe {((frame+0x120) as *const usize).read_unaligned()};
    if gfx==0 {return ret}
    unsafe {filter_selection(gfx,index,obj,out,0)};
    ret
}

// 0x326727a passes out at caller rsp+0x1a0. Replace the two outgoing
// stack arguments with r13 (gfx) and r15 (index) and reconstruct the two
// byte pointers below. No new call frame or nonvolatile register writes.
const GEOMETRY_ARGS:&[u8]=&[
    0x4c,0x89,0x6c,0x24,0x28, // mov [rsp+28h], r13
    0x4c,0x89,0x7c,0x24,0x30, // mov [rsp+30h], r15
];

unsafe extern "win64" fn geometry(row:usize,level:usize,out:usize,aux:usize,gfx:usize,index:usize)->usize {
    let original:Selector=unsafe {std::mem::transmute(BASE.load(Acquire)+METHOD)};
    unsafe {forward_geometry(original,row,level,out,aux,gfx,index)}
}

unsafe fn forward_geometry(original:Selector,row:usize,level:usize,out:usize,aux:usize,gfx:usize,index:usize)->usize {
    let frame=out-0x1a0;
    let ret=unsafe {original(row,level,out,aux,frame+0xb7,frame+0xff)};
    let obj=unsafe {(out as *const usize).read_unaligned()};
    if obj!=0 && gfx!=0 {unsafe {filter_selection(gfx,index,obj,out,2)}}
    ret
}

static HIDE_SEEN:AtomicUsize=AtomicUsize::new(0);
static HIDE_LOGGED:AtomicUsize=AtomicUsize::new(0);

unsafe fn filter_selection(gfx:usize,index:usize,obj:usize,out:usize,shift:usize) {
    let enabled=config::is_enabled();
    let include_npcs=config::include_npcs();
    let state=TABLE.gfx_state(gfx,index,obj);
    let stub_hit=TABLE.stub_object_matches(obj);
    if path2_should_hide(enabled,include_npcs,state,stub_hit) {
        unsafe {(out as *mut usize).write_unaligned(0)};
        let bits=((state.player_hidden as usize) | ((state.npc_hidden as usize)<<1))<<shift;
        if HIDE_SEEN.load(Relaxed)&bits!=bits {HIDE_SEEN.fetch_or(bits,Relaxed);}
    }
}

unsafe fn forward(base:usize, original:Selector,row:usize,level:usize,out:usize,aux:usize,lod:usize,high:usize)->usize {
    let (_,extra_start,rows_end,idx_start,idx_end)=EXTRA_ROWS.with(|c|c.get());
    let frame=out-0xa8;
    // 0x27a5b30 passes the row pointer it computed from gfx+0x48 (row range),
    // but also record the selector entry by the component index it stored at
    // frame+0x40 so a different row base can never hide an extra selection.
    let index=unsafe {((frame+0x40) as *const u32).read_unaligned()} as usize;
    let extra_row=extra_start!=0 &&
        ((row>=extra_start && row<rows_end) || (idx_end!=0 && index>=idx_start && index<idx_end));
    if extra_row {EXTRA_HITS.with(|c|c.set(c.get().saturating_add(1)));}
    let ret=unsafe {original(row,level,out,aux,lod,high)};
    if extra_row {
        let obj=unsafe {(out as *const usize).read_unaligned()};
        if obj!=0 {EXTRA_MODELS.with(|c|c.set(c.get().saturating_add(1)));}
    }

    let enabled=config::is_enabled();
    let include_npcs=config::include_npcs();
    let owner=unsafe {((frame+0x60) as *const usize).read_unaligned()};
    if owner==0 {return ret}
    let player_owner=TABLE.owner.load(Relaxed);
    if owner!=player_owner && (include_npcs || HAS_STUBBED.load(Relaxed)) {
        unsafe {record_observed(owner);}
    }
    let obj=unsafe {(out as *const usize).read_unaligned()};
    if obj==0 {return ret}
    if owner==player_owner {
        let ped=unsafe {read_local_player(base)};
        let hide_listed=TABLE.matches(ped,owner,index,obj) &&
            unsafe {read_local_player(base)}==ped;
        let hide_stub=details::should_hide_stubbed_component(
            true,enabled,include_npcs,false,TABLE.stub_object_matches(obj));
        if hide_listed || hide_stub {
            unsafe {(out as *mut usize).write_unaligned(0)};
        }
    } else {
        let npc_active=include_npcs;
        let hide_garment=npc_active && TABLE.npc_count.load(Relaxed)!=0 &&
            TABLE.npc_matches(owner,index,obj);
        let stub_hit=TABLE.stub_matches(owner,index,obj);
        let npc_undressed=stub_hit && npc_active && TABLE.npc_uncovered(owner)!=0;
        let hide_stub=details::should_hide_stubbed_component(
            false,enabled,include_npcs,npc_undressed,stub_hit);
        if hide_garment || hide_stub {
            unsafe {(out as *mut usize).write_unaligned(0)};
        }
    }
    ret
}

// Component draw call: 0x27a6860 draws the ped one component at a time (the
// component index comes from the render job; the full-loop branch is only a
// fallback), so appending rows to the gfx count was never visited. Both direct
// call sites to 0x27a5b30 are redirected here: when the drawn component is the
// NPC's body base index, the player's detail components are drawn as extra
// component calls with a per-thread proxy gfx header holding only their rows.
const COMP_DRAW_METHOD:usize=0x27a5b30;
const COMP_DRAW_SITE1:usize=0x27a6add;
const COMP_DRAW_SITE2:usize=0x27a6c1a;
const GFX_COPY:usize=0x394;
const GFX_HEAD:usize=0x3a0;
const GFX_ROWS_CAP:usize=64+details::MAX_DETAILS;
#[repr(align(16))]
struct ProxyGfx {
    head:[u8;GFX_HEAD],
    rows:[[u8;0x60];GFX_ROWS_CAP],
    descs:[[u8;0x10];GFX_ROWS_CAP],
}
impl ProxyGfx {
    const fn new()->Self {
        Self{head:[0;GFX_HEAD],rows:[[0;0x60];GFX_ROWS_CAP],descs:[[0;0x10];GFX_ROWS_CAP]}
    }
}
thread_local! {
    static PROXY:RefCell<ProxyGfx>=RefCell::new(ProxyGfx::new());
    // Proxy rows passed to extra 0x27a5b30 calls: (rows_base, extra_start,
    // rows_end, idx_start, idx_end).
    static EXTRA_ROWS:Cell<(usize,usize,usize,usize,usize)>=const {Cell::new((0,0,0,0,0))};
    static EXTRA_HITS:Cell<u32>=const {Cell::new(0)};
    static EXTRA_MODELS:Cell<u32>=const {Cell::new(0)};
}
type ComponentDraw=unsafe extern "win64" fn(
    usize,usize,usize,usize,usize,usize,usize,usize,usize,usize,usize,usize,usize,usize,usize);

// 0x27a5b30's per-index mask at gfx+0x38c is an EXCLUDE mask: `bt eax,ecx; jae
// continue` means a CLEAR bit continues to the selector and a SET bit falls
// through to the early return. Appended entries start SET (skip) and are
// cleared only after the post-selector data they make the engine dereference
// has been checked with the safe reader.
#[inline]
fn set_hidden_bit(head:&mut [u8;GFX_HEAD],idx:usize){
    let word=idx>>5;
    let at=0x38c+word*4;
    if at+4<=GFX_HEAD {
        let bit=1u32<<(idx&31);
        let v=u32::from_le_bytes(head[at..at+4].try_into().unwrap())|bit;
        head[at..at+4].copy_from_slice(&v.to_le_bytes());
    }
}

#[inline]
fn clear_hidden_bit(head:&mut [u8;GFX_HEAD],idx:usize){
    let word=idx>>5;
    let at=0x38c+word*4;
    if at+4<=GFX_HEAD {
        let bit=1u32<<(idx&31);
        let v=u32::from_le_bytes(head[at..at+4].try_into().unwrap())&!bit;
        head[at..at+4].copy_from_slice(&v.to_le_bytes());
    }
}

// Validity gate for appended components (64i). Selector 0x2a8970 writes the
// model/aux pointers from row+0x18/0x20 (or +0x30/+0x38 at level 0, +0x00/+0x08
// at level 3); post-selector 0x27a5b30 dereferences them and passes row+0x50 as
// the linked-list head to 0x27a6230 (only caller: 0x27a5ce1). That walk reads
// [rsi+0x19], [rsi+0x1a], [rsi+0x1b] and rsi=[rsi] with no sentinel other than
// 0, so a copied player row whose row+0x50 is not a readable chain crashes.
// Every check below uses safe_read; null model/list is handled by the engine.
#[inline]
fn safe_u32(addr:usize)->bool {
    if !ptr_ok(addr) {return false}
    let mut b=[0u8;4];
    safe_read(addr,&mut b)
}

fn safe_extra_model(model:usize,aux:usize)->bool {
    if !ptr_ok(model) {return false}
    let mut b=[0u8;0xa8];
    if !safe_read(model,&mut b) {return false}
    // Virtual call [model] + 0x18 (0x27a6134) and selector's slot table
    // [model+slot*8+0x50], [model+slot*4+0x80].
    let vt=usize::from_le_bytes(b[0..8].try_into().unwrap());
    if !ptr_ok(vt) {return false}
    let mut vb=[0u8;0x20];
    if !safe_read(vt,&mut vb) {return false}
    if !ptr_ok(usize::from_le_bytes(vb[0x18..0x20].try_into().unwrap())) {return false}
    // 0x27a5cd7 reads the type dword from aux, or [model+0x10] when aux is 0.
    if aux!=0 {safe_u32(aux)} else {
        let t=usize::from_le_bytes(b[0x10..0x18].try_into().unwrap());
        safe_u32(t)
    }
}

fn safe_extra_list(head:usize)->bool {
    if head==0 {return true}
    const LIMIT:usize=64;
    let mut p=head;
    for _ in 0..LIMIT {
        if p==0 {return true}
        if !ptr_ok(p) {return false}
        let mut b=[0u8;0x20];
        if !safe_read(p,&mut b) {return false}
        // 0x27a605d uses node+0x10 as a table base indexed by byte node+0x18.
        let table=usize::from_le_bytes(b[0x10..0x18].try_into().unwrap());
        if !ptr_ok(table) {return false}
        let slot=b[0x18] as usize;
        let Some(at)=table.checked_add(0x80+slot*4) else {return false};
        if !safe_u32(at) {return false}
        p=usize::from_le_bytes(b[0..8].try_into().unwrap());
    }
    false
}

// 64j: this validates only the row/model/aux/list data used by 0x27a5b30's
// selector and 0x27a6230. It is necessary but not sufficient: once the solver
// returns a model, 0x27a5b30 calls 0x4e2f530 (0x27a5f8e), which indexes the
// owner's per-component tables by `index` (crash at 0x4e2f729). Those tables
// have no loaded/count flag for appended indices, so extra draws are disabled.
#[inline]
fn extra_row_is_safe(row:&[u8;0x60],a10:usize)->bool {
    let rp=|off:usize|usize::from_le_bytes(row[off..off+8].try_into().unwrap());
    let dl=a10 as u8;
    let (model,aux)=if dl==0 && rp(0x30)!=0 {
        (rp(0x30),rp(0x38))
    } else if dl>=3 {
        // Level >=4 makes 0x2a8970 write a null model before any list use.
        if dl>=4 {return true}
        (rp(0x00),rp(0x08))
    } else {
        (rp(0x18),rp(0x20))
    };
    // Selector writes out=0 and 0x27a5b30 returns at 0x27a5c4c before any deref.
    if model==0 {return true}
    if !safe_extra_model(model,aux) {return false}
    safe_extra_list(rp(0x50))
}

// 64j: even a row that passes every check above and extra_row_is_safe still
// reaches 0x4e2f530 from 0x27a5b30 at 0x27a5f8e. That function indexes
// per-component state owned by the draw context object (arg2 = owner) at
// owner+0x5c0 (pointer, stride 0x80, byte/ptr fields), owner+0x880,
// owner+0x5c8/+0x5d0 bitsets, owner+0x870/+0x878 objects, and yields a pointer
// rdi that 0x4e2f6f0 dereferences at +0x28. Those tables are built for the
// NPC's real component indices; our appended indices exist only in the proxy
// gfx header, so their owner slots are uninitialised/out of range and there is
// no count/loaded flag guarding them. A copied player row cannot make that
// engine state valid, so extra NPC detail draws stay disabled unconditionally;
// otherwise-safe rows are counted in detail_skip_unsafe and never issued.
const EXTRA_DETAIL_DRAWS_ENABLED: bool = false;

// Diagnostic mirror of every 0x27a5b30 check on an appended component, in
// branch order. Returns 0 when 0x27a5b30 should reach the selector, else the
// first rejecting branch: 1 LOD mask, 2 row+0x4b active bit, 3 arg11 desc+0xa
// bit0, 4 gfx+0x54 bit3 / desc+0xa bit1, 5 arg12 desc+0xa bit2, 6 hidden mask
// bit set, 7 post-selector arg14 desc+0xa bit6.
#[inline]
fn extra_reject_reason(desc:&[u8;0x10],row:&[u8;0x60],head:&[u8;GFX_HEAD],idx:usize,
    a10:u8,a11:u8,a12:u8,a14:u8)->u8 {
    let lod=((desc[0x0b]>>1)&7) as u32;
    if lod!=0 && (lod>>(a10 as u32&31))&1==0 {return 1}
    if row[0x4b]&1==0 {return 2}
    if a11!=0 && desc[0x0a]&1!=0 {return 3}
    if head[0x54]&8==0 && desc[0x0a]&2!=0 {return 4}
    if a12!=0 && desc[0x0a]&4==0 {return 5}
    let at=0x38c+(idx>>5)*4;
    if at+4<=GFX_HEAD {
        let m=u32::from_le_bytes(head[at..at+4].try_into().unwrap());
        if m&(1u32<<(idx&31))!=0 {return 6}
    }
    if a14!=0 && desc[0x0a]&0x40==0 {return 7}
    0
}

#[derive(Clone,Copy,PartialEq,Eq,Debug)]
enum ExtraRowDecision {
    Issue,
    SkipUnsafe,
    Reject(u8),
}

// Pure per-row decision. Reject reasons mirror 0x27a5b30's pre-selector
// guards; every other non-issuable row (failed post-selector safety or extra
// draws disabled by 64j) is one detail_skip_unsafe reason.
#[inline]
fn extra_row_decision(reject_reason:u8,row_safe:bool,draws_enabled:bool)->ExtraRowDecision {
    if reject_reason!=0 {return ExtraRowDecision::Reject(reject_reason)}
    if !row_safe || !draws_enabled {return ExtraRowDecision::SkipUnsafe}
    ExtraRowDecision::Issue
}

// Fill the proxy header with the real gfx fields plus the published player detail
// rows at indices count..count+n. Normal rows/descs are not needed: only the
// appended indices are drawn through this header.
unsafe fn fill_proxy(buf:&mut ProxyGfx,kind:u8,gfx:usize)->Option<(usize,usize,usize)> {
    if gfx==0 || !safe_read(gfx,&mut buf.head[..GFX_COPY]) {
        DETAIL_FAIL_HEADER.fetch_add(1,Relaxed);
        return None;
    }
    buf.head[GFX_COPY..GFX_HEAD].fill(0);
    let head_u32=|off:usize|u32::from_le_bytes(buf.head[off..off+4].try_into().unwrap());
    let count=head_u32(0x1c) as usize;
    if count==0 || count>64 || count+details::MAX_DETAILS>GFX_ROWS_CAP {
        DETAIL_FAIL_COUNT.fetch_add(1,Relaxed);
        return None;
    }
    let mut tmpl_rows=[[0u8;0x60];details::MAX_DETAILS];
    let mut tmpl_descs=[[0u8;0x10];details::MAX_DETAILS];
    let Some(n)=TABLE.copy_detail(kind,&mut tmpl_rows,&mut tmpl_descs) else {
        DETAIL_FAIL_TEMPLATE.fetch_add(1,Relaxed);
        return None;
    };
    if n==0 || count+n>GFX_ROWS_CAP {DETAIL_FAIL_TEMPLATE.fetch_add(1,Relaxed); return None}
    for i in 0..n {
        let ptr=|off:usize|usize::from_le_bytes(tmpl_rows[i][off..off+8].try_into().unwrap());
        if !ptr_ok(ptr(0)) && !ptr_ok(ptr(0x18)) && !ptr_ok(ptr(0x30)) {
            DETAIL_FAIL_MODEL.fetch_add(1,Relaxed);
            return None;
        }
    }
    for i in 0..n {
        let idx=count+i;
        buf.rows[idx]=tmpl_rows[i];
        buf.descs[idx]=tmpl_descs[i];
        details::sanitize_detail_component(&mut buf.descs[idx],&mut buf.rows[idx]);
        set_hidden_bit(&mut buf.head,idx);
        let word=idx>>5;
        let bit=1u32<<(idx&31);
        let ov=0x378+word*4;
        if ov+4<=GFX_HEAD {
            let v=u32::from_le_bytes(buf.head[ov..ov+4].try_into().unwrap())&!bit;
            buf.head[ov..ov+4].copy_from_slice(&v.to_le_bytes());
        }
    }
    buf.head[0x1c..0x20].copy_from_slice(&((count+n) as u32).to_le_bytes());
    let rows_ptr=buf.rows.as_ptr() as usize as u64;
    let descs_ptr=buf.descs.as_ptr() as usize as u64;
    buf.head[0x48..0x50].copy_from_slice(&rows_ptr.to_le_bytes());
    buf.head[0x10..0x18].copy_from_slice(&descs_ptr.to_le_bytes());
    let rows_base=buf.rows.as_ptr() as usize;
    EXTRA_ROWS.with(|c|c.set((rows_base,rows_base+count*0x60,rows_base+(count+n)*0x60,count,count+n)));
    DETAIL_DRAWN.fetch_add(1,Relaxed);
    Some((buf.head.as_mut_ptr() as usize,count,n))
}

// 0x27a5b30(index, owner, arg3, arg4, stack arg5..arg15), Win64 ABI: four
// register args plus eleven stack slots.
unsafe extern "win64" fn component_draw(
    index:usize,owner:usize,a3:usize,a4:usize,a5:usize,a6:usize,a7:usize,gfx:usize,
    a9:usize,a10:usize,a11:usize,a12:usize,a13:usize,a14:usize,a15:usize
) {
    let base=BASE.load(Acquire);
    let original:ComponentDraw=unsafe {std::mem::transmute(base+COMP_DRAW_METHOD)};
    unsafe {original(index,owner,a3,a4,a5,a6,a7,gfx,a9,a10,a11,a12,a13,a14,a15)};
    if !config::include_npcs() {return;}
    if owner==0 || owner==TABLE.owner.load(Relaxed) {return;}
    let Some((kind,trigger))=TABLE.npc_detail_trigger(owner) else {return};
    if index!=trigger || gfx==0 {return;}
    PROXY.with(|cell|{
        let Ok(mut buf)=cell.try_borrow_mut() else {return};
        let Some((proxy,count,n))= (unsafe {fill_proxy(&mut buf,kind,gfx)}) else {return};
        EXTRA_HITS.with(|c|c.set(0));
        EXTRA_MODELS.with(|c|c.set(0));
        let mut run=[false;details::MAX_DETAILS];
        let mut issued=0u64;
        for i in 0..n {
            let idx=count+i;
            clear_hidden_bit(&mut buf.head,idx);
            let reject=extra_reject_reason(&buf.descs[idx],&buf.rows[idx],&buf.head,idx,
                a10 as u8,a11 as u8,a12 as u8,a14 as u8);
            let safe=reject==0 && extra_row_is_safe(&buf.rows[idx],a10);
            match extra_row_decision(reject,safe,EXTRA_DETAIL_DRAWS_ENABLED) {
                ExtraRowDecision::Reject(reason)=>{
                    match reason {
                        1=>{DETAIL_REJECT_LOD.fetch_add(1,Relaxed);}
                        2=>{DETAIL_REJECT_ROW.fetch_add(1,Relaxed);}
                        3=>{DETAIL_REJECT_ARG11.fetch_add(1,Relaxed);}
                        4=>{DETAIL_REJECT_SOFT.fetch_add(1,Relaxed);}
                        5=>{DETAIL_REJECT_ARG12.fetch_add(1,Relaxed);}
                        6=>{DETAIL_REJECT_MASK.fetch_add(1,Relaxed);}
                        7=>{DETAIL_REJECT_ARG14.fetch_add(1,Relaxed);}
                        _=>{}
                    }
                    set_hidden_bit(&mut buf.head,idx);
                }
                ExtraRowDecision::SkipUnsafe=>{
                    DETAIL_SKIP_UNSAFE.fetch_add(1,Relaxed);
                    set_hidden_bit(&mut buf.head,idx);
                }
                ExtraRowDecision::Issue=>{
                    run[i]=true;
                    issued+=1;
                }
            }
        }
        DETAIL_EXTRA_CALLS.fetch_add(issued,Relaxed);
        unsafe {
            for i in 0..n {
                if run[i] {
                    original(count+i,owner,a3,a4,a5,a6,a7,proxy,a9,a10,a11,a12,a13,a14,a15);
                }
            }
        }
        let hits=EXTRA_HITS.with(|c|c.get());
        if hits>0 {DETAIL_EXTRA_SELECTED.fetch_add(hits as u64,Relaxed);}
        let models=EXTRA_MODELS.with(|c|c.get());
        if models>0 {DETAIL_EXTRA_MODEL.fetch_add(models as u64,Relaxed);}
    });
    EXTRA_ROWS.with(|c|c.set((0,0,0,0,0)));
}

// Game function 0x5580080: stores the cover id for the next draw. The id selects the
// 256-bit masks that worn garments merged for this component, u32::MAX means no mask.
// FRAME is the RSP of the verified call site in the component draw function.
unsafe extern "win64" fn cover(id:u32,frame:usize) {
    let base=BASE.load(Acquire);
    let original:unsafe extern "win64" fn(u32)=unsafe {std::mem::transmute(base+COVER_METHOD)};
    unsafe {original(cover_id(base,id,frame))}
}

unsafe extern "win64" fn cover2(id:u32,owner:usize,index:usize) {
    let base=BASE.load(Acquire);
    let original:unsafe extern "win64" fn(u32)=unsafe {std::mem::transmute(base+COVER_METHOD)};
    unsafe {original(cover_id_for(base,id,owner,index))}
}

unsafe fn cover_id_for(base:usize,id:u32,owner:usize,index:usize)->u32 {
    let enabled=config::is_enabled();
    let include_npcs=config::include_npcs();
    if id==u32::MAX || !(enabled || include_npcs) {return id}
    if owner==0 || index>=64 {return id}
    if owner==TABLE.owner.load(Relaxed) {
        if !enabled {return id}
        let ped=unsafe {read_local_player(base)};
        if TABLE.uncovered(ped,owner)>>index&1!=0 {return u32::MAX}
    } else if include_npcs && TABLE.npc_count.load(Relaxed)!=0 &&
              TABLE.npc_uncovered(owner)>>index&1!=0 {
        return u32::MAX
    }
    id
}

unsafe fn cover_id(base:usize,id:u32,frame:usize)->u32 {
    let owner=unsafe {((frame+0x60) as *const usize).read_unaligned()};
    if owner==0 {return id}
    let index=unsafe {((frame+0x40) as *const u32).read_unaligned()} as usize;
    cover_id_for(base,id,owner,index)
}

// 0 = not hidden, 1 = player's render data, 2 = a human NPC's render data.
// GFX is only compared, the pointers to it are read safely.
fn exposed_kind(base:usize,gfx:usize)->u8 {
    if gfx==0 {return 0}
    let enabled=config::is_enabled();
    let include_npcs=config::include_npcs();
    if !enabled && !include_npcs {return 0}
    let ped=unsafe {read_local_player(base)};
    let owner=TABLE.owner.load(Relaxed);
    if enabled && TABLE.uncovered(ped,owner)!=0 && metadata::pointer(ped+0x28)==Some(owner) &&
       metadata::pointer(owner+0x158)==Some(gfx) {
        return 1;
    }
    if include_npcs && TABLE.npc_count.load(Relaxed)!=0 {
        if let Some((npc_ped,npc_owner))=TABLE.npc_gfx_target(gfx) {
            if metadata::pointer(npc_ped+0x28)==Some(npc_owner) &&
               metadata::pointer(npc_owner+0x158)==Some(gfx) {
                return 2;
            }
        }
    }
    0
}

fn exposed(base:usize,gfx:usize)->bool {exposed_kind(base,gfx)!=0}

// Merged garment masks, sorted map at gfx+0x70: data +0x78, u16 count +0x80. Entries have a
// stride of 0xa8: +0 id, +0xc u8 count, +0x10 pointer to {u8 level, 256-bit mask}.
type CoverEntry=[usize;21];
static NO_COVER:[u8;0x24]=[0;0x24];
static EMPTIED:AtomicUsize=AtomicUsize::new(0);
static NPC_EMPTIED:AtomicUsize=AtomicUsize::new(0);

// A copy of the render data header whose garment masks are all empty. An empty mask is what
// the game itself uses for uncovered components (0x5567fb0 returns zeros for id -1).
unsafe fn without_cover(gfx:usize,entries:&mut [CoverEntry;20])->Option<[usize;18]> {
    let mut head=unsafe {(gfx as *const [usize;18]).read()};
    let count=head[16] as u16 as usize;
    // The constant block has room for 20 masks.
    if count>entries.len() {return None}
    for (i,entry) in entries.iter_mut().take(count).enumerate() {
        entry[0]=unsafe {((head[15]+i*0xa8) as *const u32).read()} as usize;
        entry[1]=1<<32;
        entry[2]=NO_COVER.as_ptr() as usize;
    }
    head[15]=entries.as_ptr() as usize;
    Some(head)
}

// CNF draws figures with its own code, so the draw hooks above never run there. Like the game,
// that code skips every component whose bit is set in the render data's exclude mask.
const EXCLUDE_MASK:usize=0x38c;
const EXCLUDED_CAP:usize=256;
static EXCLUDED:Mutex<Vec<(usize,u64)>>=Mutex::new(Vec::new());

// The new mask and the bits in it that are ours. OURS no longer in MASK: the game rebuilt it.
fn merge_exclude(mask:u64,ours:u64,hide:u64)->(u64,u64) {
    let game=if mask&ours==ours {mask&!ours} else {mask};
    (game|hide,hide&!game)
}

unsafe fn hidden_components(table:&Table,gfx:usize,enabled:bool,include_npcs:bool)->u64 {
    let (state,mut hidden)=table.gfx_hidden(gfx);
    if table.stub_obj_count.load(Relaxed)==0 || !path2_should_hide(enabled,include_npcs,state,true) {return hidden}
    let (count,rows)=unsafe {(((gfx+0x1c) as *const u32).read() as usize,((gfx+0x48) as *const usize).read())};
    let mut row=[0usize;12];
    for i in 0..count.min(64) {
        let bytes=unsafe {std::slice::from_raw_parts_mut(row.as_mut_ptr().cast::<u8>(),0x60)};
        if safe_read(rows+i*0x60,bytes) && [row[0],row[3],row[6]].iter().any(|&o|table.stub_object_matches(o)) {
            hidden|=1<<i;
        }
    }
    hidden
}

// GFX is live: the game passes it to `upload`, before this frame's draws read it.
unsafe fn exclude_hidden(table:&Table,excluded:&Mutex<Vec<(usize,u64)>>,gfx:usize,enabled:bool,include_npcs:bool) {
    let hide=unsafe {hidden_components(table,gfx,enabled,include_npcs)};
    let mut list=excluded.lock().unwrap_or_else(|e|e.into_inner());
    let at=list.iter().position(|e|e.0==gfx);
    if hide==0 && at.is_none() {return}
    let words=[0,4].map(|o|unsafe {&*((gfx+EXCLUDE_MASK+o) as *const AtomicU32)});
    let mask=words[0].load(Relaxed) as u64 | (words[1].load(Relaxed) as u64)<<32;
    let (next,ours)=merge_exclude(mask,at.map_or(0,|i|list[i].1),hide);
    if next!=mask {
        words[0].store(next as u32,Relaxed);
        words[1].store((next>>32) as u32,Relaxed);
    }
    if let Some(i)=at {list.remove(i);}
    if ours!=0 {
        if list.len()>=EXCLUDED_CAP {list.remove(0);}
        list.push((gfx,ours));
    }
}

// Game function 0x3aea70: copies all masks of a figure into its shader constants. Every draw
// path takes the cut from there. It compares first, so F2 off restores the game's masks.
type Upload=unsafe extern "win64" fn(u32,usize,usize,u32);
unsafe extern "win64" fn upload(level:u32,gfx:usize,constants:usize,flag:u32) {
    let base=BASE.load(Acquire);
    let original:Upload=unsafe {std::mem::transmute(base+UPLOAD_METHOD)};
    if gfx!=0 && crate::runtime()==crate::Runtime::Cnf {
        let include_npcs=config::include_npcs();
        // Nothing else reports drawn figures there; the worker finds their owners.
        if include_npcs || HAS_STUBBED.load(Relaxed) {unsafe {record_observed(gfx);}}
        unsafe {exclude_hidden(&TABLE,&EXCLUDED,gfx,config::is_enabled(),include_npcs);}
    }
    let kind=exposed_kind(base,gfx);
    if kind!=0 {
        let mut entries=[[0;21];20];
        if let Some(head)=unsafe {without_cover(gfx,&mut entries)} {
            if kind==1 {EMPTIED.fetch_add(1,Relaxed);} else {NPC_EMPTIED.fetch_add(1,Relaxed);}
            return unsafe {original(level,head.as_ptr() as usize,constants,flag)};
        }
    }
    unsafe {original(level,gfx,constants,flag)}
}

// Game function 0x5567fb0: the same masks for strand hair, which would stay cut under a hat.
unsafe extern "win64" fn strand(gfx:usize,out:usize,level:u32,index:u32) {
    let base=BASE.load(Acquire);
    let original:unsafe extern "win64" fn(usize,usize,u32,u32)=unsafe {std::mem::transmute(base+STRAND_METHOD)};
    unsafe {original(gfx,out,level,index)};
    if exposed(base,gfx) {unsafe {(out as *mut [u8;32]).write([0;32])}}
}

// Resolver contexts of outfits whose groin piece the game wanted as a stub. Outfits are
// resolved once and kept for later, so this is tracked per context, not per character.
// Remember exactly which categories and assets were changed. Off (and any non-undressed
// copy such as wardrobe previews, cutscenes, or dressed NPCs) hides only those unstubbed
// components, never a second male component that the game already resolved to its own state.
fn groin_bit(category:u32)->u8 {
    match category {
        details::FEMALE_GROIN=>1,
        details::BODYGENITALS=>2,
        details::MALE_GROIN2=>4,
        _=>0,
    }
}

#[derive(Clone,Copy,PartialEq,Eq,Debug)]
struct StubbedCtx {
    ctx:usize,
    bits:u8,
    assets:[u32;4],
    n_assets:usize,
}

#[derive(Clone,Copy,PartialEq,Eq,Debug)]
struct UnstubRow {
    asset:u32,
    category:u32,
    own:u32,
    before:u32,
    after:u32,
}

const STUBBED_CAP:usize=256;
static STUBBED:Mutex<Vec<StubbedCtx>>=Mutex::new(Vec::new());
static HAS_STUBBED:AtomicBool=AtomicBool::new(false);
static LAST_UNSTUB_LOG:Mutex<Option<(usize,u8,[u32;4],usize)>>=Mutex::new(None);
fn stubbed()->MutexGuard<'static,Vec<StubbedCtx>> {STUBBED.lock().unwrap_or_else(|e|e.into_inner())}

fn unstub_slice(items:&mut [[u32;6]])->(u8,[u32;4],usize,[UnstubRow;4],usize) {
    let mut changed=0u8;
    let mut assets=[0u32;4];
    let mut n_assets=0usize;
    let mut rows=[UnstubRow{asset:0,category:0,own:0,before:0,after:0};4];
    let mut n_rows=0usize;
    for item in items.iter_mut() {
        let bit=groin_bit(item[3]);
        // Only override the known placeholder on the additional male slot.
        if bit==4 && (item[2]!=details::STUB_STATE || item[1]==0) {continue}
        if bit!=0 && item[1]!=0 && item[2]!=item[1] {
            let before=item[2];
            item[2]=item[1];
            let after=item[2];
            changed|=bit;
            if item[0]!=0 && n_assets<assets.len() && !assets[..n_assets].contains(&item[0]) {
                assets[n_assets]=item[0];
                n_assets+=1;
            }
            if n_rows<rows.len() {
                rows[n_rows]=UnstubRow{asset:item[0],category:item[3],own:item[1],before,after};
                n_rows+=1;
            }
        }
    }
    (changed,assets,n_assets,rows,n_rows)
}

fn record_stubbed(list:&mut Vec<StubbedCtx>,ctx:usize,changed:u8,assets:[u32;4],n_assets:usize,keep_existing:bool) {
    if changed!=0 {
        if let Some(prev)=list.iter_mut().find(|e|e.ctx==ctx) {
            prev.bits|=changed;
            for &a in &assets[..n_assets] {
                if prev.n_assets<prev.assets.len() && !prev.assets[..prev.n_assets].contains(&a) {
                    prev.assets[prev.n_assets]=a;
                    prev.n_assets+=1;
                }
            }
        } else {
            if list.len()>=STUBBED_CAP {list.remove(0);}
            list.push(StubbedCtx{ctx,bits:changed,assets,n_assets});
        }
    } else if !keep_existing {
        list.retain(|e|e.ctx!=ctx);
    }
}

unsafe fn ctx_has_any_asset(ctx:usize,wanted:&[u32])->bool {
    if wanted.is_empty() {return false}
    let (count,list)=unsafe {(((ctx+0x114) as *const u32).read() as usize,((ctx+0x118) as *const usize).read())};
    if count>256 || !ptr_ok(list) {return false}
    for i in 0..count {
        let item=unsafe {&*((list+i*0x18) as *const [u32;6])};
        if wanted.contains(&item[0]) {return true}
    }
    false
}

// Game function 0x2790c00: gives every item of an outfit the state its neighbours demand.
// Clothes demand the stub for the groin piece, which leaves a hole once they are hidden.
// Always unstub here (even while Undress is Off) so turning Undress On later does not
// leave an already-resolved outfit stuck on STUB_STATE; `forward` hides unstubbed groin
// components on every non-undressed owner (player when Off, wardrobe previews, cutscenes,
// and dressed NPCs).
unsafe extern "win64" fn resolve(ctx:usize) {
    let original:unsafe extern "win64" fn(usize)=unsafe {std::mem::transmute(BASE.load(Acquire)+RESOLVE_METHOD)};
    unsafe {original(ctx)};
    let (changed,assets,n_assets,rows,n_rows)=unsafe {unstub_detailed(ctx)};
    let mut list=stubbed();
    let keep_existing=if changed==0 {
        list.iter().find(|e|e.ctx==ctx)
            .is_some_and(|e|unsafe {ctx_has_any_asset(ctx,&e.assets[..e.n_assets])})
    } else {false};
    record_stubbed(&mut list,ctx,changed,assets,n_assets,keep_existing);
    HAS_STUBBED.store(!list.is_empty(),Release);
    drop(list);
    if changed!=0 {
        let sig=(ctx,changed,assets,n_assets);
        let mut last=LAST_UNSTUB_LOG.lock().unwrap_or_else(|e|e.into_inner());
        if *last!=Some(sig) {
            *last=Some(sig);
            drop(last);
            use std::fmt::Write;
            let mut desc=String::new();
            for (i,r) in rows[..n_rows].iter().enumerate() {
                if i>0 {desc.push_str(", ");}
                let _=write!(desc,"{:08x}(cat={:08x} own={:08x} {:08x}->{:08x})",
                    r.asset,r.category,r.own,r.before,r.after);
            }
            log_info!("clothing: unstub ctx={ctx:#x} enabled={} bits={changed:#x} rows=[{desc}]",
                if config::is_enabled() {1} else {0});
        }
    }
}

// Entries: +0 asset, +4 own state, +8 resolved state, +0xc category, stride 0x18.
unsafe fn unstub_detailed(ctx:usize)->(u8,[u32;4],usize,[UnstubRow;4],usize) {
    let (count,list)=unsafe {(((ctx+0x114) as *const u32).read() as usize,((ctx+0x118) as *const usize).read())};
    if count>256 || !ptr_ok(list) {
        return (0,[0;4],0,[UnstubRow{asset:0,category:0,own:0,before:0,after:0};4],0);
    }
    let slice=unsafe {std::slice::from_raw_parts_mut(list as *mut [u32;6],count)};
    unstub_slice(slice)
}

#[cfg(test)]
unsafe fn unstub(ctx:usize)->u8 {
    unsafe {unstub_detailed(ctx).0}
}

// The displacements are not 8-byte aligned, so no AtomicU32. Each stays inside one cache
// line, where a locked exchange is still atomic.
const _:()=assert!((COVER_SITE+1)/64==(COVER_SITE+4)/64 &&
    (RESOLVE_SITE+1)/64==(RESOLVE_SITE+4)/64 && (RESOLVE_SITE2+1)/64==(RESOLVE_SITE2+4)/64 &&
    (UPLOAD_SITE+1)/64==(UPLOAD_SITE+4)/64 && (UPLOAD_SITE2+1)/64==(UPLOAD_SITE2+4)/64 &&
    (STRAND_SITE+1)/64==(STRAND_SITE+4)/64);
unsafe fn exchange_rel32(addr:usize,old:u32,new:u32)->bool {
    let seen:u32;
    unsafe {std::arch::asm!("lock cmpxchg dword ptr [{p}], {n:e}",p=in(reg) addr,n=in(reg) new,
        inlateout("eax") old=>seen,options(nostack))}
    seen==old
}

unsafe fn redirect(base:usize,site:usize,method:usize,relay:usize)->bool {
    let mut bytes=[0;5];
    let addr=base+site;
    let (Ok(old),Ok(new))=(rel32(addr+5,base+method),rel32(addr+5,relay)) else {return false};
    if !safe_read(addr,&mut bytes) || bytes[0]!=0xe8 || bytes[1..]!=old {return false}
    let mut protect=0;
    unsafe {
        let page=addr as *mut c_void;
        if VirtualProtect(page,5,PAGE_EXECUTE_READWRITE,&mut protect)==0 {return false}
        let changed=exchange_rel32(addr+1,u32::from_le_bytes(old),u32::from_le_bytes(new));
        let mut ignored=0;
        if VirtualProtect(page,5,protect,&mut ignored)==0 {log_info!("WARNING page protection restore failed")}
        if changed && FlushInstructionCache(GetCurrentProcess(),page,5)==0 {log_info!("WARNING cache flush failed")}
        changed
    }
}

fn patch_word(displacement:[u8;4])->u64 {
    let mut bytes=WORD.to_le_bytes();
    bytes[2..6].copy_from_slice(&displacement);
    u64::from_le_bytes(bytes)
}

// The first function that differs in the file the game was mapped from. The code in memory is
// no measure: VODKA rewrites every gs:[58h] load right after mapping and detours COVER_METHOD.
fn changed_function(path:&std::path::Path)->std::io::Result<Option<usize>> {
    use std::os::windows::fs::FileExt;
    let file=std::fs::File::open(path)?;
    let mut head=[0;0x1000];
    file.seek_read(&mut head,0)?;
    let u32_at=|at:usize|head.get(at..at+4).map_or(0,|b|u32::from_le_bytes(b.try_into().unwrap()) as usize);
    let pe=u32_at(0x3c);
    let table=pe+24+(u32_at(pe+20)&0xffff);
    for (rva,len,hash) in [
        (SELECT_START,SELECT_LEN,SELECT_HASH),(DRAW_START,DRAW_LEN,DRAW_HASH),(DRAW2_START,DRAW2_LEN,DRAW2_HASH),
        (GEOMETRY_START,GEOMETRY_LEN,GEOMETRY_HASH),
        (LOOP_START,LOOP_LEN,LOOP_HASH),(COVER_START,COVER_LEN,COVER_HASH),
        (RESOLVE_START,RESOLVE_LEN,RESOLVE_HASH),(OUTFIT_START,OUTFIT_LEN,OUTFIT_HASH),(HANDLER_START,HANDLER_LEN,HANDLER_HASH),
        (UPLOAD_START,UPLOAD_LEN,UPLOAD_HASH),(BUILD_START,BUILD_LEN,BUILD_HASH),
        (UPDATE_START,UPDATE_LEN,UPDATE_HASH),(STRAND_START,STRAND_LEN,STRAND_HASH),
        (HAIR_START,HAIR_LEN,HAIR_HASH)
    ] {
        // Section header: +12 address, +16 raw size, +20 raw offset.
        let Some(at)=(0..u32_at(pe+6)&0xffff).map(|i|table+i*40)
            .find(|&s|rva>=u32_at(s+12) && rva+len<=u32_at(s+12)+u32_at(s+16))
            .map(|s|rva-u32_at(s+12)+u32_at(s+20)) else {return Ok(Some(rva))};
        let mut bytes=vec![0;len];
        if file.seek_read(&mut bytes,at as u64)?!=len || digest(&bytes)!=hash {return Ok(Some(rva))}
    }
    Ok(None)
}

// VODKA makes the whole code section writable while it rewrites the loads, and stores 0 to the
// TLS index when it is done. Patching earlier could take the write access away from under it.
fn wait_for_loader(base:usize) {
    // The system sets the index while it maps the image, so a 0 right now may be too early.
    unsafe {Sleep(2000)};
    for _ in 0..500 {
        if unsafe {((base+TLS_INDEX) as *const u32).read_volatile()}==0 {return}
        unsafe {Sleep(20)};
    }
    log_info!("WARNING TLS index still set, patching anyway");
}

pub fn install_all(gm:GameModule)->bool {
    let base=gm.base;
    log_info!("Image size={:#x} timestamp={:#x}",gm.size_of_image,gm.timestamp);
    let mut path=[0u16;4096];
    let len=unsafe {GetModuleFileNameW(base as HMODULE,path.as_mut_ptr(),4096)} as usize;
    let path=std::path::PathBuf::from(String::from_utf16_lossy(&path[..len]));
    match changed_function(&path) {
        Ok(None)=>{}
        Ok(Some(rva))=>{log_info!("Other code at {rva:#x} in {}, nothing patched",path.display());return false}
        Err(e)=>{log_info!("Cannot read {}: {e}, nothing patched",path.display());return false}
    }
    wait_for_loader(base);
    let addr=base+SITE-1;
    let mut bytes=[0;8];
    if addr%8!=0 || !safe_read(addr,&mut bytes) || bytes!=WORD.to_le_bytes() {
        log_info!("Other code at call {SITE:#x}: {bytes:02x?}, nothing patched");
        return false
    }
    let Some(relay)=alloc_near_page(base,gm.size_of_image as usize) else {return false};
    let Ok(disp)=rel32(base+SITE+5,relay as usize) else {return false};
    let callback=select as *const ();
    let jump=emit_abs_jmp(&[],callback as usize);
    // lea rdx,[rsp+8]: the caller's RSP. The setter takes only ECX, so RDX is free.
    let cover_jump=emit_abs_jmp(&[0x48,0x8d,0x54,0x24,8],cover as *const () as usize);
    let resolve_jump=emit_abs_jmp(&[],resolve as *const () as usize);
    let upload_jump=emit_abs_jmp(&[],upload as *const () as usize);
    let strand_jump=emit_abs_jmp(&[],strand as *const () as usize);
    let comp_jump=emit_abs_jmp(&[],component_draw as *const () as usize);
    let geometry_jump=emit_abs_jmp(GEOMETRY_ARGS,geometry as *const () as usize);
    let select2_jump=emit_abs_jmp(&[],select2 as *const () as usize);
    // Secondary draw path: r15=owner, rdi=component index at its cover call.
    let cover2_jump=emit_abs_jmp(&[0x4c,0x89,0xfa,0x49,0x89,0xf8],cover2 as *const () as usize);
    let mut old=0;
    let mut module=std::ptr::null_mut();
    unsafe {
        std::ptr::copy_nonoverlapping(jump.as_ptr(),relay,jump.len());
        std::ptr::copy_nonoverlapping(cover_jump.as_ptr(),relay.add(0x40),cover_jump.len());
        std::ptr::copy_nonoverlapping(resolve_jump.as_ptr(),relay.add(0x80),resolve_jump.len());
        std::ptr::copy_nonoverlapping(upload_jump.as_ptr(),relay.add(0xc0),upload_jump.len());
        std::ptr::copy_nonoverlapping(strand_jump.as_ptr(),relay.add(0x100),strand_jump.len());
        std::ptr::copy_nonoverlapping(comp_jump.as_ptr(),relay.add(0x140),comp_jump.len());
        std::ptr::copy_nonoverlapping(select2_jump.as_ptr(),relay.add(0x180),select2_jump.len());
        std::ptr::copy_nonoverlapping(cover2_jump.as_ptr(),relay.add(0x1c0),cover2_jump.len());
        std::ptr::copy_nonoverlapping(geometry_jump.as_ptr(),relay.add(0x200),geometry_jump.len());
        if VirtualProtect(relay.cast(),4096,PAGE_EXECUTE_READ,&mut old)==0 ||
           FlushInstructionCache(GetCurrentProcess(),relay.cast(),0x240)==0 ||
           GetModuleHandleExW(5,callback.cast(),&mut module)==0 {return false}
        let page=addr as *mut c_void;
        if VirtualProtect(page,8,PAGE_EXECUTE_READWRITE,&mut old)==0 {return false}
        BASE.store(base,Release);
        let word=&*(addr as *const AtomicU64);
        let changed=word.compare_exchange(WORD,patch_word(disp),AcqRel,Acquire).is_ok();
        let mut ignored=0;
        if VirtualProtect(page,8,old,&mut ignored)==0 {log_info!("WARNING page protection restore failed")}
        if changed {
            if FlushInstructionCache(GetCurrentProcess(),page,8)==0 {log_info!("WARNING cache flush failed")}
            log_info!("PATCH APPLIED category toggle call {SITE:#x} selector {METHOD:#x}");
            log_info!("{} geometry selector call {GEOMETRY_SITE:#x} selector {METHOD:#x}",
                if redirect(base,GEOMETRY_SITE,METHOD,relay as usize+0x200) {"PATCH APPLIED"} else {"NOT PATCHED"});
            log_info!("{} secondary draw call {DRAW2_SITE:#x} selector {METHOD:#x}",
                if redirect(base,DRAW2_SITE,METHOD,relay as usize+0x180) {"PATCH APPLIED"} else {"NOT PATCHED"});
            log_info!("{} body cover call {COVER_SITE:#x} setter {COVER_METHOD:#x}",
                if redirect(base,COVER_SITE,COVER_METHOD,relay as usize+0x40) {"PATCH APPLIED"} else {"NOT PATCHED"});
            log_info!("{} secondary body cover call {COVER2_SITE:#x} setter {COVER_METHOD:#x}",
                if redirect(base,COVER2_SITE,COVER_METHOD,relay as usize+0x1c0) {"PATCH APPLIED"} else {"NOT PATCHED"});
            for site in [RESOLVE_SITE,RESOLVE_SITE2] {
                log_info!("{} outfit state call {site:#x} resolver {RESOLVE_METHOD:#x}",
                    if redirect(base,site,RESOLVE_METHOD,relay as usize+0x80) {"PATCH APPLIED"} else {"NOT PATCHED"});
            }
            // The third caller, 0x35b3db0, always passes no render data.
            for site in [UPLOAD_SITE,UPLOAD_SITE2] {
                log_info!("{} garment mask call {site:#x} upload {UPLOAD_METHOD:#x}",
                    if redirect(base,site,UPLOAD_METHOD,relay as usize+0xc0) {"PATCH APPLIED"} else {"NOT PATCHED"});
            }
            log_info!("{} strand hair mask call {STRAND_SITE:#x} reader {STRAND_METHOD:#x}",
                if redirect(base,STRAND_SITE,STRAND_METHOD,relay as usize+0x100) {"PATCH APPLIED"} else {"NOT PATCHED"});
            for site in [COMP_DRAW_SITE1,COMP_DRAW_SITE2] {
                log_info!("{} NPC detail component call {site:#x} draw {COMP_DRAW_METHOD:#x}",
                    if redirect(base,site,COMP_DRAW_METHOD,relay as usize+0x140) {"PATCH APPLIED"} else {"NOT PATCHED"});
            }
        }
        changed
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_displacement_changes() {
        let word=patch_word([1,2,3,4]).to_le_bytes();
        assert_eq!(&word[..2],&WORD.to_le_bytes()[..2]);
        assert_eq!(word[1],0xe8);
        assert_eq!(&word[2..6],&[1,2,3,4]);
        assert_eq!(&word[6..],&WORD.to_le_bytes()[6..]);
        assert_eq!(patch_word(rel32(SITE+5,METHOD).unwrap()),WORD);
        // Secondary draw path selector call must still target the same selector.
        assert_eq!(rel32(GEOMETRY_SITE+5,METHOD).unwrap(),[0xf1,0x16,0x04,0xfd]);
        assert_eq!(GEOMETRY_START+GEOMETRY_LEN,0x326847c);
        assert!(emit_abs_jmp(GEOMETRY_ARGS,0).len()<=0x40);
        assert_eq!(DRAW2_LEN,0x4c0);
        assert_eq!(rel32(DRAW2_SITE+5,METHOD).unwrap(),[0x28,0x25,0xb0,0xfd]);
        // Secondary draw path cover call must still target the cover setter.
        assert_eq!(rel32(COVER2_SITE+5,COVER_METHOD).unwrap(),[0x53,0x9b,0xdd,0x02]);
    }

    #[test]
    fn secondary_draw_path_reads_its_stack_frame_and_hides_the_model() {
        let _g=config::TEST_LOCK.lock().unwrap_or_else(|e|e.into_inner());
        let mut owner_buf=vec![0usize;0x160/8];
        let owner=owner_buf.as_mut_ptr() as usize;
        let gfx=0x7777_0000usize;
        owner_buf[0x158/8]=gfx;
        let mut rows=[[0usize;3];64];
        rows[2][0]=0xAAAA;
        std::hint::black_box((&owner_buf,&rows));
        TABLE.publish_all(0,owner,0,&rows,&[],&DetailTemplate::default(),&[],&[],gfx);
        let mut frame=[0usize;64]; // 0x200 bytes: enough for frame+0x120
        let base=frame.as_mut_ptr() as usize;
        unsafe {
            ((base+0x44) as *mut u32).write_unaligned(2);
            ((base+0x120) as *mut usize).write_unaligned(gfx);
        }
        let geometry_out=base+0x1a0;
        for (index,want) in [(2,0),(3,0xAAAA)] {
            let ret=unsafe {forward_geometry(mock,0xAAAA,9,geometry_out,base+0x198,gfx,index)};
            assert_eq!(ret,0xabcdef0123456789);
            assert_eq!(frame[0x1a0/8],want);
            assert_eq!(frame[0x198/8],9);
            assert_eq!(unsafe {((base+0xb7) as *const u8).read()},0x35);
            assert_eq!(unsafe {((base+0xff) as *const u8).read()},0x67);
        }
        let out=base+0xa0;
        let ret=unsafe {forward2(0,mock,0xAAAA,0,out,base+0x80,base+0x30,base+0x31)};
        assert_eq!(ret,0xabcdef0123456789);
        assert_eq!(unsafe {(out as *const usize).read_unaligned()},0);
        // Non-hidden component index keeps its selected model.
        unsafe {
            ((base+0x44) as *mut u32).write_unaligned(3);
        }
        let ret=unsafe {forward2(0,mock,0xBBBB,0,out,base+0x80,base+0x30,base+0x31)};
        assert_eq!(ret,0xabcdef0123456789);
        assert_eq!(unsafe {(out as *const usize).read_unaligned()},0xBBBB);
        TABLE.publish(0,0,0,&rows,&[],&DetailTemplate::default());
    }

    #[test]
    fn geometry_filters_only_published_npc_rows_across_lod_changes() {
        let _g=config::TEST_LOCK.lock().unwrap_or_else(|e|e.into_inner());
        let mut rows=[[0usize;3];64];
        rows[4][0]=0xBBBB;
        let npc=NpcEntry{
            ped:0x4444_0000,owner:0x3333_0000,gfx:0x2222_0000,uncovered:1<<5,
            rows,detail:0,skip:0,src:0,trigger:usize::MAX,
        };
        let empty=[[0usize;3];64];
        TABLE.publish_all(0,0,0,&empty,&[npc],&DetailTemplate::default(),&[],&[],0);
        let mut frame=[0usize;64];
        let base=frame.as_mut_ptr() as usize;
        for (gfx,index,want) in [(0x2222_0000,4,0),(0x2222_0000,5,0xCCCC),(0x1111_0000,4,0xCCCC)] {
            unsafe {forward_geometry(mock,0xCCCC,1,base+0x1a0,base+0x198,gfx,index)};
            assert_eq!(frame[0x1a0/8],want);
        }
        TABLE.publish(0,0,0,&empty,&[],&DetailTemplate::default());
    }

    #[test]
    fn exclude_mask_hides_components_and_gives_back_only_its_own_bits() {
        let table=Table::new();
        let excluded=Mutex::new(Vec::new());
        let mut rows_buf=vec![0usize;12*40];
        rows_buf[12*9+3]=0x5750_0000; // component 9, second object: the unstubbed piece
        let mut gfx_buf=vec![0usize;0x3a0/8];
        let gfx=gfx_buf.as_mut_ptr() as usize;
        let mask=||unsafe {((gfx+EXCLUDE_MASK) as *const u64).read_unaligned()};
        unsafe {
            ((gfx+0x1c) as *mut u32).write(40);
            ((gfx+0x48) as *mut usize).write(rows_buf.as_ptr() as usize);
            ((gfx+EXCLUDE_MASK) as *mut u64).write_unaligned(1<<3); // the game's own
        }
        let mut rows=[[0usize;3];64];
        rows[3][0]=0x1000_0000;
        rows[20][1]=0x2000_0000;
        rows[35][2]=0x3000_0000;
        let none=DetailTemplate::default();
        let run=|on,npcs|unsafe {exclude_hidden(&table,&excluded,gfx,on,npcs)};
        table.publish_all(1,2,0,&rows,&[],&none,&[],&[0x5750_0000],gfx);
        run(true,false);
        assert_eq!(mask(),1<<3|1<<20|1<<35);
        // The game rebuilt its mask: added again. Off: the unstubbed piece goes, clothes return.
        unsafe {((gfx+EXCLUDE_MASK) as *mut u64).write_unaligned(1<<3)};
        run(true,false);
        assert_eq!(mask(),1<<3|1<<20|1<<35);
        table.publish_all(1,2,0,&[[0;3];64],&[],&none,&[],&[0x5750_0000],gfx);
        run(false,false);
        assert_eq!(mask(),1<<3|1<<9);
        table.publish_all(1,2,0,&[[0;3];64],&[],&none,&[],&[],gfx);
        run(false,false);
        assert_eq!(mask(),1<<3);
        assert!(excluded.lock().unwrap().is_empty());
        // An NPC hides its published garments while Nearby NPCs is on.
        let npc=NpcEntry{ped:1,owner:2,gfx,uncovered:1,rows,detail:0,skip:0,src:0,trigger:usize::MAX};
        table.publish_all(0,0,0,&[[0;3];64],&[npc],&none,&[],&[],0);
        run(false,true);
        assert_eq!(mask(),1<<3|1<<20|1<<35);
        table.publish_all(0,0,0,&[[0;3];64],&[],&none,&[],&[],0);
        run(false,false);
        assert_eq!(mask(),1<<3);
    }

    #[test]
    fn secondary_draw_gfx_match_hides_player_and_npc_clothing_and_guards_stubs() {
        let table=Table::new();
        let mut owner_buf=vec![0usize;0x160/8];
        let player_owner=owner_buf.as_mut_ptr() as usize;
        let player_gfx=0x1111_0000usize;
        let npc_gfx=0x2222_0000usize;
        let npc_owner=0x3333_0000usize;
        owner_buf[0x158/8]=player_gfx;
        let mut rows=[[0usize;3];64];
        rows[2][1]=0xAAAA;
        let mut npc_rows=[[0usize;3];64];
        npc_rows[4][0]=0xBBBB;
        let npc=[NpcEntry{
            ped:0x4444_0000,owner:npc_owner,gfx:npc_gfx,uncovered:1<<5,
            rows:npc_rows,detail:0,skip:0,src:0,trigger:usize::MAX,
        }];
        std::hint::black_box((&owner_buf,&rows,&npc));
        table.publish_all(0,player_owner,0,&rows,&npc,&DetailTemplate::default(),&[],&[],player_gfx);

        let p_hidden=table.gfx_state(player_gfx,2,0xAAAA);
        assert!(p_hidden.is_player && p_hidden.player_hidden && !p_hidden.is_npc);
        let p_stub=table.gfx_state(player_gfx,9,0);
        assert!(p_stub.is_player && !p_stub.player_hidden);
        let npc_hit=table.gfx_state(npc_gfx,4,0xBBBB);
        assert!(npc_hit.is_npc && npc_hit.npc_hidden && npc_hit.npc_uncovered);
        let npc_stub=table.gfx_state(npc_gfx,9,0);
        assert!(npc_stub.is_npc && !npc_stub.npc_hidden && npc_stub.npc_uncovered);
        // Unhidden component index fails open; a hidden index stays hidden even
        // if an LOD swap changes the model pointer (npc_hide bit semantics).
        let miss=table.gfx_state(npc_gfx,6,0xCCCC);
        assert!(miss.is_npc && !miss.npc_hidden);
        let swapped=table.gfx_state(npc_gfx,4,0xCCCC);
        assert!(swapped.is_npc && swapped.npc_hidden);

        // Hidden garments are skipped in the secondary pass for both player and NPCs.
        assert!(path2_should_hide(false,false,p_hidden,false));
        assert!(path2_should_hide(false,false,npc_hit,false));
        assert!(!path2_should_hide(false,false,p_stub,false));
        assert!(!path2_should_hide(false,false,miss,false));
        // Stub guard: player follows Undress; NPC follows Nearby NPCs and nudity;
        // unknown non-player owners (wardrobe/cutscene) stay hidden.
        assert!(path2_should_hide(false,false,p_stub,true));
        assert!(!path2_should_hide(true,false,p_stub,true));
        assert!(!path2_should_hide(false,true,npc_stub,true));
        assert!(path2_should_hide(false,false,npc_stub,true));
        assert!(path2_should_hide(false,false,GfxState::default(),true));
    }
    unsafe extern "win64" fn mock(row:usize,level:usize,out:usize,aux:usize,lod:usize,high:usize)->usize {
        unsafe {
            (out as *mut usize).write(row);
            (aux as *mut usize).write(level);
            (lod as *mut u8).write(0x35);
            (high as *mut u8).write(0x67);
        }
        0xabcdef0123456789
    }
    #[test]
    fn six_arguments_local_only_and_restore(){
        let _g = super::config::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        config::set_enabled(true);
        let mut frame=[0usize;64];
        let f=frame.as_mut_ptr() as usize;
        let row=[0x5au8;96];
        let mut player=[0usize;20];
        let ped=player.as_mut_ptr() as usize;
        let local=ped;
        let base=(&local as *const usize as usize)-RVA_LOCAL_PLAYER;

        let owner=player.as_ptr() as usize;
        let args=row.as_ptr() as usize;
        let mut rows=[[0;3];64];
        rows[1][2]=args;
        TABLE.publish(ped,owner,1<<3,&rows,&[],&DetailTemplate::default());
        for (handler,index,hide) in [
            (owner+8,1,false),(owner,0,false),(owner,1,true),(owner,64,false)
        ] {
            frame[0x60/8]=handler;
            frame[0x40/8]=index;
            let ret=unsafe {forward(base,mock,args,0xdeadbeef,f+0xa8,f+0xa0,f+0x3f,f+0x47)};
            assert_eq!(ret,0xabcdef0123456789);
            assert_eq!(frame[0xa8/8],if hide {0}else{args});
            assert_eq!(frame[0xa0/8],0xdeadbeef);
            assert_eq!(frame[7]>>56,0x35);
            assert_eq!(frame[8]>>56,0x67);
        }
        for (enabled,handler,index,id,want) in [
            (false,owner,3,7,7),(true,owner+8,3,7,7),(true,owner,1,7,7),(true,owner,64,7,7),
            (true,owner,3,7,u32::MAX),(true,owner,3,u32::MAX,u32::MAX)
        ] {
            config::set_enabled(enabled);
            frame[0x60/8]=handler;
            frame[0x40/8]=index;
            assert_eq!(unsafe {cover_id(base,id,f)},want);
        }
        // Direct owner/index form used by the secondary draw path cover hook.
        config::set_include_npcs(false);
        config::set_enabled(false);
        assert_eq!(unsafe {cover_id_for(base,7,owner,3)},7);
        config::set_enabled(true);
        assert_eq!(unsafe {cover_id_for(base,7,owner,3)},u32::MAX);
        assert_eq!(unsafe {cover_id_for(base,7,owner,1)},7);
        assert_eq!(unsafe {cover_id_for(base,7,owner+8,3)},7);

        // Same table and enabled mod: only the player's own render data counts.
        let mut body=vec![0usize;0x160/8];
        let owner=body.as_ptr() as usize;
        let mut ped=vec![0usize;8];
        ped[5]=owner;
        body[0x158/8]=0x1234_5670;
        let local=std::hint::black_box(&ped).as_ptr() as usize;
        std::hint::black_box(&body);
        let base=(&local as *const usize as usize)-RVA_LOCAL_PLAYER;
        TABLE.publish(local,owner,1<<3,&rows,&[],&DetailTemplate::default());
        assert!(exposed(base,0x1234_5670));
        assert!(!exposed(base,0x1234_5678));
        assert!(!exposed(base,0));
        TABLE.publish(local,owner,0,&rows,&[],&DetailTemplate::default());
        assert!(!exposed(base,0x1234_5670));
        TABLE.publish(local,owner,1<<3,&rows,&[],&DetailTemplate::default());
        config::set_enabled(false);
        assert!(!exposed(base,0x1234_5670));
    }

    #[test]
    fn only_the_groin_stub_becomes_real() {
        let (own,stub)=(0x44e21c90,0x6e40ccf6);
        let mut list=[[0x5ba5864b,own,stub,0xc8bc4e01,0,1],[0x1058a252,own,stub,0xa228cc57,0,1],
            [0x7d49e472,0x339ebdba,stub,0x2a7a13a4,0,1],[1,own,stub,0x1d4c528a,0,1u32]];
        let mut ctx=[0u8;0x120];
        let addr=ctx.as_mut_ptr() as usize;
        ctx[0x114]=3;
        ctx[0x118..].copy_from_slice(&(list.as_mut_ptr() as usize).to_le_bytes());
        std::hint::black_box(&mut ctx);
        assert_eq!(unsafe {unstub(addr)},3);
        assert_eq!(std::hint::black_box(&list).map(|v|v[2]),[own,stub,0x339ebdba,stub]);
        assert_eq!(unsafe {unstub(addr)},0);
        ctx[0x115]=2;
        std::hint::black_box(&mut ctx);
        list[0][2]=stub;
        std::hint::black_box(&mut list);
        assert_eq!(unsafe {unstub(addr)},0);
    }

    #[test]
    fn male_secondary_slot_only_replaces_known_stub_and_tracks_undo() {
        let mut list=[[0x76978833u32,0x44e21c90,0x6e40ccf6,details::MALE_GROIN2,0,1],
            [2,3,4,details::MALE_GROIN2,0,1],[3,0,0x6e40ccf6,details::MALE_GROIN2,0,1]];
        let mut ctx=[0usize;0x120/8];
        ctx[0x110/8]=3usize<<32;
        ctx[0x118/8]=list.as_mut_ptr() as usize;
        let addr=ctx.as_ptr() as usize;
        std::hint::black_box(&mut ctx);
        let changed=unsafe {unstub(addr)};
        assert_eq!(changed,groin_bit(details::MALE_GROIN2));
        assert_eq!(changed & groin_bit(details::BODYGENITALS),0);
        assert_eq!(list.map(|v|v[2]),[0x44e21c90,4,0x6e40ccf6]);
        assert_eq!(unsafe {unstub(addr)},0);
    }

    #[test]
    fn garment_masks_are_empty_in_the_copy_only() {
        let mut source=[[usize::MAX;21];2];
        source[0][0]=usize::MAX<<32|1;
        source[1][0]=usize::MAX<<32|7;
        let mut gfx=[0x5a5a_5a5ausize;18];
        gfx[15]=source.as_ptr() as usize;
        gfx[16]=0xabcd_0002;
        let before=gfx;
        let mut entries=[[0;21];20];
        let head=unsafe {without_cover(std::hint::black_box(&gfx).as_ptr() as usize,&mut entries)}.unwrap();
        assert_eq!(gfx,before);
        assert_eq!((&head[..15],&head[16..]),(&gfx[..15],&gfx[16..]));
        for (i,id) in [1u32,7].into_iter().enumerate() {
            // The reads of 0x3aed02..0x3aed35: id, variant count, level byte, mask.
            let entry=head[15]+i*0xa8;
            unsafe {
                assert_eq!((entry as *const u32).read(),id);
                assert_eq!(((entry+0xc) as *const u8).read(),1);
                let variant=((entry+0x10) as *const usize).read();
                assert_eq!((variant as *const [u8;0x24]).read(),[0;0x24]);
            }
        }
        gfx[16]=21;
        assert!(unsafe {without_cover(std::hint::black_box(&gfx).as_ptr() as usize,&mut entries)}.is_none());
    }

    #[test]
    fn rel32_exchange_only_on_match() {
        let mut code=[0x11u8,0xe8,1,2,3,4,0x22];
        let addr=code.as_mut_ptr() as usize+2;
        assert!(!unsafe {exchange_rel32(addr,0,0x0d0c0b0a)});
        assert!(unsafe {exchange_rel32(addr,0x04030201,0x0d0c0b0a)});
        assert_eq!(std::hint::black_box(&code),&[0x11,0xe8,0x0a,0x0b,0x0c,0x0d,0x22]);
    }

    #[test]
    fn only_body_is_uncovered_and_only_without_clothes() {
        let mut cfg=config::Config::default();
        let item=|asset,category|metadata::Item{asset,category,..Default::default()};
        let old=Snapshot{player:1,owner:2,handle:3,outfit:4,items:vec![
            item(1,0x44925bfd),item(2,0x1d4c528a),item(0,0),item(3,0x864b03ae)]};
        let mut now=old.clone();
        assert_eq!(uncovered(&old,&now,&cfg,true),0b1001);
        now.items[0].asset=9;
        assert_eq!(uncovered(&old,&now,&cfg,true),0b1000);
        now.owner=5;
        assert_eq!(uncovered(&old,&now,&cfg,true),0);
        let pants=config::SWITCHES.iter().position(|v|v.1==0x1d4c528a).unwrap();
        cfg.hide[pants]=false;
        assert_eq!(uncovered(&old,&old,&cfg,true),0);
        // All-off: never any uncovered bit, whatever the switches say.
        assert_eq!(uncovered(&old,&old,&cfg,false),0);
    }

    #[test]
    fn hat_and_glasses_only_hide_their_categories() {
        let _g = super::config::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let item=|asset:u32,category:u32|metadata::Item{asset,category,
            objects:[asset as usize*1000+1,asset as usize*1000+2,asset as usize*1000+3],
            ..Default::default()};
        let now=Snapshot{player:1,owner:2,handle:3,outfit:4,items:vec![
            item(10,0x9925c067),item(11,0x119f1244),      // Hats, Helmets
            item(12,0xd49a5421),item(13,0x7a4cdfc3),item(14,0xaa762282), // Shades, Goggles, Specs
            item(15,0x7505ef42),                          // Masks
            item(16,0x284f1925)]};                        // Necklaces (jewelry)
        // `decisions` only hides items that are unchanged since the previous refresh,
        // so both snapshots hold the same items here.
        let old=now.clone();
        let hidden=|rows:&Decisions| (0..rows.len()).filter(|&i|rows[i]!=[0;3]).collect::<Vec<_>>();

        config::set_hide_hat(true);
        config::set_hide_glasses(false);
        assert_eq!(hidden(&decisions(&old,&now,&|c|extra_hide(c))),[0,1]);

        config::set_hide_hat(false);
        config::set_hide_glasses(true);
        assert_eq!(hidden(&decisions(&old,&now,&|c|extra_hide(c))),[2,3,4]);

        config::set_hide_hat(true);
        assert_eq!(hidden(&decisions(&old,&now,&|c|extra_hide(c))),[0,1,2,3,4]);

        // All-on plus hat: nothing else changes, jewelry stays visible in every mode.
        let cfg=config::Config::default();
        let all=decisions(&old,&now,&|c|cfg.hides(c)||extra_hide(c));
        assert!(!cfg.hides(0x284f1925));
        assert_eq!(all[6],[0;3]);

        // Only hat/glasses on: the body path stays vanilla.
        let both=config::Config::default();
        assert!(!both.enabled);
        assert_eq!(uncovered(&old,&now,&both,false),0);

        config::set_hide_hat(false);
        config::set_hide_glasses(false);
        assert_eq!(hidden(&decisions(&old,&now,&|c|extra_hide(c))),Vec::<usize>::new());
    }

    #[test]
    fn changed_outfit_and_aliases_fail_open() {
        let cfg=config::Config::default();
        let hide=|c|cfg.hides(c);
        let a=metadata::Item{asset:42,category:0x7505ef42,objects:[100,200,300],..Default::default()};
        let old=Snapshot{player:1,owner:2,handle:3,outfit:4,items:vec![a]};
        let mut now=old.clone();
        let table=Table::new();
        table.publish(1,2,0,&decisions(&old,&now,&hide),&[],&DetailTemplate::default());
        for obj in a.objects {assert!(table.matches(1,2,0,obj))}
        assert!(!table.matches(1,2,0,400));
        assert!(!table.matches(9,2,0,100));
        assert!(!table.matches(1,5,0,100));
        now.items[0].objects[0]=400;
        assert_eq!(decisions(&old,&now,&hide)[0],[0;3]);
        now.items.push(a);
        assert_eq!(decisions(&now,&now,&hide)[0],[400,0,0]);
        now.items[0].category=0;
        assert_eq!(decisions(&now,&now,&hide)[0],[0;3]);
    }

    #[test]
    fn publication_never_mixes_generations() {
        let table=Table::new();
        let mut rows=[[0;3];64];
        rows[0][0]=10;
        table.publish(1,2,0,&rows,&[],&DetailTemplate::default());
        table.seq.fetch_add(1,SeqCst);
        assert!(!table.matches(1,2,0,10));
        table.seq.fetch_add(1,SeqCst);
        std::thread::scope(|s| {
            s.spawn(||for _ in 0..30000 {
                assert!(!table.matches(1,2,0,20));
                assert!(!table.matches(3,4,0,10));
            });
            for _ in 0..500 {
                rows[0][0]=20;
                table.publish(3,4,0,&rows,&[],&DetailTemplate::default());
                rows[0][0]=10;
                table.publish(1,2,0,&rows,&[],&DetailTemplate::default());
            }
        });
    }

    #[test]
    fn filter_decision_player_always_npc_only_when_switch_on_and_human() {
        for enabled in [false,true] {
            for include_npcs in [false,true] {
                assert!(ped_included(true,None,enabled,include_npcs));
                assert!(ped_included(true,Some(false),enabled,include_npcs));
                // Nearby NPCs is independent of the player's Undress switch.
                assert_eq!(ped_included(false,Some(true),enabled,include_npcs),include_npcs);
                assert!(!ped_included(false,None,enabled,include_npcs));
                assert!(!ped_included(false,Some(false),enabled,include_npcs));
            }
        }
        assert!(ped_included(false,Some(true),false,true));
        assert!(!ped_included(false,Some(false),true,true));
    }

    #[test]
    fn npc_table_is_isolated_from_the_player_and_cleared_when_empty() {
        let table=Table::new();
        let mut rows=[[0;3];64];
        rows[1][2]=0x1110;
        let mut npc_rows=[[0;3];64];
        npc_rows[2][0]=0x2220;
        let npc=[NpcEntry{
            ped:0x100_0000,owner:0x200_0000,gfx:0x300_0000,uncovered:1<<4,rows:npc_rows,detail:0,skip:0,src:0,trigger:usize::MAX,
        }];
        table.publish(1,2,0,&rows,&npc,&DetailTemplate::default());
        assert!(table.matches(1,2,1,0x1110));
        assert!(!table.matches(1,2,2,0x2220));
        assert!(!table.npc_matches(2,1,0x1110));
        assert!(table.npc_matches(0x200_0000,2,0x2220));
        // Hidden components match by index too, so an LOD object-pointer swap
        // cannot make the garment visible again between worker scans.
        assert!(table.npc_matches(0x200_0000,2,0x3330));
        assert!(!table.npc_matches(0x200_0000,3,0x3330));
        assert!(!table.npc_matches(0x200_0001,2,0x2220));
        assert_eq!(table.npc_uncovered(0x200_0000),1<<4);
        assert_eq!(table.npc_uncovered(2),0);
        assert_eq!(table.npc_gfx_target(0x300_0000),Some((0x100_0000,0x200_0000)));
        assert_eq!(table.npc_gfx_target(0x400_0000),None);
        // An in-progress publication fails open for NPC readers too.
        table.seq.fetch_add(1,SeqCst);
        assert!(!table.npc_matches(0x200_0000,2,0x2220));
        assert_eq!(table.npc_uncovered(0x200_0000),0);
        assert_eq!(table.npc_gfx_target(0x300_0000),None);
        table.seq.fetch_add(1,SeqCst);
        table.publish(1,2,0,&rows,&[],&DetailTemplate::default());
        assert!(table.matches(1,2,1,0x1110));
        assert!(!table.npc_matches(0x200_0000,2,0x2220));
        assert!(!table.npc_matches(0x200_0000,1,0x1110));
    }

    #[test]
    fn exposed_npc_requires_switch_enabled_and_matching_gfx() {
        let _g=config::TEST_LOCK.lock().unwrap_or_else(|e|e.into_inner());
        config::set_enabled(true);
        config::set_include_npcs(true);
        let local_ped=vec![0usize;8];
        let local=std::hint::black_box(&local_ped).as_ptr() as usize;
        let slot=local;
        let base=(&slot as *const usize as usize)-RVA_LOCAL_PLAYER;
        let mut npc_ped=vec![0usize;8];
        let mut owner_buf=vec![0usize;0x160/8];
        let owner=owner_buf.as_ptr() as usize;
        npc_ped[0x28/8]=owner;
        owner_buf[0x158/8]=0x5555_0000;
        let gfx=0x5555_0000usize;
        let npc_ped_ptr=npc_ped.as_ptr() as usize;
        std::hint::black_box(&npc_ped);
        std::hint::black_box(&owner_buf);
        let rows=[[0usize;3];64];
        let mut npc_rows=[[0usize;3];64];
        npc_rows[0][0]=0x9999;
        let npc=[NpcEntry{ped:npc_ped_ptr,owner,gfx,uncovered:1<<0,rows:npc_rows,detail:0,skip:0,src:0,trigger:usize::MAX}];
        TABLE.publish(local,0,0,&rows,&npc,&DetailTemplate::default());
        assert_eq!(exposed_kind(base,gfx),2);
        assert!(exposed(base,gfx));
        assert_eq!(exposed_kind(base,0),0);
        assert_eq!(exposed_kind(base,0x5555_0008),0);
        let mut frame=[0usize;64];
        frame[0x60/8]=owner;
        frame[0x40/8]=0;
        let f=frame.as_mut_ptr() as usize;
        assert_eq!(unsafe {cover_id(base,7,f)},u32::MAX);
        config::set_include_npcs(false);
        assert_eq!(exposed_kind(base,gfx),0);
        assert_eq!(unsafe {cover_id(base,7,f)},7);
        // Nearby NPCs On with player Undress Off still exposes only NPCs.
        config::set_include_npcs(true);
        config::set_enabled(false);
        assert_eq!(exposed_kind(base,gfx),2);
        assert_eq!(unsafe {cover_id(base,7,f)},u32::MAX);
        config::set_include_npcs(false);
        assert_eq!(exposed_kind(base,gfx),0);
        assert_eq!(unsafe {cover_id(base,7,f)},7);
        config::set_enabled(false);
        config::set_include_npcs(false);
    }

    #[test]
    fn nearby_npcs_on_does_not_strip_player_when_player_undress_off() {
        let _g=config::TEST_LOCK.lock().unwrap_or_else(|e|e.into_inner());
        let local_ped=vec![0usize;8];
        let player_buf=vec![0usize;0x160/8];
        let player_owner=player_buf.as_ptr() as usize;
        let player_ped=local_ped.as_ptr() as usize;
        let local=player_ped;
        let base=(&local as *const usize as usize)-RVA_LOCAL_PLAYER;
        let gfx=0x6666_0000usize;
        // Set the player owner pointer after allocating the vectors so no
        // immutable binding is mutated.
        let mut local_ped=local_ped;
        local_ped[0x28/8]=player_owner;
        let mut player_buf=player_buf;
        player_buf[0x158/8]=gfx;
        std::hint::black_box(&local_ped);
        std::hint::black_box(&player_buf);
        let rows=[[0usize;3];64];
        TABLE.publish(player_ped,player_owner,1<<3,&rows,&[],&DetailTemplate::default());
        let mut frame=[0usize;64];
        frame[0x60/8]=player_owner;
        frame[0x40/8]=3;
        let f=frame.as_mut_ptr() as usize;

        // Nearby NPCs On, player Undress Off: the player's stale published
        // uncovered/cover state must never expose or strip the player.
        config::set_enabled(false);
        config::set_include_npcs(true);
        assert_eq!(exposed_kind(base,gfx),0);
        assert_eq!(unsafe {cover_id(base,7,f)},7);

        // Player Undress On, Nearby NPCs Off: player undress works as before.
        config::set_enabled(true);
        config::set_include_npcs(false);
        assert_eq!(exposed_kind(base,gfx),1);
        assert_eq!(unsafe {cover_id(base,7,f)},u32::MAX);
        config::set_enabled(false);
        assert_eq!(exposed_kind(base,gfx),0);
        TABLE.publish(0,0,0,&rows,&[],&DetailTemplate::default());
    }

    #[test]
    fn npc_current_snapshot_hides_immediately_without_a_second_scan() {
        let cfg=config::Config::default();
        let item=|asset,category,objects|metadata::Item{asset,category,objects,..Default::default()};
        let old=Snapshot{player:1,owner:2,handle:3,outfit:4,items:vec![
            item(1,0xdead0001,[100,101,102]),
            item(2,0xdead0002,[200,201,202]),
            item(3,0xdead0003,[300,301,302])]};
        let mut now=old.clone();
        // LOD/outfit rebuild changes the garment objects and cover pointer.
        now.items[0].objects=[110,111,112];
        now.items[0].cover=9;
        let hide=|c:u32|cfg.hides(c)||extra_hide(c);
        // The player two-scan rule skips the changed row...
        assert_eq!(decisions(&old,&now,&hide)[0],[0;3]);
        // ...but an NPC hides the changed row from the validated single snapshot.
        let rows=decisions_now(&now,&hide);
        assert_eq!(rows[0],[110,111,112]);
        assert_eq!(rows[1],[200,201,202]);
        assert_eq!(rows[2],[300,301,302]);
        // Protected body parts are uncovered in the same single snapshot.
        assert_eq!(uncovered_now(&now,&cfg,true),0);
        let body=Snapshot{player:1,owner:2,handle:3,outfit:4,items:vec![
            item(1,0x44925bfd,[1,2,3]),item(2,0x3817131d,[4,0,0])]};
        assert_eq!(uncovered_now(&body,&cfg,true),0b11);
        assert_eq!(uncovered_now(&body,&cfg,false),0);
    }

    #[test]
    fn publish_flips_are_counted_but_owner_and_row_updates_are_not_flicker() {
        let mut track=NpcTrack{alive:true,..Default::default()};
        let mut stats=NpcStats::default();
        let entry=|gfx:usize,obj:usize|{
            let mut rows=[[0usize;3];64];
            rows[0][0]=obj;
            Some(NpcEntry{ped:10,owner:20,gfx,uncovered:0,rows,detail:0,skip:0,src:0,trigger:usize::MAX})
        };
        // First hide is the intended start, not a flicker flip.
        apply_published(&mut track,&mut stats,entry(0x1000,1));
        assert_eq!((stats.reapplied,stats.unpublished,stats.state_changes),(0,0,0));
        // A snapshot/LOD/gfx update replaces the entry atomically: still hidden, no flip.
        apply_published(&mut track,&mut stats,entry(0x2000,2));
        assert_eq!(track.published.as_ref().unwrap().gfx,0x2000);
        assert_eq!((stats.reapplied,stats.unpublished,stats.state_changes),(0,0,0));
        // Losing and regaining the hide are two flicker transitions on this ped.
        apply_published(&mut track,&mut stats,None);
        assert_eq!((stats.reapplied,stats.unpublished,stats.state_changes,stats.max_ped_changes),(0,1,1,1));
        apply_published(&mut track,&mut stats,entry(0x3000,3));
        assert_eq!((stats.reapplied,stats.unpublished,stats.state_changes,stats.max_ped_changes),(1,1,2,2));
        assert_eq!(track.window_changes,2);
    }

    #[test]
    fn eviction_only_recycles_unseen_slots_after_grace() {
        let track=|last_seen:u64,published:bool|NpcTrack{
            ped:1,owner:2,last_seen,published:if published {
                Some(NpcEntry{ped:1,owner:2,gfx:3,uncovered:0,rows:[[0;3];64],detail:0,skip:0,src:0,trigger:usize::MAX})
            } else {None},
            alive:true,..Default::default()
        };
        let tick=20;
        // An observed-this-tick track is never eligible.
        let tracks=[track(tick,true),track(18,true)];
        assert_eq!(pick_eviction(&tracks,tick),None);
        // A dormant (unpublished) unseen slot is preferred over a published one.
        let tracks=[track(10,true),track(2,false),track(tick,true)];
        assert_eq!(pick_eviction(&tracks,tick),Some(1));
        // After the grace period, the oldest unseen slot is recycled.
        let tracks=[track(10,true),track(2,true),track(15,true)];
        assert_eq!(pick_eviction(&tracks,tick),Some(1));
        // Seen within the grace period is not recycled yet.
        let tracks=[track(15,true),track(tick,true)];
        assert_eq!(pick_eviction(&tracks,tick),None);
    }

    #[test]
    fn npc_table_publishes_the_full_cap_and_fails_open_during_publication() {
        let table=Table::new();
        let rows=[[0usize;3];64];
        let npcs=(0..NPC_CAP).map(|i|{
            let mut npc_rows=[[0usize;3];64];
            npc_rows[5][1]=0x10000+i*16;
            NpcEntry{ped:0x1000+i*16,owner:0x2000+i*16,gfx:0x3000+i*16,
                uncovered:1<<4,rows:npc_rows,detail:0,skip:0,src:0,trigger:usize::MAX}
        }).collect::<Vec<_>>();
        table.publish(1,2,0,&rows,&npcs,&DetailTemplate::default());
        for i in [0,1,NPC_CAP-1] {
            assert!(table.npc_matches(0x2000+i*16,5,0x10000+i*16));
            assert_eq!(table.npc_uncovered(0x2000+i*16),1<<4);
            assert_eq!(table.npc_gfx_target(0x3000+i*16),Some((0x1000+i*16,0x2000+i*16)));
        }
        assert!(!table.npc_matches(0x2000,6,0x1234));
        assert!(!table.npc_matches(0x2000+16,6,0x1234));
        table.seq.fetch_add(1,SeqCst);
        assert!(!table.npc_matches(0x2000,5,0x10000));
        assert_eq!(table.npc_uncovered(0x2000),0);
        assert_eq!(table.npc_gfx_target(0x3000),None);
    }

    #[test]
    fn npc_detail_and_template_are_published_atomically() {
        let table=Table::new();
        let rows=[[0usize;3];64];
        let entry=|ped:usize,owner:usize,gfx:usize,detail:u8|{
            let mut npc_rows=[[0usize;3];64];
            npc_rows[0][0]=0x1111;
            NpcEntry{ped,owner,gfx,uncovered:1<<1,rows:npc_rows,detail,skip:0,src:0,
                trigger:if detail!=0 {5} else {usize::MAX}}
        };
        let mut tmpl=DetailTemplate::default();
        tmpl.kind=details::KIND_FEMALE;
        tmpl.count=2;
        tmpl.rows[0][0..8].copy_from_slice(&0x12345678usize.to_le_bytes());
        tmpl.rows[1][0x30..0x38].copy_from_slice(&0x23456789usize.to_le_bytes());
        tmpl.descs[0][0..2].copy_from_slice(&0x5a5au16.to_le_bytes());
        tmpl.descs[1][0..2].copy_from_slice(&0xa5a5u16.to_le_bytes());
        let npc=[entry(0x10,0x20,0x30,details::KIND_FEMALE),entry(0x40,0x50,0x60,0)];
        table.publish(1,2,0,&rows,&npc,&tmpl);
        assert_eq!(table.npc_detail(0x20),details::KIND_FEMALE);
        assert_eq!(table.npc_detail(0x20),details::KIND_FEMALE);
        assert_eq!(table.npc_detail(0x50),0);
        assert_eq!(table.npc_detail(0x99),0);
        assert_eq!(table.npc_detail_trigger(0x20),Some((details::KIND_FEMALE,5)));
        assert_eq!(table.npc_detail_trigger(0x50),None);
        assert_eq!(table.npc_detail_trigger(0x99),None);
        // Trigger 0 is a valid component index; only usize::MAX means none.
        let table0=Table::new();
        let mut z=entry(0x10,0x20,0x30,details::KIND_FEMALE);
        z.trigger=0;
        table0.publish(1,2,0,&rows,&[z],&tmpl);
        assert_eq!(table0.npc_detail_trigger(0x20),Some((details::KIND_FEMALE,0)));
        let mut out_rows=[[0u8;0x60];details::MAX_DETAILS];
        let mut out_descs=[[0u8;0x10];details::MAX_DETAILS];
        assert_eq!(table.copy_detail(details::KIND_FEMALE,&mut out_rows,&mut out_descs),Some(2));
        assert_eq!(&out_rows[0][0..8],&0x12345678usize.to_le_bytes());
        assert_eq!(&out_rows[1][0x30..0x38],&0x23456789usize.to_le_bytes());
        assert_eq!(&out_descs[1][0..2],&0xa5a5u16.to_le_bytes());
        assert_eq!(table.copy_detail(details::KIND_MALE,&mut out_rows,&mut out_descs),None);
        assert_eq!(table.copy_detail(0,&mut out_rows,&mut out_descs),None);
        // A publication in progress fails closed for the detail readers too.
        assert_eq!(table.npc_detail_trigger(0x20),Some((details::KIND_FEMALE,5)));
        table.seq.fetch_add(1,SeqCst);
        assert_eq!(table.npc_detail(0x20),0);
        assert_eq!(table.npc_detail_trigger(0x20),None);
        assert_eq!(table.copy_detail(details::KIND_FEMALE,&mut out_rows,&mut out_descs),None);
        table.seq.fetch_add(1,SeqCst);
        // Clearing the template stops the detail path with the next publish.
        table.publish(1,2,0,&rows,&npc,&DetailTemplate::default());
        assert_eq!(table.copy_detail(details::KIND_FEMALE,&mut out_rows,&mut out_descs),None);
        assert_eq!(table.npc_detail(0x20),details::KIND_FEMALE);
    }
    #[test]
    fn extra_guard_diagnostics_match_component_draw_guards() {
        let mut desc=[0u8;0x10];
        desc[0x0a]=0x93;
        desc[0x0b]=0x0f;
        let mut row=[0u8;0x60];
        row[0x4b]=0x02;
        details::sanitize_detail_component(&mut desc,&mut row);
        let mut head=[0u8;GFX_HEAD];
        // Sanitized descriptor/row pass every guard including the high index word.
        for idx in [19usize,33,66] {
            assert_eq!(extra_reject_reason(&desc,&row,&head,idx,1,1,1,1),0);
        }
        // gfx+0x38c bit set is an EXCLUDE bit in 0x27a5b30 (bt/jae): it must be cleared.
        head[0x38c..0x390].copy_from_slice(&(1u32<<19).to_le_bytes());
        assert_eq!(extra_reject_reason(&desc,&row,&head,19,1,1,1,1),6);
        clear_hidden_bit(&mut head,19);
        assert_eq!(extra_reject_reason(&desc,&row,&head,19,1,1,1,1),0);
        // Word 2 lives past the copied 0x394 header inside the zeroed 0x3a0 head.
        head[0x394..0x398].copy_from_slice(&(1u32<<2).to_le_bytes());
        assert_eq!(extra_reject_reason(&desc,&row,&head,66,1,1,1,1),6);
        clear_hidden_bit(&mut head,66);
        assert_eq!(extra_reject_reason(&desc,&row,&head,66,1,1,1,1),0);
        // Each remaining guard is reported in branch order.
        let mut d=desc; d[0x0b]=0x04; // LOD mask bit1 set, level 0 not in mask
        assert_eq!(extra_reject_reason(&d,&row,&head,19,0,0,0,0),1);
        assert_eq!(extra_reject_reason(&d,&row,&head,19,1,0,0,0),0);
        let mut r=row; r[0x4b]&=!1;
        assert_eq!(extra_reject_reason(&desc,&r,&head,19,1,0,0,0),2);
        let mut d=desc; d[0x0a]|=1;
        assert_eq!(extra_reject_reason(&d,&row,&head,19,1,1,0,0),3);
        let mut d=desc; d[0x0a]|=2;
        assert_eq!(extra_reject_reason(&d,&row,&head,19,1,0,0,0),4);
        let mut d=desc; d[0x0a]&=!4;
        assert_eq!(extra_reject_reason(&d,&row,&head,19,1,0,1,0),5);
        let mut d=desc; d[0x0a]&=!0x40;
        assert_eq!(extra_reject_reason(&d,&row,&head,19,1,0,0,1),7);
    }
    #[test]
    fn extra_row_decision_skips_even_safe_rows_when_draws_are_disabled() {
        // 64j: a row can pass every pre-selector guard and extra_row_is_safe
        // yet still crash in 0x4e2f530 on uninitialised owner per-index state.
        // The shipped configuration must never issue an appended draw.
        assert!(!EXTRA_DETAIL_DRAWS_ENABLED);
        assert_eq!(extra_row_decision(0,true,false),ExtraRowDecision::SkipUnsafe);
        assert_eq!(extra_row_decision(0,false,false),ExtraRowDecision::SkipUnsafe);
        assert_eq!(extra_row_decision(0,true,true),ExtraRowDecision::Issue);
        assert_eq!(extra_row_decision(6,true,false),ExtraRowDecision::Reject(6));
        assert_eq!(extra_row_decision(6,false,true),ExtraRowDecision::Reject(6));
        assert_eq!(extra_row_decision(7,true,true),ExtraRowDecision::Reject(7));

        let mut desc=[0u8;0x10];
        desc[0x0a]=0x93;
        desc[0x0b]=0x0f;
        let mut row=[0u8;0x60];
        row[0x4b]=0x02;
        details::sanitize_detail_component(&mut desc,&mut row);
        let head=[0u8;GFX_HEAD];
        let reject=extra_reject_reason(&desc,&row,&head,19,1,1,1,1);
        assert_eq!(reject,0);
        assert_eq!(extra_row_decision(reject,true,EXTRA_DETAIL_DRAWS_ENABLED),
            ExtraRowDecision::SkipUnsafe);
    }

    #[test]
    fn extra_row_safety_rejects_bad_model_aux_or_list_chain() {
        let mut model=Box::new([0u64;0x20]);
        let mut vt=Box::new([0u64;4]);
        let mut aux=Box::new([0u64;1]);
        let mut typeptr=Box::new([0u64;1]);
        let mut node=Box::new([0u64;4]);
        let mut table=Box::new([0u64;0x20]);
        vt[3]=0x1_4000_1000; // canonical [vtable+0x18] code pointer
        model[0]=vt.as_ptr() as usize as u64;
        model[2]=typeptr.as_ptr() as usize as u64; // model+0x10 fallback type pointer
        aux[0]=0x15;
        typeptr[0]=0x41;
        let model_p=model.as_ptr() as usize;
        let aux_p=aux.as_ptr() as usize;
        let node_p=node.as_ptr() as usize;
        node[2]=table.as_ptr() as usize as u64;
        node[3]=2; // byte node+0x18 table slot
        let put=|row:&mut [u8;0x60],off:usize,v:usize|{
            row[off..off+8].copy_from_slice(&v.to_le_bytes());
        };
        let mut row=[0u8;0x60];
        put(&mut row,0x18,model_p);
        put(&mut row,0x20,aux_p);
        assert!(extra_row_is_safe(&row,1));
        // row+0x50 is the 0x27a6230 list head: null is handled, garbage is not.
        put(&mut row,0x50,node_p);
        assert!(extra_row_is_safe(&row,1));
        put(&mut row,0x50,usize::MAX);
        assert!(!extra_row_is_safe(&row,1));
        put(&mut row,0x50,0xdead_beefusize);
        assert!(!extra_row_is_safe(&row,1));
        // A chain whose next node is invalid (-1) also fails the walk.
        put(&mut row,0x50,node_p);
        node[0]=usize::MAX as u64;
        assert!(!extra_row_is_safe(&row,1));
        node[0]=0;
        assert!(extra_row_is_safe(&row,1));
        // Node+0x10 table pointer and slot must be readable.
        node[2]=usize::MAX as u64;
        assert!(!extra_row_is_safe(&row,1));
        node[2]=table.as_ptr() as usize as u64;
        node[3]=2;
        put(&mut row,0x50,0);
        // aux==0 falls back to [model+0x10]; both must be readable.
        put(&mut row,0x20,0);
        assert!(extra_row_is_safe(&row,1));
        model[2]=usize::MAX as u64;
        assert!(!extra_row_is_safe(&row,1));
        model[2]=typeptr.as_ptr() as usize as u64;
        put(&mut row,0x20,usize::MAX);
        assert!(!extra_row_is_safe(&row,1));
        put(&mut row,0x20,aux_p);
        // Bad model pointer (or null selector result) by level.
        model[0]=usize::MAX as u64;
        assert!(!extra_row_is_safe(&row,1));
        model[0]=vt.as_ptr() as usize as u64;
        put(&mut row,0x18,usize::MAX);
        assert!(!extra_row_is_safe(&row,1));
        put(&mut row,0x18,0);
        assert!(extra_row_is_safe(&row,1)); // selector returns null, no deref
        // Level 0 uses row+0x30/+0x38 when +0x30 is non-null; level 3 +0x00/+0x08.
        let mut r0=[0u8;0x60];
        put(&mut r0,0x30,model_p);
        put(&mut r0,0x38,aux_p);
        assert!(extra_row_is_safe(&r0,0));
        put(&mut r0,0x30,usize::MAX);
        assert!(!extra_row_is_safe(&r0,0));
        let mut r3=[0u8;0x60];
        put(&mut r3,0x00,model_p);
        put(&mut r3,0x08,aux_p);
        assert!(extra_row_is_safe(&r3,3));
        put(&mut r3,0x00,usize::MAX);
        assert!(!extra_row_is_safe(&r3,3));
        // Level >=4: selector returns a null model and no row pointer is used.
        assert!(extra_row_is_safe(&r3,4));
    }

    #[test]
    fn jason_unstub_and_second_resolve_pass_preserve_records_and_keep_lucia_unchanged() {
        // Jason's two live rows: 76978833 (MALE_GROIN2, own=Base) and 7d49e472 (BODYGENITALS, own=0x339ebdba).
        let mut jason=[
            [0x76978833u32,0x44e21c90,details::STUB_STATE,details::MALE_GROIN2,0,1],
            [0x7d49e472,0x339ebdba,details::STUB_STATE,details::BODYGENITALS,0,1],
        ];
        let (changed,assets,n_assets,rows,n_rows)=unstub_slice(&mut jason);
        assert_eq!(changed,groin_bit(details::MALE_GROIN2)|groin_bit(details::BODYGENITALS));
        assert_eq!(&assets[..n_assets],&[0x76978833,0x7d49e472]);
        assert_eq!(n_rows,2);
        assert_eq!(rows[0].before,details::STUB_STATE);
        assert_eq!(rows[0].after,0x44e21c90);
        assert_eq!(rows[1].before,details::STUB_STATE);
        assert_eq!(rows[1].after,0x339ebdba);
        assert_eq!(jason[0][2],0x44e21c90);
        assert_eq!(jason[1][2],0x339ebdba);

        let mut tracked=Vec::new();
        record_stubbed(&mut tracked,0x1000,changed,assets,n_assets,false);
        assert_eq!(tracked.len(),1);
        assert_eq!(tracked[0].bits,6);

        // Second pass of 0x2791fa0 (0x2791ff8) sees items already unstubbed: keep_existing preserves record.
        let (changed2,assets2,n_assets2,_,_)=unstub_slice(&mut jason);
        assert_eq!(changed2,0);
        record_stubbed(&mut tracked,0x1000,changed2,assets2,n_assets2,true);
        assert_eq!(tracked.len(),1);
        assert_eq!(tracked[0].bits,6);

        // Reused ctx with different outfit (keep_existing=false) drops the stale entry.
        record_stubbed(&mut tracked,0x1000,0,[0;4],0,false);
        assert!(tracked.is_empty());

        // Lucia: FEMALE_GROIN unstubs to own (0x44e21c90); BODYHAIR and NIPPLES stay untouched.
        let mut lucia=[
            [0xc4a50ff5u32,0x44e21c90,0x44e21c90,details::NIPPLES,0,1],
            [0x1058a252,0x44e21c90,details::STUB_STATE,details::BODYHAIR,0,1],
            [0x5ba5864b,0x44e21c90,details::STUB_STATE,details::FEMALE_GROIN,0,1],
        ];
        let (l_changed,l_assets,l_n,_,_)=unstub_slice(&mut lucia);
        assert_eq!(l_changed,groin_bit(details::FEMALE_GROIN));
        assert_eq!(&l_assets[..l_n],&[0x5ba5864b]);
        assert_eq!(lucia[0][2],0x44e21c90);
        assert_eq!(lucia[1][2],details::STUB_STATE);
        assert_eq!(lucia[2][2],0x44e21c90);
    }

    #[test]
    fn forward_stub_guard_hides_off_wardrobe_cutscenes_and_dressed_npcs_and_shows_undressed() {
        let _g=super::config::TEST_LOCK.lock().unwrap_or_else(|e|e.into_inner());
        let mut frame=[0usize;64];
        let f=frame.as_mut_ptr() as usize;
        let player_buf=[0usize;20];
        let ped=player_buf.as_ptr() as usize;
        let local=ped;
        let base=(&local as *const usize as usize)-RVA_LOCAL_PLAYER;
        let player_owner=0x500_0000usize;
        let wardrobe_owner=0x600_0000usize;
        let giorgio_owner=0x700_0000usize;
        let groin_obj=0x800_0010usize;
        let other_obj=0x800_0020usize;
        let giorgio_obj=0x800_0030usize;

        let rows=[[0usize;3];64];
        let giorgio=NpcEntry{
            ped:0x900_0000,owner:giorgio_owner,gfx:0x910_0000,
            uncovered:1<<6,rows:[[0;3];64],detail:0,skip:0,src:0,trigger:usize::MAX,
        };
        let stub_owners=[(wardrobe_owner,1u64<<6),(giorgio_owner,1u64<<6)];
        let stub_objs=[groin_obj,giorgio_obj];
        TABLE.publish_all(ped,player_owner,1<<6,&rows,&[giorgio],&DetailTemplate::default(),
            &stub_owners,&stub_objs,0);

        let mut call=|owner:usize,index:usize,obj:usize|->usize {
            frame[0x60/8]=owner;
            frame[0x40/8]=index;
            frame[0xa8/8]=0;
            let _=unsafe {forward(base,mock,obj,0,f+0xa8,f+0xa0,f+0x3f,f+0x47)};
            frame[0xa8/8]
        };

        // Undress Off, Nearby NPCs Off: player groin hidden (via stub_objs
        // even if rows empty), wardrobe preview hidden (frame 0 via stub_objs
        // and via stub_owners), Giorgio hidden, non-groin component unaffected.
        config::set_enabled(false);
        config::set_include_npcs(false);
        assert_eq!(call(player_owner,6,groin_obj),0);
        assert_eq!(call(player_owner,2,other_obj),other_obj);
        assert_eq!(call(wardrobe_owner,6,groin_obj),0);
        assert_eq!(call(wardrobe_owner,6,other_obj),0); // hidden by stub_owners index 6
        assert_eq!(call(wardrobe_owner,2,other_obj),other_obj);
        assert_eq!(call(giorgio_owner,6,giorgio_obj),0);

        // Undress Off, Nearby NPCs On: player stays untouched/hidden;
        // undressed Giorgio is visible; wardrobe preview stays hidden.
        config::set_enabled(false);
        config::set_include_npcs(true);
        assert_eq!(call(player_owner,6,groin_obj),0);
        assert_eq!(call(player_owner,2,other_obj),other_obj);
        assert_eq!(call(giorgio_owner,6,giorgio_obj),giorgio_obj);
        assert_eq!(call(wardrobe_owner,6,groin_obj),0);
        assert_eq!(call(wardrobe_owner,6,other_obj),0);

        // Undress On, Nearby NPCs Off: player groin VISIBLE; wardrobe & dressed Giorgio HIDDEN.
        config::set_enabled(true);
        config::set_include_npcs(false);
        assert_eq!(call(player_owner,6,groin_obj),groin_obj);
        assert_eq!(call(wardrobe_owner,6,groin_obj),0);
        assert_eq!(call(giorgio_owner,6,giorgio_obj),0);

        // Undress On, Nearby NPCs On: player groin VISIBLE, undressed Giorgio VISIBLE,
        // wardrobe preview copy (not in npcs -> npc_uncovered == 0) STILL HIDDEN.
        config::set_include_npcs(true);
        assert_eq!(call(player_owner,6,groin_obj),groin_obj);
        assert_eq!(call(giorgio_owner,6,giorgio_obj),giorgio_obj);
        assert_eq!(call(wardrobe_owner,6,groin_obj),0);
        assert_eq!(call(wardrobe_owner,6,other_obj),0);
        // Clean up global TABLE/config state for subsequent tests.
        config::set_enabled(false);
        config::set_include_npcs(false);
        TABLE.publish_all(0,0,0,&rows,&[],&DetailTemplate::default(),&[],&[],0);
    }
}
