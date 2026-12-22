//! Start flow: confirm, guard, hold saves, backup, guard again, jump, truthful
//! result. The game and the file system are reached only through `Env`, so
//! every step is testable. The only call that changes story state is
//! `Env::jump`, reached only after a verified backup with the saves held.
use super::{
    catalogue::{MISSIONS, Mission},
    confirm::{Confirm, Step},
    guard::{self, Refusal, Snapshot},
    vh::{Avail, FlowState},
};

/// A backup that takes longer than this is abandoned (its late result is ignored).
pub const BACKUP_TIMEOUT_MS: u64 = 120_000;
/// A save already running when the hold starts may finish for this long.
pub const HOLD_WAIT_MS: u64 = 20_000;
/// After an accepted jump, how long the result is awaited (the game-side
/// timeout of the jump itself is shorter, see `live::JUMP_TIMEOUT_FRAMES`).
pub const RESULT_TIMEOUT_MS: u64 = 240_000;
/// Controller state is asked at most this often (each call searches the script heaps).
pub const POLL_MS: u64 = 400;
/// The controller turns busy a moment after the call; "not busy" earlier means nothing.
const MIN_BUSY_MS: u64 = 2500;
/// After the jump ended, the mission flag may still follow for this long.
const SETTLE_MS: u64 = 5000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Jump {
    /// ViceHook took the jump; it runs over many frames.
    Accepted,
    /// ViceHook refused; `output` is its one-line text, `fault` = the story VM faulted.
    Refused { output: String, fault: bool },
}

/// What the controller and the story show right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Poll {
    pub state: Option<FlowState>,
    /// The mission's node (or one of its `also` nodes) is an active flow node.
    pub node_active: Option<bool>,
    /// The game's mission flag.
    pub flag: Option<bool>,
}

pub trait Env {
    fn now_ms(&self) -> u64;
    /// Facts for the guard; `fresh` re-reads them from the game right now.
    fn snapshot(&self, fresh: bool) -> Snapshot;
    fn avail(&self) -> Avail;
    /// Holds game saves for a short while; call every tick. `Some(bits)` = saves
    /// waiting, `None` = cannot hold.
    fn hold(&self) -> Option<u32>;
    /// Lets saves go; `drop_bits` (if not 0) are held saves to forget.
    fn release(&self, drop_bits: u32);
    /// Starts the backup on a worker thread; its result is read back by token.
    fn begin_backup(&self, token: u64);
    /// `Ok` carries the backup folder relative to the mods folder.
    fn backup_result(&self, token: u64) -> Option<Result<String, String>>;
    fn jump(&self, mission: &Mission) -> Jump;
    fn poll(&self, mission: &Mission) -> Poll;
    fn log(&self, line: String);
    /// The mission may lie before the current story position (only a warning).
    fn may_miss_characters(&self, mission: usize) -> bool;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Refused(Refusal),
    Armed,
    /// Armed, and the mission may lie before the current story position.
    ArmedMissing,
    BackingUp,
    BackupFailed,
    HoldFailed,
    Accepted,
    Started,
    Offered,
    Failed,
    NotStarted,
    NeedsViceHook,
    Unsupported,
    VmFaulted,
}

impl Status {
    /// Short text on the mission page; also the i18n source string.
    pub fn text(self) -> &'static str {
        match self {
            Status::Refused(r) => r.text(),
            Status::Armed => "Story progress will change, press Enter again",
            Status::ArmedMissing => "Characters may be missing, press Enter again",
            Status::BackingUp => "Backing up",
            Status::BackupFailed => "Backup failed",
            Status::HoldFailed => "Cannot hold saves",
            Status::Accepted => "Jump accepted",
            Status::Started => "Started",
            Status::Offered => "Offered in story",
            Status::Failed => "Start failed",
            Status::NotStarted => "Not started",
            Status::NeedsViceHook => "Newer ViceHook required",
            Status::Unsupported => "Not available on this game build",
            Status::VmFaulted => "Story script fault, restart the game",
        }
    }
    pub const OTHER: [Status; 13] = [
        Status::Armed,
        Status::ArmedMissing,
        Status::BackingUp,
        Status::BackupFailed,
        Status::HoldFailed,
        Status::Accepted,
        Status::Started,
        Status::Offered,
        Status::Failed,
        Status::NotStarted,
        Status::NeedsViceHook,
        Status::Unsupported,
        Status::VmFaulted,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Idle,
    /// Saves are held; waiting for the first calm guard check before the backup.
    Holding { since: u64, checked: Option<u64> },
    Backing { token: u64, since: u64 },
    /// `flowRun` was accepted; `done` = when the controller was last seen finished.
    Jumping { since: u64, polled: Option<u64>, saw_busy: bool, done: Option<u64> },
}

