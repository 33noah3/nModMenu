//! Story-mode wallet (cash) and bank (BuckMe) service for game build 1.0.2.1.
//!
//! Approach per Kerosene (MIT): the game has no money natives, so the numbers
//! live in the inventory currency item / the account getter. Every game
//! function and RVA used here is checked against the expected build and the
//! expected first bytes of the function before it is called. The menu only
//! queues requests; all game calls run on the ViceHook script fiber.
//!
//! Readback:
//!  - wallet cash: the character's inventory cash getter (`+0xA10` getter)
//!  - bank: the game's bank balance getter
//! Both are polled every few fiber ticks and stored in atomics for the UI.

use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use crate::log as raw_log;

const IMAGE_SIZE: usize = 0x0B06_D000;
const BUILD_STAMP: u32 = 0x6AF7_83D4; // PE timestamp 1794606036

// Data / function RVAs (build 1.0.2.1).
const RVA_LOCAL_PLAYER: usize = 0x0AB5_6E38;
const RVA_ENTITY_FROM_HANDLE: usize = 0x0050_AB0D0;
const RVA_READY: usize = 0x0012_9270;
const RVA_CURRENCY_DEF: usize = 0x0333_8D40;
const RVA_INV_CASH: usize = 0x00B7_CA10;
const RVA_PAY: usize = 0x011F_C930;
const RVA_BANK_GET: usize = 0x00B7_C910;
const RVA_NEW_TRANSACTION: usize = 0x02EC_2410;
const RVA_FIND_SLOTS: usize = 0x008F_8C70;
const RVA_MAKE_CHANGE: usize = 0x02EB_A520;
const RVA_ADD_CHANGE: usize = 0x015A_4F20;
const RVA_FREE_CHANGE: usize = 0x00BF_E920;
const RVA_COMMIT: usize = 0x00DA_ABA0;
const RVA_FREE: usize = 0x04D9_C130;
const RVA_NO_ITEM_ID: usize = 0x0ABB_6900;
const RVA_NO_TRANSACTION: usize = 0x0AB3_CD80;

const OFF_HANDLE: usize = 0x9C;
const OFF_INV_ID: usize = 0x0C;
const OFF_INV_STORAGE: usize = 0x10;
const OFF_INV_QUERY: usize = 0x198;
const OFF_TX_CHANGES: usize = 0x16C;
const SLOT_SIZE: usize = 0x38;

const MONEY_ITEM: u32 = 0x7C40_7083; // joaat("currency_cash")
const BUCKET_BANK: u32 = 0x545A_A73A;
const PAY_REASON: u32 = 0xBC94_03C8;

pub const WALLET_CAP: i64 = 20_000;
/// The game's own bank account limit: $2,000,000.
pub const BANK_CAP: i64 = 2_000_000;
const MAX_PLAUSIBLE: i64 = 1_000_000_000_000;

/// Steps offered for wallet cash changes; all fit the $20,000 cash cap.
pub const CASH_STEPS: [i64; 7] = [500, 1_000, 2_500, 5_000, 10_000, 15_000, 20_000];
pub const CASH_DEFAULT_IDX: usize = 3; // $5,000
/// Steps offered for bank changes; all fit the $2,000,000 account cap and the
/// last/maximum step lands exactly on the cap.
pub const BANK_STEPS: [i64; 10] = [
    1_000,
    5_000,
    15_000,
    50_000,
    100_000,
    250_000,
    500_000,
    1_000_000,
    1_500_000,
    2_000_000,
];
pub const BANK_DEFAULT_IDX: usize = 4; // $100,000

const UNKNOWN: i64 = i64::MIN;
static CASH_READ: AtomicI64 = AtomicI64::new(UNKNOWN);
static BANK_READ: AtomicI64 = AtomicI64::new(UNKNOWN);
static AVAILABLE: AtomicBool = AtomicBool::new(false);
static BASE: AtomicUsize = AtomicUsize::new(0);
static CHECKED: AtomicBool = AtomicBool::new(false);
static REASON: OnceLock<&'static str> = OnceLock::new();
static FIRST_READ: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    AddCash(i64),
    AddBank(i64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    Ok,
    NoPlayer,
    NotReady,
    NoCashItem,
    Invalid,
    AtLimit,
    Refused,
    Unconfirmed,
    AccountFull,
    Unavailable,
}

