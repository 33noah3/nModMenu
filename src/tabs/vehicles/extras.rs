//! Vehicle extras owned by the Vehicles tab: Nitro and Bulletproof Tyres.
//! All native calls run on the ViceHook script fiber; the menu only sets
//! desired switches and reads availability.
//! Nitro native ids / approach per VISE + Kerosene (MIT): the shop's boost part
//! NITROUS_BOOST_BASIC 0x587B20F4 in the BOOST slot 0xCF237743 makes the game's
//! own nitrous usable (fire while accelerating: Horn / L3); the powertrain
//! natives _HAS_NITROUS, _OVERRIDE_NITROUS_CAPACITY, _SET_NITROUS_LEVEL keep
//! the bottle full and are the fallback when the part does not take.
//! SET_VEHICLE_TYRES_CAN_BURST is kept false while active, including after
//! leaving the vehicle, and restored on off/reset.
#![allow(unsafe_op_in_unsafe_fn)]
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::LibraryLoader::GetProcAddress;
use windows::core::s;

// Script native hashes (GTA VI build 1.0.2.1, natives-1794606036.json).
const NAT_PLAYER_PED_ID: u64 = 0x6471_F11F_F69D_8A77;
const NAT_DOES_ENTITY_EXIST: u64 = 0xD1F0_E988_2BD4_2914;
const NAT_IS_PED_IN_ANY_VEHICLE: u64 = 0xE2DA_35F4_6685_4298;
const NAT_GET_VEHICLE_PED_IS_USING: u64 = 0xE5D1_5782_9F6B_52FE;
const NAT_HAS_NITROUS: u64 = 0xCAC4_3A3D_F623_52DD; // VEHICLE::_HAS_NITROUS
const NAT_OVERRIDE_NITROUS_CAPACITY: u64 = 0x2004_0CD6_E831_8D64;
const NAT_SET_NITROUS_LEVEL: u64 = 0xF860_8BD9_6BB7_A1E7;
const NAT_GET_MOD_SLOT: u64 = 0x5F92_5840_40AF_FA8B;
const NAT_FIT_PART: u64 = 0xF8D9_720A_B963_3C40;
const NAT_REMOVE_PART: u64 = 0xBAF4_5734_DD93_7C4E;
const NAT_GET_VEHICLE_TYRES_CAN_BURST: u64 = 0x04A1_1805_2839_F2CC;
const NAT_SET_VEHICLE_TYRES_CAN_BURST: u64 = 0xCAEF_901A_142F_5B16;

const SLOT_BOOST: u32 = 0xCF23_7743;
const NITROUS_BOOST_BASIC: u32 = 0x587B_20F4;

type NativeInitFn = unsafe extern "C-unwind" fn(u64);
type NativePush64Fn = unsafe extern "C-unwind" fn(u64);
type NativeCallFn = unsafe extern "C-unwind" fn() -> *mut u64;
type NativeExistsFn = unsafe extern "C-unwind" fn(u64) -> u8;

static NAT_INIT: AtomicUsize = AtomicUsize::new(0);
static NAT_PUSH: AtomicUsize = AtomicUsize::new(0);
static NAT_CALL: AtomicUsize = AtomicUsize::new(0);
static NAT_EXISTS: AtomicUsize = AtomicUsize::new(0);
static INIT_DONE: AtomicBool = AtomicBool::new(false);
static SERVICE_OK: AtomicBool = AtomicBool::new(false);
static CAP_MASK: AtomicUsize = AtomicUsize::new(0);
static NITRO_DESIRED: AtomicBool = AtomicBool::new(false);
static TYRES_DESIRED: AtomicBool = AtomicBool::new(false);

const CAP_BASE: usize = 1 << 0;
const CAP_NITRO: usize = 1 << 1;
const CAP_TYRES: usize = 1 << 2;

pub(super) type Veh = [u64; 2];

fn caps_ok(mask: usize) -> bool {
    if !INIT_DONE.load(Ordering::Acquire) {
        return true;
    }
    SERVICE_OK.load(Ordering::Acquire) && CAP_MASK.load(Ordering::Acquire) & mask == mask
}

pub(super) fn nitro_available() -> bool {
    caps_ok(CAP_BASE | CAP_NITRO)
}
pub(super) fn bulletproof_tyres_available() -> bool {
    caps_ok(CAP_BASE | CAP_TYRES)
}

pub(super) fn set_nitro(on: bool) {
    NITRO_DESIRED.store(on, Ordering::Release);
}
pub(super) fn set_bulletproof_tyres(on: bool) {
    TYRES_DESIRED.store(on, Ordering::Release);
}