pub struct Starter {
    phase: Phase,
    confirm: Confirm,
    token: u64,
    mission: usize,
    status: Option<(usize, Status)>,
    /// A script call faulted: no further start this session.
    faulted: bool,
    /// Save bits ViceHook reported waiting while held.
    held: u32,
    /// The last line written to the log: an identical one is not written again.
    last_log: Option<String>,
}

impl Starter {
    pub const fn new() -> Self {
        Self { phase: Phase::Idle, confirm: Confirm::new(), token: 0, mission: 0, status: None, faulted: false, held: 0, last_log: None }
    }

    pub fn status_for(&self, mission: usize) -> Option<Status> {
        self.status.filter(|(m, _)| *m == mission).map(|(_, s)| s)
    }

    pub fn running(&self) -> bool {
        self.phase != Phase::Idle
    }

    pub fn faulted(&self) -> bool {
        self.faulted
    }

    /// Writes a log line unless it repeats the previous one (pressing Start again
    /// with the same refusal would otherwise fill the log).
    fn note(&mut self, env: &dyn Env, line: String) {
        if self.last_log.as_deref() != Some(line.as_str()) {
            env.log(line.clone());
            self.last_log = Some(line);
        }
    }

    fn set(&mut self, env: &dyn Env, status: Status, step: &str, result: &str, reason: &str) {
        let m = &MISSIONS[self.mission];
        self.status = Some((self.mission, status));
        self.note(
            env,
            format!(
                "missions: start mission={:#010X} node={:#010X} step={step} result={result} reason={reason}",
                m.title_key, m.node
            ),
        );
    }

    /// Ends the start: saves go (the held ones are forgotten only when `drop`).
    fn finish(&mut self, env: &dyn Env, status: Status, step: &str, result: &str, reason: &str, drop: bool) {
        env.release(if drop { self.held } else { 0 });
        self.held = 0;
        self.phase = Phase::Idle;
        self.set(env, status, step, result, reason);
    }

    /// Enter on "Start Mission". Presses while a start is running are ignored.
    pub fn press(&mut self, env: &dyn Env, mission: usize) {
        if self.running() || mission >= MISSIONS.len() {
            return;
        }
        self.mission = mission;
        let unavailable = if self.faulted {
            Some((Status::VmFaulted, "story script faulted earlier"))
        } else {
            match env.avail() {
                Avail::Ready => None,
                Avail::NeedsViceHook => Some((Status::NeedsViceHook, "ViceHook story exports missing")),
                Avail::Unsupported => Some((Status::Unsupported, "game build or feature unsupported")),
            }
        };
        if let Some((status, why)) = unavailable {
            self.confirm.clear();
            self.set(env, status, "press", "unavailable", why);
            return;
        }
        if let Err(why) = guard::check(&env.snapshot(false)) {
            self.confirm.clear();
            self.set(env, Status::Refused(why), "guard", "refused", &format!("{why:?}"));
            return;
        }
        match self.confirm.press(mission, env.now_ms()) {
            Step::Armed if env.may_miss_characters(mission) => {
                self.set(env, Status::ArmedMissing, "confirm", "armed", "press Enter again, warning=characters_may_be_missing")
            }
            Step::Armed => self.set(env, Status::Armed, "confirm", "armed", "press Enter again, warning=none"),
            Step::Confirmed => {
                self.held = 0;
                self.phase = Phase::Holding { since: env.now_ms(), checked: None };
                self.set(env, Status::BackingUp, "hold", "started", "saves held before the backup");
            }
        }
    }

