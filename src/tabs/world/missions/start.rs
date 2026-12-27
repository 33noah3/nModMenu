//! Replay flow: confirm, guard, backup, guard again, request, truthful result.
//! The game and the file system are reached only through `Env`, so every step is
//! testable. `Env::request` is reached only after a verified backup.
use super::{
    catalogue::{MISSIONS, Mission},
    confirm::{Confirm, Step},
    guard::{self, Refusal, Snapshot},
};

/// A backup that takes longer than this is abandoned (its late result is ignored).
pub const BACKUP_TIMEOUT_MS: u64 = 120_000;
/// After the request, how long the game may take to begin loading the save.
pub const RESULT_TIMEOUT_MS: u64 = 180_000;

pub trait Env {
    fn now_ms(&self) -> u64;
    /// Facts for the guard; `fresh` re-reads them from the game right now.
    fn snapshot(&self, fresh: bool) -> Snapshot;
    /// Why no replay is possible at all right now, whatever the mission.
    fn blocked(&self) -> Option<Status>;
    /// Starts the backup on a worker thread; its result is read back by token.
    fn begin_backup(&self, token: u64);
    /// `Ok` carries the backup folder relative to the mods folder.
    fn backup_result(&self, token: u64) -> Option<Result<String, String>>;
    /// Asks the game for its replay of the mission.
    fn request(&self, mission: &Mission) -> Result<(), &'static str>;
    /// Counts the starts of the story script (one per save load).
    fn story_starts(&self) -> u32;
    fn log(&self, line: String);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Refused(Refusal),
    Armed,
    BackingUp,
    BackupFailed,
    Requested,
    Started,
    NotStarted,
    NeedsViceHook,
    Unsupported,
    /// The scripts are prepared at the next save load.
    LoadSave,
}

impl Status {
    /// Short text on the mission page; also the i18n source string.
    pub fn text(self) -> &'static str {
        match self {
            Status::Refused(r) => r.text(),
            Status::Armed => "Unsaved progress is lost, press Enter again",
            Status::BackingUp => "Backing up",
            Status::BackupFailed => "Backup failed",
            Status::Requested => "Replay requested",
            Status::Started => "Started",
            Status::NotStarted => "Not started",
            Status::NeedsViceHook => "Newer ViceHook required",
            Status::Unsupported => "Not available on this game build",
            Status::LoadSave => "Load a save first",
        }
    }
    #[cfg(test)]
    pub const OTHER: [Status; 9] = [
        Status::Armed,
        Status::BackingUp,
        Status::BackupFailed,
        Status::Requested,
        Status::Started,
        Status::NotStarted,
        Status::NeedsViceHook,
        Status::Unsupported,
        Status::LoadSave,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Idle,
    Backing { token: u64, since: u64 },
    /// The game was asked; `starts` = story script starts seen before that.
    Requested { since: u64, starts: u32 },
}

pub struct Starter {
    phase: Phase,
    confirm: Confirm,
    token: u64,
    mission: usize,
    status: Option<(usize, Status)>,
    /// The last line written to the log: an identical one is not written again.
    last_log: Option<String>,
}

impl Starter {
    pub const fn new() -> Self {
        Self { phase: Phase::Idle, confirm: Confirm::new(), token: 0, mission: 0, status: None, last_log: None }
    }

    pub fn status_for(&self, mission: usize) -> Option<Status> {
        self.status.filter(|(m, _)| *m == mission).map(|(_, s)| s)
    }

    pub fn running(&self) -> bool {
        self.phase != Phase::Idle
    }

    fn set(&mut self, env: &dyn Env, status: Status, step: &str, result: &str, reason: &str) {
        self.status = Some((self.mission, status));
        self.note(env, step, result, reason);
    }

