//! The game's own mission replay. Its scripts hold a complete, unused replay: a
//! service that stores the context, reloads the newest save, runs one mission in a
//! sandbox and returns to the save. The shipped scripts never create that service
//! and drop a replayed mission whose story conditions no longer hold. Six
//! same-size script patches change that, in memory only and all or none. They
//! contain script instructions alone, nothing in them refers to this module.
//!
//! The story script starts anew with every save load; the patch is checked and
//! written right before its first instruction (`on_script_entry`). A replay is then
//! asked for with one script event (`request`).
use super::probe::{Live, Mem};
use std::sync::{
    Mutex,
    atomic::{AtomicU8, AtomicU32, Ordering},
};

/// Name hashes, code sizes and layout of the two scripts (build 1.0.2.1).
const STORY: u32 = 0x5B5E_EFFE;
const HUB: u32 = 0x17CA_1D94;
const STORY_CODE: u32 = 0x5_B326;
const HUB_CODE: u32 = 0x2E_DE2D;
/// The story script's only entry point.
const STORY_ENTRY: usize = 0x5_1BD4;
/// The hub among the story script's imports.
const HUB_IMPORT: usize = 3;
const PROGRAM_NAME: usize = 0x10;
const PROGRAM_CODE: usize = 0xE8;
const PROGRAM_CODE_SIZE: usize = 0xF8;
const PROGRAM_IMPORT_COUNT: usize = 0x144;
const PROGRAM_IMPORTS: usize = 0x148;
const IMPORT_BYTES: usize = 24;
const THREAD_VALID: usize = 0x10;
const THREAD_FRAME: usize = 0x48;

struct Site {
    /// In the hub script, else in the story script.
    hub: bool,
    at: usize,
    old: &'static [u8],
    new: &'static [u8],
}

const fn hex<const N: usize>(s: &str) -> [u8; N] {
    const fn digit(c: u8) -> u8 {
        match c {
            b'0'..=b'9' => c - b'0',
            b'a'..=b'f' => c - b'a' + 10,
            _ => panic!("not a hex digit"),
        }
    }
    let s = s.as_bytes();
    assert!(s.len() == 2 * N);
    let mut out = [0; N];
    let mut i = 0;
    while i < N {
        out[i] = digit(s[2 * i]) << 4 | digit(s[2 * i + 1]);
        i += 1;
    }
    out
}

/// In writing order: the helpers before anything that calls them, and the call that
/// brings the replay to life last.
///
/// The helpers, as script code:
/// `confirm(service)`  runs the service's own start as a coroutine, without the
///                     confirmation screen that has no content;
/// `install(a, b, c)`  the original call, then `new` the replay service into the
///                     story's empty slot and `new` its event receiver;
/// `mark(service, id)` sets an unused bit on that mission's activity. Only a replay gets
///                     there, so for every other start the next two do what the game does;
/// `ready(a)`          the original check, or the activity carries that bit;
/// `withdraw(a, b)`    nothing if the activity carries that bit, else the original call.
const SITES: [Site; 6] = [
    // Code of a function only the receiver below calls: the five helpers.
    Site {
        hub: true,
        at: 0x49C6A,
        old: &hex::<208>("d696e033a7b6fbffaa6ba7b6a4b1b34fa86cd3c1a160f6c251ef99d8326ea087e093bf112c85a160f6c2859427edac76\
             a087aa0dc8112c11a160f6c21539a3f5b017e05e267fa0877c87d06767857be1ada08746dc32ad112c61a160f6c2091d\
             d500b017e05e7be177a08708dc32776767857be139a087d2dc3239112c25a160fbffcb44a7b6a4a087a4dd0bb017e05e\
             676785112c85dc32a4dd0b972311dc32a4dd0b97237ca1601a907be16ea08703dc326e97237ca160f6c2c9b413e2b017\
             e05e7be130a087d5dc32306767857be1"),
        new: &hex::<208>("37abd5038bad7a080616850af122c17393855eb1b3111a3c97c1801e506237ab757a08b78cf410b1b3e0ea64e5c1038b\
             85c60685fbffd300a7b6a4f4108b3485a160fbff5e8aa7b6a4fbff6226a7b6a4dd0b07efa38b34858b34d58b34ad6840\
             4f6a2497506237ab25038badc606edc6064db78c3e5d856840aaf52a1120a6d519b719b74cfe052758531acd112c0550\
             6237abd58982ed1fcd65daef22a4b57a084cfe05275853a0c41acd8de637ab75b78c4cfe05275853a0c420a67cdd0b8d\
             e67a08b78cf410b1b385b7f890c18de6"),
    },
    // Mission start, in the block that only runs with the replay flag set: mark the
    // activity (`mark`). The room comes from sharing a failure exit with the check above.
    Site {
        hub: true,
        at: 0x2DDB10,
        old: &hex::<33>("bbf0c54cfed51fcdb5ffef22a4b5d73230bbf0c5b1b385ec2facc12c9530bba7b6"),
        new: &hex::<33>("bbf0c54cfed51fcdb5ffef22a4b520a6e5bbf03dbbf0c54cfed5b1b385842b22c1"),
    },
    // Activity state machine: a marked activity counts as ready (`ready`).
    Site {
        hub: true,
        at: 0x2341AD,
        old: &hex::<11>("4cfeed1fcd65daef22a4b5"),
        new: &hex::<11>("b1b385932b22c100000000"),
    },
    // The second place with the same check.
    Site {
        hub: true,
        at: 0x23421C,
        old: &hex::<11>("4cfeed1fcd65daef22a4b5"),
        new: &hex::<11>("b1b385932b22c100000000"),
    },
    // Withdrawal of an activity whose own conditions fail: skipped for a marked one (`withdraw`).
    Site {
        hub: true,
        at: 0x2E6FFA,
        old: &hex::<7>("b1b385b7f890c1"),
        new: &hex::<7>("b1b385875622c1"),
    },
    // Start of the story: register the replay service and its receiver (`install`). Written last.
    Site {
        hub: false,
        at: 0x51530,
        old: &hex::<7>("b1b3e0ea64e5c1"),
        new: &hex::<7>("b1b3aa3c2b22c1"),
    },
];

