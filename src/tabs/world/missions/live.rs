//! The real `start::Env`: guard facts from the game, the backup on its own
//! thread, the save hold and the jump through ViceHook's exports.
use super::{
    backup,
    catalogue::Mission,
    facts,
    start::{Env, Jump, Poll},
    vh::{self, Api, Avail, HOLD_FAILED},
};
use crate::core::log::{ASSET_DIR, DIR};
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};

/// Our own backup folder, next to the mod files (never in the game's save folder).
const BACKUPS: &str = "story-backups";

/// Each `holdGameSaves` call lasts this long; ViceHook ticks plugin fibers on only
/// about 1 of 8 frames, so the hold must bridge the gaps (it lapses by itself).
const HOLD_MS: u32 = 3000;
/// Frames the jump may run in the game before ViceHook gives up (docs default 18000;
/// the observed jump needed 192).
const JUMP_TIMEOUT_FRAMES: u32 = 3600;

static RESULT: Mutex<Option<(u64, Result<String, String>)>> = Mutex::new(None);

pub struct Live<'a>(pub &'a dyn Api);

impl Live<'static> {
    pub fn real() -> Self {
        Live(&vh::Real)
    }
}

/// Is a flow node of the mission among the active nodes?
pub fn holds_node(nodes: &[u32], m: &Mission) -> bool {
    nodes.contains(&m.node) || m.also.iter().any(|n| nodes.contains(n))
}

/// Model Changer holds saves itself; one holder only (last call wins).
fn model_changer_active() -> bool {
    crate::tabs::player::model_changer::suppress_protagonist_hooks() || crate::tabs::player::model_changer::changing_model()
}

pub fn now_ms() -> u64 {
    static T0: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    T0.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
}

fn unix_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Saves folder and destination, both resolved from the running mod's location.
fn paths(mods: &Path) -> Result<(PathBuf, PathBuf), backup::Error> {
    let root = mods.parent().ok_or(backup::Error::NoLauncherRoot)?;
    Ok((backup::find_saves(root)?, mods.join(ASSET_DIR).join(BACKUPS)))
}

/// Runs one backup and returns the folder relative to the mods folder.
pub fn backup_blocking(mods: &Path, unix: u64) -> Result<String, String> {
    let (src, dest) = paths(mods).map_err(|e| e.code().to_string())?;
    let done = backup::run(&src, &dest, &backup::folder_name(unix)).map_err(|e| e.code().to_string())?;
    let rel = done.dir.strip_prefix(mods).unwrap_or(&done.dir).to_string_lossy().replace('\\', "/");
    crate::log(format!("missions: backup files={} bytes={} dir={rel}", done.files, done.bytes));
    Ok(rel)
}