impl Outcome {
    fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::NoPlayer => "no_player",
            Self::NotReady => "not_ready",
            Self::NoCashItem => "no_cash_item",
            Self::Invalid => "invalid",
            Self::AtLimit => "at_limit",
            Self::Refused => "refused",
            Self::Unconfirmed => "unconfirmed",
            Self::AccountFull => "account_full",
            Self::Unavailable => "unavailable",
        }
    }
}

fn log(msg: &str) {
    raw_log(format!("wallet: {msg}"));
}

/// Formats an integer as `$12,345`.
pub fn money(v: i64) -> String {
    let neg = v < 0;
    let digits = v.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    if neg {
        format!("-${out}")
    } else {
        format!("${out}")
    }
}

fn nearest_index(steps: &[i64], value: i64) -> usize {
    let mut best = 0;
    let mut best_d = u64::MAX;
    for (i, &s) in steps.iter().enumerate() {
        let d = s.abs_diff(value);
        if d < best_d {
            best = i;
            best_d = d;
        }
    }
    best
}

pub fn nearest_cash_step(value: i64) -> usize {
    nearest_index(&CASH_STEPS, value)
}

pub fn nearest_bank_step(value: i64) -> usize {
    nearest_index(&BANK_STEPS, value)
}

pub fn available() -> bool {
    AVAILABLE.load(Ordering::Acquire)
}

pub fn reason() -> &'static str {
    REASON.get().copied().unwrap_or("not initialized yet")
}

pub fn cash_readback() -> Option<i64> {
    if available() {
        let v = CASH_READ.load(Ordering::Acquire);
        (v != UNKNOWN).then_some(v)
    } else {
        None
    }
}

pub fn bank_readback() -> Option<i64> {
    if available() {
        let v = BANK_READ.load(Ordering::Acquire);
        (v != UNKNOWN).then_some(v)
    } else {
        None
    }
}

pub fn cash_text() -> String {
    cash_readback().map_or_else(|| "-".to_string(), money)
}

pub fn bank_text() -> String {
    bank_readback().map_or_else(|| "-".to_string(), money)
}

pub fn cash_step_text(idx: usize) -> String {
    money(CASH_STEPS[idx.min(CASH_STEPS.len() - 1)])
}

pub fn bank_step_text(idx: usize) -> String {
    money(BANK_STEPS[idx.min(BANK_STEPS.len() - 1)])
}

/// Amount actually paid for an Add Cash request: `min(amount, WALLET_CAP - current)`.
/// Zero means the wallet is already at the cap.
fn cash_add_pay(before: i64, amount: i64) -> i64 {
    if before >= WALLET_CAP || amount < 1 {
        0
    } else {
        amount.min(WALLET_CAP - before)
    }
}

/// Amount actually paid for an Add Bank request: `min(amount, BANK_CAP - current)`.
/// Zero means the bank account is already at the cap.
fn bank_add_pay(before: i64, amount: i64) -> i64 {
    if before >= BANK_CAP || amount < 1 {
        0
    } else {
        amount.min(BANK_CAP - before)
    }
}

fn bank_gain_result(before: i64, target: i64, after: i64) -> &'static str {
    if after == target {
        "ok"
    } else if after > before {
        "partial"
    } else {
        "unconfirmed"
    }
}

/// Preview/screenshot fixture only: makes the readback getters return these
/// values in the offline preview process (never calls game code).
pub fn preview_fill(cash: i64, bank: i64) {
    AVAILABLE.store(true, Ordering::Release);
    CASH_READ.store(cash, Ordering::Release);
    BANK_READ.store(bank, Ordering::Release);
}

fn enqueue(cmd: Cmd) -> bool {
    if !available() {
        return false;
    }
    let valid = match cmd {
        Cmd::AddCash(a) | Cmd::AddBank(a) => a >= 1,
    };
    if !valid {
        return false;
    }
    QUEUE.lock().unwrap_or_else(|e| e.into_inner()).push_back(cmd);
    true
}

pub fn request_add_cash(amount: i64) -> bool {
    enqueue(Cmd::AddCash(amount))
}
pub fn request_add_bank(amount: i64) -> bool {
    enqueue(Cmd::AddBank(amount))
}

static QUEUE: Mutex<std::collections::VecDeque<Cmd>> = Mutex::new(std::collections::VecDeque::new());

#[derive(Clone, Copy)]
enum PendingKind {
    AddCash {
        inv: usize,
        requested: i64,
        paid: i64,
        before: i64,
    },
    AddBank {
        requested: i64,
        paid: i64,
        before: i64,
        target: i64,
    },
}

