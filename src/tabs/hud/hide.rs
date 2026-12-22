//! Separate HUD queue and minimap widget visibility hooks. See research/MINIMAP_HIDE.md.
//! Relays and flags live outside this DLL so in-flight execution survives detach.

use crate::log;
use std::{
    ffi::{OsString, c_void},
    io::{Read, Seek, SeekFrom},
    os::windows::ffi::OsStringExt,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU8, Ordering},
    },
};
use windows::{
    Win32::{Foundation::HMODULE, System::LibraryLoader::*},
    core::{PCWSTR, s},
};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn VirtualAlloc(addr: *mut c_void, len: usize, ty: u32, protect: u32) -> *mut c_void;
    fn VirtualProtect(addr: *mut c_void, len: usize, new: u32, old: *mut u32) -> i32;
    fn FlushInstructionCache(handle: *mut c_void, base: *const c_void, size: usize) -> i32;
}

/// Verified HUD hook RVA for the 1.0.2.1 build.
pub(crate) const HUD_RVA: usize = 0x0538_A130;
// Shared UI sync is a build signature only. Never patch the UI list loop.
pub(crate) const MINIMAP_RVA: usize = 0x0530_D618;
const PANEL_WORD: usize = 0x0530_D680;
const PANEL_SYNC: usize = 0x0530_D7A0;
const SET_PROXY: usize = 0x0059_15B0;
const DIRTY: usize = 0x0076_C100;
const PANEL_ORIGINAL: [u8; 8] = [0x48, 0x89, 0xf1, 0xe8, 0x18, 1, 0, 0];
const PANEL_SIGS: &[(usize, &[u8])] = &[
    (
        PANEL_WORD,
        &[
            0x48, 0x89, 0xf1, 0xe8, 0x18, 1, 0, 0, 0x80, 0xbe, 0x55, 1, 0, 0, 1, 0x75, 0x2e, 0x81,
            0xbe, 0x4c, 1, 0, 0, 0x80, 0, 0, 0, 0xf, 0x95, 0xc0,
        ],
    ),
    (
        PANEL_SYNC,
        &[
            0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x30, 0x48, 0x8b, 1, 0x48, 0x8d, 0xb1, 0xc8, 0, 0,
            0,
        ],
    ),
    (
        SET_PROXY,
        &[
            0x56, 0x53, 0x48, 0x83, 0xec, 0x28, 0x89, 0xd3, 0x48, 0x89, 0xce, 0xe8, 0x30, 0xc1,
            0xd7, 4, 0x84, 0xc0, 0x74, 0x11,
        ],
    ),
    (
        DIRTY,
        &[
            0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x20, 0x8b, 0x81, 0x4c, 1, 0, 0, 0x48, 0x89, 0xce,
            0x89, 0xd7, 0xc4, 0xe2, 0x78, 0xf2, 0xca,
        ],
    ),
    (0x102d630, BOUNDS),
    (0x5a28739, &[0x48, 0x89, 0x86, 0xc8, 2, 0, 0]),
    (0x5a28773, &[0x48, 0x89, 0x86, 0xd0, 2, 0, 0]),
    (0x5a287ad, &[0x48, 0x89, 0x86, 0xd8, 2, 0, 0]),
    (0x530d6f9, &[0x48, 0x8b, 0x49, 8]),
    (
        0x530d77d,
        &[
            0x48, 0x8b, 0x41, 0x40, 0x48, 0x85, 0xc0, 0x74, 0x13, 0x83, 0x78, 8, 0, 0x7e, 0xd,
            0xf0, 0xff, 0x40, 8, 0xc5, 0xf8, 0x10, 0x41, 0x38,
        ],
    ),
    (
        0x10da4a9,
        &[
            0x8b, 0xb9, 0x6c, 1, 0, 0, 0x48, 0x89, 0xce, 0x48, 0x85, 0xff, 0x74, 0x35, 0x48, 0x8b,
            0x9e, 0x70, 1, 0, 0,
        ],
    ),
];
const MAP_WIDGET: usize = 0x0619_EBA0;
// The aligned word includes the preceding JE. Both the fall-through and
// the texture rebind jump (0xB85846) enter the MOV at word+2.
const IMAGE_WORD: usize = 0x00B8_57A0;
const IMAGE_CHECK: usize = IMAGE_WORD + 9;
const IMAGE_DONE: usize = 0x00B8_57B6;
const IMAGE_SET: usize = 0x00B8_584D;
const MAP_ORIGINAL8: [u8; 8] = [0x74, 0x49, 0x48, 0x8b, 0x8e, 0xe0, 1, 0];
const MAP_SITE: &[u8] = &[
    0x74, 0x49, 0x48, 0x8b, 0x8e, 0xe0, 1, 0, 0, 0x80, 0xb9, 0x55, 1, 0, 0, 0, 0x0f, 0x84, 0x95, 0,
    0, 0, 0xc5, 0xfa, 0x10, 0x86, 0x24, 2, 0, 0,
];
const UI_SYNC: &[u8] = &[
    0x80, 0xf9, 2, 0x75, 0xe3, 0x48, 0x8b, 0x86, 0xe8, 0x12, 0, 0, 0x48, 0x8b, 0x0c, 0xf8, 0xe8,
    0x23, 0, 0, 0, 0x8a, 0x0c, 0x3b, 0, 0xc0, 0x80, 0xe1, 0xfd, 0x08, 0xc1, 0x88, 0x0c, 0x3b, 0x8b,
    0x86, 0xe4, 0x12, 0, 0, 0xeb, 0xbe,
];

/// Out-of-play / UI guard RVAs (bytes unless noted) from VISE v0.8.0 docs (MIT).
const RVA_FRONTEND_ACTIVE: usize = 0x0984_8C01;
const RVA_USER_PAUSE: usize = 0x0ABB_E2E0;
const RVA_MENU_PAUSE: usize = 0x0ABB_E2E1;
const RVA_SYSTEM_PAUSE: usize = 0x0744_6278;
const RVA_PAUSE_REQUEST: usize = 0x0744_6279;
const RVA_USER_PAUSE_SET: usize = 0x0744_627A;
const RVA_USER_PAUSE_CLEAR: usize = 0x0744_627B;
const RVA_EXTRA_PAUSE: usize = 0x0745_3ED0;
const RVA_MODAL_MANAGER_PTR: usize = 0x09E2_4DF8;
const MODAL_SHOWING_OFFSET: u8 = 0x14;

/// Full 16-byte HUD prologue checked against the game image on disk.
pub(crate) const HUD_PROLOGUE: [u8; 16] = [
    0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x89, 0xCE, 0x48, 0x8B, 0x0A, 0x48, 0x89, 0xD7,
];

/// First 8 bytes of the HUD site (whole instructions only). The first 8 bytes
/// are replaced atomically with a rel32 jump plus NOPs, preserving bytes
/// beyond the stolen instructions.
const HUD_ORIGINAL8: [u8; 8] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x48];
/// Whole instructions stolen by the HUD patch: 3 pushes + `sub rsp, 0x20`.
const HUD_STOLEN: usize = 7;

pub(crate) const PATH: &str =
    "hook:HUD.DRAW@0x0538A130+map-image@0x00B857A2+panel@0x0530D680+ui-check@0x0530D618";
pub(crate) const MINIMAP_PATH: &str =
    "hook:map-image@0x00B857A2+panel@0x0530D680+ui-check@0x0530D618";

/// Desired-state bit: Hide Game HUD switch on (global HUD hidden).
pub(crate) const HUD_HIDDEN_BIT: u8 = 1;
/// Desired-state bit: minimap hidden (Hide Game HUD OR Hide Minimap on).
pub(crate) const MINIMAP_HIDDEN_BIT: u8 = 2;

/// Combined desired bits: HUD hidden if Hide Game HUD is on; minimap hidden if
/// Hide Game HUD or Hide Minimap is on.
static DESIRED: AtomicU8 = AtomicU8::new(0);
static APPLIED_HUD: AtomicU8 = AtomicU8::new(APPLIED_UNKNOWN);
static APPLIED_MINIMAP: AtomicU8 = AtomicU8::new(APPLIED_UNKNOWN);
static INIT_DONE: AtomicBool = AtomicBool::new(false);

pub(crate) const APPLIED_UNKNOWN: u8 = 0;
pub(crate) const APPLIED_SHOWN: u8 = 1;
pub(crate) const APPLIED_HIDDEN: u8 = 2;