pub(super) unsafe fn init(vh: HMODULE) {
    if INIT_DONE.swap(true, Ordering::AcqRel) {
        return;
    }
    let init_fn = GetProcAddress(vh, s!("nativeInit")).map(|f| f as usize).unwrap_or(0);
    let push_fn = GetProcAddress(vh, s!("nativePush64")).map(|f| f as usize).unwrap_or(0);
    let call_fn = GetProcAddress(vh, s!("nativeCall")).map(|f| f as usize).unwrap_or(0);
    let exists_fn = GetProcAddress(vh, s!("nativeExists")).map(|f| f as usize).unwrap_or(0);
    if init_fn == 0 || push_fn == 0 || call_fn == 0 || exists_fn == 0 {
        crate::log("vehicles: extras disabled (ViceHook missing nativeInit/nativePush64/nativeCall/nativeExists)");
        return;
    }
    NAT_INIT.store(init_fn, Ordering::Release);
    NAT_PUSH.store(push_fn, Ordering::Release);
    NAT_CALL.store(call_fn, Ordering::Release);
    NAT_EXISTS.store(exists_fn, Ordering::Release);
    let mut mask = 0usize;
    let mut add = |cap: usize, natives: &[u64]| {
        if natives.iter().all(|&h| native_exists(h)) {
            mask |= cap;
        }
    };
    add(
        CAP_BASE,
        &[
            NAT_PLAYER_PED_ID,
            NAT_DOES_ENTITY_EXIST,
            NAT_IS_PED_IN_ANY_VEHICLE,
            NAT_GET_VEHICLE_PED_IS_USING,
        ],
    );
    add(
        CAP_NITRO,
        &[
            NAT_HAS_NITROUS,
            NAT_OVERRIDE_NITROUS_CAPACITY,
            NAT_SET_NITROUS_LEVEL,
            NAT_GET_MOD_SLOT,
            NAT_FIT_PART,
            NAT_REMOVE_PART,
        ],
    );
    add(
        CAP_TYRES,
        &[NAT_GET_VEHICLE_TYRES_CAN_BURST, NAT_SET_VEHICLE_TYRES_CAN_BURST],
    );
    CAP_MASK.store(mask, Ordering::Release);
    SERVICE_OK.store(true, Ordering::Release);
    crate::log(format!(
        "vehicles: extras ready (base={} nitro={} bulletproof_tyres={})",
        mask & CAP_BASE != 0,
        nitro_available(),
        bulletproof_tyres_available()
    ));
}

unsafe fn native_exists(hash: u64) -> bool {
    let f = NAT_EXISTS.load(Ordering::Acquire);
    if f == 0 {
        return false;
    }
    let exists: NativeExistsFn = core::mem::transmute(f);
    exists(hash) != 0
}

unsafe fn call_native(hash: u64, args: &[u64]) -> Option<[u64; 2]> {
    if !native_exists(hash) {
        return None;
    }
    let init_addr = NAT_INIT.load(Ordering::Acquire);
    let push_addr = NAT_PUSH.load(Ordering::Acquire);
    let call_addr = NAT_CALL.load(Ordering::Acquire);
    if init_addr == 0 || push_addr == 0 || call_addr == 0 {
        return None;
    }
    let init_fn: NativeInitFn = core::mem::transmute(init_addr);
    let push_fn: NativePush64Fn = core::mem::transmute(push_addr);
    let call_fn: NativeCallFn = core::mem::transmute(call_addr);
    init_fn(hash);
    for &a in args {
        push_fn(a);
    }
    let ret = call_fn();
    if ret.is_null() {
        return None;
    }
    Some([*ret, *ret.add(1)])
}

#[inline]
fn fbits(v: f32) -> u64 {
    v.to_bits() as u64
}

unsafe fn entity_exists(ent: Veh) -> bool {
    ent != [0; 2] && call_native(NAT_DOES_ENTITY_EXIST, &ent).is_some_and(|r| r[0] != 0)
}

unsafe fn current_vehicle() -> Option<Veh> {
    let ped = call_native(NAT_PLAYER_PED_ID, &[])?;
    if !entity_exists(ped) {
        return None;
    }
    if call_native(NAT_IS_PED_IN_ANY_VEHICLE, &[ped[0], ped[1], 0, 0, 0])?[0] == 0 {
        return None;
    }
    let veh = call_native(NAT_GET_VEHICLE_PED_IS_USING, &[ped[0], ped[1], 0])?;
    entity_exists(veh).then_some(veh)
}

fn fmt_veh(veh: Veh) -> String {
    format!("{:x}:{:x}", veh[0], veh[1])
}

fn on_str(on: bool) -> &'static str {
    if on { "on" } else { "off" }
}

const MAX_TRACKED: usize = 8;
const FIT_WAIT_TICKS: u16 = 60; // ~1 s at 60 fps before the capacity fallback

// --- Pure controllers (tested without native calls) ---

pub(super) trait NitroHost {
    fn has_nitrous(&mut self, veh: Veh) -> Option<bool>;
    fn override_capacity(&mut self, veh: Veh, capacity: f32) -> Option<()>;
    fn set_level(&mut self, veh: Veh, level: f32) -> Option<()>;
    fn exists(&mut self, veh: Veh) -> bool;
    /// Raw slot item: >0 item, 0 empty, -1 unknown (same as the game reader).
    fn slot_item(&mut self, veh: Veh, slot: u32) -> i64;
    fn fit_part(&mut self, veh: Veh, item: u32) -> Option<()>;
    fn remove_part(&mut self, veh: Veh, item: u32) -> Option<()>;
    fn mod_native_ok(&mut self) -> bool {
        true
    }
    fn emit(&mut self, line: String);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
struct NitroApplied {
    veh: Veh,
    fitted: bool,
    overridden: bool,
    fit_wait: u16,
}

#[derive(Default)]
pub(super) struct NitroCtrl {
    last_on: bool,
    applied: Vec<NitroApplied>,
    failed_for: Option<Veh>,
    ever_applied: bool,
    last_current: Option<Veh>,
    left_logged_for: Option<Veh>,
}

impl NitroCtrl {
    pub(super) const fn new() -> Self {
        Self {
            last_on: false,
            applied: Vec::new(),
            failed_for: None,
            ever_applied: false,
            last_current: None,
            left_logged_for: None,
        }
    }