struct Pending {
    kind: PendingKind,
    ticks_left: u16,
}

static PENDING: Mutex<Option<Pending>> = Mutex::new(None);

// ---- Build and signature check -------------------------------------------------

struct Sig {
    rva: usize,
    bytes: &'static [u8],
}

const SIGS: &[Sig] = &[
    Sig { rva: RVA_READY, bytes: &[0x48, 0x89, 0xD0, 0x48, 0x85, 0xD2, 0x74, 0x0A, 0x89, 0xCA, 0x48, 0x89] },
    Sig { rva: RVA_CURRENCY_DEF, bytes: &[0x56, 0x48, 0x8B, 0x05, 0x58, 0xE8, 0x87, 0x07, 0x48, 0x85, 0xC0, 0x74] },
    Sig { rva: RVA_ENTITY_FROM_HANDLE, bytes: &[0x48, 0x83, 0xEC, 0x28, 0xE8, 0x17, 0x00, 0x00, 0x00, 0x48, 0x85, 0xC0] },
    Sig { rva: RVA_INV_CASH, bytes: &[0x48, 0x85, 0xC9, 0x74, 0x10, 0xBA, 0x83, 0x70, 0x40, 0x7C, 0x41, 0xB8] },
    Sig { rva: RVA_PAY, bytes: &[0x4D, 0x85, 0xC9, 0x0F, 0x8F, 0xA7, 0x7E, 0xCC, 0x01, 0x8B, 0x05, 0x41] },
    Sig { rva: RVA_BANK_GET, bytes: &[0x48, 0x83, 0xEC, 0x28, 0x48, 0x8B, 0x05, 0x1D, 0xA5, 0xFD, 0x09, 0x48] },
    Sig { rva: RVA_NEW_TRANSACTION, bytes: &[0x48, 0x83, 0xEC, 0x28, 0x89, 0xD0, 0x48, 0x8D, 0x54, 0x24, 0x27, 0x44] },
    Sig { rva: RVA_FIND_SLOTS, bytes: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81] },
    Sig { rva: RVA_MAKE_CHANGE, bytes: &[0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0x48] },
    Sig { rva: RVA_ADD_CHANGE, bytes: &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x81, 0xEC, 0x18, 0x02, 0x00, 0x00] },
    Sig { rva: RVA_FREE_CHANGE, bytes: &[0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x48] },
    Sig { rva: RVA_COMMIT, bytes: &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x89, 0xD6, 0x49, 0x8B] },
    Sig { rva: RVA_FREE, bytes: &[0xE9, 0x1B, 0x00, 0x00, 0x00, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC] },
];

fn set_reason(r: &'static str) -> bool {
    let _ = REASON.set(r);
    false
}

/// Checks the game image and every RVA this service calls. Logs one line.
pub unsafe fn init(base: usize, image_size: usize) {
    if CHECKED.swap(true, Ordering::AcqRel) {
        return;
    }
    BASE.store(base, Ordering::Release);
    let mut why: &'static str = "unknown";
    let mut available_now = false;
    if base == 0 || image_size != IMAGE_SIZE {
        why = "game build image size mismatch (needs 1.0.2.1)";
    } else {
        // PE header: DOS e_lfanew at +0x3C, PE timestamp at +8, SizeOfImage at +0x50.
        let mut pe_off_bytes = [0u8; 4];
        let mut stamp_bytes = [0u8; 4];
        let mut size_bytes = [0u8; 4];
        let pe_off = if crate::player::safe_read_bytes(base + 0x3C, &mut pe_off_bytes) {
            u32::from_le_bytes(pe_off_bytes) as usize
        } else {
            0
        };
        let ok = pe_off >= 0x40
            && pe_off <= 0x1000
            && crate::player::safe_read_bytes(base + pe_off + 8, &mut stamp_bytes)
            && crate::player::safe_read_bytes(base + pe_off + 0x50, &mut size_bytes);
        if !ok {
            why = "game PE header unreadable";
        } else {
            let stamp = u32::from_le_bytes(stamp_bytes);
            let size = crate::title_image_size(u32::from_le_bytes(size_bytes)) as usize;
            if stamp != BUILD_STAMP || size != IMAGE_SIZE {
                why = "game build is not 1.0.2.1";
            } else {
                let mut bad = 0usize;
                for (i, sig) in SIGS.iter().enumerate() {
                    if sig.rva + sig.bytes.len() > image_size {
                        bad = i + 1;
                        break;
                    }
                    let mut got = [0u8; 16];
                    let n = sig.bytes.len();
                    if !crate::player::safe_read_bytes(base + sig.rva, &mut got[..n])
                        || &got[..n] != sig.bytes
                    {
                        bad = i + 1;
                        break;
                    }
                }
                if bad != 0 {
                    let sig = &SIGS[bad - 1];
                    log(&format!(
                        "init available=false reason=signature_mismatch rva=0x{:X}",
                        sig.rva
                    ));
                } else {
                    available_now = true;
                }
            }
        }
    }
    AVAILABLE.store(available_now, Ordering::Release);
    if !available_now {
        set_reason(why);
        log(&format!("init available=false reason={why}"));
    } else {
        log("init available=true build=1.0.2.1");
    }
}