/// Pure mapping of the two switches to desired hidden bits. The minimap bit
/// is the OR of both switches so Hide Game HUD and Hide Minimap never fight.
pub(crate) fn desired_flags(hide_game_hud: bool, hide_minimap: bool) -> u8 {
    let mut flags = 0;
    if hide_game_hud {
        flags |= HUD_HIDDEN_BIT;
    }
    if hide_game_hud || hide_minimap {
        flags |= MINIMAP_HIDDEN_BIT;
    }
    flags
}

/// True when one target's last applied state differs from its desired hidden state.
/// Unknown means untouched, so an initial off state never touches the game.
pub(crate) fn needs_change(desired_hidden: bool, applied: u8) -> bool {
    match applied {
        APPLIED_UNKNOWN => desired_hidden,
        APPLIED_SHOWN => desired_hidden,
        APPLIED_HIDDEN => !desired_hidden,
        _ => desired_hidden,
    }
}

/// Pure per-target plan: `(hud_change_needed, minimap_change_needed)`.
pub(crate) fn pending_calls(desired: u8, applied_hud: u8, applied_minimap: u8) -> (bool, bool) {
    (
        needs_change(desired & HUD_HIDDEN_BIT != 0, applied_hud),
        needs_change(desired & MINIMAP_HIDDEN_BIT != 0, applied_minimap),
    )
}

fn applied_state(hidden: bool) -> u8 {
    if hidden {
        APPLIED_HIDDEN
    } else {
        APPLIED_SHOWN
    }
}

/// Requests the combined HUD/minimap hidden state from the UI thread.
pub(crate) fn request_state(hide_game_hud: bool, hide_minimap: bool) {
    if !SWITCH.swap(hide_minimap, Ordering::AcqRel) && hide_minimap {
        REQUEST.store(true, Ordering::Release);
    }
    DESIRED.store(
        desired_flags(hide_game_hud, hide_minimap),
        Ordering::Release,
    );
}

// ---------------------------------------------------------------------------
// Tiny x86-64 code builder for the HUD relay stub.
// ---------------------------------------------------------------------------

struct Code {
    bytes: Vec<u8>,
    labels: Vec<Option<usize>>,
    fixups: Vec<(usize, usize)>,
}

impl Code {
    fn new() -> Self {
        Self {
            bytes: Vec::with_capacity(256),
            labels: Vec::new(),
            fixups: Vec::new(),
        }
    }

    fn label(&mut self) -> usize {
        self.labels.push(None);
        self.labels.len() - 1
    }

    fn bind(&mut self, label: usize) {
        self.labels[label] = Some(self.bytes.len());
    }

    fn jcc(&mut self, opcode: [u8; 2], label: usize) {
        self.bytes.extend(opcode);
        let pos = self.bytes.len();
        self.bytes.extend([0, 0, 0, 0]);
        self.fixups.push((pos, label));
    }

    fn je(&mut self, label: usize) {
        self.jcc([0x0F, 0x84], label);
    }

    fn jne(&mut self, label: usize) {
        self.jcc([0x0F, 0x85], label);
    }

    fn finish(mut self) -> Vec<u8> {
        for (pos, label) in self.fixups {
            let target = self.labels[label].expect("relay label bound") as i64;
            let rel = i32::try_from(target - (pos as i64 + 4)).expect("relay branch in range");
            self.bytes[pos..pos + 4].copy_from_slice(&rel.to_le_bytes());
        }
        self.bytes
    }
}

fn emit_mov_rax_imm64(c: &mut Vec<u8>, value: u64) {
    c.push(0x48);
    c.push(0xB8);
    c.extend(value.to_le_bytes());
}

fn emit_cmp_byte_rax_imm0(c: &mut Vec<u8>) {
    c.extend([0x80, 0x38, 0x00]);
}

fn emit_cmp_dword_rax_imm0(c: &mut Vec<u8>) {
    c.extend([0x83, 0x38, 0x00]);
}

fn emit_jmp_rax(c: &mut Vec<u8>) {
    c.extend([0xFF, 0xE0]);
}

fn emit_stolen_and_return(c: &mut Vec<u8>, original: &[u8; 8], stolen: usize, site: usize) {
    c.extend_from_slice(&original[..stolen]);
    emit_mov_rax_imm64(c, (site + stolen) as u64);
    emit_jmp_rax(c);
}

/// Relay for the HUD draw method (`0x0538A130`). The skip flag is in the relay
/// page at `flag_addr`. When hiding, it only skips while the game is in normal
/// gameplay: any out-of-play/frontend/pause/modal flag keeps the original draw
/// path, preserving pause menu, phone, map screen, modals and alert UI.
pub(crate) fn build_hud_relay(
    base: usize,
    site: usize,
    stolen: usize,
    flag_addr: usize,
) -> Vec<u8> {
    let mut c = Code::new();
    let orig = c.label();
    gameplay_guards(&mut c, base, flag_addr, orig);
    c.bytes.push(0xC3);
    c.bind(orig);
    emit_stolen_and_return(&mut c.bytes, &HUD_ORIGINAL8, stolen, site);
    c.finish()
}

fn gameplay_guards(c: &mut Code, base: usize, flag_addr: usize, orig: usize) {
    emit_mov_rax_imm64(&mut c.bytes, flag_addr as u64);
    emit_cmp_byte_rax_imm0(&mut c.bytes);
    c.je(orig);

    // Any byte guard non-zero -> draw normally (out of gameplay).
    for rva in [
        RVA_FRONTEND_ACTIVE,
        RVA_USER_PAUSE,
        RVA_MENU_PAUSE,
        RVA_SYSTEM_PAUSE,
        RVA_PAUSE_REQUEST,
        RVA_USER_PAUSE_SET,
        RVA_USER_PAUSE_CLEAR,
    ] {
        emit_mov_rax_imm64(&mut c.bytes, (base + rva) as u64);
        emit_cmp_byte_rax_imm0(&mut c.bytes);
        c.jne(orig);
    }

    // Extra pause dword non-zero -> draw normally.
    emit_mov_rax_imm64(&mut c.bytes, (base + RVA_EXTRA_PAUSE) as u64);
    emit_cmp_dword_rax_imm0(&mut c.bytes);
    c.jne(orig);

    // Modal/alert manager present and showing (manager+0x14 != 0) -> draw normally.
    emit_mov_rax_imm64(&mut c.bytes, (base + RVA_MODAL_MANAGER_PTR) as u64);
    c.bytes.extend([0x48, 0x8B, 0x00]); // mov rax, [rax]
    c.bytes.extend([0x48, 0x85, 0xC0]); // test rax, rax
    let after_modal = c.label();
    c.je(after_modal);
    c.bytes.extend([0x83, 0x78, MODAL_SHOWING_OFFSET, 0x00]); // cmp dword [rax+0x14], 0
    c.jne(orig);
    c.bind(after_modal);
}

// Run the displaced sync first. Only override a selected radar widget with a
// live proxy. Leave local/effective state alone. Re-arm visibility dirty so
// the stock loop keeps this widget scheduled and restores it on the first
// unfiltered sync, including after detach. Cached identities are comparison keys only.
fn panel_relay(base: usize, flag: usize) -> Vec<u8> {
    let mut c = Code::new();
    let done = c.label();
    c.bytes.extend([0x48, 0x89, 0xf1]);
    emit_mov_rax_imm64(&mut c.bytes, (base + PANEL_SYNC) as u64);
    c.bytes.extend([0xff, 0xd0]);
    let again = c.label();
    let next = c.label();
    let matched = c.label();
    emit_mov_rax_imm64(&mut c.bytes, flag as u64);
    c.bytes.extend([0x0f, 0xb6, 0x48, 2, 0x48, 0x83, 0xc0, 16]); // count and triples
    c.bind(again);
    c.bytes.extend([0x85, 0xc9]);
    c.je(done);
    c.bytes.extend([0x48, 0x39, 0x30]);
    c.jne(next);
    c.bytes.extend([0x48, 0x8b, 0x16, 0x48, 0x39, 0x50, 8]);
    c.jne(next);
    c.bytes
        .extend([0x48, 0x8b, 0x56, 0x70, 0x48, 0x39, 0x50, 16]);
    c.je(matched);
    c.bind(next);
    c.bytes.extend([0x48, 0x83, 0xc0, 32, 0xff, 0xc9]);
    c.jne(again);
    c.je(done);
    c.bind(matched);
    c.bytes.extend([0x49, 0x89, 0xc2]); // preserve matched slot in r10 through guards
    c.bytes.extend([0x80, 0xbe, 0x55, 1, 0, 0, 1]);
    c.jne(done);
    gameplay_guards(&mut c, base, flag, done);
    c.bytes.extend([0x41, 0xc6, 0x42, 24, 1]); // sync reached for this identity
    c.bytes
        .extend([0x48, 0x8d, 0x8e, 0xc8, 0, 0, 0, 0x31, 0xd2]);
    emit_mov_rax_imm64(&mut c.bytes, (base + SET_PROXY) as u64);
    c.bytes.extend([0xff, 0xd0, 0x83, 0x8e, 0x4c, 1, 0, 0, 1]); // dirty |= 1
    emit_mov_rax_imm64(&mut c.bytes, flag as u64);
    c.bytes.extend([0xc6, 0x40, 1, 1]);
    c.bind(done);
    emit_mov_rax_imm64(&mut c.bytes, (base + PANEL_WORD + 8) as u64);
    emit_jmp_rax(&mut c.bytes);
    c.finish()
}