impl Env for Live<'_> {
    fn now_ms(&self) -> u64 {
        now_ms()
    }
    fn snapshot(&self, fresh: bool) -> super::guard::Snapshot {
        // Natives run only on the script fiber, where `tick` calls this with
        // `fresh`; elsewhere the last sample counts while it is recent.
        if fresh { facts::sample(now_ms()) } else { facts::cached(now_ms()) }
    }
    fn avail(&self) -> Avail {
        vh::availability(self.0)
    }
    fn hold(&self) -> Option<u32> {
        if model_changer_active() {
            return None;
        }
        Some(self.0.hold(HOLD_MS)).filter(|b| *b != HOLD_FAILED)
    }
    fn release(&self, drop_bits: u32) {
        if drop_bits != 0 {
            self.0.drop_held(drop_bits);
        }
        self.0.hold(0);
        crate::log(format!("missions: saves released dropped={drop_bits:#X}"));
    }
    fn begin_backup(&self, token: u64) {
        *RESULT.lock().unwrap_or_else(|e| e.into_inner()) = None;
        let spawned = std::thread::Builder::new().name("missions-backup".into()).spawn(move || {
            let r = match DIR.get() {
                Some(mods) => backup_blocking(mods, unix_secs()),
                None => Err("no mods folder".into()),
            };
            *RESULT.lock().unwrap_or_else(|e| e.into_inner()) = Some((token, r));
        });
        if spawned.is_err() {
            *RESULT.lock().unwrap_or_else(|e| e.into_inner()) = Some((token, Err("thread".into())));
        }
    }
    fn backup_result(&self, token: u64) -> Option<Result<String, String>> {
        RESULT.lock().unwrap_or_else(|e| e.into_inner()).as_ref().filter(|(t, _)| *t == token).map(|(_, r)| r.clone())
    }
    fn jump(&self, mission: &Mission) -> Jump {
        // restart=1: ViceHook starts the flow again when the jump ends with it stopped.
        let line = format!("jump {:08X} restart=1 timeout={JUMP_TIMEOUT_FRAMES}", mission.node);
        let (ok, out) = self.0.flow_run(&line);
        facts::note_jump(now_ms());
        let output = vh::one_line(&out);
        crate::log(format!("missions: flowRun accepted={ok} output={output}"));
        if ok { Jump::Accepted } else { Jump::Refused { output, fault: vh::is_fault(&out) } }
    }
    fn poll(&self, mission: &Mission) -> Poll {
        let state = self.0.flow_state();
        // The node list is only meaningful once the jump is over.
        let node_active = state
            .filter(|s| !s.busy)
            .and_then(|_| self.0.active_nodes())
            .map(|n| holds_node(&n, mission));
        Poll { state, node_active, flag: super::probe::live_flag().map(|f| f == 1) }
    }
    fn log(&self, line: String) {
        crate::log(line);
    }
    fn may_miss_characters(&self, mission: usize) -> bool {
        super::may_miss_characters(mission)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tabs::world::missions::{
        catalogue::MISSIONS,
        vh::{FlowState, tests::Fake},
    };
    use std::fs;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nmm-live-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn backup_resolves_paths_from_the_mods_folder_and_logs_a_relative_path() {
        let root = tmp("ok");
        let saves = root.join("data").join("abcd1234").join("saves").join("guid").join("v1");
        fs::create_dir_all(&saves).unwrap();
        fs::write(saves.join("0"), b"story").unwrap();
        let mods = root.join("mods");
        fs::create_dir_all(&mods).unwrap();
        let rel = backup_blocking(&mods, 1_000_000_000).unwrap();
        assert_eq!(rel, "nModMenu/story-backups/story-20010909-014640");
        assert_eq!(fs::read(mods.join(&rel).join("guid/v1/0")).unwrap(), b"story");
        assert_eq!(fs::read(saves.join("0")).unwrap(), b"story");
        // Same second again: a second folder, the first stays.
        let rel2 = backup_blocking(&mods, 1_000_000_000).unwrap();
        assert_ne!(rel, rel2);
        assert!(mods.join(&rel).is_dir());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn missing_or_ambiguous_save_folder_refuses() {
        let root = tmp("bad");
        let mods = root.join("mods");
        fs::create_dir_all(&mods).unwrap();
        assert_eq!(backup_blocking(&mods, 0), Err("no_save_folder".into()));
        fs::create_dir_all(root.join("data/a/saves")).unwrap();
        fs::create_dir_all(root.join("data/b/saves")).unwrap();
        assert_eq!(backup_blocking(&mods, 0), Err("ambiguous_save_folder".into()));
        assert!(!mods.join(ASSET_DIR).exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn hold_release_and_drop_go_through_the_export_table() {
        let api = Fake::new();
        let live = Live(&api);
        api.hold_ret.set(0b110);
        assert_eq!(live.hold(), Some(0b110));
        assert_eq!(*api.holds.borrow(), [HOLD_MS]);
        api.hold_ret.set(HOLD_FAILED);
        assert_eq!(live.hold(), None);
        live.release(0);
        assert_eq!((api.holds.borrow().last().copied(), api.dropped.borrow().len()), (Some(0), 0));
        live.release(0b100);
        assert_eq!(*api.dropped.borrow(), [0b100]);
        assert_eq!(api.holds.borrow().last().copied(), Some(0));
    }

    #[test]
    fn jump_line_and_refusal_text_come_from_the_documented_syntax() {
        let api = Fake::new();
        let live = Live(&api);
        assert_eq!(live.jump(&MISSIONS[23]), Jump::Accepted); // Girls' Trip
        assert_eq!(api.runs.borrow()[0], "jump 33EE17F7 restart=1 timeout=3600");
        *api.run.borrow_mut() = (false, "refused: controller busy\nsee C:\\x\\log.txt".into());
        assert_eq!(live.jump(&MISSIONS[23]), Jump::Refused { output: "refused: controller busy see <path>".into(), fault: false });
        *api.run.borrow_mut() = (false, "a script call faulted, flow refused until restart".into());
        assert!(matches!(live.jump(&MISSIONS[23]), Jump::Refused { fault: true, .. }));
    }

    #[test]
    fn poll_reads_nodes_only_when_idle_and_matches_also_nodes() {
        let api = Fake::new();
        let live = Live(&api);
        let m = &MISSIONS[0]; // Prologue has an `also` node
        *api.nodes.borrow_mut() = Some(vec![1, m.also[0]]);
        assert_eq!(live.poll(m).node_active, Some(true));
        *api.nodes.borrow_mut() = Some(vec![1, 2]);
        assert_eq!(live.poll(m).node_active, Some(false));
        *api.nodes.borrow_mut() = None;
        assert_eq!(live.poll(m).node_active, None);
        api.state.set(Some(FlowState { running: true, ticking: true, busy: true }));
        *api.nodes.borrow_mut() = Some(vec![m.node]);
        assert_eq!(live.poll(m).node_active, None);
        api.state.set(None);
        assert_eq!(live.poll(m).state, None);
        assert_eq!(live.avail(), Avail::Ready);
        api.complete.set(false);
        assert_eq!(live.avail(), Avail::NeedsViceHook);
    }
}