    /// Called every tick on the game's script fiber while the menu needs it.
    pub fn tick(&mut self, env: &dyn Env) {
        let now = env.now_ms();
        match self.phase {
            Phase::Idle => {
                if self.confirm.expired(now) {
                    self.confirm.clear();
                    if matches!(self.status_for(self.mission), Some(Status::Armed | Status::ArmedMissing)) {
                        self.status = None;
                    }
                }
            }
            Phase::Holding { since, checked } => {
                let Some(bits) = env.hold() else {
                    return self.finish(env, Status::HoldFailed, "hold", "failed", "cannot hold saves", false);
                };
                self.held |= bits;
                if checked.is_some_and(|t| now.saturating_sub(t) < POLL_MS) {
                    return;
                }
                match guard::check(&env.snapshot(true)) {
                    Ok(()) => {
                        self.token += 1;
                        self.phase = Phase::Backing { token: self.token, since: now };
                        self.note(env, format!("missions: start step=hold result=ok reason=waiting_saves={:#X}", self.held));
                        env.begin_backup(self.token);
                    }
                    Err(Refusal::SaveInProgress | Refusal::AutosaveRunning) if now.saturating_sub(since) <= HOLD_WAIT_MS => {
                        self.phase = Phase::Holding { since, checked: Some(now) };
                    }
                    Err(why) => {
                        self.finish(env, Status::Refused(why), "guard", "refused", &format!("{why:?} while holding"), false);
                    }
                }
            }
            Phase::Backing { token, since } => {
                let Some(bits) = env.hold() else {
                    return self.finish(env, Status::HoldFailed, "hold", "failed", "lost the hold during the backup", false);
                };
                self.held |= bits;
                match env.backup_result(token) {
                    // The late result of this token is never used.
                    None if now.saturating_sub(since) > BACKUP_TIMEOUT_MS => {
                        self.finish(env, Status::BackupFailed, "backup", "failed", "timeout", false);
                    }
                    None => {}
                    Some(Err(e)) => self.finish(env, Status::BackupFailed, "backup", "failed", &e, false),
                    Some(Ok(rel)) => {
                        let m = &MISSIONS[self.mission];
                        self.note(
                            env,
                            format!(
                                "missions: start mission={:#010X} node={:#010X} step=backup result=ok reason={rel}",
                                m.title_key, m.node
                            ),
                        );
                        self.after_backup(env, now);
                    }
                }
            }
            Phase::Jumping { since, polled, saw_busy, done } => {
                if let Some(bits) = env.hold() {
                    self.held |= bits;
                }
                if now.saturating_sub(since) > RESULT_TIMEOUT_MS {
                    // State unknown: whatever saves were asked for meanwhile are forgotten.
                    return self.finish(env, Status::NotStarted, "result", "timeout", "controller never finished", true);
                }
                if polled.is_some_and(|t| now.saturating_sub(t) < POLL_MS) {
                    return;
                }
                self.jumping(env, now, since, saw_busy, done);
            }
        }
    }

    /// A verified backup exists: check the guard again, then jump.
    fn after_backup(&mut self, env: &dyn Env, now: u64) {
        if let Err(why) = guard::check(&env.snapshot(true)) {
            self.finish(env, Status::Refused(why), "guard", "refused", &format!("{why:?} after backup"), false);
            return;
        }
        match env.jump(&MISSIONS[self.mission]) {
            Jump::Refused { output, fault } => {
                self.faulted |= fault;
                let status = if fault { Status::VmFaulted } else { Status::Failed };
                // A faulted call may have left the story half way: forget held saves.
                self.finish(env, status, "jump", "refused", &output, fault);
            }
            Jump::Accepted => {
                self.phase = Phase::Jumping { since: now, polled: None, saw_busy: false, done: None };
                self.set(env, Status::Accepted, "jump", "accepted", "flow jump runs over many frames");
            }
        }
    }

    fn jumping(&mut self, env: &dyn Env, now: u64, since: u64, mut saw_busy: bool, mut done: Option<u64>) {
        let p = env.poll(&MISSIONS[self.mission]);
        if let Some(st) = p.state {
            if st.busy {
                (saw_busy, done) = (true, None);
            } else if saw_busy || now.saturating_sub(since) >= MIN_BUSY_MS {
                let d = *done.get_or_insert(now);
                if p.flag == Some(true) {
                    return self.finish(env, Status::Started, "result", "started", "mission flag became active", false);
                }
                if now.saturating_sub(d) >= SETTLE_MS {
                    // Jump over, no mission flag: say what the story shows. A story left in
                    // an unclear state forgets the saves asked for meanwhile.
                    let (status, result, why, drop) = match (st.running, p.node_active, p.flag) {
                        (false, ..) => (Status::Failed, "failed", "flow stopped after the jump", true),
                        (_, Some(true), Some(false)) => (Status::Offered, "offered", "node active, mission flag off", false),
                        (_, Some(true), _) => (Status::Failed, "failed", "mission flag unreadable", true),
                        (_, Some(false), _) => (Status::Failed, "failed", "target node not active", true),
                        (_, None, _) => (Status::Failed, "failed", "active nodes unreadable", true),
                    };
                    return self.finish(env, status, "result", result, why, drop);
                }
            }
        }
        self.phase = Phase::Jumping { since, polled: Some(now), saw_busy, done };
    }