    pub(super) fn step<H: NitroHost>(
        &mut self,
        host: &mut H,
        supported: bool,
        on: bool,
        current: Option<Veh>,
    ) {
        let toggled = on != self.last_on;
        self.last_on = on;
        if !supported {
            if toggled {
                if on {
                    host.emit("vehicles: nitro=on veh=- result=unavailable".into());
                } else {
                    host.emit("vehicles: nitro=off veh=- result=ok".into());
                }
            }
            if !on && !self.applied.is_empty() {
                release_nitro_all(host, &mut self.applied, "off", true);
            } else {
                self.applied.clear();
            }
            self.failed_for = None;
            if !on {
                self.ever_applied = false;
            }
            self.last_current = None;
            self.left_logged_for = None;
            return;
        }
        if !on {
            if !self.applied.is_empty() {
                release_nitro_all(host, &mut self.applied, "off", true);
            } else if toggled {
                host.emit("vehicles: nitro=off veh=- result=ok".into());
            }
            self.failed_for = None;
            self.ever_applied = false;
            self.last_current = None;
            self.left_logged_for = None;
            return;
        }
        if self.last_current != current {
            if let Some(prev) = self.last_current
                && current.is_none()
                && self.applied.iter().any(|a| a.veh == prev)
                && self.left_logged_for != Some(prev)
            {
                host.emit(format!(
                    "vehicles: nitro=on veh={} result=kept reason=left_vehicle",
                    fmt_veh(prev)
                ));
                self.left_logged_for = Some(prev);
            }
            if current.is_some() {
                self.left_logged_for = None;
            }
            self.last_current = current;
        }
        if current.is_none() && toggled && self.applied.is_empty() {
            host.emit("vehicles: nitro=on veh=- result=waiting".into());
        }
        if let Some(v) = current
            && !self.applied.iter().any(|a| a.veh == v)
            && self.failed_for != Some(v)
        {
            if self.failed_for.is_some() && self.failed_for != Some(v) {
                self.failed_for = None;
            }
            while self.applied.len() >= MAX_TRACKED {
                let old = self.applied.remove(0);
                release_nitro_one(host, old, "evicted", false);
            }
            let reapply = self.ever_applied;
            match apply_nitro_new(host, v) {
                Ok((record, info, slot)) => {
                    self.applied.push(record);
                    self.ever_applied = true;
                    self.failed_for = None;
                    host.emit(format!(
                        "vehicles: nitro=on veh={} reapply={reapply} result=ok {info} slot=0x{slot:08x}",
                        fmt_veh(v)
                    ));
                }
                Err(e) => {
                    self.failed_for = Some(v);
                    host.emit(format!(
                        "vehicles: nitro=on veh={} reapply={reapply} result={e}",
                        fmt_veh(v)
                    ));
                }
            }
        }
        // Keep every tracked vehicle topped up every active tick; leaving the
        // vehicle keeps its record (and bottle) until the switch is turned off.
        let mut i = 0;
        while i < self.applied.len() {
            let mut a = self.applied[i];
            if !host.exists(a.veh) {
                self.applied.remove(i);
                host.emit(format!(
                    "vehicles: nitro=on veh={} result=gone reason=dropped",
                    fmt_veh(a.veh)
                ));
                continue;
            }
            if a.fitted && !a.overridden {
                match host.has_nitrous(a.veh) {
                    Some(false) => {
                        if a.fit_wait > 0 {
                            a.fit_wait -= 1;
                        }
                        if a.fit_wait == 0 && host.override_capacity(a.veh, 100.0).is_some() {
                            a.overridden = true;
                            host.emit(format!(
                                "vehicles: nitro=on veh={} result=ok part=fitted_not_taken capacity=override_100",
                                fmt_veh(a.veh)
                            ));
                        }
                    }
                    _ => a.fit_wait = 0,
                }
            }
            let _ = host.set_level(a.veh, 1.0);
            self.applied[i] = a;
            i += 1;
        }
    }
}

fn apply_nitro_new<H: NitroHost>(
    host: &mut H,
    v: Veh,
) -> Result<(NitroApplied, String, u32), &'static str> {
    let before = host.has_nitrous(v).ok_or("has_nitrous_unavailable")?;
    let mut record = NitroApplied {
        veh: v,
        ..Default::default()
    };
    let (part, capacity) = if before {
        ("existing", "kept")
    } else {
        let slot = host.slot_item(v, SLOT_BOOST);
        let mut fit_pending = false;
        if host.mod_native_ok() && slot <= 0 && host.fit_part(v, NITROUS_BOOST_BASIC).is_some() {
            record.fitted = true;
            record.fit_wait = FIT_WAIT_TICKS;
            fit_pending = true;
        }
        if fit_pending {
            ("fitted", "pending")
        } else {
            let reason = if slot > 0 { "slot_occupied" } else { "fit_unavailable" };
            if host.override_capacity(v, 100.0).is_none() {
                return Err("override_unavailable");
            }
            record.overridden = true;
            (reason, "override_100")
        }
    };
    if host.set_level(v, 1.0).is_none() {
        if record.fitted {
            let _ = host.remove_part(v, NITROUS_BOOST_BASIC);
        }
        return Err("set_level_unavailable");
    }
    let after = host.has_nitrous(v).unwrap_or(before);
    let slot = if record.fitted {
        host.slot_item(v, SLOT_BOOST).max(0) as u32
    } else {
        0
    };
    Ok((
        record,
        format!(
            "has_nitrous={before}->{after} part={part} capacity={capacity} level=1.0"
        ),
        slot,
    ))
}

fn release_nitro_all<H: NitroHost>(
    host: &mut H,
    applied: &mut Vec<NitroApplied>,
    reason: &'static str,
    off: bool,
) -> bool {
    let list = std::mem::take(applied);
    let mut ok = true;
    for a in list {
        if !release_nitro_one(host, a, reason, off) {
            ok = false;
        }
    }
    ok
}