fn require_available() -> Option<usize> {
    let avail = AVAILABLE.load(Ordering::Acquire);
    if !avail {
        return None;
    }
    let base = BASE.load(Ordering::Acquire);
    (base != 0).then_some(base)
}

// ---- Direct game function signatures ------------------------------------------

type EntityFromHandleFn = unsafe extern "C-unwind" fn(u32) -> usize;
type ReadyFn = unsafe extern "C-unwind" fn(u32, u64) -> u32;
type CurrencyDefFn = unsafe extern "C-unwind" fn(u32) -> usize;
type InventoryCashFn = unsafe extern "C-unwind" fn(usize) -> i64;
type BankGetFn = unsafe extern "C-unwind" fn() -> i64;
type PayFn = unsafe extern "C-unwind" fn(usize, *mut u32, u32, i64, u32, *const u8);
type NewTransactionFn = unsafe extern "C-unwind" fn(usize, u32, u8, u32) -> usize;
type FindSlotsFn =
    unsafe extern "C-unwind" fn(usize, u32, i64, *mut SlotList, usize, usize) -> u8;
type MakeChangeFn = unsafe extern "C-unwind" fn(
    usize,
    u32,
    i64,
    usize,
    u32,
    u8,
    u32,
    usize,
    u64,
    u8,
);
type AddChangeFn = unsafe extern "C-unwind" fn(usize, usize, u8);
type FreeChangeFn = unsafe extern "C-unwind" fn(usize);
type CommitFn = unsafe extern "C-unwind" fn(usize, *mut u32, *mut usize);
type FreeFn = unsafe extern "C-unwind" fn(usize);
type DeleteTransactionFn = unsafe extern "C-unwind" fn(usize, u32);

#[repr(C, align(16))]
struct SlotList {
    capacity: u32,
    count: u32,
    data: *mut u8,
    own: [u8; 4 * SLOT_SIZE],
}

unsafe fn inventory_current(base: usize) -> Option<(usize, u32, u64, usize)> {
    let info: usize = crate::player::safe_read(base.checked_add(RVA_LOCAL_PLAYER)?)?;
    if !crate::player::plausible_ptr(info) {
        return None;
    }
    let handle: u32 = crate::player::safe_read(info.wrapping_add(OFF_HANDLE))?;
    if handle == 0 {
        return None;
    }
    let entity_fn: EntityFromHandleFn =
        std::mem::transmute(base.checked_add(RVA_ENTITY_FROM_HANDLE)?);
    let inv = entity_fn(handle);
    if !crate::player::plausible_ptr(inv) {
        return None;
    }
    let id: u32 = crate::player::safe_read(inv.wrapping_add(OFF_INV_ID))?;
    let storage: u64 = crate::player::safe_read(inv.wrapping_add(OFF_INV_STORAGE))?;
    let query: usize = crate::player::safe_read(inv.wrapping_add(OFF_INV_QUERY))?;
    if !crate::player::plausible_ptr(query) {
        return None;
    }
    Some((inv, id, storage, query))
}

unsafe fn inventory_cash(base: usize, inv: usize) -> Option<i64> {
    let f: InventoryCashFn = std::mem::transmute(base.checked_add(RVA_INV_CASH)?);
    let v = f(inv);
    (0..=MAX_PLAUSIBLE).contains(&v).then_some(v)
}

unsafe fn bank_balance(base: usize) -> Option<i64> {
    let f: BankGetFn = std::mem::transmute(base.checked_add(RVA_BANK_GET)?);
    let v = f();
    (0..=MAX_PLAUSIBLE).contains(&v).then_some(v)
}