const LIMIT: usize = 96;
const LINKS: [usize; 4] = [0x1e0, 0x2c8, 0x2d0, 0x2d8];
const BOUNDS: &[u8] = &[
    0xc5, 0xfb, 0x10, 0x81, 0x20, 1, 0, 0, 0xc5, 0xfb, 0x11, 2, 0xc5, 0xfb, 0x10, 0x81, 0x18, 1, 0,
    0, 0xc4, 0xc1, 0x7b, 0x11, 0, 0xc3,
];

#[derive(Default, Copy, Clone)]
struct Widget {
    addr: usize,
    vt: usize,
    parent: usize,
    depth: i8,
    via: usize,
    local: u8,
    effective: u8,
    rect: [f32; 4],
    count: u32,
    list: usize,
    proxy: bool,
    flags: u32,
    link: u8,
    target: bool,
    synced: bool,
}

fn field<T: Copy>(p: usize, offset: usize) -> Option<T> {
    if !crate::player::plausible_ptr(p) {
        return None;
    }
    unsafe { crate::player::safe_read(p.checked_add(offset)?) }
}

fn widget(addr: usize, base: usize, depth: i8, via: usize) -> Option<Widget> {
    // Read one coherent copy of the common layout. Only follow child slots
    // whose reverse link also points at this exact object.
    let bytes = field::<[u8; 0x178]>(addr, 0)?;
    let q = |i: usize| usize::from_le_bytes(bytes[i..i + 8].try_into().unwrap());
    let vt = q(0);
    if !(0x5f41000..0x67e2000).contains(&vt.checked_sub(base)?)
        || bytes[0x154] > 1
        || bytes[0x155] > 1
    {
        return None;
    }
    let proxy = q(0xd0);
    let handle = field::<usize>(proxy, 0x40).unwrap_or_default();
    let pair = |i| {
        let a = q(i);
        [f32::from_bits(a as u32), f32::from_bits((a >> 32) as u32)]
    };
    let [x, y] = pair(0x120);
    let [w, h] = pair(0x118);
    Some(Widget {
        addr,
        vt,
        parent: q(0x70),
        depth,
        via,
        local: bytes[0x154],
        effective: bytes[0x155],
        rect: [x, y, w, h],
        count: (q(0x168) >> 32) as u32,
        list: q(0x170),
        flags: q(0x148) as u32,
        proxy: field::<i32>(handle, 8).is_some_and(|n| n > 0)
            && field::<usize>(proxy, 0x38).is_some_and(|p| p != 0),
        ..Widget::default()
    })
}

// The minimap group is the topmost ancestor that still has exactly the
// controller's bounds. It also owns the blurred panel and the corner icon.
// The size cap keeps a full-screen HUD layer from ever counting as the group.
fn group_index(ancestors: &[Widget]) -> usize {
    let r = ancestors[0].rect;
    if !(r[2] > 0. && r[2] < 1920. && r[3] > 0. && r[3] < 1080.) {
        return 0;
    }
    ancestors.iter().take_while(|a| a.rect == r).count() - 1
}

fn snapshot(root: usize, base: usize, rows: &mut [Widget; LIMIT]) -> usize {
    let Some(controller) = widget(root, base, 0, 0) else {
        return 0;
    };
    if controller.vt != base + MAP_WIDGET {
        return 0;
    }
    let links = LINKS.map(|offset| field::<usize>(root, offset).unwrap_or_default());
    rows[0] = controller;
    let mut n = 1;
    for level in 1..=4 {
        let p = rows[n - 1].parent;
        if rows[..n].iter().any(|r| r.addr == p) {
            break;
        }
        let Some(row) = widget(p, base, -level, n - 1) else {
            break;
        };
        rows[n] = row;
        n += 1;
    }
    let ancestors = n;
    let group = group_index(&rows[..n]);

    // Breadth first from the controller and each ancestor, depth three
    // below each branch. A second budget bounds corrupt or sparse arrays.
    let mut budget = LIMIT * 4;
    for i in 0..LIMIT {
        if i >= n || n == LIMIT {
            break;
        }
        let r = rows[i];
        if r.depth >= 3 || r.count > 4096 || r.list == 0 {
            continue;
        }
        for j in 0..r.count as usize {
            if n == LIMIT || budget == 0 {
                break;
            }
            budget -= 1;
            let Some(p) = field::<usize>(r.list, j * 8) else {
                break;
            };
            if p == 0 || rows[..n].iter().any(|v| v.addr == p) {
                continue;
            }
            let Some(row) = widget(p, base, r.depth.max(0) + 1, i) else {
                continue;
            };
            if row.parent == r.addr {
                rows[n] = row;
                n += 1;
            }
        }
    }
    for i in 0..n {
        let r = rows[i];
        let mut branch = i;
        while branch >= ancestors {
            branch = rows[branch].via;
        }
        let link = links
            .iter()
            .enumerate()
            .fold(0, |bits, (j, p)| bits | (u8::from(*p == r.addr) << j));
        rows[i].link = link;
        // The image has a dedicated setter; the rest of the group goes with it.
        rows[i].target = link & 1 == 0 && r.parent != 0 && r.flags & 1 == 0 && branch <= group;
    }
    n
}

struct Report {
    rows: Box<[Widget; LIMIT]>,
    count: usize,
    base: usize,
}
static REPORT: Mutex<Option<Report>> = Mutex::new(None);
static SWITCH: AtomicBool = AtomicBool::new(false);
static REQUEST: AtomicBool = AtomicBool::new(false);

fn log_report() {
    let Some(report) = REPORT.lock().unwrap_or_else(|e| e.into_inner()).take() else {
        return;
    };
    let rows = &report.rows[..report.count];
    for (i, r) in rows.iter().enumerate() {
        let relation = match r.depth {
            0 => "controller",
            ..=-1 => "parent",
            1 if r.via != 0 => "sibling",
            _ => "child",
        };
        let parent = rows
            .iter()
            .position(|v| v.addr == r.parent)
            .map_or(-1, |i| i as i32);
        log(format!(
            "hud: radar_widget id={i} rel={relation} depth={} parent={parent} via={} vt=0x{:08X} local={} effective={} xywh={:.2?} children={} proxy={} flags={:x} links={:x} target={} synced={}",
            r.depth,
            r.via,
            r.vt - report.base,
            r.local,
            r.effective,
            r.rect,
            r.count,
            r.proxy,
            r.flags,
            r.link,
            r.target,
            r.synced
        ));
    }
}