    /// Menu unload or shutdown: let saves go now. A jump that may be running drops
    /// held saves (its end state is not seen).
    pub fn abort(&mut self, env: &dyn Env) {
        if self.running() {
            let jumping = matches!(self.phase, Phase::Jumping { .. });
            self.finish(env, Status::NotStarted, "result", "aborted", "menu unloaded", jumping);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    struct Fake {
        now: Cell<u64>,
        snap: Cell<Snapshot>,
        snap_fresh: Cell<Option<Snapshot>>,
        avail: Cell<Avail>,
        hold: Cell<Option<u32>>,
        holds: Cell<u32>,
        releases: RefCell<Vec<u32>>,
        backup: RefCell<Option<Result<String, String>>>,
        backups: Cell<u32>,
        jumps: Cell<u32>,
        jump: RefCell<Jump>,
        poll: Cell<Poll>,
        log: RefCell<Vec<String>>,
        order: RefCell<Vec<&'static str>>,
        warn: Cell<bool>,
    }

    fn good() -> Snapshot {
        Snapshot {
            layout_ok: Some(true),
            mission_active: Some(false),
            cutscene: Some(false),
            player_down: Some(false),
            loading: Some(false),
            swapped_model: Some(false),
            right_protagonist: Some(true),
            save_in_progress: Some(false),
            autosave_running: Some(false),
            controller_ready: Some(true),
            cooldown: Some(false),
        }
    }

    const IDLE: FlowState = FlowState { running: true, ticking: true, busy: false };
    const BUSY: FlowState = FlowState { running: true, ticking: true, busy: true };

    fn poll(state: Option<FlowState>, node_active: Option<bool>, flag: Option<bool>) -> Poll {
        Poll { state, node_active, flag }
    }

    impl Fake {
        fn new() -> Self {
            Self {
                now: Cell::new(0),
                snap: Cell::new(good()),
                snap_fresh: Cell::new(None),
                avail: Cell::new(Avail::Ready),
                hold: Cell::new(Some(0)),
                holds: Cell::new(0),
                releases: RefCell::new(Vec::new()),
                backup: RefCell::new(None),
                backups: Cell::new(0),
                jumps: Cell::new(0),
                jump: RefCell::new(Jump::Accepted),
                poll: Cell::new(poll(Some(BUSY), None, Some(false))),
                log: RefCell::new(Vec::new()),
                order: RefCell::new(Vec::new()),
                warn: Cell::new(false),
            }
        }
        fn at(&self, ms: u64) {
            self.now.set(ms);
        }
        fn later(&self, ms: u64) {
            self.now.set(self.now.get() + ms);
        }
        fn pos(&self, name: &str) -> Option<usize> {
            self.order.borrow().iter().position(|n| *n == name)
        }
    }

    impl Env for Fake {
        fn now_ms(&self) -> u64 {
            self.now.get()
        }
        fn snapshot(&self, fresh: bool) -> Snapshot {
            self.order.borrow_mut().push(if fresh { "guard2" } else { "guard1" });
            if fresh { self.snap_fresh.get().unwrap_or(self.snap.get()) } else { self.snap.get() }
        }
        fn avail(&self) -> Avail {
            self.avail.get()
        }
        fn hold(&self) -> Option<u32> {
            self.holds.set(self.holds.get() + 1);
            if self.holds.get() == 1 {
                self.order.borrow_mut().push("hold");
            }
            self.hold.get()
        }
        fn release(&self, drop_bits: u32) {
            self.order.borrow_mut().push("release");
            self.releases.borrow_mut().push(drop_bits);
        }
        fn begin_backup(&self, _t: u64) {
            self.order.borrow_mut().push("backup");
            self.backups.set(self.backups.get() + 1);
        }
        fn backup_result(&self, _t: u64) -> Option<Result<String, String>> {
            self.backup.borrow().clone()
        }
        fn jump(&self, _m: &Mission) -> Jump {
            self.order.borrow_mut().push("jump");
            self.jumps.set(self.jumps.get() + 1);
            self.jump.borrow().clone()
        }
        fn poll(&self, _m: &Mission) -> Poll {
            self.poll.get()
        }
        fn log(&self, line: String) {
            self.log.borrow_mut().push(line);
        }
        fn may_miss_characters(&self, _m: usize) -> bool {
            self.warn.get()
        }
    }

    /// Arms and confirms; the starter is now holding saves.
    fn confirmed(s: &mut Starter, f: &Fake) {
        s.press(f, 0);
        assert_eq!(s.status_for(0), Some(Status::Armed));
        s.press(f, 0);
        assert_eq!(s.status_for(0), Some(Status::BackingUp));
        assert!(s.running());
    }

    /// Confirmed, hold calm, backup verified, jump accepted (now in the jump phase).
    fn jumping(s: &mut Starter, f: &Fake) {
        confirmed(s, f);
        s.tick(f); // hold + guard -> backup starts
        assert_eq!(f.backups.get(), 1);
        *f.backup.borrow_mut() = Some(Ok("nModMenu/story-backups/story-1".into()));
        s.tick(f);
        assert_eq!(s.status_for(0), Some(Status::Accepted));
        assert_eq!(f.jumps.get(), 1);
    }

    /// Ticks until the poll interval has passed each time.
    fn ticks(s: &mut Starter, f: &Fake, n: u32) {
        for _ in 0..n {
            f.later(POLL_MS + 1);
            s.tick(f);
        }
    }

    #[test]
    fn missing_or_unsupported_vicehook_only_reports() {
        for (avail, want) in [(Avail::NeedsViceHook, Status::NeedsViceHook), (Avail::Unsupported, Status::Unsupported)] {
            let (mut s, f) = (Starter::new(), Fake::new());
            f.avail.set(avail);
            s.press(&f, 0);
            assert_eq!(s.status_for(0), Some(want));
            assert!(!s.running());
            assert_eq!((f.holds.get(), f.backups.get(), f.jumps.get()), (0, 0, 0));
            assert!(f.order.borrow().is_empty() && f.releases.borrow().is_empty());
        }
    }

    #[test]
    fn full_flow_holds_then_backs_up_then_checks_again_then_jumps() {
        let (mut s, f) = (Starter::new(), Fake::new());
        confirmed(&mut s, &f);
        // Press while a start is running is ignored.
        s.press(&f, 0);
        assert_eq!(f.backups.get(), 0);
        s.tick(&f);
        // Still backing up: nothing else happens.
        s.tick(&f);
        assert_eq!((f.backups.get(), f.jumps.get()), (1, 0));
        *f.backup.borrow_mut() = Some(Ok("nModMenu/story-backups/story-1".into()));
        s.tick(&f);
        let (hold, backup, jump) = (f.pos("hold").unwrap(), f.pos("backup").unwrap(), f.pos("jump").unwrap());
        assert!(hold < backup && backup < jump, "{:?}", f.order.borrow());
        // guard (press), guard (press), hold, guard after hold, backup, guard after backup, jump.
        assert_eq!(*f.order.borrow(), ["guard1", "guard1", "hold", "guard2", "backup", "guard2", "jump"]);
        assert_eq!(s.status_for(0), Some(Status::Accepted));
        assert!(f.releases.borrow().is_empty(), "saves stay held during the jump");
        // Busy for a long time: still just accepted, never started.
        ticks(&mut s, &f, 20);
        assert_eq!(s.status_for(0), Some(Status::Accepted));
        // Controller finished and the mission flag is up.
        f.poll.set(poll(Some(IDLE), Some(true), Some(true)));
        ticks(&mut s, &f, 1);
        assert_eq!(s.status_for(0), Some(Status::Started));
        assert!(!s.running());
        assert_eq!(*f.releases.borrow(), [0], "released, nothing dropped on success");
        let log = f.log.borrow().join("\n");
        for step in ["step=confirm result=armed", "step=hold result=started", "step=hold result=ok", "step=backup result=ok reason=nModMenu/story-backups/story-1", "step=jump result=accepted", "step=result result=started"] {
            assert!(log.contains(step), "{step}\n{log}");
        }
        assert!(log.contains(&format!("mission={:#010X} node={:#010X}", MISSIONS[0].title_key, MISSIONS[0].node)));
    }

    #[test]
    fn no_jump_without_a_verified_backup_and_the_hold_is_released() {
        for result in [Some(Err("source_changed".to_string())), None] {
            let (mut s, f) = (Starter::new(), Fake::new());
            confirmed(&mut s, &f);
            s.tick(&f);
            *f.backup.borrow_mut() = result.clone();
            s.tick(&f);
            if result.is_none() {
                assert_eq!(s.status_for(0), Some(Status::BackingUp));
                f.at(BACKUP_TIMEOUT_MS + 1);
                s.tick(&f);
            }
            assert_eq!(s.status_for(0), Some(Status::BackupFailed));
            assert_eq!(f.jumps.get(), 0);
            assert!(!s.running());
            assert_eq!(*f.releases.borrow(), [0]);
            // A late backup result never starts a jump.
            *f.backup.borrow_mut() = Some(Ok("late".into()));
            s.tick(&f);
            assert_eq!(f.jumps.get(), 0);
        }
    }

    #[test]
    fn saves_that_cannot_be_held_stop_the_start_before_any_backup() {
        let (mut s, f) = (Starter::new(), Fake::new());
        f.hold.set(None);
        confirmed(&mut s, &f);
        s.tick(&f);
        assert_eq!(s.status_for(0), Some(Status::HoldFailed));
        assert_eq!((f.backups.get(), f.jumps.get()), (0, 0));
        assert_eq!(*f.releases.borrow(), [0]);
        // Lost during the backup: the same.
        let (mut s, f) = (Starter::new(), Fake::new());
        confirmed(&mut s, &f);
        s.tick(&f);
        f.hold.set(None);
        s.tick(&f);
        assert_eq!(s.status_for(0), Some(Status::HoldFailed));
        assert_eq!(f.jumps.get(), 0);
    }

    #[test]
    fn guards_refuse_before_hold_while_holding_and_after_the_backup() {
        let (mut s, f) = (Starter::new(), Fake::new());
        let mut busy = good();
        busy.cutscene = Some(true);
        f.snap.set(busy);
        s.press(&f, 0);
        assert_eq!(s.status_for(0), Some(Status::Refused(Refusal::Cutscene)));
        assert_eq!((f.holds.get(), f.backups.get()), (0, 0));
        // Autosave unknown at the first check refuses (fail closed).
        let mut unk = good();
        unk.autosave_running = None;
        f.snap.set(unk);
        s.press(&f, 0);
        assert_eq!(s.status_for(0), Some(Status::Refused(Refusal::Unknown)));
        // Something changes while holding: refused, hold released, no backup.
        f.snap.set(good());
        confirmed(&mut s, &f);
        let mut down = good();
        down.player_down = Some(true);
        f.snap_fresh.set(Some(down));
        s.tick(&f);
        assert_eq!(s.status_for(0), Some(Status::Refused(Refusal::PlayerDown)));
        assert_eq!((f.backups.get(), f.releases.borrow().clone()), (0, vec![0]));
        // Something changes during the backup: refused, no jump.
        f.snap_fresh.set(None);
        confirmed(&mut s, &f);
        s.tick(&f);
        f.snap_fresh.set(Some(down));
        *f.backup.borrow_mut() = Some(Ok("x".into()));
        s.tick(&f);
        assert_eq!(s.status_for(0), Some(Status::Refused(Refusal::PlayerDown)));
        assert_eq!(f.jumps.get(), 0);
        assert_eq!(*f.releases.borrow(), [0, 0]);
    }

    #[test]
    fn a_save_already_running_is_waited_for_but_not_forever() {
        let (mut s, f) = (Starter::new(), Fake::new());
        confirmed(&mut s, &f);
        let mut saving = good();
        saving.autosave_running = Some(true);
        f.snap_fresh.set(Some(saving));
        ticks(&mut s, &f, 5);
        assert_eq!((s.status_for(0), f.backups.get()), (Some(Status::BackingUp), 0));
        // It ends: the backup starts.
        f.snap_fresh.set(None);
        ticks(&mut s, &f, 1);
        assert_eq!(f.backups.get(), 1);
        // Never ends: refused after the wait.
        let (mut s, f) = (Starter::new(), Fake::new());
        confirmed(&mut s, &f);
        f.snap_fresh.set(Some(saving));
        s.tick(&f);
        f.at(HOLD_WAIT_MS + 1);
        s.tick(&f);
        assert_eq!(s.status_for(0), Some(Status::Refused(Refusal::AutosaveRunning)));
        assert_eq!((f.backups.get(), f.releases.borrow().clone()), (0, vec![0]));
    }

    #[test]
    fn guard_is_not_asked_every_tick_while_holding() {
        let (mut s, f) = (Starter::new(), Fake::new());
        confirmed(&mut s, &f);
        let mut saving = good();
        saving.save_in_progress = Some(true);
        f.snap_fresh.set(Some(saving));
        for _ in 0..50 {
            f.later(10);
            s.tick(&f);
        }
        let checks = f.order.borrow().iter().filter(|n| **n == "guard2").count();
        assert!(checks <= 2, "{checks}");
        assert_eq!(f.holds.get(), 50, "the hold itself is renewed every tick");
    }

    #[test]
    fn vicehook_refusal_is_logged_and_a_fault_blocks_later_starts() {
        let (mut s, f) = (Starter::new(), Fake::new());
        *f.jump.borrow_mut() = Jump::Refused { output: "flow: controller is busy".into(), fault: false };
        jumping_refused(&mut s, &f);
        assert_eq!(s.status_for(0), Some(Status::Failed));
        assert_eq!(*f.releases.borrow(), [0]);
        assert!(f.log.borrow().iter().any(|l| l.contains("step=jump result=refused reason=flow: controller is busy")));
        assert!(!s.faulted());
        // A faulted VM: clear status, held saves forgotten, no further start.
        let (mut s, f) = (Starter::new(), Fake::new());
        f.hold.set(Some(0b101));
        *f.jump.borrow_mut() = Jump::Refused { output: "story VM faulted".into(), fault: true };
        jumping_refused(&mut s, &f);
        assert_eq!(s.status_for(0), Some(Status::VmFaulted));
        assert_eq!(*f.releases.borrow(), [0b101]);
        assert!(s.faulted());
        let before = f.order.borrow().len();
        s.press(&f, 1);
        assert_eq!(s.status_for(1), Some(Status::VmFaulted));
        assert_eq!(f.order.borrow().len(), before, "nothing is touched after a fault");
    }

    fn jumping_refused(s: &mut Starter, f: &Fake) {
        confirmed(s, f);
        s.tick(f);
        *f.backup.borrow_mut() = Some(Ok("x".into()));
        s.tick(f);
        assert!(!s.running());
    }

    #[test]
    fn a_not_yet_busy_controller_is_not_a_finished_jump() {
        let (mut s, f) = (Starter::new(), Fake::new());
        jumping(&mut s, &f);
        // Idle right after the call (busy not raised yet): keep waiting.
        f.poll.set(poll(Some(IDLE), Some(false), Some(false)));
        ticks(&mut s, &f, 3);
        assert!(s.running());
        // Unreadable state: keep waiting too.
        f.poll.set(poll(None, None, None));
        ticks(&mut s, &f, 3);
        assert!(s.running());
        // Busy, then idle with the flag: started.
        f.poll.set(poll(Some(BUSY), None, Some(false)));
        ticks(&mut s, &f, 2);
        f.poll.set(poll(Some(IDLE), Some(true), Some(true)));
        ticks(&mut s, &f, 1);
        assert_eq!(s.status_for(0), Some(Status::Started));
    }

    #[test]
    fn node_active_without_a_mission_is_offered_after_the_flag_had_time() {
        let (mut s, f) = (Starter::new(), Fake::new());
        jumping(&mut s, &f);
        ticks(&mut s, &f, 2);
        f.poll.set(poll(Some(IDLE), Some(true), Some(false)));
        ticks(&mut s, &f, 3);
        assert!(s.running(), "the mission flag may still follow");
        // The flag arrives in time: started, not offered.
        f.poll.set(poll(Some(IDLE), Some(true), Some(true)));
        ticks(&mut s, &f, 1);
        assert_eq!(s.status_for(0), Some(Status::Started));
        // No flag after the settle time: offered, saves not dropped.
        let (mut s, f) = (Starter::new(), Fake::new());
        jumping(&mut s, &f);
        ticks(&mut s, &f, 2);
        f.poll.set(poll(Some(IDLE), Some(true), Some(false)));
        ticks(&mut s, &f, 20);
        assert_eq!(s.status_for(0), Some(Status::Offered));
        assert_eq!(*f.releases.borrow(), [0]);
        assert!(!s.running());
    }

    #[test]
    fn a_jump_that_ends_wrong_is_reported_failed_and_forgets_held_saves() {
        let cases = [
            ("flow stopped", poll(Some(FlowState { running: false, ticking: false, busy: false }), Some(false), Some(false))),
            ("node missing", poll(Some(IDLE), Some(false), Some(false))),
            ("nodes unreadable", poll(Some(IDLE), None, Some(false))),
            ("flag unreadable", poll(Some(IDLE), Some(true), None)),
        ];
        for (name, end) in cases {
            let (mut s, f) = (Starter::new(), Fake::new());
            f.hold.set(Some(0b10));
            jumping(&mut s, &f);
            ticks(&mut s, &f, 2);
            f.poll.set(end);
            ticks(&mut s, &f, 20);
            assert_eq!(s.status_for(0), Some(Status::Failed), "{name}");
            assert_eq!(*f.releases.borrow(), [0b10], "{name}");
            assert!(!s.running(), "{name}");
        }
    }

    #[test]
    fn a_jump_that_never_ends_times_out_as_not_started_and_forgets_held_saves() {
        let (mut s, f) = (Starter::new(), Fake::new());
        f.hold.set(Some(0b100));
        jumping(&mut s, &f);
        let start = f.now.get();
        ticks(&mut s, &f, 5);
        assert!(s.running());
        f.at(start + RESULT_TIMEOUT_MS + 1);
        s.tick(&f);
        assert_eq!(s.status_for(0), Some(Status::NotStarted));
        assert_eq!(*f.releases.borrow(), [0b100]);
        assert!(!s.running());
    }

    #[test]
    fn abort_releases_the_hold_in_every_phase() {
        // Holding, backing up: released, nothing dropped, no jump.
        for ticks_before in [0, 1] {
            let (mut s, f) = (Starter::new(), Fake::new());
            f.hold.set(Some(0b1));
            confirmed(&mut s, &f);
            for _ in 0..ticks_before {
                s.tick(&f);
            }
            s.abort(&f);
            assert!(!s.running());
            assert_eq!((f.releases.borrow().clone(), f.jumps.get()), (vec![0], 0));
        }
        // Jumping: the end state is not seen, held saves are forgotten.
        let (mut s, f) = (Starter::new(), Fake::new());
        f.hold.set(Some(0b1));
        jumping(&mut s, &f);
        s.abort(&f);
        assert_eq!(*f.releases.borrow(), [0b1]);
        // Idle: nothing to do.
        let (mut s, f) = (Starter::new(), Fake::new());
        s.abort(&f);
        assert!(f.releases.borrow().is_empty());
    }

    #[test]
    fn a_refusal_disarms_and_the_confirm_times_out_cleanly() {
        let (mut s, f) = (Starter::new(), Fake::new());
        s.press(&f, 0);
        f.at(crate::tabs::world::missions::confirm::WINDOW_MS + 1);
        s.tick(&f);
        assert_eq!(s.status_for(0), None);
        s.press(&f, 0);
        assert_eq!(s.status_for(0), Some(Status::Armed));
        // Another mission re-arms instead of confirming.
        s.press(&f, 1);
        assert_eq!((s.status_for(1), f.holds.get()), (Some(Status::Armed), 0));
        // A refusal in between disarms.
        let mut busy = good();
        busy.mission_active = Some(true);
        f.snap.set(busy);
        s.press(&f, 1);
        f.snap.set(good());
        s.press(&f, 1);
        assert_eq!((s.status_for(1), f.holds.get()), (Some(Status::Armed), 0));
    }

    #[test]
    fn a_mission_that_may_lie_behind_the_story_warns_but_starts_on_the_second_enter() {
        for (warn, status, tag) in [
            (true, Status::ArmedMissing, "warning=characters_may_be_missing"),
            (false, Status::Armed, "warning=none"),
        ] {
            let (mut s, f) = (Starter::new(), Fake::new());
            f.warn.set(warn);
            s.press(&f, 0);
            assert_eq!(s.status_for(0), Some(status));
            assert!(!s.running());
            assert!(f.log.borrow().last().unwrap().contains(&format!("step=confirm result=armed reason=press Enter again, {tag}")));
            // Nothing else changed: the second Enter holds, backs up and jumps as always.
            jumping_from_armed(&mut s, &f);
            assert_eq!((f.backups.get(), f.jumps.get()), (1, 1));
            assert_eq!(*f.order.borrow(), ["guard1", "guard1", "hold", "guard2", "backup", "guard2", "jump"]);
        }
        // A warning that was not acted on goes away with the confirm window.
        let (mut s, f) = (Starter::new(), Fake::new());
        f.warn.set(true);
        s.press(&f, 0);
        f.at(super::super::confirm::WINDOW_MS + 1);
        s.tick(&f);
        assert_eq!(s.status_for(0), None);
    }

    /// Second Enter after an armed first one, then the backup result and the jump.
    fn jumping_from_armed(s: &mut Starter, f: &Fake) {
        s.press(f, 0);
        assert_eq!(s.status_for(0), Some(Status::BackingUp));
        s.tick(f);
        *f.backup.borrow_mut() = Some(Ok("nModMenu/story-backups/story-1".into()));
        s.tick(f);
        assert_eq!(s.status_for(0), Some(Status::Accepted));
    }

    #[test]
    fn repeated_identical_refusals_are_logged_once_and_a_new_reason_again() {
        let (mut s, f) = (Starter::new(), Fake::new());
        let mut snap = good();
        snap.cooldown = Some(true);
        f.snap.set(snap);
        for _ in 0..10 {
            s.press(&f, 0);
        }
        assert_eq!(f.log.borrow().len(), 1, "{:?}", f.log.borrow());
        assert!(f.log.borrow()[0].contains("step=guard result=refused reason=Cooldown"));
        // Another reason is a change: logged. So is another mission.
        snap.cooldown = Some(false);
        snap.cutscene = Some(true);
        f.snap.set(snap);
        s.press(&f, 0);
        s.press(&f, 0);
        assert_eq!(f.log.borrow().len(), 2);
        s.press(&f, 1);
        assert_eq!(f.log.borrow().len(), 3);
        // Missing ViceHook repeats just as often and is also written once.
        let (mut s, f) = (Starter::new(), Fake::new());
        f.avail.set(Avail::NeedsViceHook);
        for _ in 0..10 {
            s.press(&f, 0);
        }
        assert_eq!(f.log.borrow().len(), 1);
        // The same refusal again after other steps ran is written again.
        let (mut s, f) = (Starter::new(), Fake::new());
        let mut snap = good();
        snap.cooldown = Some(true);
        f.snap.set(snap);
        s.press(&f, 0);
        f.snap.set(good());
        s.press(&f, 0); // armed
        f.snap.set(snap);
        s.press(&f, 0);
        assert_eq!(f.log.borrow().len(), 3);
    }

    #[test]
    fn status_texts_are_distinct_and_non_empty() {
        let mut t: Vec<&str> = Status::OTHER.iter().map(|s| s.text()).chain(Refusal::ALL.iter().map(|r| r.text())).collect();
        let n = t.len();
        t.sort();
        t.dedup();
        assert_eq!(t.len(), n);
        assert!(t.iter().all(|s| !s.is_empty()));
    }
}
