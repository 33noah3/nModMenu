//! Lightweight lock-free performance timing with one summary line every 10 s.
//! Zero per-frame logging and zero allocations on hot paths (UI loop, script
//! fiber, NPC worker, lock waits).

use std::sync::{
    Mutex, MutexGuard, OnceLock,
    atomic::{AtomicU64, Ordering},
};
use std::time::Instant;

pub const LOG_INTERVAL_MS: u64 = 10_000;
const MAX_FIBER_MODS: usize = 16;

static START: OnceLock<Instant> = OnceLock::new();
static LAST_LOG_MS: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct StatSnapshot {
    pub count: u64,
    pub total_us: u64,
    pub max_us: u64,
}

impl StatSnapshot {
    pub fn avg_us(self) -> u64 {
        if self.count == 0 {
            0
        } else {
            self.total_us / self.count
        }
    }
}

struct AtomicStat {
    count: AtomicU64,
    total_us: AtomicU64,
    max_us: AtomicU64,
}

impl AtomicStat {
    const fn new() -> Self {
        Self {
            count: AtomicU64::new(0),
            total_us: AtomicU64::new(0),
            max_us: AtomicU64::new(0),
        }
    }

    #[inline]
    fn record(&self, us: u64) {
        self.count.fetch_add(1, Ordering::Relaxed);
        self.total_us.fetch_add(us, Ordering::Relaxed);
        self.max_us.fetch_max(us, Ordering::Relaxed);
    }

    fn take(&self) -> StatSnapshot {
        let count = self.count.swap(0, Ordering::Relaxed);
        let total_us = self.total_us.swap(0, Ordering::Relaxed);
        let max_us = self.max_us.swap(0, Ordering::Relaxed);
        StatSnapshot {
            count,
            total_us,
            max_us,
        }
    }
}