/// Reads as in `Mem`, plus the few writes of the patch.
trait Scripts: Mem {
    fn write(&self, addr: usize, bytes: &[u8]) -> bool;
    fn u32(&self, addr: usize) -> Option<u32> {
        let mut b = [0; 4];
        self.read(addr, &mut b).then(|| u32::from_le_bytes(b))
    }
    fn ptr(&self, addr: usize) -> Option<usize> {
        let mut b = [0; 8];
        self.read(addr, &mut b).then(|| u64::from_le_bytes(b) as usize)
    }
    fn holds(&self, addr: usize, want: &[u8]) -> bool {
        let mut b = vec![0; want.len()];
        self.read(addr, &mut b) && b == want
    }
}

impl Scripts for Live {
    fn write(&self, addr: usize, bytes: &[u8]) -> bool {
        use std::ffi::c_void;
        const PAGE_READWRITE: u32 = 4;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn VirtualProtect(a: *mut c_void, n: usize, new: u32, old: *mut u32) -> i32;
            fn WriteProcessMemory(p: *mut c_void, a: *mut c_void, b: *const c_void, n: usize, put: *mut usize) -> i32;
            fn GetCurrentProcess() -> *mut c_void;
        }
        let at = addr as *mut c_void;
        let (mut old, mut put) = (0, 0);
        // SAFETY: the OS validates the range; callers compared its bytes just before.
        unsafe {
            if VirtualProtect(at, bytes.len(), PAGE_READWRITE, &mut old) == 0 {
                return false;
            }
            let ok = WriteProcessMemory(GetCurrentProcess(), at, bytes.as_ptr().cast(), bytes.len(), &mut put) != 0;
            VirtualProtect(at, bytes.len(), old, &mut old);
            ok && put == bytes.len()
        }
    }
}

/// Addresses of all sites, from the loaded story script and its import table.
fn locate(m: &dyn Scripts, story: usize) -> Result<[usize; SITES.len()], &'static str> {
    let script = |program: usize, name: u32, size: u32| {
        (m.u32(program + PROGRAM_NAME)? == name && m.u32(program + PROGRAM_CODE_SIZE)? == size)
            .then(|| m.ptr(program + PROGRAM_CODE))
            .flatten()
    };
    let story_code = script(story, STORY, STORY_CODE).ok_or("story script differs")?;
    let hub = m
        .u32(story + PROGRAM_IMPORT_COUNT)
        .filter(|n| *n as usize > HUB_IMPORT)
        .and_then(|_| m.ptr(story + PROGRAM_IMPORTS))
        .and_then(|table| m.ptr(table + HUB_IMPORT * IMPORT_BYTES))
        .ok_or("hub script not linked")?;
    let hub_code = script(hub, HUB, HUB_CODE).ok_or("hub script differs")?;
    Ok(SITES.each_ref().map(|s| s.at + if s.hub { hub_code } else { story_code }))
}