// UI thread only. The panel relay compares identity triples, never
// dereferences an address saved on an earlier frame. Rebuild on replacement
// and periodically for late layout changes. Logging runs on the tick thread.
unsafe extern "system" fn refresh(root: usize, base: usize, panel: usize, flag: usize) {
    unsafe {
        let last = (flag + 16) as *mut usize;
        let age = (flag + 24) as *mut u8;
        let delay = (flag + 25) as *mut u8;
        if !SWITCH.load(Ordering::Acquire) {
            *delay = 0;
        } else if REQUEST.swap(false, Ordering::AcqRel) {
            *delay = 4;
        }
        let report = *delay == 1;
        *delay = (*delay).saturating_sub(1);
        if *last == root && *age > 0 && !report {
            *age -= 1;
            return;
        }
        // Heap, not stack: this runs on a game thread of unknown stack size.
        let Ok(mut rows) = Box::<[Widget; LIMIT]>::try_from(vec![Widget::default(); LIMIT]) else {
            return;
        };
        let n = snapshot(root, base, &mut rows);
        if n == 0 {
            if report {
                *delay = 1;
            }
            return;
        }
        let count = AtomicU8::from_ptr((panel + 2) as *mut u8);
        if report {
            for j in 0..count.load(Ordering::Acquire) as usize {
                let key = panel + 16 + j * 32;
                if read_flag(key + 24) != 0 {
                    let id = (key as *const [usize; 3]).read();
                    if let Some(row) = rows[..n]
                        .iter_mut()
                        .find(|r| [r.addr, r.vt, r.parent] == id)
                    {
                        row.synced = true;
                    }
                }
            }
            if let Ok(mut out) = REPORT.try_lock() {
                *out = Some(Report {
                    rows: rows.clone(),
                    count: n,
                    base,
                })
            } else {
                *delay = 1;
            }
            // The diagnostic never schedules a visibility change.
            if *last == root && *age > 0 {
                return;
            }
        }
        *last = root;
        *age = 59;
        let dirty: unsafe extern "system" fn(usize, u32) = std::mem::transmute(base + DIRTY);
        count.store(0, Ordering::Release);
        let mut k = 0;
        for r in rows[..n].iter().filter(|r| r.target) {
            let slot = (panel + 16 + k * 32) as *mut usize;
            for (j, key) in [r.addr, r.vt, r.parent].into_iter().enumerate() {
                std::sync::atomic::AtomicUsize::from_ptr(slot.add(j)).store(key, Ordering::Relaxed);
            }
            write_flag(slot as usize + 24, 0);
            k += 1;
        }
        count.store(k as u8, Ordering::Release);
        for r in rows[..n].iter().filter(|r| r.target && r.effective == 1) {
            dirty(r.addr, 1);
        }
    }
}

// Gate lives in the permanent relay. Disarm waits for the callback to
// return into relay memory before allowing DLL unload.
fn emit_refresh(c: &mut Code, base: usize, flag: usize, panel: usize) {
    let skip = c.label();
    emit_mov_rax_imm64(&mut c.bytes, flag as u64);
    c.bytes.extend([
        0x49, 0x89, 0xc1, 0xb0, 1, 0xb2, 2, 0xf0, 0x41, 0x0f, 0xb0, 0x51, 8,
    ]); // r9=flag, cmpxchg [r9+8],dl
    c.jne(skip);
    c.bytes.extend([0x48, 0x89, 0xf1, 0x48, 0xba]);
    c.bytes.extend(base.to_le_bytes());
    c.bytes.extend([0x49, 0xb8]);
    c.bytes.extend(panel.to_le_bytes());
    emit_mov_rax_imm64(&mut c.bytes, refresh as *const () as u64);
    c.bytes
        .extend([0x48, 0x83, 0xec, 0x20, 0xff, 0xd0, 0x48, 0x83, 0xc4, 0x20]); // Win64 home space
    emit_mov_rax_imm64(&mut c.bytes, flag as u64);
    c.bytes.extend([0xc6, 0x40, 8, 1]);
    c.bind(skip);
    c.bytes.extend_from_slice(&MAP_SITE[2..9]);
}

// Re-enter the game's existing setter call with DL=false. It updates the
// image's local visibility, propagates effective visibility to children and
// schedules UI sync. No foreign call frame, retained pointers on the setter path.
fn map_relay(base: usize, flag: usize, panel: usize) -> Vec<u8> {
    let mut c = Code::new();
    let stock = c.label();
    let done = c.label();
    let hidden = c.label();
    c.bytes.extend_from_slice(&MAP_SITE[2..9]); // mov rcx,[rsi+1e0] (image)
    emit_mov_rax_imm64(&mut c.bytes, (base + MAP_WIDGET) as u64);
    c.bytes.extend([0x48, 0x39, 0x06]); // cmp [rsi],rax (controller vtable)
    c.jne(stock);
    gameplay_guards(&mut c, base, flag, stock);
    emit_refresh(&mut c, base, flag, panel);
    // The title checks for a bound image before entering this block.
    // Read the two live booleans separately from our own request flag.
    emit_mov_rax_imm64(&mut c.bytes, flag as u64);
    c.bytes.extend([0x0f, 0xb7, 0x91, 0x54, 1, 0, 0]); // movzx edx,word [rcx+154]
    c.bytes.extend([0x66, 0x89, 0x50, 4]); // local, effective at last visit
    c.bytes.extend([0xc6, 0x40, 1, 1]); // gameplay image reached
    c.bytes.extend([0x85, 0xd2]); // both flags already clear?
    c.je(hidden);
    c.bytes.extend([0x84, 0xd2]); // local flag already clear?
    c.je(done);
    c.bytes.extend([0xc6, 0x40, 2, 1, 0x31, 0xd2]); // requested, xor edx,edx
    emit_mov_rax_imm64(&mut c.bytes, (base + IMAGE_SET) as u64);
    emit_jmp_rax(&mut c.bytes);
    c.bind(hidden);
    c.bytes.extend([0x80, 0x78, 2, 0]); // only count readback after a request
    c.je(done);
    c.bytes.extend([0xc6, 0x40, 3, 1]);
    c.bind(done);
    emit_mov_rax_imm64(&mut c.bytes, (base + IMAGE_DONE) as u64);
    emit_jmp_rax(&mut c.bytes);
    c.bind(stock);
    emit_mov_rax_imm64(&mut c.bytes, (base + IMAGE_CHECK) as u64);
    emit_jmp_rax(&mut c.bytes);
    c.finish()
}

fn image_patch(word: usize, relay: usize) -> Result<[u8; 8], &'static str> {
    let mut patch = MAP_ORIGINAL8;
    let rel = i32::try_from(relay as i64 - (word + 7) as i64).map_err(|_| "rel32_range")?;
    patch[2] = 0xe9;
    patch[3..7].copy_from_slice(&rel.to_le_bytes());
    // Offset 7 and the following untouched byte are unreachable MOV tails.
    Ok(patch)
}

// ---------------------------------------------------------------------------
// Install / restore plumbing.
// ---------------------------------------------------------------------------

/// Relay pages are 4 KiB; the skip flag sits near the end, clear of code.
const RELAY_PAGE: usize = 0x1000;
const RELAY_FLAG_OFFSET: usize = 0xF00;

#[derive(Clone, Copy)]
struct Readback {
    rva: usize,
    hidden_before: u8,
    hidden_after: u8,
    skip_before: u8,
    skip_after: u8,
}

struct HookSlot {
    installed: bool,
    relay: usize,
    flag: usize,
    patch: [u8; 8],
    original: [u8; 8],
    readback: Option<Readback>,
}

impl HookSlot {
    fn new(original: [u8; 8]) -> Self {
        Self {
            installed: false,
            relay: 0,
            flag: 0,
            patch: [0; 8],
            original,
            readback: None,
        }
    }
}

struct State {
    base: usize,
    image_size: usize,
    hud: HookSlot,
    map: HookSlot,
    panel: HookSlot,
}

impl State {
    fn new() -> Self {
        Self {
            base: 0,
            image_size: 0,
            hud: HookSlot::new(HUD_ORIGINAL8),
            map: HookSlot::new(MAP_ORIGINAL8),
            panel: HookSlot::new(PANEL_ORIGINAL),
        }
    }
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let state = guard.get_or_insert_with(State::new);
    f(state)
}