fn release_nitro_one<H: NitroHost>(
    host: &mut H,
    a: NitroApplied,
    reason: &'static str,
    off: bool,
) -> bool {
    let action = if off { "off" } else { "on" };
    if !host.exists(a.veh) {
        host.emit(format!(
            "vehicles: nitro={action} veh={} result=gone reason={reason}",
            fmt_veh(a.veh)
        ));
        return true;
    }
    let mut ok = true;
    let capacity = if a.overridden {
        if host.override_capacity(a.veh, 0.0).is_some() {
            match host.has_nitrous(a.veh) {
                Some(false) => "restored",
                Some(true) => "sent_still_has",
                None => "sent_no_readback",
            }
        } else {
            ok = false;
            "failed"
        }
    } else {
        "none"
    };
    let part = if a.fitted {
        if host.slot_item(a.veh, SLOT_BOOST) == i64::from(NITROUS_BOOST_BASIC) {
            if host.remove_part(a.veh, NITROUS_BOOST_BASIC).is_some() {
                "removed"
            } else {
                ok = false;
                "remove_failed"
            }
        } else {
            "not_ours"
        }
    } else {
        "none"
    };
    let readback = opt_bool(host.has_nitrous(a.veh));
    host.emit(format!(
        "vehicles: nitro={action} veh={} capacity={capacity} part={part} reason={reason} result={} readback_has={readback}",
        fmt_veh(a.veh),
        if ok { "ok" } else { "partial_failed" },
    ));
    ok
}

fn opt_bool(v: Option<bool>) -> &'static str {
    match v {
        Some(true) => "true",
        Some(false) => "false",
        None => "n/a",
    }
}

pub(super) trait TyresHost {
    fn exists(&mut self, veh: Veh) -> bool;
    fn get_can_burst(&mut self, veh: Veh) -> Option<bool>;
    fn set_can_burst(&mut self, veh: Veh, can: bool) -> Option<()>;
    fn emit(&mut self, line: String);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct TyresApplied {
    pub veh: Veh,
    pub original: bool,
}

#[derive(Default)]
pub(super) struct TyresCtrl {
    last_on: bool,
    applied: Vec<TyresApplied>,
    failed_for: Option<Veh>,
    ever_applied: bool,
    last_current: Option<Veh>,
    left_logged_for: Option<Veh>,
}

impl TyresCtrl {
    pub(super) const fn new() -> Self {
        Self {
            last_on: false,
            applied: Vec::new(),
            failed_for: None,
            ever_applied: false,
            last_current: None,
            left_logged_for: None,
        }
    }