fn is_patched(m: &dyn Scripts, at: &[usize]) -> bool {
    SITES.iter().zip(at).all(|(s, a)| m.holds(*a, s.new))
}

/// Writes the sites that still hold their original bytes. Any other byte anywhere
/// means no write at all; a write that fails takes the earlier ones back.
fn patch(m: &dyn Scripts, story: usize) -> Result<[usize; SITES.len()], &'static str> {
    let at = locate(m, story)?;
    let mut todo = Vec::new();
    for (s, a) in SITES.iter().zip(at) {
        if m.holds(a, s.old) {
            todo.push((s, a));
        } else if !m.holds(a, s.new) {
            return Err("script bytes differ");
        }
    }
    for (i, (s, a)) in todo.iter().enumerate() {
        if !(m.write(*a, s.new) && m.holds(*a, s.new)) {
            // Newest first, and stop at a failure: a call never outlives its helper.
            for (s, a) in todo[..=i].iter().rev() {
                if !(m.write(*a, s.old) && m.holds(*a, s.old)) {
                    return Err("write failed, not taken back");
                }
            }
            return Err("write failed");
        }
    }
    Ok(at)
}

/// Whether a replay can be asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum State {
    /// The story script has not started since this module came in.
    NotSeen,
    Ready,
    Failed,
}

static STATE: AtomicU8 = AtomicU8::new(State::NotSeen as u8);
static STARTS: AtomicU32 = AtomicU32::new(0);
static AT: Mutex<[usize; SITES.len()]> = Mutex::new([0; SITES.len()]);

/// Runs before the game's script interpreter takes up any script thread, so the
/// usual case is five plain reads. A new story script is caught before its first
/// instruction, which is before the hub code it calls can run.
///
/// # Safety
/// `thread` is the script thread the interpreter is about to run.
pub unsafe fn on_script_entry(thread: usize) {
    // SAFETY: the interpreter itself reads the same thread and frame fields next,
    // and runs the frame's program.
    let story = unsafe {
        let ptr = |a: usize| *(a as *const usize);
        if *((thread + THREAD_VALID) as *const u8) != 1 {
            return;
        }
        let frame = ptr(thread + THREAD_FRAME);
        let (pc, program) = (ptr(frame), ptr(frame + 8));
        if program == 0
            || *((program + PROGRAM_NAME) as *const u32) != STORY
            || pc != ptr(program + PROGRAM_CODE) + STORY_ENTRY
        {
            return;
        }
        program
    };
    let result = if exact_build(&Live, super::probe::base()) { patch(&Live, story) } else { Err("game build differs") };
    let state = match result {
        Ok(at) => {
            *AT.lock().unwrap_or_else(|e| e.into_inner()) = at;
            State::Ready
        }
        Err(_) => State::Failed,
    };
    STATE.store(state as u8, Ordering::Release);
    let starts = STARTS.fetch_add(1, Ordering::AcqRel) + 1;
    crate::log(format!("missions: story script start={starts} replay={}", result.err().unwrap_or("ready")));
}

/// Story script starts seen; one more after a request means its save load began.
pub fn story_starts() -> u32 {
    STARTS.load(Ordering::Acquire)
}

pub fn state() -> State {
    match STATE.load(Ordering::Acquire) {
        0 => State::NotSeen,
        1 => State::Ready,
        _ => State::Failed,
    }
}

/// The game's `post script event(manager, channel, message)`.
const POST_RVA: usize = 0x1B9_6760;
const POST_CODE: [u8; 19] = hex("4157415641554154565755534881ec78010000");
const MANAGER_RVA: usize = 0x78A_EF38;
const BUILD_STAMP: u32 = 0x6AF7_83D4;
const IMAGE_SIZE: u32 = 0xB06_D000;
/// Channel and message type the replay service's receiver waits for.
const CHANNEL: u32 = 0x14B6_FFAA;
const REPLAY: u32 = 0xB841_988C;

/// The one game build the scripts and addresses here belong to, `POST_RVA` untouched.
fn exact_build(m: &dyn Scripts, base: usize) -> bool {
    base != 0
        && m.u32(base + 0x3C).filter(|o| *o <= 0x1000).is_some_and(|o| {
            let pe = base + o as usize;
            m.u32(pe + 8) == Some(BUILD_STAMP) && m.u32(pe + 0x50).map(crate::title_image_size) == Some(IMAGE_SIZE)
        })
        && m.holds(base + POST_RVA, &POST_CODE)
}