fn verify_file_sig(
    base: usize,
    image_size: usize,
    rva: usize,
    expected: &[u8],
) -> Result<(), &'static str> {
    const TEXT_RVA_START: usize = 0x1000;
    const TEXT_FILE_DELTA: usize = 0xC00;
    if base == 0 || rva < TEXT_RVA_START {
        return Err("image_range");
    }
    if rva
        .checked_add(expected.len())
        .is_none_or(|end| end > image_size)
    {
        return Err("image_range");
    }
    let mut path = [0u16; 4096];
    let len = unsafe { GetModuleFileNameW(Some(HMODULE(base as _)), &mut path) } as usize;
    if len == 0 || len >= path.len() {
        return Err("module_path");
    }
    let path = OsString::from_wide(&path[..len]);
    let mut file = std::fs::File::open(path).map_err(|_| "file_open")?;
    file.seek(SeekFrom::Start((rva - TEXT_FILE_DELTA) as u64))
        .map_err(|_| "file_seek")?;
    let mut actual = vec![0u8; expected.len()];
    file.read_exact(&mut actual).map_err(|_| "file_read")?;
    if actual != expected {
        return Err("file_mismatch");
    }
    Ok(())
}

fn read8(addr: usize) -> [u8; 8] {
    let mut out = [0u8; 8];
    unsafe {
        for (i, b) in out.iter_mut().enumerate() {
            *b = ((addr + i) as *const u8).read_volatile();
        }
    }
    out
}

fn write8(addr: usize, bytes: [u8; 8]) -> Result<(), &'static str> {
    let mut old = 0u32;
    unsafe {
        if VirtualProtect(addr as *mut c_void, 8, 0x40, &mut old) == 0 {
            return Err("virtual_protect");
        }
        // The site is 8-byte aligned; one atomic 8-byte store swaps the patch.
        (addr as *mut u64).write_volatile(u64::from_le_bytes(bytes));
        let flushed = FlushInstructionCache(-1isize as *mut c_void, addr as *const c_void, 8);
        let restored = VirtualProtect(addr as *mut c_void, 8, old, &mut 0u32);
        if flushed == 0 {
            return Err("flush_instruction_cache");
        }
        if restored == 0 {
            return Err("virtual_protect_restore");
        }
    }
    Ok(())
}

fn read_flag(flag: usize) -> u8 {
    if flag == 0 {
        0
    } else {
        unsafe { (flag as *const u8).read_volatile() }
    }
}

fn write_flag(flag: usize, value: u8) {
    if flag != 0 {
        unsafe { (flag as *mut u8).write_volatile(value) };
    }
}

fn alloc_near(base: usize, size: usize) -> Result<usize, &'static str> {
    for delta in (0x1_0000..0x6000_0000usize).step_by(0x1_0000) {
        for candidate in [base.checked_sub(delta), base.checked_add(delta)]
            .into_iter()
            .flatten()
        {
            if candidate < 0x1_0000 {
                continue;
            }
            let p = unsafe { VirtualAlloc(candidate as *mut c_void, size, 0x3000, 0x40) };
            if !p.is_null() {
                return Ok(p as usize);
            }
        }
    }
    Err("relay_allocation")
}

fn make_patch(
    original: &[u8; 8],
    stolen: usize,
    site: usize,
    relay: usize,
) -> Result<[u8; 8], &'static str> {
    let rel = i32::try_from(relay as i64 - (site + 5) as i64).map_err(|_| "rel32_range")?;
    let mut patch = *original;
    patch[0] = 0xE9;
    patch[1..5].copy_from_slice(&rel.to_le_bytes());
    for b in &mut patch[5..stolen] {
        *b = 0x90;
    }
    Ok(patch)
}

fn install_slot(state: &mut State, rva: usize) -> Result<(), &'static str> {
    // ViceHook's optional unloadHandlerRegister is best-effort only; DllMain
    // detach also calls shutdown(), so the HUD hook installs without it.
    let base = state.base;
    if rva == HUD_RVA {
        verify_file_sig(base, state.image_size, rva, &HUD_PROLOGUE)?;
    }
    if rva == PANEL_WORD {
        for &(addr, sig) in PANEL_SIGS {
            verify_file_sig(base, state.image_size, addr, sig)?;
            if unsafe { std::slice::from_raw_parts((base + addr) as *const u8, sig.len()) } != sig {
                return Err("panel_runtime_mismatch");
            }
        }
    }
    let site = base + rva;
    if rva == IMAGE_WORD {
        verify_file_sig(base, state.image_size, MINIMAP_RVA, UI_SYNC)?;
        for (addr, sig) in [
            (rva, MAP_SITE),
            (
                0xb83ec0,
                &[
                    0x56, 0x48, 0x83, 0xec, 0x20, 0x48, 0x89, 0xce, 0xe8, 0x23, 0, 0, 0, 0x48,
                    0x83, 0xbe,
                ],
            ),
            (
                0xb844e0,
                &[
                    0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xec,
                    0xc0, 0, 0,
                ],
            ),
            (
                0xb85846,
                &[
                    0xe9, 0x57, 0xff, 0xff, 0xff, 0xb2, 1, 0xe8, 0x4e, 0xec, 0xff, 0xff, 0xe9,
                    0x5f, 0xff, 0xff, 0xff,
                ],
            ),
            (
                0xb844a0,
                &[
                    0x56, 0x48, 0x83, 0xec, 0x20, 0x38, 0x91, 0x54, 1, 0, 0, 0x75, 6, 0x48, 0x83,
                    0xc4, 0x20, 0x5e, 0xc3, 0x88, 0x91, 0x54, 1, 0, 0, 0xba, 0xa2, 6, 0xa8, 0xe1,
                    0x48, 0x89, 0xce, 0xe8, 0x3a, 0x0c, 0, 0, 0x48, 0x89, 0xf1, 0x48, 0x83, 0xc4,
                    0x20, 0x5e, 0xe9, 0xed, 0x59, 0xae, 0xff,
                ],
            ),
        ] {
            verify_file_sig(base, state.image_size, addr, sig)?;
            if unsafe { std::slice::from_raw_parts((base + addr) as *const u8, sig.len()) } != sig {
                return Err("ui_runtime_mismatch");
            }
        }
        for (offset, method) in [
            (0x48, 0x582ad20),
            (0x50, 0x5805550),
            (0xc8, 0xb83ec0),
            (0xf8, 0x591980),
            (0x360, 0xb844e0),
        ] {
            let addr = MAP_WIDGET + offset;
            if addr + 8 > state.image_size || read8(base + addr) != (base + method).to_le_bytes() {
                return Err("widget_vtable");
            }
        }
    }
    let panel_flag = state.panel.flag;
    let slot = if rva == HUD_RVA {
        &mut state.hud
    } else if rva == PANEL_WORD {
        &mut state.panel
    } else {
        &mut state.map
    };
    if slot.installed {
        return Err("previous_patch_still_installed");
    }
    if read8(site) != slot.original {
        return Err("runtime_mismatch");
    }
    // The second panel page holds at most 96 32-byte identity records.
    let relay = alloc_near(
        base,
        if rva == PANEL_WORD {
            RELAY_PAGE * 2
        } else {
            RELAY_PAGE
        },
    )?;
    let flag = relay + RELAY_FLAG_OFFSET;
    let code = if rva == HUD_RVA {
        build_hud_relay(base, site, HUD_STOLEN, flag)
    } else if rva == PANEL_WORD {
        panel_relay(base, flag)
    } else {
        map_relay(base, flag, panel_flag)
    };
    if code.len() >= RELAY_FLAG_OFFSET {
        return Err("relay_too_large");
    }
    unsafe {
        std::ptr::copy_nonoverlapping(code.as_ptr(), relay as *mut u8, code.len());
        (flag as *mut u8).write_volatile(0);
        if FlushInstructionCache(-1isize as *mut c_void, relay as *const c_void, code.len()) == 0 {
            return Err("relay_flush");
        }
    }
    let patch = if rva == IMAGE_WORD {
        image_patch(site, relay)?
    } else {
        make_patch(
            &slot.original,
            if rva == PANEL_WORD { 8 } else { HUD_STOLEN },
            site,
            relay,
        )?
    };
    let published = write8(site, patch);
    // Flush/protection restoration can fail after publication. Retain the
    // disabled relay for teardown if the jump reached the image.
    if published.is_err() && read8(site) != patch {
        return published;
    }
    slot.relay = relay;
    slot.flag = flag;
    slot.patch = patch;
    slot.installed = true;
    published
}

fn restore_slot(base: usize, rva: usize, slot: &mut HookSlot) -> Result<bool, &'static str> {
    if !slot.installed {
        return Ok(false);
    }
    write_flag(slot.flag, 0);
    if rva == IMAGE_WORD {
        let gate = unsafe { AtomicU8::from_ptr((slot.flag + 8) as *mut u8) };
        while gate.compare_exchange(1, 0, Ordering::AcqRel, Ordering::Acquire) == Err(2) {
            std::hint::spin_loop();
        }
    }
    let site = base + rva;
    if read8(site) != slot.patch {
        return Err("runtime_changed");
    }
    write8(site, slot.original)?;
    slot.installed = false;
    Ok(true)
}

