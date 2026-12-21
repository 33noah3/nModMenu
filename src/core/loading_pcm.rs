//! Local game recordings with a missing-pack fallback. The game acknowledges starts even when the
//! loading mix is silent. Submit once on the overlay thread so a stalled
//! frontend Update cannot swallow open/close in the latest-wins game queue.
use super::*;
use std::sync::{
    OnceLock,
    mpsc::{SyncSender, sync_channel},
};
use std::time::Instant;

#[link(name = "winmm")]
unsafe extern "system" {
    fn PlaySoundW(data: *const u8, module: usize, flags: u32) -> i32;
}

// SND_MEMORY | SND_NODEFAULT | SND_NOSTOP. Synchronous on our own thread,
// so the buffer stays alive, and we never interrupt another PlaySound.
const FLAGS: u32 = 4 | 2 | 16;
const RATE: u32 = 24000;
const SAMPLES: usize = 1440;
const PEAK: i16 = 6800;
const SIZE: usize = 44 + 2 * SAMPLES;
static UPDATES: AtomicU32 = AtomicU32::new(0);
static NEXT: AtomicU32 = AtomicU32::new(1);
static PLAYER: OnceLock<Option<SyncSender<Request>>> = OnceLock::new();

struct Request {
    id: u32,
    cue: Cue,
    tick: u32,
    time: Instant,
    report: bool,
    pcm: Option<&'static [u8]>,
}

pub(super) fn tick() {
    UPDATES.fetch_add(1, Ordering::Relaxed);
}

pub(crate) fn wave(cue: Cue) -> [u8; SIZE] {
    let (from, to, length) = match cue {
        Cue::Open => (620., 1050., 1440),
        Cue::Close => (940., 510., 1440),
        Cue::Navigate => (830., 760., 720),
        Cue::Change => (970., 1090., 840),
        Cue::Slider => (1040., 1160., 640),
        Cue::TabPrev => (520., 620., 900),
        Cue::TabNext => (620., 520., 900),
        Cue::Select => (800., 1280., 1200),
        Cue::Confirm => (880., 1320., 1320),
        Cue::Back => (730., 490., 1080),
        Cue::Toggle => (700., 980., 1000),
        Cue::Error => (360., 180., 1100),
    };
    let mut wav = [0; SIZE];
    wav[..4].copy_from_slice(b"RIFF");
    wav[4..8].copy_from_slice(&((SIZE - 8) as u32).to_le_bytes());
    wav[8..16].copy_from_slice(b"WAVEfmt ");
    wav[16..20].copy_from_slice(&16u32.to_le_bytes());
    wav[20..24].copy_from_slice(&[1, 0, 1, 0]);
    wav[24..28].copy_from_slice(&RATE.to_le_bytes());
    wav[28..32].copy_from_slice(&(RATE * 2).to_le_bytes());
    wav[32..36].copy_from_slice(&[2, 0, 16, 0]);
    wav[36..40].copy_from_slice(b"data");
    wav[40..44].copy_from_slice(&((SIZE - 44) as u32).to_le_bytes());
    for (i, dst) in wav[44..].chunks_exact_mut(2).take(length).enumerate() {
        let t = i as f32 / (length - 1) as f32;
        let phase = std::f32::consts::TAU * i as f32 / RATE as f32 * (from + (to - from) * t * 0.5);
        let gain = (t * 16.).min(1.) * (1. - t) * (1. - t);
        let sample = (PEAK as f32 * gain * phase.sin()) as i16;
        dst.copy_from_slice(&sample.to_le_bytes());
    }
    wav
}

// The root hashes and byte lengths follow research/menu-audio/build.py.
// Shared roots (Change/Slider, TabPrev/TabNext) are stored once. No game data
// in the DLL.
const ASSETS: [(u32, usize); 10] = [
    (0x14c4e9bd, 38912),
    (0x0e69d3cc, 41984),
    (0x306289d4, 4420),
    (0x83875608, 4420),
    (0x603c2b0e, 4420),
    (0xbea25ea1, 19456),
    (0x857c4a54, 22528),
    (0xc4557289, 10288),
    (0xadbd3722, 21034),
    (0xac3aa67c, 69120),
];
const PACK_SIZE: usize = 236670;
static PACK: OnceLock<Option<Vec<u8>>> = OnceLock::new();

pub(crate) fn asset(cue: Cue) -> u32 {
    ASSETS[match cue {
        Cue::Open => 0,
        Cue::Close => 1,
        Cue::Navigate => 2,
        Cue::Change | Cue::Slider => 3,
        Cue::TabPrev | Cue::TabNext => 4,
        Cue::Select => 5,
        Cue::Confirm => 6,
        Cue::Back => 7,
        Cue::Toggle => 8,
        Cue::Error => 9,
    }]
    .0
}