    /// Writes a log line unless it repeats the previous one (pressing Replay again
    /// with the same refusal would otherwise fill the log).
    fn note(&mut self, env: &dyn Env, step: &str, result: &str, reason: &str) {
        let id = MISSIONS[self.mission].id;
        let line = format!("missions: replay mission={id:#010X} step={step} result={result} reason={reason}");
        if self.last_log.as_ref() != Some(&line) {
            env.log(line.clone());
            self.last_log = Some(line);
        }
    }

    fn finish(&mut self, env: &dyn Env, status: Status, step: &str, result: &str, reason: &str) {
        self.phase = Phase::Idle;
        self.set(env, status, step, result, reason);
    }

    /// Enter on "Replay Mission". Presses while a replay is being prepared are ignored.
    pub fn press(&mut self, env: &dyn Env, mission: usize) {
        if self.running() || mission >= MISSIONS.len() {
            return;
        }
        self.mission = mission;
        if env.blocked().is_some() {
            // The greyed row already says why.
            self.confirm.clear();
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
                self.set(env, Status::BackingUp, "backup", "started", "confirmed");
                env.begin_backup(self.token);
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
                    if self.status_for(self.mission) == Some(Status::Armed) {
                        self.status = None;
                    }
                }
            }
            Phase::Backing { token, since } => match env.backup_result(token) {
                // The late result of this token is never used.
                None if now.saturating_sub(since) > BACKUP_TIMEOUT_MS => {
                    self.finish(env, Status::BackupFailed, "backup", "failed", "timeout");
                }
                None => {}
                Some(Err(e)) => self.finish(env, Status::BackupFailed, "backup", "failed", &e),
                Some(Ok(rel)) => {
                    self.note(env, "backup", "ok", &rel);
                    self.after_backup(env, now);
                }
            },
            Phase::Requested { since, starts } => {
                if env.story_starts() != starts {
                    self.finish(env, Status::Started, "result", "started", "the game loads the save for the replay");
                } else if now.saturating_sub(since) > RESULT_TIMEOUT_MS {
                    self.finish(env, Status::NotStarted, "result", "timeout", "no save load seen");
                }
            }
        }
    }

    /// A verified backup exists: check the guard again, then ask the game.
    fn after_backup(&mut self, env: &dyn Env, now: u64) {
        if let Err(why) = guard::check(&env.snapshot(true)) {
            return self.finish(env, Status::Refused(why), "guard", "refused", &format!("{why:?} after backup"));
        }
        let starts = env.story_starts();
        match env.request(&MISSIONS[self.mission]) {
            Err(why) => self.finish(env, Status::NotStarted, "request", "failed", why),
            Ok(()) => {
                self.phase = Phase::Requested { since: now, starts };
                self.set(env, Status::Requested, "request", "sent", "waiting for the save load");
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
        blocked: Cell<Option<Status>>,
        backup: RefCell<Option<(u64, Result<String, String>)>>,
        token: Cell<u64>,
        answer: Cell<Result<(), &'static str>>,
        starts: Cell<u32>,
        log: RefCell<Vec<String>>,
        order: RefCell<Vec<&'static str>>,
    }

    fn good() -> Snapshot {
        let no = Some(false);
        Snapshot {
            layout_ok: Some(true),
            mission_active: no,
            cutscene: no,
            player_down: no,
            loading: no,
            swapped_model: no,
            save_in_progress: no,
            autosave_running: no,
            cooldown: no,
        }
    }

    impl Fake {
        fn new() -> Self {
            Self {
                now: Cell::new(0),
                snap: Cell::new(good()),
                blocked: Cell::new(None),
                backup: RefCell::new(None),
                token: Cell::new(0),
                answer: Cell::new(Ok(())),
                starts: Cell::new(3),
                log: RefCell::new(Vec::new()),
                order: RefCell::new(Vec::new()),
            }
        }
        /// The backup asked for last ends like this.
        fn backed_up(&self, r: Result<&str, &str>) {
            *self.backup.borrow_mut() = Some((self.token.get(), r.map(String::from).map_err(String::from)));
        }
        fn requests(&self) -> usize {
            self.order.borrow().iter().filter(|n| **n == "request").count()
        }
    }

    impl Env for Fake {
        fn now_ms(&self) -> u64 {
            self.now.get()
        }
        fn snapshot(&self, fresh: bool) -> Snapshot {
            self.order.borrow_mut().push(if fresh { "fresh guard" } else { "guard" });
            self.snap.get()
        }
        fn blocked(&self) -> Option<Status> {
            self.blocked.get()
        }
        fn begin_backup(&self, token: u64) {
            self.order.borrow_mut().push("backup");
            self.token.set(token);
        }
        fn backup_result(&self, token: u64) -> Option<Result<String, String>> {
            self.backup.borrow().as_ref().filter(|(t, _)| *t == token).map(|(_, r)| r.clone())
        }
        fn request(&self, _: &Mission) -> Result<(), &'static str> {
            self.order.borrow_mut().push("request");
            self.answer.get()
        }
        fn story_starts(&self) -> u32 {
            self.starts.get()
        }
        fn log(&self, line: String) {
            self.log.borrow_mut().push(line);
        }
    }

    /// Arms and confirms: the backup runs now.
    fn confirmed(s: &mut Starter, f: &Fake) {
        s.press(f, 0);
        assert_eq!((s.status_for(0), s.running()), (Some(Status::Armed), false));
        s.press(f, 0);
        assert_eq!((s.status_for(0), s.running()), (Some(Status::BackingUp), true));
    }

    #[test]
    fn a_blocked_replay_touches_nothing() {
        let (mut s, f) = (Starter::new(), Fake::new());
        s.press(&f, 0); // armed
        f.blocked.set(Some(Status::LoadSave));
        s.press(&f, 0);
        f.blocked.set(None);
        s.press(&f, 0);
        assert_eq!((s.status_for(0), s.running()), (Some(Status::Armed), false));
        assert_eq!(*f.order.borrow(), ["guard", "guard"]);
    }

    #[test]
    fn full_flow_backs_up_checks_again_asks_the_game_and_sees_the_load() {
        let (mut s, f) = (Starter::new(), Fake::new());
        confirmed(&mut s, &f);
        s.press(&f, 0); // ignored meanwhile
        s.press(&f, 1);
        s.tick(&f);
        assert_eq!(f.requests(), 0);
        f.backed_up(Ok("nModMenu/story-backups/story-1"));
        s.tick(&f);
        assert_eq!(*f.order.borrow(), ["guard", "guard", "backup", "fresh guard", "request"]);
        assert_eq!(s.status_for(0), Some(Status::Requested));
        s.tick(&f);
        assert_eq!(s.status_for(0), Some(Status::Requested));
        f.starts.set(4);
        s.tick(&f);
        assert_eq!((s.status_for(0), s.running(), f.requests()), (Some(Status::Started), false, 1));
        let log = f.log.borrow().join("\n");
        let id = format!("mission={:#010X}", MISSIONS[0].id);
        assert!(f.log.borrow().iter().all(|l| l.contains(&id)), "{log}");
        for step in ["step=backup result=ok reason=nModMenu/story-backups/story-1", "step=request result=sent", "step=result result=started"] {
            assert!(log.contains(step), "{step}\n{log}");
        }
        // Again and again.
        confirmed(&mut s, &f);
        assert_eq!(f.requests(), 1);
        f.backed_up(Ok("x"));
        s.tick(&f);
        assert_eq!(f.requests(), 2);
    }

    #[test]
    fn no_request_without_a_verified_backup() {
        let (mut s, f) = (Starter::new(), Fake::new());
        confirmed(&mut s, &f);
        f.backed_up(Err("source_changed"));
        s.tick(&f);
        assert_eq!((s.status_for(0), s.running()), (Some(Status::BackupFailed), false));
        // Too slow: given up, and its late result is not taken for the next one's.
        confirmed(&mut s, &f);
        f.now.set(BACKUP_TIMEOUT_MS + 1);
        s.tick(&f);
        assert_eq!((s.status_for(0), s.running()), (Some(Status::BackupFailed), false));
        f.backed_up(Ok("late"));
        s.tick(&f);
        confirmed(&mut s, &f);
        s.tick(&f);
        assert_eq!((s.status_for(0), f.requests()), (Some(Status::BackingUp), 0));
    }

    #[test]
    fn the_guard_refuses_before_and_after_the_backup() {
        let (mut s, f) = (Starter::new(), Fake::new());
        f.snap.set(Snapshot { cutscene: Some(true), ..good() });
        s.press(&f, 0);
        assert_eq!(s.status_for(0), Some(Status::Refused(Refusal::Cutscene)));
        f.snap.set(Snapshot { autosave_running: None, ..good() });
        s.press(&f, 0);
        assert_eq!(s.status_for(0), Some(Status::Refused(Refusal::Unknown)));
        f.snap.set(good());
        confirmed(&mut s, &f);
        f.snap.set(Snapshot { autosave_running: Some(true), ..good() });
        f.backed_up(Ok("x"));
        s.tick(&f);
        assert_eq!((s.status_for(0), s.running()), (Some(Status::Refused(Refusal::AutosaveRunning)), false));
        assert_eq!(f.requests(), 0);
    }

    #[test]
    fn a_failed_or_ignored_request_ends_as_not_started() {
        let (mut s, f) = (Starter::new(), Fake::new());
        f.answer.set(Err("scripts not patched"));
        confirmed(&mut s, &f);
        f.backed_up(Ok("x"));
        s.tick(&f);
        assert_eq!((s.status_for(0), s.running()), (Some(Status::NotStarted), false));
        f.answer.set(Ok(()));
        confirmed(&mut s, &f);
        f.backed_up(Ok("x"));
        s.tick(&f);
        f.now.set(RESULT_TIMEOUT_MS);
        s.tick(&f);
        assert!(s.running());
        f.now.set(RESULT_TIMEOUT_MS + 1);
        s.tick(&f);
        assert_eq!((s.status_for(0), s.running()), (Some(Status::NotStarted), false));
    }

    #[test]
    fn a_refusal_disarms_and_the_confirm_times_out_cleanly() {
        let (mut s, f) = (Starter::new(), Fake::new());
        s.press(&f, 0);
        f.now.set(crate::tabs::world::missions::confirm::WINDOW_MS + 1);
        s.tick(&f);
        assert_eq!(s.status_for(0), None);
        s.press(&f, 0);
        // Another mission re-arms instead of confirming.
        s.press(&f, 1);
        assert_eq!((s.status_for(1), s.running()), (Some(Status::Armed), false));
        // A refusal in between disarms.
        f.snap.set(Snapshot { mission_active: Some(true), ..good() });
        s.press(&f, 1);
        f.snap.set(good());
        s.press(&f, 1);
        assert_eq!((s.status_for(1), s.running()), (Some(Status::Armed), false));
    }

    #[test]
    fn repeated_identical_refusals_are_logged_once_and_a_new_reason_again() {
        let (mut s, f) = (Starter::new(), Fake::new());
        f.snap.set(Snapshot { cooldown: Some(true), ..good() });
        for _ in 0..10 {
            s.press(&f, 0);
        }
        assert_eq!(f.log.borrow().len(), 1, "{:?}", f.log.borrow());
        assert!(f.log.borrow()[0].contains("step=guard result=refused reason=Cooldown"));
        f.snap.set(Snapshot { cutscene: Some(true), ..good() });
        s.press(&f, 0);
        s.press(&f, 0);
        assert_eq!(f.log.borrow().len(), 2);
        s.press(&f, 1);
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