unsafe fn ready_ok(base: usize, id: u32, storage: u64) -> bool {
    let Some(addr) = base.checked_add(RVA_READY) else {
        return false;
    };
    let f: ReadyFn = std::mem::transmute(addr);
    f(id, storage) != 0
}

unsafe fn currency_def(base: usize, bucket: u32) -> Option<usize> {
    let f: CurrencyDefFn = std::mem::transmute(base.checked_add(RVA_CURRENCY_DEF)?);
    let p = f(bucket);
    crate::player::plausible_ptr(p).then_some(p)
}

// ---- Actions --------------------------------------------------------------------

unsafe fn refresh_readback(base: usize) {
    if let Some(v) = bank_balance(base) {
        BANK_READ.store(v, Ordering::Release);
    }
    match inventory_current(base) {
        Some((inv, ..)) => {
            if let Some(v) = inventory_cash(base, inv) {
                CASH_READ.store(v, Ordering::Release);
            } else {
                CASH_READ.store(UNKNOWN, Ordering::Release);
            }
        }
        None => {
            CASH_READ.store(UNKNOWN, Ordering::Release);
        }
    }
}

unsafe fn handle_add_cash(base: usize, amount: i64) {
    let Some((inv, id, storage, query)) = inventory_current(base) else {
        log(&format!(
            "action=add_cash path=pay amount={amount} paid=0 before=- target=- after=- delta=0 readback=- result=no_player"
        ));
        return;
    };
    if !ready_ok(base, id, storage) {
        log(&format!(
            "action=add_cash path=pay amount={amount} paid=0 before=- target=- after=- delta=0 readback=- result=not_ready"
        ));
        return;
    }
    let Some(before) = inventory_cash(base, inv) else {
        log(&format!(
            "action=add_cash path=pay amount={amount} paid=0 before=- target=- after=- delta=0 readback=- result=invalid"
        ));
        return;
    };
    let readback_before = money(before);
    let pay = cash_add_pay(before, amount);
    if pay == 0 {
        CASH_READ.store(before, Ordering::Release);
        log(&format!(
            "action=add_cash path=pay amount={amount} paid=0 before={before} target={before} after={before} delta=0 readback={readback_before} result=at_limit"
        ));
        return;
    }
    let target = before + pay;
    let Some(none) = crate::player::safe_read::<u32>(base + RVA_NO_TRANSACTION) else {
        log(&format!(
            "action=add_cash path=pay amount={amount} paid={pay} before={before} target={target} after={before} delta=0 readback={readback_before} result=unavailable"
        ));
        return;
    };
    let mut tx = none;
    let flags: u8 = 0;
    let pay_fn: PayFn = std::mem::transmute(base + RVA_PAY);
    pay_fn(query, &mut tx, MONEY_ITEM, pay, PAY_REASON, &flags);
    if tx == none {
        log(&format!(
            "action=add_cash path=pay amount={amount} paid={pay} before={before} target={target} after={before} delta=0 readback={readback_before} result=refused"
        ));
        return;
    }
    // The game books the payment on its own time; poll across ticks.
    let after = inventory_cash(base, inv).unwrap_or(before);
    if after > before {
        CASH_READ.store(after, Ordering::Release);
        let result = if after == target { "ok" } else { "partial" };
        log(&format!(
            "action=add_cash path=pay amount={amount} paid={pay} before={before} target={target} after={after} delta={} readback={} result={result}",
            after - before,
            money(after)
        ));
        return;
    }
    *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = Some(Pending {
        kind: PendingKind::AddCash {
            inv,
            requested: amount,
            paid: pay,
            before,
        },
        ticks_left: 90,
    });
}

struct BankAddStart {
    before: i64,
    target: i64,
    paid: i64,
}