pub(crate) fn recording(pack: &[u8], cue: Cue) -> Option<&[u8]> {
    if pack.len() != PACK_SIZE || !pack.starts_with(b"MENU24K1") {
        return None;
    }
    let mut rest = &pack[8..];
    let mut selected = None;
    for (hash, len) in ASSETS {
        rest = rest
            .strip_prefix(&hash.to_le_bytes())?
            .strip_prefix(&(len as u32).to_le_bytes())?;
        let (pcm, tail) = rest.split_at_checked(len)?;
        if hash == asset(cue) {
            selected = Some(pcm);
        }
        rest = tail;
    }
    selected.filter(|_| rest.is_empty())
}

fn load_pack() -> Option<Vec<u8>> {
    use std::io::Read;
    let path = crate::asset_path("loading.pcm")?;
    let file = std::fs::File::open(path).ok()?;
    let mut data = Vec::with_capacity(PACK_SIZE);
    file.take(PACK_SIZE as u64 + 1)
        .read_to_end(&mut data)
        .ok()?;
    recording(&data, Cue::Open)?;
    Some(data)
}

// WAVEHDR and WAVEFORMATEX for 24 kHz mono signed PCM. Independent WinMM
// streams allow navigation during the ~870 ms closing tail. No callbacks
// into the DLL, no device reset and no change to other sounds.
#[repr(C)]
struct Header {
    data: *const u8,
    len: u32,
    recorded: u32,
    user: usize,
    flags: u32,
    loops: u32,
    next: usize,
    reserved: usize,
}
const HEADER_SIZE: u32 = size_of::<Header>() as u32;
const FORMAT: [u16; 9] = [1, 1, RATE as u16, 0, (RATE * 2) as u16, 0, 2, 16, 0];

#[link(name = "winmm")]
unsafe extern "system" {
    fn waveOutOpen(
        handle: *mut usize,
        device: u32,
        format: *const u16,
        callback: usize,
        user: usize,
        flags: u32,
    ) -> u32;
    fn waveOutPrepareHeader(handle: usize, header: *mut Header, size: u32) -> u32;
    fn waveOutWrite(handle: usize, header: *mut Header, size: u32) -> u32;
    fn waveOutUnprepareHeader(handle: usize, header: *mut Header, size: u32) -> u32;
    fn waveOutClose(handle: usize) -> u32;
}

struct Voice {
    device: usize,
    header: *mut Header,
    request: Request,
    write_result: u32,
}

impl Request {
    fn finish(self, reason: &str, code: u32) {
        if self.report {
            let elapsed = self.time.elapsed().as_millis();
            let updates = UPDATES.load(Ordering::Relaxed).wrapping_sub(self.tick);
            let name = cue_label(cue_id(self.cue));
            let hash = asset(self.cue);
            let source = if self.pcm.is_some() {
                "game"
            } else {
                "fallback"
            };
            log(format!(
                "sound: instance={} route=loading_pcm source={source} asset={hash:#010x} cue={name} updates={updates} elapsed_ms={elapsed} end_reason={reason} mmresult={code}",
                self.id
            ));
        }
    }
}

unsafe fn begin(req: Request, voices: &mut Vec<Voice>) {
    if req.time.elapsed().as_millis() > 120 {
        return req.finish("expired", 0);
    }
    let Some(pcm) = req.pcm else {
        let wav = wave(req.cue);
        let ok = PlaySoundW(wav.as_ptr(), 0, FLAGS) != 0;
        return req.finish(if ok { "completed" } else { "winmm_rejected" }, 0);
    };
    if voices.len() >= 8 {
        return req.finish("busy", 0);
    }
    let mut device = 0;
    let code = waveOutOpen(&mut device, u32::MAX, FORMAT.as_ptr(), 0, 0, 0);
    if code != 0 {
        return req.finish("open_failed", code);
    }
    // PCM has process lifetime. Keep the header stable and exclusively owned
    // by WinMM from prepare through successful unprepare, even on write error.
    let header = Box::into_raw(Box::new(Header {
        data: pcm.as_ptr(),
        len: pcm.len() as u32,
        ..std::mem::zeroed()
    }));
    let code = waveOutPrepareHeader(device, header, HEADER_SIZE);
    if code != 0 {
        drop(Box::from_raw(header));
        waveOutClose(device);
        return req.finish("prepare_failed", code);
    }
    let write_result = waveOutWrite(device, header, HEADER_SIZE);
    voices.push(Voice {
        device,
        header,
        request: req,
        write_result,
    });
}

unsafe fn reap(voices: &mut Vec<Voice>) {
    for index in (0..voices.len()).rev() {
        let voice = &voices[index];
        let code = waveOutUnprepareHeader(voice.device, voice.header, HEADER_SIZE);
        if code == 33 {
            // WAVERR_STILLPLAYING
            continue;
        }
        let voice = voices.swap_remove(index);
        let close = waveOutClose(voice.device);
        if code != 0 {
            // A driver may still own the header. Never free it in that case.
            voice.request.finish("unprepare_failed", code);
            continue;
        }
        drop(Box::from_raw(voice.header));
        if voice.write_result != 0 {
            voice.request.finish("write_failed", voice.write_result);
        } else {
            voice.request.finish("completed", close);
        }
    }
}