static UI_FRAME: AtomicStat = AtomicStat::new();
static UI_PAINT: AtomicStat = AtomicStat::new();
static FIBER_TOTAL: AtomicStat = AtomicStat::new();
static FIBER_MOD_NAMES: [OnceLock<&'static str>; MAX_FIBER_MODS] =
    [const { OnceLock::new() }; MAX_FIBER_MODS];
static FIBER_MODS: [AtomicStat; MAX_FIBER_MODS] = [const { AtomicStat::new() }; MAX_FIBER_MODS];
static OUTFIT_TICK: AtomicStat = AtomicStat::new();
static OUTFIT_WATCH: AtomicStat = AtomicStat::new();
static NPC_SCAN: AtomicStat = AtomicStat::new();
static ESP_BUILD: AtomicStat = AtomicStat::new();
static LOCK_WAIT: AtomicStat = AtomicStat::new();

#[inline]
pub fn now_ms() -> u64 {
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// Pure 10 s window gate: returns true when `interval_ms` has elapsed since `last_ms`.
pub fn window_due(now_ms: u64, last_ms: u64, interval_ms: u64) -> bool {
    interval_ms > 0 && now_ms.saturating_sub(last_ms) >= interval_ms
}

#[inline]
pub fn record_ui_frame(us: u64) {
    UI_FRAME.record(us);
}

#[inline]
pub fn record_ui_paint(us: u64) {
    UI_PAINT.record(us);
}

#[inline]
pub fn record_fiber_total(us: u64) {
    FIBER_TOTAL.record(us);
}

#[inline]
pub fn record_fiber_mod(index: usize, name: &'static str, us: u64) {
    if index < MAX_FIBER_MODS {
        let _ = FIBER_MOD_NAMES[index].set(name);
        FIBER_MODS[index].record(us);
    }
}

#[inline]
pub fn record_outfit_tick(us: u64) {
    OUTFIT_TICK.record(us);
}

#[inline]
pub fn record_outfit_watch(us: u64) {
    OUTFIT_WATCH.record(us);
}

#[allow(dead_code)]
#[inline]
pub fn record_npc_scan(us: u64) {
    NPC_SCAN.record(us);
}

#[inline]
pub fn record_esp(us: u64) {
    ESP_BUILD.record(us);
}

#[inline]
pub fn record_lock_wait(us: u64) {
    LOCK_WAIT.record(us);
}

/// Acquire a mutex while recording lock wait time in microseconds.
#[inline]
pub fn lock_timed<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    let t0 = Instant::now();
    let guard = mutex.lock().unwrap_or_else(|e| e.into_inner());
    let wait_us = t0.elapsed().as_micros() as u64;
    record_lock_wait(wait_us);
    guard
}

pub fn format_summary(
    ui_frame: StatSnapshot,
    ui_paint: StatSnapshot,
    fiber: StatSnapshot,
    mods: &[(&str, StatSnapshot)],
    outfit: StatSnapshot,
    watch: StatSnapshot,
    npc_scan: StatSnapshot,
    esp: StatSnapshot,
    lock_wait: StatSnapshot,
) -> String {
    use std::fmt::Write;
    let mut line = format!(
        "perf: ui_frame={}/{}us({}) ui_paint={}/{}us({}) fiber={}/{}us({})",
        ui_frame.avg_us(),
        ui_frame.max_us,
        ui_frame.count,
        ui_paint.avg_us(),
        ui_paint.max_us,
        ui_paint.count,
        fiber.avg_us(),
        fiber.max_us,
        fiber.count,
    );
    line.push_str(" mods=[");
    let mut first = true;
    for &(name, stat) in mods {
        if stat.count == 0 {
            continue;
        }
        if !first {
            line.push(',');
        }
        first = false;
        let _ = write!(line, "{name}={}/{}us", stat.avg_us(), stat.max_us);
    }
    let _ = write!(
        line,
        "] outfit={}/{}us({}) watch={}/{}us({}) npc_scan={}/{}us({}) esp={}/{}us({}) lock_wait_max={}us({})",
        outfit.avg_us(),
        outfit.max_us,
        outfit.count,
        watch.avg_us(),
        watch.max_us,
        watch.count,
        npc_scan.avg_us(),
        npc_scan.max_us,
        npc_scan.count,
        esp.avg_us(),
        esp.max_us,
        esp.count,
        lock_wait.max_us,
        lock_wait.count,
    );
    line
}

/// Call periodically from a non-hook thread (e.g. UI loop). Emits at most one
/// summary line every 10 seconds when any sample was recorded.
pub fn maybe_log() {
    let now = now_ms();
    let last = LAST_LOG_MS.load(Ordering::Relaxed);
    if !window_due(now, last, LOG_INTERVAL_MS) {
        return;
    }
    if LAST_LOG_MS
        .compare_exchange(last, now, Ordering::AcqRel, Ordering::Relaxed)
        .is_err()
    {
        return;
    }
    let ui_frame = UI_FRAME.take();
    let ui_paint = UI_PAINT.take();
    let fiber = FIBER_TOTAL.take();
    let outfit = OUTFIT_TICK.take();
    let watch = OUTFIT_WATCH.take();
    let npc_scan = NPC_SCAN.take();
    let esp = ESP_BUILD.take();
    let lock_wait = LOCK_WAIT.take();
    let mut mods: Vec<(&str, StatSnapshot)> = Vec::with_capacity(MAX_FIBER_MODS);
    for i in 0..MAX_FIBER_MODS {
        let s = FIBER_MODS[i].take();
        if s.count > 0 {
            let name = FIBER_MOD_NAMES[i].get().copied().unwrap_or("tab");
            mods.push((name, s));
        }
    }
    let any = ui_frame.count > 0
        || ui_paint.count > 0
        || fiber.count > 0
        || outfit.count > 0
        || watch.count > 0
        || npc_scan.count > 0
        || esp.count > 0
        || lock_wait.count > 0;
    if any {
        crate::log(format_summary(
            ui_frame, ui_paint, fiber, &mods, outfit, watch, npc_scan, esp, lock_wait,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_due_enforces_ten_second_cadence() {
        assert!(!window_due(0, 0, LOG_INTERVAL_MS));
        assert!(!window_due(9_999, 0, LOG_INTERVAL_MS));
        assert!(window_due(10_000, 0, LOG_INTERVAL_MS));
        assert!(!window_due(15_000, 10_000, LOG_INTERVAL_MS));
        assert!(window_due(20_000, 10_000, LOG_INTERVAL_MS));
        assert!(!window_due(5_000, 10_000, LOG_INTERVAL_MS));
        assert!(!window_due(10_000, 0, 0));
    }

    #[test]
    fn atomic_stat_tracks_avg_max_and_resets_on_take() {
        let s = AtomicStat::new();
        assert_eq!(s.take(), StatSnapshot::default());
        s.record(100);
        s.record(300);
        s.record(200);
        let snap = s.take();
        assert_eq!(snap.count, 3);
        assert_eq!(snap.total_us, 600);
        assert_eq!(snap.avg_us(), 200);
        assert_eq!(snap.max_us, 300);
        assert_eq!(s.take(), StatSnapshot::default());
    }

    #[test]
    fn summary_line_formats_all_required_sections() {
        let s = |count, total_us, max_us| StatSnapshot {
            count,
            total_us,
            max_us,
        };
        let line = format_summary(
            s(100, 5_000, 320),
            s(10, 12_000, 2_400),
            s(120, 18_000, 650),
            &[("player", s(120, 9_600, 400)), ("weapons", s(120, 2_400, 90))],
            s(12, 1_200, 210),
            s(6, 300, 80),
            s(125, 37_500, 1_100),
            s(60, 6_000, 420),
            s(40, 200, 45),
        );
        assert_eq!(
            line,
            "perf: ui_frame=50/320us(100) ui_paint=1200/2400us(10) fiber=150/650us(120) mods=[player=80/400us,weapons=20/90us] outfit=100/210us(12) watch=50/80us(6) npc_scan=300/1100us(125) esp=100/420us(60) lock_wait_max=45us(40)"
        );
    }
}