unsafe fn start_bank_add(base: usize, amount: i64) -> Result<BankAddStart, Outcome> {
    if amount < 1 {
        return Err(Outcome::Invalid);
    }
    let Some((_inv, id, storage, query)) = inventory_current(base) else {
        return Err(Outcome::NoPlayer);
    };
    if !ready_ok(base, id, storage) {
        return Err(Outcome::NotReady);
    }
    let before = bank_balance(base).ok_or(Outcome::Unavailable)?;
    let pay = bank_add_pay(before, amount);
    if pay == 0 {
        BANK_READ.store(before, Ordering::Release);
        return Err(Outcome::AtLimit);
    }
    let target = before + pay;
    let def = currency_def(base, BUCKET_BANK).ok_or(Outcome::Refused)?;
    let none = crate::player::safe_read::<u32>(base + RVA_NO_TRANSACTION).ok_or(Outcome::Unavailable)?;
    let new_tx: NewTransactionFn = std::mem::transmute(base + RVA_NEW_TRANSACTION);
    let mut tx = new_tx(query, PAY_REASON, 0, 0);
    if tx == 0 {
        return Err(Outcome::Refused);
    }
    let mut slots = SlotList {
        capacity: 4,
        count: 0,
        data: std::ptr::null_mut(),
        own: [0u8; 4 * SLOT_SIZE],
    };
    slots.data = slots.own.as_mut_ptr();
    let find_slots: FindSlotsFn = std::mem::transmute(base + RVA_FIND_SLOTS);
    let found = find_slots(query, MONEY_ITEM, pay, &mut slots, def, 0) != 0;
    let mut fits: i64 = 0;
    let mut seen_parts = 0usize;
    let make_change: MakeChangeFn = std::mem::transmute(base + RVA_MAKE_CHANGE);
    let add_change: AddChangeFn = std::mem::transmute(base + RVA_ADD_CHANGE);
    let free_change: FreeChangeFn = std::mem::transmute(base + RVA_FREE_CHANGE);
    let mut no_item_id = [0u8; 16];
    let have_id = crate::player::safe_read_bytes(base + RVA_NO_ITEM_ID, &mut no_item_id);
    let mut count = 0usize;
    if found && !slots.data.is_null() {
        count = (slots.count as usize).min(64);
        for k in 0..count {
            let slot = slots.data.wrapping_add(k * SLOT_SIZE);
            let slot_id = crate::player::safe_read::<u32>(slot.wrapping_add(0x30) as usize).unwrap_or(0);
            let part = crate::player::safe_read::<i64>(slot.wrapping_add(0x20) as usize).unwrap_or(0);
            let g0 = crate::player::safe_read::<u64>(slot as usize).unwrap_or(0);
            let g1 = crate::player::safe_read::<u64>(slot.wrapping_add(8) as usize).unwrap_or(0);
            if slot_id == 0 || g0 == 0 || g1 == 0 || part <= 0 || !have_id {
                continue;
            }
            seen_parts += 1;
            let mut change = [0u8; 0x200];
            make_change(
                change.as_mut_ptr() as usize,
                MONEY_ITEM,
                part,
                slot as usize,
                slot_id,
                0,
                PAY_REASON,
                no_item_id.as_ptr() as usize,
                0,
                1,
            );
            add_change(tx, change.as_mut_ptr() as usize, 0);
            free_change(change.as_mut_ptr() as usize);
            fits += part;
        }
    }
    let changes = crate::player::safe_read::<u32>(tx + OFF_TX_CHANGES).unwrap_or(0);
    let mut transaction = none;
    let mut delete_tx = false;
    if changes != 0 {
        let commit: CommitFn = std::mem::transmute(base + RVA_COMMIT);
        commit(query, &mut transaction, &mut tx);
    } else {
        delete_tx = true;
    }
    if slots.data != slots.own.as_mut_ptr() && !slots.data.is_null() {
        let free: FreeFn = std::mem::transmute(base + RVA_FREE);
        free(slots.data as usize);
    }
    if delete_tx && tx != 0 {
        if let Some(vt) = crate::player::safe_read::<usize>(tx) {
            if crate::player::plausible_ptr(vt) {
                if let Some(addr) = crate::player::safe_read::<usize>(vt + 3 * 8) {
                    let del: DeleteTransactionFn = std::mem::transmute(addr);
                    del(tx, 1);
                }
            }
        }
    }
    if !have_id {
        return Err(Outcome::Refused);
    }
    if transaction == none {
        if found && seen_parts == 0 && count > 0 {
            return Err(Outcome::AccountFull);
        }
        return Err(Outcome::Refused);
    }
    let paid_now = if fits > 0 { pay.min(fits) } else { pay };
    Ok(BankAddStart {
        before,
        target,
        paid: paid_now,
    })
}