fn start() -> Option<SyncSender<Request>> {
    let (tx, rx) = sync_channel::<Request>(8);
    std::thread::Builder::new()
        .name("menu-cues".into())
        .spawn(move || {
            let mut voices = Vec::with_capacity(8);
            loop {
                let next = if voices.is_empty() {
                    let Ok(req) = rx.recv() else {
                        break;
                    };
                    Some(req)
                } else {
                    rx.recv_timeout(std::time::Duration::from_millis(10)).ok()
                };
                unsafe {
                    reap(&mut voices);
                    if let Some(req) = next {
                        begin(req, &mut voices);
                    }
                }
            }
        })
        .ok()?;
    Some(tx)
}

pub(crate) fn enabled(loading: u32, queued_flag: u8) -> bool {
    loading != 0 && queued_flag & 1 != 0
}

unsafe fn read<const N: usize>(addr: usize) -> Option<[u8; N]> {
    let mut bytes = [0; N];
    safe_read_bytes(addr, &mut bytes).then_some(bytes)
}

// Only menu cues enter here. Tagged previews and normal play keep the game route.
const MUTE_LOADING: bool = true;

pub(super) unsafe fn submit(cue: Cue, sound: u32, set: u32) -> bool {
    if STATE.load(Ordering::Acquire) != STATE_READY {
        return false;
    }
    let base = GAME_BASE.load(Ordering::Acquire);
    if base == 0 {
        return false;
    }
    let loading = read(base + RVA_LOADING)
        .map(u32::from_le_bytes)
        .unwrap_or_default();
    if loading == 0 {
        return false;
    }
    let Some([queued_flag]) = read(base + RVA_QUEUED_FLAG) else {
        return false;
    };
    if !enabled(loading, queued_flag) {
        return false;
    }
    // User choice 2026-12-17: the WinMM recordings sounded wrong; keep the menu silent while loading.
    if MUTE_LOADING {
        if CUE_LOG_COUNT.fetch_add(1, Ordering::AcqRel) < MAX_CUE_LOGS_PER_STATE {
            log(format!("sound: cue={cue:?} state=loading route=muted reason=user_choice"));
        }
        return true;
    }
    let Some(tx) = PLAYER.get_or_init(start) else {
        return false;
    };
    let report = CUE_LOG_COUNT.fetch_add(1, Ordering::AcqRel) < MAX_CUE_LOGS_PER_STATE;
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let pcm = PACK
        .get_or_init(load_pack)
        .as_deref()
        .and_then(|pack| recording(pack, cue));
    let req = Request {
        pcm,
        id,
        cue,
        report,
        time: Instant::now(),
        tick: UPDATES.load(Ordering::Relaxed),
    };
    let before = if report {
        read(base + RVA_QUEUED_COUNT)
            .map(u32::from_le_bytes)
            .unwrap_or(u32::MAX)
    } else {
        0
    };
    let sent = tx.try_send(req).is_ok();
    if report {
        let name = cue_label(cue_id(cue));
        let state = state_name(CURRENT_STATE.load(Ordering::Acquire));
        let scene = read(base + RVA_LOADING_SCENE)
            .map(usize::from_le_bytes)
            .is_some_and(|p| p != 0);
        let [latch] = read(base + RVA_G_FE + OFF_FE_PAUSED).unwrap_or([0xff]);
        let [create] = read(base + RVA_CREATE_ENABLED).unwrap_or([0xff]);
        let [alloc] = read(base + RVA_ALLOC_ENABLED).unwrap_or([0xff]);
        let count = read(base + RVA_QUEUED_COUNT)
            .map(u32::from_le_bytes)
            .unwrap_or(u32::MAX);
        let source = if pcm.is_some() { "game" } else { "fallback" };
        let hash = asset(cue);
        let flags = if pcm.is_some() { 0 } else { FLAGS };
        let peak = pcm.map_or(PEAK as u16, |bytes| {
            bytes
                .chunks_exact(2)
                .map(|pair| i16::from_le_bytes([pair[0], pair[1]]).unsigned_abs())
                .max()
                .unwrap_or(0)
        });
        let reason = if sent { "submitted" } else { "busy" };
        log(format!(
            "sound: cue={name} state={state} path=overlay queued_flag={queued_flag} q_before={before} q_after={count} played={sent} reason={reason} route=loading_pcm source={source} asset={hash:#010x} created=no pause_flag={latch:#04x} loading_flag={loading} create_gate={create} alloc_gate={alloc} sound={sound:#010x} set={set:#010x} loading_scene={scene} instance={id} device=windows_default pcm_peak={peak} winmm_flags={flags:#x}"
        ));
    }
    true
}