fn unload_log_status(registered: bool) -> &'static str {
    if registered {
        "registered"
    } else {
        "unavailable fallback=dll_detach"
    }
}

pub(crate) fn init_fiber(vh: HMODULE, base: usize, image_size: usize) {
    with_state(|state| {
        state.base = base;
        state.image_size = image_size;
    });
    if INIT_DONE.swap(true, Ordering::AcqRel) {
        return;
    }
    let mut module = HMODULE::default();
    let mut unload_ok = false;
    unsafe {
        if let Some(register) = GetProcAddress(vh, s!("unloadHandlerRegister"))
            .map(|f| std::mem::transmute::<_, unsafe extern "C" fn(HMODULE, extern "C" fn())>(f))
            && GetModuleHandleExW(
                GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS
                    | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
                PCWSTR(unload as *const () as *const u16),
                &mut module,
            )
            .is_ok()
        {
            register(module, unload);
            unload_ok = true;
        }
    }
    log(format!(
        "hud: hide_game_hud init path={PATH} hud=true minimap=map-image unload={} result=ok",
        unload_log_status(unload_ok)
    ));
}

fn process_hud_want(state: &mut State, want_hidden: bool) {
    let before = if want_hidden { 0 } else { 1 };
    if want_hidden {
        match install_slot(state, HUD_RVA) {
            Ok(()) => {
                write_flag(state.hud.flag, 1);
                APPLIED_HUD.store(APPLIED_HIDDEN, Ordering::Release);
                log(format!(
                    "hud: hide_game_hud=on action=install rva=0x{HUD_RVA:08X} path={PATH} result=ok"
                ));
                state.hud.readback = Some(Readback {
                    rva: HUD_RVA,
                    hidden_before: before,
                    hidden_after: 1,
                    skip_before: 0,
                    skip_after: 1,
                });
            }
            Err(reason) => {
                APPLIED_HUD.store(APPLIED_HIDDEN, Ordering::Release);
                log(format!(
                    "hud: hide_game_hud=on action=install rva=0x{HUD_RVA:08X} path={PATH} result=skipped reason={reason}"
                ));
            }
        }
    } else {
        match restore_slot(state.base, HUD_RVA, &mut state.hud) {
            Ok(true) => {
                APPLIED_HUD.store(APPLIED_SHOWN, Ordering::Release);
                log(format!(
                    "hud: hide_game_hud=off action=restore rva=0x{HUD_RVA:08X} path={PATH} result=ok"
                ));
                state.hud.readback = Some(Readback {
                    rva: HUD_RVA,
                    hidden_before: before,
                    hidden_after: 0,
                    skip_before: 1,
                    skip_after: 0,
                });
            }
            Ok(false) => {
                APPLIED_HUD.store(APPLIED_SHOWN, Ordering::Release);
            }
            Err(reason) => {
                APPLIED_HUD.store(APPLIED_SHOWN, Ordering::Release);
                log(format!(
                    "hud: hide_game_hud=off action=restore rva=0x{HUD_RVA:08X} path={PATH} result=failed reason={reason}"
                ));
            }
        }
    }
}

fn process_minimap_want(state: &mut State, want_hidden: bool) {
    let was_installed = state.map.installed;
    let result = if want_hidden {
        let installed =
            install_slot(state, PANEL_WORD).and_then(|_| install_slot(state, IMAGE_WORD));
        if installed.is_ok() {
            write_flag(state.panel.flag, 1);
            write_flag(state.map.flag + 8, 1);
            write_flag(state.map.flag, 1);
        } else {
            restore_slot(state.base, IMAGE_WORD, &mut state.map)
                .and(restore_slot(state.base, PANEL_WORD, &mut state.panel))
                .unwrap_or_else(|e| {
                    log(format!("hud: minimap rollback failed {e}"));
                    false
                });
        }
        installed
    } else {
        restore_slot(state.base, IMAGE_WORD, &mut state.map)
            .and(restore_slot(state.base, PANEL_WORD, &mut state.panel))
            .map(|_| ())
    };
    APPLIED_MINIMAP.store(applied_state(want_hidden), Ordering::Release);
    let status = if want_hidden { "on" } else { "off" };
    let outcome = match result {
        Ok(()) => "ok".to_owned(),
        Err(e) => format!("failed reason={e}"),
    };
    let detail = if !want_hidden && was_installed {
        let f = state.map.flag;
        if read_flag(f + 1) == 0 {
            " image_seen=false".to_owned()
        } else {
            format!(
                " image_seen=true hide_requested={} hidden_readback={} last_local={} last_effective={} targets={} panel_proxy_hide={}",
                read_flag(f + 2) != 0,
                read_flag(f + 3) != 0,
                read_flag(f + 4),
                read_flag(f + 5),
                read_flag(state.panel.flag + 2),
                read_flag(state.panel.flag + 1) != 0
            )
        }
    } else {
        String::new()
    };
    log(format!(
        "hud: hide_minimap={status} path={MINIMAP_PATH} result={outcome}{detail}"
    ));
}

pub(crate) fn tick(base: usize) {
    if base == 0 {
        return;
    }
    log_report();
    let desired = DESIRED.load(Ordering::Acquire);
    with_state(|state| {
        if state.base == 0 {
            state.base = base;
        }
        if state.base != base {
            // The game image moved (unexpected in one process); do not touch
            // stale addresses from an older base.
            return;
        }

        // One-time readback line: log once on the tick after a HUD change.
        if let Some(rb) = state.hud.readback.take() {
            let hidden_next = u8::from(desired & HUD_HIDDEN_BIT != 0);
            let skip_next = read_flag(state.hud.flag);
            log(format!(
                "hud: hide_game_hud={} rva=0x{:08X} path={PATH} result=readback hidden_before={} hidden_after={} hidden_next={hidden_next} skip_before={} skip_after={} skip_next={skip_next}",
                if rb.hidden_after != 0 { "on" } else { "off" },
                rb.rva,
                rb.hidden_before,
                rb.hidden_after,
                rb.skip_before,
                rb.skip_after
            ));
        }

        let applied_minimap = APPLIED_MINIMAP.load(Ordering::Acquire);
        let (hud_due, minimap_due) = pending_calls(
            desired,
            APPLIED_HUD.load(Ordering::Acquire),
            applied_minimap,
        );
        if !hud_due && !minimap_due {
            return;
        }
        if hud_due {
            let want = desired & HUD_HIDDEN_BIT != 0;
            process_hud_want(state, want);
        }
        if minimap_due {
            let want = desired & MINIMAP_HIDDEN_BIT != 0;
            process_minimap_want(state, want);
        }
    });
}

pub(crate) fn shutdown() {
    SWITCH.store(false, Ordering::Release);
    REQUEST.store(false, Ordering::Release);
    DESIRED.store(0, Ordering::Release);
    with_state(|state| {
        if state.base == 0 {
            APPLIED_HUD.store(APPLIED_SHOWN, Ordering::Release);
            APPLIED_MINIMAP.store(APPLIED_SHOWN, Ordering::Release);
            return;
        }
        match restore_slot(state.base, HUD_RVA, &mut state.hud) {
            Ok(true) => {
                APPLIED_HUD.store(APPLIED_SHOWN, Ordering::Release);
                log(format!(
                    "hud: hide_game_hud=off action=restore rva=0x{HUD_RVA:08X} path={PATH} result=ok reason=unload"
                ));
            }
            Ok(false) => {
                APPLIED_HUD.store(APPLIED_SHOWN, Ordering::Release);
            }
            Err(reason) => {
                log(format!(
                    "hud: hide_game_hud=off action=restore rva=0x{HUD_RVA:08X} path={PATH} result=failed reason={reason} context=unload"
                ));
            }
        }
        if state.map.installed || state.panel.installed {
            process_minimap_want(state, false);
        }
        APPLIED_HUD.store(APPLIED_SHOWN, Ordering::Release);
        APPLIED_MINIMAP.store(APPLIED_SHOWN, Ordering::Release);
    });
}