unsafe fn handle_add_bank(base: usize, amount: i64) {
    let start = match start_bank_add(base, amount) {
        Ok(s) => s,
        Err(e) => {
            let now = bank_balance(base);
            if let Some(v) = now {
                BANK_READ.store(v, Ordering::Release);
            }
            let before_txt = now.map_or_else(|| "-".to_string(), |v| v.to_string());
            let target_txt = now.map_or_else(
                || "-".to_string(),
                |b| bank_add_pay(b, amount).saturating_add(b).to_string(),
            );
            let readback = now.map_or_else(|| "-".to_string(), money);
            log(&format!(
                "action=add_bank path=transaction amount={amount} paid=0 before={before_txt} target={target_txt} after={before_txt} delta=0 readback={readback} result={}",
                e.as_str()
            ));
            return;
        }
    };
    let after_now = bank_balance(base).unwrap_or(start.before);
    if after_now > start.before {
        BANK_READ.store(after_now, Ordering::Release);
        let result = bank_gain_result(start.before, start.target, after_now);
        log(&format!(
            "action=add_bank path=transaction amount={amount} paid={} before={} target={} after={} delta={} readback={} result={result}",
            start.paid,
            start.before,
            start.target,
            after_now,
            after_now - start.before,
            money(after_now)
        ));
        return;
    }
    *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = Some(Pending {
        kind: PendingKind::AddBank {
            requested: amount,
            paid: start.paid,
            before: start.before,
            target: start.target,
        },
        ticks_left: 180,
    });
}

unsafe fn poll_pending(base: usize) {
    let Some(mut pending) = PENDING.lock().unwrap_or_else(|e| e.into_inner()).take() else {
        return;
    };
    let mut done = false;
    match pending.kind {
        PendingKind::AddCash {
            inv,
            requested,
            paid,
            before,
        } => {
            let after = inventory_current(base)
                .filter(|&(cur, ..)| cur == inv)
                .and_then(|(cur, ..)| inventory_cash(base, cur))
                .unwrap_or(before);
            let target = before + paid;
            if after > before {
                CASH_READ.store(after, Ordering::Release);
                let result = if after == target { "ok" } else { "partial" };
                log(&format!(
                    "action=add_cash path=pay amount={requested} paid={paid} before={before} target={target} after={after} delta={} readback={} result={result}",
                    after - before,
                    money(after)
                ));
                done = true;
            } else if pending.ticks_left == 0 {
                log(&format!(
                    "action=add_cash path=pay amount={requested} paid={paid} before={before} target={target} after={after} delta=0 readback={} result=unconfirmed",
                    money(after)
                ));
                done = true;
            }
        }
        PendingKind::AddBank {
            requested,
            paid,
            before,
            target,
        } => {
            let after = bank_balance(base).unwrap_or(before);
            if after > before {
                BANK_READ.store(after, Ordering::Release);
                let result = bank_gain_result(before, target, after);
                log(&format!(
                    "action=add_bank path=transaction amount={requested} paid={paid} before={before} target={target} after={after} delta={} readback={} result={result}",
                    after - before,
                    money(after)
                ));
                done = true;
            } else if pending.ticks_left == 0 {
                log(&format!(
                    "action=add_bank path=transaction amount={requested} paid={paid} before={before} target={target} after={after} delta=0 readback={} result=unconfirmed",
                    money(after)
                ));
                done = true;
            }
        }
    }
    if !done {
        pending.ticks_left = pending.ticks_left.saturating_sub(1);
        *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = Some(pending);
    } else {
        // Read the other side too so both rows are fresh after an action.
        refresh_readback(base);
    }
}

