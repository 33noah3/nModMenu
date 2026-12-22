//! Start flow: confirm, guard, backup, guard again, jump, truthful result.
//! The game and the file system are reached only through `Env`, so every step
//! is testable. Nothing here writes story state; the only game call is
//! `Env::jump`, which is reached only after a verified backup.
use super::{
    catalogue::{MISSIONS, Mission},
    confirm::{Confirm, Step},
    guard::{self, Refusal, Snapshot},
};

/// A backup that takes longer than this is abandoned (its late result is ignored).
pub const BACKUP_TIMEOUT_MS: u64 = 120_000;
/// After an accepted jump, how long the result is awaited.
pub const RESULT_TIMEOUT_MS: u64 = 90_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Jump {
    /// The jump could not be requested; nothing was changed.
    Unavailable(&'static str),
    /// Handed over, the game has not picked it up yet.
    Queued,
    /// The game's story controller accepted the jump.
    Accepted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    Pending,
    Accepted,
    /// The mission flag became active.
    MissionActive,
    /// The story moved on but the mission is only offered (no mission flag).
    Offered,
    Failed(&'static str),
}

pub trait Env {
    fn now_ms(&self) -> u64;
    /// Facts for the guard; `fresh` re-reads them from the game right now.
    fn snapshot(&self, fresh: bool) -> Snapshot;
    /// Starts the backup on a worker thread; its result is read back by token.
    fn begin_backup(&self, token: u64);
    /// `Ok` carries the backup folder relative to the mods folder.
    fn backup_result(&self, token: u64) -> Option<Result<String, String>>;
    fn jump(&self, mission: &Mission) -> Jump;
    fn progress(&self) -> Progress;
    fn log(&self, line: String);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Disabled,
    Refused(Refusal),
    Armed,
    BackingUp,
    BackupFailed,
    Queued,
    Accepted,
    Started,
    Offered,
    Failed,
    NotStarted,
}

impl Status {
    /// Short text on the mission page; also the i18n source string.
    pub fn text(self) -> &'static str {
        match self {
            Status::Disabled => "Starting is not available yet",
            Status::Refused(r) => r.text(),
            Status::Armed => "Story progress will change, press Enter again",
            Status::BackingUp => "Backing up",
            Status::BackupFailed => "Backup failed",
            Status::Queued => "Queued",
            Status::Accepted => "Jump accepted",
            Status::Started => "Started",
            Status::Offered => "Offered in story",
            Status::Failed => "Start failed",
            Status::NotStarted => "Not started",
        }
    }
    pub const OTHER: [Status; 10] = [
        Status::Disabled,
        Status::Armed,
        Status::BackingUp,
        Status::BackupFailed,
        Status::Queued,
        Status::Accepted,
        Status::Started,
        Status::Offered,
        Status::Failed,
        Status::NotStarted,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Idle,
    Backing { token: u64, since: u64 },
    Waiting { since: u64 },
}

pub struct Starter {
    phase: Phase,
    confirm: Confirm,
    token: u64,
    mission: usize,
    status: Option<(usize, Status)>,
}

impl Starter {
    pub const fn new() -> Self {
        Self { phase: Phase::Idle, confirm: Confirm::new(), token: 0, mission: 0, status: None }
    }

    pub fn status_for(&self, mission: usize) -> Option<Status> {
        self.status.filter(|(m, _)| *m == mission).map(|(_, s)| s)
    }

    pub fn running(&self) -> bool {
        self.phase != Phase::Idle
    }

    fn set(&mut self, env: &dyn Env, status: Status, step: &str, result: &str, reason: &str) {
        let m = &MISSIONS[self.mission];
        self.status = Some((self.mission, status));
        env.log(format!(
            "missions: start mission={:#010X} node={:#010X} step={step} result={result} reason={reason}",
            m.title_key, m.node
        ));
    }

    /// Enter on "Start Mission". Presses while a start is running are ignored.
    pub fn press(&mut self, env: &dyn Env, mission: usize, enabled: bool) {
        if self.running() || mission >= MISSIONS.len() {
            return;
        }
        self.mission = mission;
        if !enabled {
            self.set(env, Status::Disabled, "press", "disabled", "start switched off");
            return;
        }
        if let Err(why) = guard::check(&env.snapshot(false)) {
            self.confirm.clear();
            self.set(env, Status::Refused(why), "guard", "refused", &format!("{why:?}"));
            return;
        }
        match self.confirm.press(mission, env.now_ms()) {
            Step::Armed => self.set(env, Status::Armed, "confirm", "armed", "press Enter again"),
            Step::Confirmed => {
                self.token += 1;
                self.phase = Phase::Backing { token: self.token, since: env.now_ms() };
                self.set(env, Status::BackingUp, "backup", "started", "before jump");
                env.begin_backup(self.token);
            }
        }
    }

    /// Called every frame the menu is open (on the game's script thread).
    pub fn tick(&mut self, env: &dyn Env) {
        let now = env.now_ms();
        match self.phase {
            Phase::Idle => {
                if self.confirm.expired(now) {
                    self.confirm.clear();
                    if self.status_for(self.mission) == Some(Status::Armed) {
                        self.status = None;
                    }
                }
            }
            Phase::Backing { token, since } => match env.backup_result(token) {
                None if now.saturating_sub(since) > BACKUP_TIMEOUT_MS => {
                    // The late result of this token is never used.
                    self.phase = Phase::Idle;
                    self.set(env, Status::BackupFailed, "backup", "failed", "timeout");
                }
                None => {}
                Some(Err(e)) => {
                    self.phase = Phase::Idle;
                    self.set(env, Status::BackupFailed, "backup", "failed", &e);
                }
                Some(Ok(rel)) => {
                    let m = &MISSIONS[self.mission];
                    env.log(format!(
                        "missions: start mission={:#010X} node={:#010X} step=backup result=ok reason={rel}",
                        m.title_key, m.node
                    ));
                    self.after_backup(env, now);
                }
            },
            Phase::Waiting { since } => match env.progress() {
                Progress::Pending => {
                    if now.saturating_sub(since) > RESULT_TIMEOUT_MS {
                        self.phase = Phase::Idle;
                        self.set(env, Status::NotStarted, "result", "timeout", "no mission flag, no story change seen");
                    }
                }
                Progress::Accepted => {
                    if self.status_for(self.mission) != Some(Status::Accepted) {
                        self.set(env, Status::Accepted, "jump", "accepted", "story controller took the jump");
                    }
                }
                Progress::MissionActive => {
                    self.phase = Phase::Idle;
                    self.set(env, Status::Started, "result", "started", "mission flag became active");
                }
                Progress::Offered => {
                    self.phase = Phase::Idle;
                    self.set(env, Status::Offered, "result", "offered", "story moved on, mission flag stayed off");
                }
                Progress::Failed(why) => {
                    self.phase = Phase::Idle;
                    self.set(env, Status::Failed, "result", "failed", why);
                }
            },
        }
    }

    /// A verified backup exists: check the guard again, then jump.
    fn after_backup(&mut self, env: &dyn Env, now: u64) {
        if let Err(why) = guard::check(&env.snapshot(true)) {
            self.phase = Phase::Idle;
            self.set(env, Status::Refused(why), "guard", "refused", &format!("{why:?} after backup"));
            return;
        }
        match env.jump(&MISSIONS[self.mission]) {
            Jump::Unavailable(why) => {
                self.phase = Phase::Idle;
                self.set(env, Status::Failed, "jump", "failed", why);
            }
            Jump::Queued => {
                self.phase = Phase::Waiting { since: now };
                self.set(env, Status::Queued, "jump", "queued", "waiting for the story thread");
            }
            Jump::Accepted => {
                self.phase = Phase::Waiting { since: now };
                self.set(env, Status::Accepted, "jump", "accepted", "story controller took the jump");
            }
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
        backup: RefCell<Option<Result<String, String>>>,
        backups: Cell<u32>,
        jumps: Cell<u32>,
        jump: Cell<Jump>,
        progress: Cell<Progress>,
        log: RefCell<Vec<String>>,
        order: RefCell<Vec<&'static str>>,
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
            controller_ready: Some(true),
            cooldown: Some(false),
        }
    }

    impl Fake {
        fn new() -> Self {
            Self {
                now: Cell::new(0),
                snap: Cell::new(good()),
                snap_fresh: Cell::new(None),
                backup: RefCell::new(None),
                backups: Cell::new(0),
                jumps: Cell::new(0),
                jump: Cell::new(Jump::Accepted),
                progress: Cell::new(Progress::Pending),
                log: RefCell::new(Vec::new()),
                order: RefCell::new(Vec::new()),
            }
        }
        fn at(&self, ms: u64) {
            self.now.set(ms);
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
            self.jump.get()
        }
        fn progress(&self) -> Progress {
            self.progress.get()
        }
        fn log(&self, line: String) {
            self.log.borrow_mut().push(line);
        }
    }

    /// Arms and confirms; leaves the starter in the backup phase.
    fn confirmed(s: &mut Starter, f: &Fake) {
        s.press(f, 0, true);
        assert_eq!(s.status_for(0), Some(Status::Armed));
        s.press(f, 0, true);
        assert_eq!(s.status_for(0), Some(Status::BackingUp));
    }

    #[test]
    fn disabled_never_touches_anything() {
        let (mut s, f) = (Starter::new(), Fake::new());
        s.press(&f, 0, false);
        assert_eq!(s.status_for(0), Some(Status::Disabled));
        assert_eq!((f.backups.get(), f.jumps.get()), (0, 0));
        assert!(f.order.borrow().is_empty());
    }

    #[test]
    fn full_flow_backs_up_before_the_jump_and_checks_the_guard_twice() {
        let (mut s, f) = (Starter::new(), Fake::new());
        confirmed(&mut s, &f);
        // Still backing up: nothing else happens, a press is ignored.
        s.tick(&f);
        s.press(&f, 0, true);
        assert_eq!((f.backups.get(), f.jumps.get()), (1, 0));
        *f.backup.borrow_mut() = Some(Ok("nModMenu/story-backups/story-1".into()));
        s.tick(&f);
        assert_eq!(s.status_for(0), Some(Status::Accepted));
        assert_eq!(*f.order.borrow(), ["guard1", "guard1", "backup", "guard2", "jump"]);
        // Accepted is not Started.
        s.tick(&f);
        assert_eq!(s.status_for(0), Some(Status::Accepted));
        assert!(s.running());
        // A press while the start is running is ignored.
        s.press(&f, 0, true);
        assert_eq!((f.backups.get(), f.jumps.get()), (1, 1));
        f.progress.set(Progress::MissionActive);
        s.tick(&f);
        assert_eq!(s.status_for(0), Some(Status::Started));
        assert!(!s.running());
        let log = f.log.borrow().join("\n");
        for step in ["step=confirm result=armed", "step=backup result=started", "step=backup result=ok reason=nModMenu/story-backups/story-1", "step=jump result=accepted", "step=result result=started"] {
            assert!(log.contains(step), "{step}\n{log}");
        }
        assert!(log.contains(&format!("mission={:#010X} node={:#010X}", MISSIONS[0].title_key, MISSIONS[0].node)));
    }

    #[test]
    fn no_jump_without_a_verified_backup() {
        for result in [Some(Err("source_changed".to_string())), None] {
            let (mut s, f) = (Starter::new(), Fake::new());
            confirmed(&mut s, &f);
            *f.backup.borrow_mut() = result.clone();
            s.tick(&f);
            if result.is_none() {
                // Still waiting; after the timeout the start is abandoned.
                assert_eq!(s.status_for(0), Some(Status::BackingUp));
                f.at(BACKUP_TIMEOUT_MS + 1);
                s.tick(&f);
            }
            assert_eq!(s.status_for(0), Some(Status::BackupFailed));
            assert_eq!(f.jumps.get(), 0);
            assert!(!s.running());
            // A late backup result never starts a jump.
            *f.backup.borrow_mut() = Some(Ok("late".into()));
            s.tick(&f);
            assert_eq!(f.jumps.get(), 0);
        }
    }

    #[test]
    fn first_guard_refuses_and_second_guard_refuses_after_the_backup() {
        let (mut s, f) = (Starter::new(), Fake::new());
        let mut busy = good();
        busy.cutscene = Some(true);
        f.snap.set(busy);
        s.press(&f, 0, true);
        assert_eq!(s.status_for(0), Some(Status::Refused(Refusal::Cutscene)));
        assert_eq!(f.backups.get(), 0);
        // Something changes during the backup: the second check refuses, no jump.
        f.snap.set(good());
        confirmed(&mut s, &f);
        let mut down = good();
        down.player_down = Some(true);
        f.snap_fresh.set(Some(down));
        *f.backup.borrow_mut() = Some(Ok("x".into()));
        s.tick(&f);
        assert_eq!(s.status_for(0), Some(Status::Refused(Refusal::PlayerDown)));
        assert_eq!(f.jumps.get(), 0);
        assert!(!s.running());
        // Unknown facts refuse too (fail closed).
        let mut unk = good();
        unk.controller_ready = None;
        f.snap.set(unk);
        s.press(&f, 0, true);
        assert_eq!(s.status_for(0), Some(Status::Refused(Refusal::Unknown)));
    }

    #[test]
    fn a_refusal_disarms_and_the_confirm_times_out_cleanly() {
        let (mut s, f) = (Starter::new(), Fake::new());
        s.press(&f, 0, true);
        // The window ends: the status disappears and the next press arms again.
        f.at(crate::tabs::world::missions::confirm::WINDOW_MS + 1);
        s.tick(&f);
        assert_eq!(s.status_for(0), None);
        s.press(&f, 0, true);
        assert_eq!(s.status_for(0), Some(Status::Armed));
        // Another mission re-arms instead of confirming.
        s.press(&f, 1, true);
        assert_eq!((s.status_for(1), f.backups.get()), (Some(Status::Armed), 0));
        // A refusal in between disarms.
        let mut busy = good();
        busy.mission_active = Some(true);
        f.snap.set(busy);
        s.press(&f, 1, true);
        f.snap.set(good());
        s.press(&f, 1, true);
        assert_eq!((s.status_for(1), f.backups.get()), (Some(Status::Armed), 0));
    }

    #[test]
    fn results_are_mapped_truthfully() {
        let cases = [
            (Jump::Unavailable("no verified story-flow jump"), None, Status::Failed),
            (Jump::Queued, None, Status::Queued),
            (Jump::Queued, Some(Progress::Accepted), Status::Accepted),
            (Jump::Accepted, Some(Progress::Offered), Status::Offered),
            (Jump::Accepted, Some(Progress::Failed("blocked")), Status::Failed),
            (Jump::Accepted, Some(Progress::MissionActive), Status::Started),
        ];
        for (jump, progress, want) in cases {
            let (mut s, f) = (Starter::new(), Fake::new());
            f.jump.set(jump);
            confirmed(&mut s, &f);
            *f.backup.borrow_mut() = Some(Ok("x".into()));
            s.tick(&f);
            if let Some(p) = progress {
                f.progress.set(p);
                s.tick(&f);
            }
            assert_eq!(s.status_for(0), Some(want), "{jump:?} {progress:?}");
            // Queued or accepted alone is never reported as started.
            assert!(want == Status::Started || s.status_for(0) != Some(Status::Started));
        }
        // No result at all ends as "Not started", not as success.
        let (mut s, f) = (Starter::new(), Fake::new());
        confirmed(&mut s, &f);
        *f.backup.borrow_mut() = Some(Ok("x".into()));
        s.tick(&f);
        f.at(RESULT_TIMEOUT_MS + 1);
        s.tick(&f);
        assert_eq!(s.status_for(0), Some(Status::NotStarted));
        assert!(!s.running());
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