    pub(super) fn step<H: TyresHost>(
        &mut self,
        host: &mut H,
        supported: bool,
        on: bool,
        current: Option<Veh>,
    ) {
        let toggled = on != self.last_on;
        self.last_on = on;
        if !supported {
            if toggled {
                if on {
                    host.emit("vehicles: bulletproof_tyres=on veh=- result=unavailable".into());
                } else {
                    host.emit("vehicles: bulletproof_tyres=off veh=- result=ok".into());
                }
            }
            if !on && !self.applied.is_empty() {
                release_tyres_all(host, &mut self.applied, "off", true);
            } else {
                self.applied.clear();
            }
            self.failed_for = None;
            if !on {
                self.ever_applied = false;
            }
            self.last_current = None;
            self.left_logged_for = None;
            return;
        }
        if !on {
            if !self.applied.is_empty() {
                release_tyres_all(host, &mut self.applied, "off", true);
            } else if toggled {
                host.emit("vehicles: bulletproof_tyres=off veh=- result=ok".into());
            }
            self.failed_for = None;
            self.ever_applied = false;
            self.last_current = None;
            self.left_logged_for = None;
            return;
        }
        if self.last_current != current {
            if let Some(prev) = self.last_current
                && current.is_none()
                && self.applied.iter().any(|a| a.veh == prev)
                && self.left_logged_for != Some(prev)
            {
                host.emit(format!(
                    "vehicles: bulletproof_tyres=on veh={} result=kept reason=left_vehicle",
                    fmt_veh(prev)
                ));
                self.left_logged_for = Some(prev);
            }
            if current.is_some() {
                self.left_logged_for = None;
            }
            self.last_current = current;
        }
        if current.is_none() && toggled && self.applied.is_empty() {
            host.emit("vehicles: bulletproof_tyres=on veh=- result=waiting".into());
        }
        // Drop records for vehicles that no longer exist; keep all live ones
        // (including the last vehicle after the player exits it).
        let mut i = 0;
        while i < self.applied.len() {
            if !host.exists(self.applied[i].veh) {
                let a = self.applied.remove(i);
                host.emit(format!(
                    "vehicles: bulletproof_tyres=on veh={} result=gone reason=dropped",
                    fmt_veh(a.veh)
                ));
            } else {
                i += 1;
            }
        }
        if let Some(v) = current {
            if !self.applied.iter().any(|a| a.veh == v) && self.failed_for != Some(v) {
                if self.failed_for.is_some() && self.failed_for != Some(v) {
                    self.failed_for = None;
                }
                while self.applied.len() >= MAX_TRACKED {
                    let old = self.applied.remove(0);
                    restore_tyres_one(host, old, "evicted", false);
                }
                let reapply = self.ever_applied;
                let Some(original) = host.get_can_burst(v) else {
                    self.failed_for = Some(v);
                    host.emit(format!(
                        "vehicles: bulletproof_tyres=on veh={} reapply={reapply} result=failed_read original=n/a readback=n/a",
                        fmt_veh(v)
                    ));
                    return;
                };
                let set_ok = host.set_can_burst(v, false).is_some();
                let readback = host.get_can_burst(v);
                if set_ok && readback == Some(false) {
                    self.applied.push(TyresApplied { veh: v, original });
                    self.ever_applied = true;
                    self.failed_for = None;
                    host.emit(format!(
                        "vehicles: bulletproof_tyres=on veh={} original={} reapply={reapply} result=ok readback=0",
                        fmt_veh(v), original
                    ));
                } else {
                    self.failed_for = Some(v);
                    host.emit(format!(
                        "vehicles: bulletproof_tyres=on veh={} original={original} reapply={reapply} result=failed readback={}",
                        fmt_veh(v),
                        readback.map_or("n/a".into(), |b| b.to_string())
                    ));
                }
            }
        }
        // Re-assert cheaply on every tracked live vehicle, including the last
        // vehicle after the player exited it (keeps tyres protected from shots).
        let tracked: Vec<Veh> = self.applied.iter().map(|a| a.veh).collect();
        for v in tracked {
            if host.exists(v) {
                host.set_can_burst(v, false);
            }
        }
    }
}

fn release_tyres_all<H: TyresHost>(
    host: &mut H,
    applied: &mut Vec<TyresApplied>,
    reason: &'static str,
    off: bool,
) -> bool {
    let list = std::mem::take(applied);
    let mut ok = true;
    for a in list {
        if !restore_tyres_one(host, a, reason, off) {
            ok = false;
        }
    }
    ok
}

fn restore_tyres_one<H: TyresHost>(
    host: &mut H,
    a: TyresApplied,
    reason: &'static str,
    off: bool,
) -> bool {
    let action = if off { "off" } else { "restore" };
    if !host.exists(a.veh) {
        host.emit(format!(
            "vehicles: bulletproof_tyres={action} veh={} original={} result=gone reason={reason}",
            fmt_veh(a.veh), a.original
        ));
        return true;
    }
    if host.set_can_burst(a.veh, a.original).is_none() {
        host.emit(format!(
            "vehicles: bulletproof_tyres={action} veh={} original={} result=failed reason={reason} readback=n/a",
            fmt_veh(a.veh), a.original
        ));
        return false;
    }
    let read = host.get_can_burst(a.veh);
    let ok = read == Some(a.original);
    host.emit(format!(
        "vehicles: bulletproof_tyres={action} veh={} original={} result={} readback={} reason={reason}",
        fmt_veh(a.veh), a.original,
        if ok { "ok" } else { "unconfirmed" },
        read.map_or("n/a".into(), |b| b.to_string())
    ));
    ok
}

// --- Runtime hosts ---

struct GameNitro;
impl NitroHost for GameNitro {
    fn has_nitrous(&mut self, veh: Veh) -> Option<bool> {
        unsafe { call_native(NAT_HAS_NITROUS, &[veh[0], veh[1]]).map(|r| r[0] != 0) }
    }
    fn override_capacity(&mut self, veh: Veh, capacity: f32) -> Option<()> {
        unsafe {
            call_native(
                NAT_OVERRIDE_NITROUS_CAPACITY,
                &[veh[0], veh[1], fbits(capacity)],
            )
            .map(|_| ())
        }
    }
    fn set_level(&mut self, veh: Veh, level: f32) -> Option<()> {
        unsafe {
            call_native(NAT_SET_NITROUS_LEVEL, &[veh[0], veh[1], fbits(level)]).map(|_| ())
        }
    }
    fn exists(&mut self, veh: Veh) -> bool {
        unsafe { entity_exists(veh) }
    }
    fn slot_item(&mut self, veh: Veh, slot: u32) -> i64 {
        unsafe {
            match call_native(NAT_GET_MOD_SLOT, &[veh[0], veh[1], u64::from(slot)]) {
                Some(r) => {
                    let got = r[0] as u32;
                    if got == slot || got == u32::MAX {
                        -1
                    } else {
                        i64::from(got)
                    }
                }
                None => -1,
            }
        }
    }
    fn fit_part(&mut self, veh: Veh, item: u32) -> Option<()> {
        unsafe {
            call_native(NAT_FIT_PART, &[veh[0], veh[1], u64::from(item)]).map(|_| ())
        }
    }
    fn remove_part(&mut self, veh: Veh, item: u32) -> Option<()> {
        unsafe {
            call_native(NAT_REMOVE_PART, &[veh[0], veh[1], u64::from(item)]).map(|_| ())
        }
    }
    fn emit(&mut self, line: String) {
        crate::log(line);
    }
}

struct GameTyres;
impl TyresHost for GameTyres {
    fn exists(&mut self, veh: Veh) -> bool {
        unsafe { entity_exists(veh) }
    }
    fn get_can_burst(&mut self, veh: Veh) -> Option<bool> {
        unsafe {
            call_native(NAT_GET_VEHICLE_TYRES_CAN_BURST, &[veh[0], veh[1]])
                .map(|r| r[0] != 0)
        }
    }
    fn set_can_burst(&mut self, veh: Veh, can: bool) -> Option<()> {
        unsafe {
            call_native(
                NAT_SET_VEHICLE_TYRES_CAN_BURST,
                &[veh[0], veh[1], u64::from(can)],
            )
            .map(|_| ())
        }
    }
    fn emit(&mut self, line: String) {
        crate::log(line);
    }
}

static NITRO_CTRL: Mutex<NitroCtrl> = Mutex::new(NitroCtrl::new());
static TYRES_CTRL: Mutex<TyresCtrl> = Mutex::new(TyresCtrl::new());

pub(super) unsafe fn tick() {
    let nitro_on = NITRO_DESIRED.load(Ordering::Acquire);
    let tyres_on = TYRES_DESIRED.load(Ordering::Acquire);
    // Only read the game vehicle while at least one switch is on.
    let current = if nitro_on || tyres_on {
        current_vehicle()
    } else {
        None
    };
    let nitro_supported = caps_ok(CAP_BASE | CAP_NITRO);
    let tyres_supported = caps_ok(CAP_BASE | CAP_TYRES);
    {
        let mut ctrl = NITRO_CTRL.lock().unwrap_or_else(|e| e.into_inner());
        ctrl.step(&mut GameNitro, nitro_supported, nitro_on, current);
    }
    {
        let mut ctrl = TYRES_CTRL.lock().unwrap_or_else(|e| e.into_inner());
        ctrl.step(&mut GameTyres, tyres_supported, tyres_on, current);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const V1: Veh = [0x11, 0x12];
    const V2: Veh = [0x21, 0x22];

    #[derive(Default)]
    struct FakeNitro {
        vehs: Vec<(Veh, bool, i64)>,
        calls: Vec<String>,
        logs: Vec<String>,
        fail_level: bool,
        fit_works: bool,
        gone: Vec<Veh>,
        mod_ok: bool,
    }
    impl FakeNitro {
        fn new() -> Self {
            Self {
                mod_ok: true,
                fit_works: true,
                ..Default::default()
            }
        }
        fn idx(&mut self, veh: Veh) -> usize {
            if let Some(i) = self.vehs.iter().position(|v| v.0 == veh) {
                i
            } else {
                self.vehs.push((veh, false, 0));
                self.vehs.len() - 1
            }
        }
        fn set_has(&mut self, veh: Veh, has: bool) {
            let i = self.idx(veh);
            self.vehs[i].1 = has;
        }
        fn set_slot(&mut self, veh: Veh, slot: i64) {
            let i = self.idx(veh);
            self.vehs[i].2 = slot;
        }
    }
    impl NitroHost for FakeNitro {
        fn has_nitrous(&mut self, veh: Veh) -> Option<bool> {
            let i = self.idx(veh);
            Some(self.vehs[i].1)
        }
        fn override_capacity(&mut self, veh: Veh, capacity: f32) -> Option<()> {
            self.calls.push(format!("override:{capacity}"));
            if capacity > 0.0 {
                self.set_has(veh, true);
            }
            Some(())
        }
        fn set_level(&mut self, _veh: Veh, level: f32) -> Option<()> {
            if self.fail_level {
                return None;
            }
            self.calls.push(format!("level:{level}"));
            Some(())
        }
        fn exists(&mut self, veh: Veh) -> bool {
            !self.gone.contains(&veh)
        }
        fn slot_item(&mut self, veh: Veh, _slot: u32) -> i64 {
            let i = self.idx(veh);
            self.vehs[i].2
        }
        fn fit_part(&mut self, veh: Veh, item: u32) -> Option<()> {
            self.calls.push(format!("fit:0x{item:08x}"));
            if self.fit_works {
                self.set_slot(veh, i64::from(item));
                self.set_has(veh, true);
                Some(())
            } else {
                None
            }
        }
        fn remove_part(&mut self, veh: Veh, item: u32) -> Option<()> {
            self.calls.push(format!("remove:0x{item:08x}"));
            let i = self.idx(veh);
            if self.vehs[i].2 == i64::from(item) {
                self.vehs[i].2 = 0;
            }
            Some(())
        }
        fn mod_native_ok(&mut self) -> bool {
            self.mod_ok
        }
        fn emit(&mut self, line: String) {
            self.logs.push(line);
        }
    }

    #[test]
    fn nitro_fits_game_part_and_keeps_it_after_leaving() {
        let mut ctrl = NitroCtrl::new();
        let mut host = FakeNitro::new();
        // Toggle on without a vehicle: waiting, no native calls.
        ctrl.step(&mut host, true, true, None);
        assert_eq!(host.logs, ["vehicles: nitro=on veh=- result=waiting"]);
        assert!(host.calls.is_empty());
        // Enter vehicle: fits NITROUS_BOOST_BASIC in BOOST (no capacity override).
        ctrl.step(&mut host, true, true, Some(V1));
        assert_eq!(host.calls.first().map(String::as_str), Some("fit:0x587b20f4"));
        assert!(host.logs[1].contains("vehicles: nitro=on veh=11:12 reapply=false result=ok"));
        assert!(host.logs[1].contains("has_nitrous=false->true part=fitted"));
        assert!(host.logs[1].contains("capacity=pending level=1.0 slot=0x587b20f4"));
        assert!(!host.calls.iter().any(|c| c.starts_with("override:")));
        let levels_before = host.calls.iter().filter(|c| *c == "level:1").count();
        // Leave vehicle: kept on the vehicle, no release, bottle still topped up.
        ctrl.step(&mut host, true, true, None);
        let kept = host.logs.last().unwrap();
        assert!(kept.contains("vehicles: nitro=on veh=11:12 result=kept reason=left_vehicle"), "{kept}");
        assert!(!host.logs.iter().any(|l| l.contains("stopped")));
        let levels_after = host.calls.iter().filter(|c| *c == "level:1").count();
        assert_eq!(levels_after, levels_before + 1);
        // Next tick with no vehicle stays quiet.
        let logs = host.logs.len();
        ctrl.step(&mut host, true, true, None);
        assert_eq!(host.logs.len(), logs);
        // Re-enter same vehicle: no reapply log, still tracked.
        ctrl.step(&mut host, true, true, Some(V1));
        assert_eq!(host.logs.len(), logs);
        // Enter another vehicle while on: both stay tracked and protected.
        ctrl.step(&mut host, true, true, Some(V2));
        assert_eq!(host.logs.len(), logs + 1);
        assert!(host.logs.last().unwrap().contains("veh=21:22 reapply=true"));
        assert_eq!(host.logs.last().unwrap().matches("part=fitted").count(), 1);
        // Turn off: both released; fitted parts removed; level capacity cleared.
        ctrl.step(&mut host, true, false, Some(V2));
        let off_lines: Vec<&String> = host.logs.iter().filter(|l| l.starts_with("vehicles: nitro=off veh=")).collect();
        assert_eq!(off_lines.len(), 2, "{:?}", host.logs);
        for line in off_lines {
            assert!(line.contains("part=removed"), "{line}");
            assert!(line.contains("result=ok"), "{line}");
        }
        assert_eq!(host.calls.iter().filter(|c| *c == "remove:0x587b20f4").count(), 2);
    }

    #[test]
    fn nitro_override_fallback_when_part_does_not_take_and_toggle_off_when_already_on() {
        let mut ctrl = NitroCtrl::new();
        let mut host = FakeNitro {
            fit_works: false,
            ..FakeNitro::new()
        };
        ctrl.step(&mut host, true, true, Some(V1));
        // Fit failed immediately -> capacity override in the same apply.
        assert!(host.logs[0].contains("part=fit_unavailable capacity=override_100"));
        assert!(host.calls.contains(&"override:100".to_string()));
        // Off restores capacity to 0 via override and reports readback.
        host.set_has(V1, true);
        ctrl.step(&mut host, true, false, Some(V1));
        let off = host.logs.last().unwrap();
        assert!(off.contains("vehicles: nitro=off veh=11:12 capacity=sent_still_has part=none reason=off result=ok"), "{off}");
        assert!(host.calls.contains(&"override:0".to_string()));
        // Toggling on (waiting) then off with nothing tracked logs off once.
        let mut ctrl = NitroCtrl::new();
        let mut host = FakeNitro::new();
        ctrl.step(&mut host, true, true, None);
        ctrl.step(&mut host, true, false, None);
        assert_eq!(host.logs.len(), 2);
        assert!(host.logs[1].contains("vehicles: nitro=off veh=- result=ok"));
        // Another boost part already in the slot: no fit call, capacity override.
        let mut ctrl = NitroCtrl::new();
        let mut host = FakeNitro::new();
        host.set_slot(V1, 1);
        ctrl.step(&mut host, true, true, Some(V1));
        assert!(host.logs[0].contains("part=slot_occupied capacity=override_100"));
        assert!(!host.calls.iter().any(|c| c.starts_with("fit:")));
    }

    #[test]
    fn nitro_failed_apply_logs_once_until_vehicle_changes() {
        let mut ctrl = NitroCtrl::new();
        let mut host = FakeNitro {
            fail_level: true,
            ..FakeNitro::new()
        };
        ctrl.step(&mut host, true, true, Some(V1));
        assert_eq!(host.logs.len(), 1);
        assert!(host.logs[0].contains("result=set_level_unavailable"));
        ctrl.step(&mut host, true, true, Some(V1));
        assert_eq!(host.logs.len(), 1);
        ctrl.step(&mut host, true, true, Some(V2));
        assert_eq!(host.logs.len(), 2);
        // Unsupported build: toggling on logs unavailable and makes no calls.
        let mut ctrl = NitroCtrl::new();
        let mut host = FakeNitro::new();
        ctrl.step(&mut host, false, true, Some(V1));
        assert!(host.calls.is_empty());
        assert_eq!(host.logs, ["vehicles: nitro=on veh=- result=unavailable"]);
    }

    #[test]
    fn nitro_fit_wait_falls_back_to_capacity_after_ticks() {
        let mut ctrl = NitroCtrl::new();
        let mut host = FakeNitro::new();
        // Simulate a fit that reports success but never makes HAS_NITROUS true.
        struct StickyFit(FakeNitro);
        impl NitroHost for StickyFit {
            fn has_nitrous(&mut self, veh: Veh) -> Option<bool> {
                self.0.has_nitrous(veh)
            }
            fn override_capacity(&mut self, veh: Veh, cap: f32) -> Option<()> {
                self.0.override_capacity(veh, cap)
            }
            fn set_level(&mut self, veh: Veh, level: f32) -> Option<()> {
                self.0.set_level(veh, level)
            }
            fn exists(&mut self, veh: Veh) -> bool {
                self.0.exists(veh)
            }
            fn slot_item(&mut self, veh: Veh, slot: u32) -> i64 {
                self.0.slot_item(veh, slot)
            }
            fn fit_part(&mut self, veh: Veh, item: u32) -> Option<()> {
                self.0.calls.push(format!("fit:0x{item:08x}"));
                self.0.set_slot(veh, i64::from(item));
                Some(())
            }
            fn remove_part(&mut self, veh: Veh, item: u32) -> Option<()> {
                self.0.remove_part(veh, item)
            }
            fn mod_native_ok(&mut self) -> bool {
                true
            }
            fn emit(&mut self, line: String) {
                self.0.emit(line)
            }
        }
        let mut host = StickyFit(host);
        ctrl.step(&mut host, true, true, Some(V1));
        assert!(host.0.logs[0].contains("part=fitted capacity=pending"));
        assert!(!host.0.calls.iter().any(|c| c == "override:100"));
        for _ in 0..FIT_WAIT_TICKS {
            ctrl.step(&mut host, true, true, Some(V1));
        }
        assert!(host.0.calls.contains(&"override:100".to_string()));
        assert!(host.0.logs.iter().any(|l| l.contains("part=fitted_not_taken capacity=override_100")));
    }

    #[derive(Default)]
    struct FakeTyres {
        can_burst: bool,
        logs: Vec<String>,
        calls: Vec<String>,
        gone: Vec<Veh>,
    }
    impl FakeTyres {
        fn new() -> Self {
            Self {
                can_burst: true,
                ..Default::default()
            }
        }
    }
    impl TyresHost for FakeTyres {
        fn exists(&mut self, veh: Veh) -> bool {
            !self.gone.contains(&veh)
        }
        fn get_can_burst(&mut self, _veh: Veh) -> Option<bool> {
            Some(self.can_burst)
        }
        fn set_can_burst(&mut self, veh: Veh, can: bool) -> Option<()> {
            self.calls.push(format!("set:{:x}:{can}", veh[0]));
            self.can_burst = can;
            Some(())
        }
        fn emit(&mut self, line: String) {
            self.logs.push(line);
        }
    }

    #[test]
    fn tyres_apply_keep_after_leaving_and_restore_on_off() {
        let mut ctrl = TyresCtrl::new();
        let mut host = FakeTyres::new();
        // On with no vehicle: waiting only.
        ctrl.step(&mut host, true, true, None);
        assert_eq!(host.logs, ["vehicles: bulletproof_tyres=on veh=- result=waiting"]);
        // Enter V1: one on log, tyres protected.
        ctrl.step(&mut host, true, true, Some(V1));
        assert_eq!(host.logs.len(), 2);
        assert_eq!(
            host.logs[1],
            "vehicles: bulletproof_tyres=on veh=11:12 original=true reapply=false result=ok readback=0"
        );
        assert!(!host.can_burst);
        // Same vehicle active tick re-asserts false without logging.
        host.can_burst = true;
        ctrl.step(&mut host, true, true, Some(V1));
        assert!(!host.can_burst);
        assert_eq!(host.logs.len(), 2);
        // Leaving vehicle keeps protection on the last vehicle (no restore).
        host.can_burst = true;
        ctrl.step(&mut host, true, true, None);
        assert!(!host.can_burst, "exiting must keep tyres protected");
        let kept = host.logs.last().unwrap();
        assert!(kept.contains("vehicles: bulletproof_tyres=on veh=11:12 result=kept reason=left_vehicle"), "{kept}");
        assert!(!host.logs.iter().any(|l| l.contains("restore")), "{:?}", host.logs);
        // Further ticks without vehicle keep re-asserting false, no log spam.
        host.can_burst = true;
        ctrl.step(&mut host, true, true, None);
        assert!(!host.can_burst);
        assert_eq!(host.logs.len(), 3);
        // Enter another vehicle while on: both stay protected, new apply logs once.
        host.can_burst = true;
        ctrl.step(&mut host, true, true, Some(V2));
        assert_eq!(host.logs.len(), 4);
        assert!(host.logs[3].contains("vehicles: bulletproof_tyres=on veh=21:22 original=true reapply=true result=ok readback=0"));
        assert!(!host.can_burst);
        // Turn off: both restored to their original value true (tyres burstable again).
        ctrl.step(&mut host, true, false, Some(V2));
        assert!(host.can_burst);
        let off_lines: Vec<&String> = host.logs.iter().filter(|l| l.starts_with("vehicles: bulletproof_tyres=off veh=")).collect();
        assert_eq!(off_lines.len(), 2, "{:?}", host.logs);
        for line in off_lines {
            assert!(line.contains("original=true"), "{line}");
            assert!(line.contains("result=ok readback=true"), "{line}");
        }
    }

    #[test]
    fn tyres_toggle_off_with_none_and_gone_or_evicted_handling() {
        let mut ctrl = TyresCtrl::new();
        let mut host = FakeTyres::new();
        ctrl.step(&mut host, true, true, None);
        ctrl.step(&mut host, true, false, None);
        assert_eq!(host.logs.len(), 2);
        assert_eq!(host.logs[1], "vehicles: bulletproof_tyres=off veh=- result=ok");
        // Gone vehicle record is dropped while on.
        let mut ctrl = TyresCtrl::new();
        let mut host = FakeTyres::new();
        ctrl.step(&mut host, true, true, Some(V1));
        host.gone.push(V1);
        ctrl.step(&mut host, true, true, None);
        let gone = host.logs.last().unwrap();
        assert!(gone.contains("vehicles: bulletproof_tyres=on veh=11:12 result=gone reason=dropped"), "{gone}");
        // Unsupported build: toggling on logs unavailable and makes no calls.
        let mut ctrl = TyresCtrl::new();
        let mut host = FakeTyres::new();
        ctrl.step(&mut host, false, true, Some(V1));
        assert!(host.calls.is_empty());
        assert_eq!(host.logs, ["vehicles: bulletproof_tyres=on veh=- result=unavailable"]);
        // Eviction beyond MAX_TRACKED restores the oldest vehicle.
        let mut ctrl = TyresCtrl::new();
        let mut host = FakeTyres::new();
        for i in 0..=MAX_TRACKED as u64 {
            let v = [0x100 + i, 0x200];
            ctrl.step(&mut host, true, true, Some(v));
        }
        let evict = host.logs.iter().find(|l| l.contains("reason=evicted")).expect("evicted restore log");
        assert!(evict.contains("vehicles: bulletproof_tyres=restore veh=100:200"), "{evict}");
        assert!(evict.contains("result=ok"), "{evict}");
    }
}