/// Runs on the ViceHook script fiber once per frame.
pub unsafe fn tick(_me: Option<[u64; 2]>, _game_base: usize, frame: u32) {
    let Some(base) = require_available() else {
        return;
    };
    if !FIRST_READ.swap(true, Ordering::AcqRel) || frame % 12 == 0 {
        refresh_readback(base);
    }
    if PENDING.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
        poll_pending(base);
        return;
    }
    let cmd = QUEUE.lock().unwrap_or_else(|e| e.into_inner()).pop_front();
    let Some(cmd) = cmd else {
        return;
    };
    match cmd {
        Cmd::AddCash(amount) => handle_add_cash(base, amount),
        Cmd::AddBank(amount) => handle_add_bank(base, amount),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn money_groups_thousands() {
        assert_eq!(money(0), "$0");
        assert_eq!(money(5), "$5");
        assert_eq!(money(999), "$999");
        assert_eq!(money(1_000), "$1,000");
        assert_eq!(money(12_345), "$12,345");
        assert_eq!(money(20_000), "$20,000");
        assert_eq!(money(999_999_999), "$999,999,999");
        assert_eq!(money(2_000_000), "$2,000,000");
        assert_eq!(money(-1_234), "-$1,234");
    }

    #[test]
    fn step_tables_are_ascending_and_bounded() {
        assert!(CASH_STEPS.windows(2).all(|w| w[0] < w[1]));
        assert!(BANK_STEPS.windows(2).all(|w| w[0] < w[1]));
        assert!(*CASH_STEPS.last().unwrap() <= WALLET_CAP);
        assert!(*BANK_STEPS.last().unwrap() <= BANK_CAP);
        assert_eq!(*BANK_STEPS.last().unwrap(), BANK_CAP);
        assert!(BANK_STEPS.iter().all(|&s| s <= 2_000_000));
        assert!(!BANK_STEPS.contains(&10_000_000));
        assert!(!BANK_STEPS.contains(&100_000_000));
        assert!(CASH_STEPS.contains(&CASH_STEPS[CASH_DEFAULT_IDX]));
        assert!(BANK_STEPS.contains(&BANK_STEPS[BANK_DEFAULT_IDX]));
        assert_eq!(BANK_STEPS[BANK_DEFAULT_IDX], 100_000);
        assert_eq!(CASH_STEPS[nearest_cash_step(4_800)], 5_000);
        assert_eq!(BANK_STEPS[nearest_bank_step(120_000)], 100_000);
        assert_eq!(BANK_STEPS[nearest_bank_step(1_600_000)], 1_500_000);
        assert_eq!(BANK_STEPS[nearest_bank_step(999_999_999)], 2_000_000);
        assert_eq!(BANK_STEPS[nearest_bank_step(-50)], 1_000);
    }

    #[test]
    fn outcome_and_step_text_helpers() {
        assert_eq!(Outcome::Ok.as_str(), "ok");
        assert_eq!(Outcome::AtLimit.as_str(), "at_limit");
        assert_eq!(cash_step_text(CASH_DEFAULT_IDX), "$5,000");
        assert_eq!(bank_step_text(BANK_DEFAULT_IDX), "$100,000");
        assert_eq!(cash_step_text(999), "$20,000");
    }

    #[test]
    fn readback_is_unavailable_before_init() {
        // AVAILABLE starts false in the test process unless init ran.
        if !available() {
            assert_eq!(cash_readback(), None);
            assert_eq!(bank_readback(), None);
            assert_eq!(cash_text(), "-");
            assert_eq!(bank_text(), "-");
        }
    }

    #[test]
    fn add_pay_clamps_to_wallet_and_bank_caps() {
        assert_eq!(cash_add_pay(0, 5_000), 5_000);
        assert_eq!(cash_add_pay(18_000, 5_000), 2_000);
        assert_eq!(cash_add_pay(19_999, 5_000), 1);
        assert_eq!(cash_add_pay(19_999, 20_000), 1);
        assert_eq!(cash_add_pay(WALLET_CAP, 5_000), 0);
        assert_eq!(cash_add_pay(WALLET_CAP + 5, 5_000), 0);
        assert_eq!(cash_add_pay(5_000, 0), 0);
        assert_eq!(bank_add_pay(0, 1_000), 1_000);
        assert_eq!(bank_add_pay(100_000, 15_000), 15_000);
        assert_eq!(bank_add_pay(1_999_000, 5_000), 1_000);
        assert_eq!(bank_add_pay(2_000_000, 1_000), 0);
        assert_eq!(bank_add_pay(1_999_999, 2_000_000), 1);
        assert_eq!(bank_add_pay(BANK_CAP - 1, BANK_CAP), 1);
        assert_eq!(bank_add_pay(BANK_CAP, 1_000), 0);
        assert_eq!(bank_add_pay(BANK_CAP + 5, 1_000), 0);
        assert_eq!(bank_add_pay(100_000, 0), 0);
        // The paid amount always lands exactly on the cap, never past it.
        for (before, amount) in [(18_000, 5_000), (19_999, 20_000), (0, 20_000)] {
            assert_eq!(before + cash_add_pay(before, amount), WALLET_CAP.min(before + amount));
        }
        for (before, amount) in [(0, 2_000_000), (1_500_000, 2_000_000), (1_999_000, 50_000)] {
            assert_eq!(
                before + bank_add_pay(before, amount),
                BANK_CAP.min(before + amount),
                "before {before} amount {amount}"
            );
        }
    }

    #[test]
    fn bank_gain_result_classifies_gain() {
        assert_eq!(bank_gain_result(100_000, 250_000, 250_000), "ok");
        assert_eq!(bank_gain_result(100_000, 250_000, 150_000), "partial");
        assert_eq!(bank_gain_result(100_000, 250_000, 100_000), "unconfirmed");
    }
}