fn manager(m: &dyn Scripts, base: usize) -> Option<usize> {
    exact_build(m, base).then(|| m.ptr(base + MANAGER_RVA)).flatten().filter(|p| *p != 0)
}

/// Asks the game to replay mission `id`. Script fiber only: the event is delivered
/// at once when it is posted from a script thread.
pub fn request(id: u32) -> Result<(), &'static str> {
    if state() != State::Ready || !is_patched(&Live, &*AT.lock().unwrap_or_else(|e| e.into_inner())) {
        return Err("scripts not patched");
    }
    let base = super::probe::base();
    let manager = manager(&Live, base).ok_or("no event manager")?;
    // Type, value, second value (the receiver takes this one), 12 unused bytes.
    let message: [u32; 6] = [REPLAY, id, id, 0, 0, 0];
    // SAFETY: the function's bytes were just compared; it copies the message.
    unsafe {
        let post: unsafe extern "C-unwind" fn(usize, u32, *const u32) = std::mem::transmute(base + POST_RVA);
        post(manager, CHANNEL, message.as_ptr());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    const STORY_AT: usize = 0x10_0000;
    const HUB_AT: usize = 0x20_0000;
    const TABLE_AT: usize = 0x30_0000;
    const STORY_CODE_AT: usize = 0x100_0000;
    const HUB_CODE_AT: usize = 0x200_0000;

    /// Two loaded scripts in a few blocks of memory.
    struct Fake {
        blocks: RefCell<Vec<(usize, Vec<u8>)>>,
        writes: Cell<usize>,
        /// This write (counted from 0) and, if set, all later ones fail.
        fail: Cell<Option<(usize, bool)>>,
    }

    impl Mem for Fake {
        fn read(&self, addr: usize, buf: &mut [u8]) -> bool {
            self.blocks.borrow().iter().any(|(at, b)| {
                let part = addr.checked_sub(*at).and_then(|o| b.get(o..o + buf.len()));
                part.map(|p| buf.copy_from_slice(p)).is_some()
            })
        }
    }
    impl Scripts for Fake {
        fn write(&self, addr: usize, bytes: &[u8]) -> bool {
            let n = self.writes.replace(self.writes.get() + 1);
            if self.fail.get().is_some_and(|(k, on)| n == k || (on && n > k)) {
                return false;
            }
            self.set(addr, bytes);
            true
        }
    }
    impl Fake {
        fn new() -> Self {
            let program = |name: u32, code: usize, size: u32| {
                let mut p = vec![0; 0x150];
                p[PROGRAM_NAME..][..4].copy_from_slice(&name.to_le_bytes());
                p[PROGRAM_CODE..][..8].copy_from_slice(&(code as u64).to_le_bytes());
                p[PROGRAM_CODE_SIZE..][..4].copy_from_slice(&size.to_le_bytes());
                p[PROGRAM_IMPORT_COUNT..][..4].copy_from_slice(&7u32.to_le_bytes());
                p[PROGRAM_IMPORTS..][..8].copy_from_slice(&(TABLE_AT as u64).to_le_bytes());
                p
            };
            let f = Fake {
                blocks: RefCell::new(vec![
                    (STORY_AT, program(STORY, STORY_CODE_AT, STORY_CODE)),
                    (HUB_AT, program(HUB, HUB_CODE_AT, HUB_CODE)),
                    (TABLE_AT, vec![0; 7 * IMPORT_BYTES]),
                    (STORY_CODE_AT, vec![0; STORY_CODE as usize]),
                    (HUB_CODE_AT, vec![0; HUB_CODE as usize]),
                ]),
                writes: Cell::new(0),
                fail: Cell::new(None),
            };
            f.set(TABLE_AT + HUB_IMPORT * IMPORT_BYTES, &(HUB_AT as u64).to_le_bytes());
            for s in &SITES {
                f.set(s.at + if s.hub { HUB_CODE_AT } else { STORY_CODE_AT }, s.old);
            }
            f
        }
        fn set(&self, addr: usize, bytes: &[u8]) {
            let mut blocks = self.blocks.borrow_mut();
            let (at, b) = blocks.iter_mut().find(|(at, b)| (*at..at + b.len()).contains(&addr)).unwrap();
            b[addr - *at..][..bytes.len()].copy_from_slice(bytes);
        }
        fn image(&self) -> Vec<(usize, Vec<u8>)> {
            self.blocks.borrow().clone()
        }
    }

    #[test]
    fn sites_fit_their_scripts_and_do_not_overlap() {
        for (i, s) in SITES.iter().enumerate() {
            assert!(s.old.len() == s.new.len() && s.old != s.new);
            assert!(s.at + s.new.len() <= if s.hub { HUB_CODE } else { STORY_CODE } as usize);
            for t in &SITES[i + 1..] {
                assert!(s.hub != t.hub || s.at + s.new.len() <= t.at || t.at + t.new.len() <= s.at);
            }
        }
    }

    #[test]
    fn original_scripts_are_patched_once_and_recognised_again() {
        let f = Fake::new();
        let at = locate(&f, STORY_AT).unwrap();
        assert!(!is_patched(&f, &at));
        assert_eq!(patch(&f, STORY_AT), Ok(at));
        assert!(is_patched(&f, &at) && f.writes.get() == SITES.len());
        // The next save load finds it in place.
        assert_eq!(patch(&f, STORY_AT), Ok(at));
        assert_eq!(f.writes.get(), SITES.len());
        // The story script was loaded anew, the hub was not.
        f.set(at[5], SITES[5].old);
        assert!(!is_patched(&f, &at) && patch(&f, STORY_AT).is_ok() && is_patched(&f, &at));
    }

    #[test]
    fn one_foreign_byte_anywhere_means_no_write_at_all() {
        for k in 0..SITES.len() {
            let f = Fake::new();
            let at = locate(&f, STORY_AT).unwrap();
            let mut odd = SITES[k].old.to_vec();
            *odd.last_mut().unwrap() ^= 1;
            f.set(at[k], &odd);
            assert_eq!(patch(&f, STORY_AT), Err("script bytes differ"));
            assert_eq!(f.writes.get(), 0);
        }
        for (at, why) in [
            (STORY_AT + PROGRAM_CODE_SIZE, "story script differs"),
            (HUB_AT + PROGRAM_CODE_SIZE, "hub script differs"),
            (HUB_AT + PROGRAM_NAME, "hub script differs"),
            (STORY_AT + PROGRAM_IMPORT_COUNT, "hub script not linked"),
        ] {
            let f = Fake::new();
            f.set(at, &[1, 0, 0, 0]);
            assert_eq!((patch(&f, STORY_AT), f.writes.get()), (Err(why), 0));
        }
    }

    #[test]
    fn a_failed_write_takes_the_earlier_ones_back() {
        for k in 0..SITES.len() {
            let f = Fake::new();
            let before = f.image();
            f.fail.set(Some((k, false)));
            assert_eq!(patch(&f, STORY_AT), Err("write failed"));
            assert!(f.image() == before, "site {k}");
            // Nothing can be written any more: the helpers stay while a call to them may.
            let f = Fake::new();
            f.fail.set(Some((k, true)));
            assert_eq!(patch(&f, STORY_AT), Err("write failed, not taken back"));
            assert!(k == 0 || f.holds(HUB_CODE_AT + SITES[0].at, SITES[0].new));
        }
    }

    #[test]
    fn the_event_needs_the_exact_build_and_an_untouched_function() {
        const BASE: usize = 0x4000_0000;
        let f = Fake::new();
        f.blocks.borrow_mut().extend([
            (BASE, vec![0; 0x400]),
            (BASE + POST_RVA, POST_CODE.to_vec()),
            (BASE + MANAGER_RVA, 0x1234u64.to_le_bytes().to_vec()),
        ]);
        f.set(BASE + 0x3C, &0x100u32.to_le_bytes());
        f.set(BASE + 0x108, &BUILD_STAMP.to_le_bytes());
        f.set(BASE + 0x150, &IMAGE_SIZE.to_le_bytes());
        assert_eq!(manager(&f, BASE), Some(0x1234));
        for at in [0x108, 0x150, POST_RVA + 4] {
            let mut old = [0];
            assert!(f.read(BASE + at, &mut old));
            f.set(BASE + at, &[old[0] ^ 1]);
            assert_eq!(manager(&f, BASE), None);
            f.set(BASE + at, &old);
        }
        f.set(BASE + MANAGER_RVA, &[0; 8]);
        assert_eq!((manager(&f, BASE), manager(&f, 0)), (None, None));
    }

    #[test]
    fn nothing_is_asked_for_without_the_patch() {
        assert_eq!((state(), story_starts()), (State::NotSeen, 0));
        assert_eq!(request(1), Err("scripts not patched"));
    }
}