extern "C" fn unload() {
    shutdown();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hud_relay_stub_embeds_original_prologue_guards_and_flag() {
        let flag = 0x1000_0F00usize;
        let base = 0x1400_0000usize;
        let hud = build_hud_relay(base, base + HUD_RVA, HUD_STOLEN, flag);
        assert!(hud.windows(7).any(|w| w == &HUD_ORIGINAL8[..7]));
        assert!(hud.windows(2).any(|w| w == [0xFF, 0xE0]));
        assert!(hud.len() < RELAY_FLAG_OFFSET);
        for rva in [
            RVA_FRONTEND_ACTIVE,
            RVA_USER_PAUSE,
            RVA_MENU_PAUSE,
            RVA_SYSTEM_PAUSE,
            RVA_PAUSE_REQUEST,
            RVA_USER_PAUSE_SET,
            RVA_USER_PAUSE_CLEAR,
            RVA_EXTRA_PAUSE,
            RVA_MODAL_MANAGER_PTR,
        ] {
            let addr = (base + rva) as u64;
            assert!(
                hud.windows(8).any(|w| w == addr.to_le_bytes()),
                "guard rva {rva:#x} missing from HUD relay"
            );
        }
    }

    #[test]
    fn image_patch_preserves_branch_and_both_entries() {
        let word = 0x140000000 + IMAGE_WORD;
        assert_eq!(word % 8, 0);
        assert_eq!(MAP_ORIGINAL8, MAP_SITE[..8]);
        for target in [word - 0x1234, word + 0x5000] {
            let code = image_patch(word, target).unwrap();
            assert_eq!(code[..3], [0x74, 0x49, 0xe9]);
            let delta = i32::from_le_bytes(code[3..7].try_into().unwrap());
            assert_eq!((word + 7) as i64 + delta as i64, target as i64);
            assert_eq!(code[7], MAP_ORIGINAL8[7]);
        }
        assert!(image_patch(word, word + 0x90000000).is_err());
    }

    #[test]
    fn radar_layout_signatures_match_field_offsets() {
        assert_eq!(BOUNDS[4..8], 0x120u32.to_le_bytes());
        assert_eq!(BOUNDS[16..20], 0x118u32.to_le_bytes());
        for (i, offset) in LINKS[1..].iter().enumerate() {
            assert_eq!(PANEL_SIGS[5 + i].1[3..], (*offset as u32).to_le_bytes());
        }
    }

    #[test]
    fn snapshot_checks_reverse_links_caps_depth_and_tags_image() {
        let base = 0x140000000usize;
        let mut nodes = [[0usize; 96]; 6];
        let ptrs = nodes.each_ref().map(|r| r.as_ptr() as usize);
        let edges = [[ptrs[1], ptrs[5]], [ptrs[2], 0], [ptrs[3], 0], [ptrs[4], 0]];
        for (i, node) in nodes.iter_mut().enumerate() {
            node[0] = base + MAP_WIDGET;
            if i > 0 {
                node[0x70 / 8] = ptrs[i - 1];
            }
            if i < 4 {
                node[0x168 / 8] = 2 << 32;
                node[0x170 / 8] = edges[i].as_ptr() as usize;
            }
        }
        nodes[0][0x1e0 / 8] = ptrs[1];
        std::hint::black_box(&nodes);
        let mut rows = [Widget::default(); LIMIT];
        assert_eq!(snapshot(ptrs[0], base, &mut rows), 4);
        assert_eq!(rows[1].link, 1);
        assert!(!rows[1].target);
        assert!(rows[3].target);
        assert_eq!(rows[3].depth, 3);
        assert_eq!(field::<usize>(usize::MAX, 8), None);
    }

    #[test]
    fn group_stops_at_the_first_ancestor_with_other_bounds() {
        let row = |rect| Widget { rect, ..Widget::default() };
        let map = [-16., 1688., 764., 496.];
        let full = [0., 0., 3840., 2160.];
        // Layout logged in game: controller, two equal parents, then the HUD corner.
        assert_eq!(group_index(&[map, map, map, [64., 1752., 684., 352.]].map(row)), 2);
        assert_eq!(group_index(&[map, full].map(row)), 0);
        assert_eq!(group_index(&[full, full].map(row)), 0);
        assert_eq!(group_index(&[[0.; 4], [0.; 4]].map(row)), 0);
    }

    #[test]
    fn snapshot_targets_siblings_in_the_group_but_not_beyond_it() {
        let base = 0x140000000usize;
        // 0 corner, 1 group, 2 controller, 3 image, 4 panel, 5 other corner item
        let mut nodes = [[0usize; 96]; 6];
        let ptrs = nodes.each_ref().map(|r| r.as_ptr() as usize);
        let edges = [[ptrs[1], ptrs[5]], [ptrs[2], ptrs[4]], [ptrs[3], 0]];
        let pair = |a: f32, b: f32| a.to_bits() as usize | ((b.to_bits() as usize) << 32);
        for (i, parent) in [None, Some(0), Some(1), Some(2), Some(1), Some(0)].iter().enumerate() {
            nodes[i][0] = base + MAP_WIDGET;
            nodes[i][0x70 / 8] = parent.map_or(0, |p| ptrs[p]);
            if i < 3 {
                nodes[i][0x168 / 8] = 2 << 32;
                nodes[i][0x170 / 8] = edges[i].as_ptr() as usize;
            }
            if i == 1 || i == 2 {
                nodes[i][0x118 / 8] = pair(764., 496.);
                nodes[i][0x120 / 8] = pair(-16., 1688.);
            }
        }
        nodes[2][0x1e0 / 8] = ptrs[3];
        std::hint::black_box(&nodes);
        let mut rows = [Widget::default(); LIMIT];
        let n = snapshot(ptrs[2], base, &mut rows);
        let target = |i: usize| rows[..n].iter().find(|r| r.addr == ptrs[i]).unwrap().target;
        assert!(target(4) && target(1));
        assert!(!target(0) && !target(3) && !target(5));
    }

    #[test]
    fn panel_patch_replaces_exactly_the_stock_sync_call_and_argument() {
        assert_eq!(PANEL_WORD % 8, 0);
        assert_eq!(PANEL_SIGS[0].0, PANEL_WORD);
        assert_eq!(PANEL_SIGS[0].1[..8], PANEL_ORIGINAL);
        assert_eq!(
            PANEL_WORD + 8 + u32::from_le_bytes(PANEL_ORIGINAL[4..].try_into().unwrap()) as usize,
            PANEL_SYNC
        );
        let patch = make_patch(&PANEL_ORIGINAL, 8, PANEL_WORD, PANEL_WORD + 0x100).unwrap();
        assert_eq!(patch, [0xe9, 0xfb, 0, 0, 0, 0x90, 0x90, 0x90]);
    }

    // Exercise the emitted relay with the title's RSI controller input,
    // a separate texture node and mock stock/check/set continuations.
    #[test]
    #[cfg(target_arch = "x86_64")]
    fn image_relay_hides_then_reads_back_and_restores_only_gameplay_radar() {
        unsafe extern "system" {
            fn VirtualFree(addr: *mut c_void, len: usize, ty: u32) -> i32;
        }
        let base = 0x140000000usize;
        let mut storage = [0usize; 4];
        let flags =
            unsafe { std::slice::from_raw_parts_mut(storage.as_mut_ptr().cast::<u8>(), 32) };
        flags[0] = 1;
        flags[8] = 1;
        // First call exercises the callback gate and fast path with no game calls.
        flags[24] = 20;
        let mut pause = 0u8;
        let zero = 0u64;
        let mut node = [0usize; 64];
        node[0] = base + MAP_WIDGET;
        flags[16..24].copy_from_slice(&(node.as_ptr() as usize).to_le_bytes());
        let mut sibling = [0usize; 64];
        sibling[0x70 / 8] = node.as_ptr() as usize;
        sibling[0x150 / 8] = 1 << 40;
        let mut image = [0u8; 0x160];
        let children = [0, sibling.as_ptr() as usize, image.as_ptr() as usize];
        node[0x168 / 8] = 3 << 32;
        node[0x170 / 8] = children.as_ptr() as usize;
        node[0x1e0 / 8] = image.as_mut_ptr() as usize;
        let page = unsafe { VirtualAlloc(std::ptr::null_mut(), RELAY_PAGE, 0x3000, 0x40) } as usize;
        assert_ne!(page, 0);
        let mut code = vec![0x56, 0x48, 0x89, 0xce]; // push rsi; mov rsi,rcx
        let mut panel_flags = [0u8; 48];
        panel_flags[0] = 1;
        panel_flags[2] = 1;
        panel_flags[16..24].copy_from_slice(&(sibling.as_ptr() as usize).to_le_bytes());
        panel_flags[32..40].copy_from_slice(&(node.as_ptr() as usize).to_le_bytes());
        let mut relay = map_relay(
            base,
            flags.as_mut_ptr() as usize,
            panel_flags.as_ptr() as usize,
        );
        let split = relay.len();

        relay.extend([0x56, 0x48, 0x89, 0xce, 0x48, 0x83, 0xec, 0x20]);
        relay.extend(panel_relay(base, panel_flags.as_mut_ptr() as usize));
        let mut redirect = |rva: usize, to: usize| {
            let mut found = false;
            for i in 0..=relay.len() - 8 {
                if relay[i..i + 8] == (base + rva).to_le_bytes() {
                    relay[i..i + 8].copy_from_slice(&to.to_le_bytes());
                    found = true;
                }
            }
            assert!(found);
        };
        for rva in [
            RVA_FRONTEND_ACTIVE,
            RVA_USER_PAUSE,
            RVA_SYSTEM_PAUSE,
            RVA_PAUSE_REQUEST,
            RVA_USER_PAUSE_SET,
            RVA_USER_PAUSE_CLEAR,
            RVA_EXTRA_PAUSE,
            RVA_MODAL_MANAGER_PTR,
        ] {
            redirect(rva, &zero as *const u64 as usize);
        }
        redirect(RVA_MENU_PAUSE, &mut pause as *mut u8 as usize);

        redirect(PANEL_SYNC, page + 1160);
        redirect(SET_PROXY, page + 1184);
        redirect(PANEL_WORD + 8, page + 1200);
        redirect(IMAGE_CHECK, page + 1024);
        redirect(IMAGE_SET, page + 1056);
        redirect(IMAGE_DONE, page + 1088);
        let panel = relay.split_off(split);
        // Fall through the original JE, then exercise the taken JE on the
        // alternative entry below. Both paths lead to the same patched MOV.
        code.extend([0x48, 0x85, 0xc9, 0x90]); // test rcx,rcx (non-null)
        code.extend(image_patch(page + 8, page + 96).unwrap());
        code.resize(83, 0xcc); // word+2+0x49
        code.extend([0xeb, 0xb5]); // back to word+2
        code.resize(96, 0xcc);
        code.extend(relay);
        assert!(code.len() < 1024);
        code.resize(1024, 0xcc);
        // Original show decision. If effective=0, set DL=1 and enter setter.
        code.extend([0x80, 0xb9, 0x55, 1, 0, 0, 0, 0x75, 55, 0xb2, 1, 0xeb, 19]);
        code.resize(1056, 0xcc);
        code.extend([
            0x88, 0x91, 0x54, 1, 0, 0, 0x88, 0x91, 0x55, 1, 0, 0, 0x5e, 0xc3,
        ]);
        code.resize(1088, 0xcc);
        code.extend([0x5e, 0xc3]);
        code.resize(1160, 0xcc);
        // Stock sync shows proxy and clears dirty.
        code.extend([
            0xc6, 0x81, 0xc8, 0, 0, 0, 1, 0xc6, 0x81, 0x4c, 1, 0, 0, 0, 0xc3,
        ]);
        code.resize(1184, 0xcc);
        code.extend([0x88, 0x11, 0xc3]);
        code.resize(1200, 0xcc);
        code.extend([0x48, 0x83, 0xc4, 0x20, 0x5e, 0xc3]);
        code.resize(1280, 0xcc);
        code.extend(panel);
        unsafe {
            std::ptr::copy_nonoverlapping(code.as_ptr(), page as *mut u8, code.len());
            assert_ne!(
                FlushInstructionCache(-1isize as *mut _, page as *const _, code.len()),
                0
            );
            let run: unsafe extern "system" fn(*const usize) = std::mem::transmute(page);
            let visible = 0x154..0x156;
            run(node.as_ptr());
            assert_eq!(flags[8], 1);
            assert_eq!(flags[24], 19);
            let sync: unsafe extern "system" fn(*mut usize) = std::mem::transmute(page + 1280);
            sync(sibling.as_mut_ptr());
            assert_eq!(sibling[0xc8 / 8], 0);
            assert_eq!(sibling[0x148 / 8] >> 32, 1);
            assert_eq!(panel_flags[1], 1);
            assert_eq!(panel_flags[40], 1);
            assert_eq!(flags[..6], [1, 1, 0, 0, 0, 0]); // no false success on an initially hidden image
            image[visible.clone()].fill(1);
            // Change the test to xor eax,eax; nop so JE is taken, then
            // re-enter at the same address as the game's rebind edge.
            std::ptr::copy_nonoverlapping([0x31u8, 0xc0, 0x90].as_ptr(), (page + 4) as *mut u8, 3);
            assert_ne!(
                FlushInstructionCache(-1isize as *mut _, page as *const _, code.len()),
                0
            );
            run(node.as_ptr());
            assert_eq!(flags[..6], [1, 1, 1, 0, 1, 1]);
            assert_eq!(image[visible.clone()], [0, 0]);
            run(node.as_ptr());
            assert_eq!(flags[..6], [1, 1, 1, 1, 0, 0]);
            std::ptr::write_volatile(&mut pause, 1);
            sync(sibling.as_mut_ptr());
            assert_eq!(sibling[0xc8 / 8], 1);
            assert_eq!(sibling[0x148 / 8] >> 32, 0);
            run(node.as_ptr());
            assert_eq!(image[visible.clone()], [1, 1]);
            std::ptr::write_volatile(&mut pause, 0);
            run(node.as_ptr());
            assert_eq!(image[visible.clone()], [0, 0]);
            std::ptr::write_volatile(&mut flags[0], 0);
            run(node.as_ptr());
            assert_eq!(image[visible.clone()], [1, 1]);
            std::ptr::write_volatile(&mut flags[0], 1);
            std::ptr::write_volatile(&mut panel_flags[0], 0);
            sync(sibling.as_mut_ptr());
            assert_eq!(sibling[0xc8 / 8], 1);
            std::ptr::write_volatile(&mut panel_flags[0], 1);
            node[0] = base + 0x0619_e740;
            sibling[0] = 42; // reused address, different vtable
            sync(sibling.as_mut_ptr());
            assert_eq!(sibling[0xc8 / 8], 1);
            run(node.as_ptr());
            assert_eq!(image[visible], [1, 1]);
            assert_ne!(VirtualFree(page as *mut _, 0, 0x8000), 0);
        }
    }

    #[test]
    fn unload_registration_is_best_effort_and_shutdown_is_safe_idempotent() {
        assert_eq!(unload_log_status(true), "registered");
        assert_eq!(unload_log_status(false), "unavailable fallback=dll_detach");
        // Shutdown with no hook installed/base is safe and idempotent, and
        // clearing desired state leaves HUD/minimap shown.
        request_state(true, true);
        assert_ne!(DESIRED.load(Ordering::Acquire), 0);
        shutdown();
        shutdown();
        assert_eq!(DESIRED.load(Ordering::Acquire), 0);
        assert_eq!(APPLIED_HUD.load(Ordering::Acquire), APPLIED_SHOWN);
        assert_eq!(APPLIED_MINIMAP.load(Ordering::Acquire), APPLIED_SHOWN);
        assert_eq!(
            pending_calls(
                DESIRED.load(Ordering::Acquire),
                APPLIED_HUD.load(Ordering::Acquire),
                APPLIED_MINIMAP.load(Ordering::Acquire)
            ),
            (false, false)
        );
    }

    #[test]
    fn hud_patch_bytes_fit_atomic_eight_byte_write() {
        let original = HUD_ORIGINAL8;
        let site = 0x1400_0000 + HUD_RVA;
        let relay = site + 0x1000;
        let patch = make_patch(&original, HUD_STOLEN, site, relay).unwrap();
        assert_eq!(patch[0], 0xE9);
        assert_eq!(&patch[5..7], &[0x90, 0x90]);
        assert_eq!(patch[7], original[7]);
    }
}
