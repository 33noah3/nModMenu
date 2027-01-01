//! The real `start::Env`: guard facts from the game, the backup on its own
//! thread, the request to the game's own replay.
use super::{
    backup,
    catalogue::Mission,
    facts, replay,
    start::{Env, Status},
    vh,
};
use crate::core::log::{ASSET_DIR, DIR};
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};

static RESULT: Mutex<Option<(u64, Result<String, String>)>> = Mutex::new(None);

pub struct Live;

pub fn now_ms() -> u64 {
    static T0: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    T0.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
}

fn unix_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// The saves the running game uses: Darner's data folder, the one Tequila Native was
/// started with, CNF's own folder, else the one next to the mods folder (LARP).
fn saves(mods: &Path) -> Result<PathBuf, backup::Error> {
    let env = |name: &str| std::env::var_os(name);
    let beside = || Ok(mods.parent().ok_or(backup::Error::NoDataFolder)?.join("data"));
    let (data, sub) = match crate::runtime() {
        crate::Runtime::Cnf => return backup::cnf_saves(&env),
        crate::Runtime::Darner => backup::darner_saves(&env)?,
        crate::Runtime::TequilaNative => backup::tequila_native_saves(&env, beside()?)?,
        crate::Runtime::Larp => (beside()?, "saves".into()),
    };
    backup::find_saves(&data, &sub)
}

/// Runs one backup and returns the folder relative to the mods folder.
pub fn backup_blocking(mods: &Path, unix: u64) -> Result<String, String> {
    let src = saves(mods).map_err(|e| e.code())?;
    let done = backup::run(&src, &mods.join(ASSET_DIR).join(backup::BACKUPS_DIR), &backup::folder_name(unix)).map_err(|e| e.code())?;
    let rel = done.dir.strip_prefix(mods).unwrap_or(&done.dir).to_string_lossy().replace('\\', "/");
    crate::log(format!("missions: backup files={} bytes={} dir={rel}", done.files, done.bytes));
    Ok(rel)
}

impl Env for Live {
    fn now_ms(&self) -> u64 {
        now_ms()
    }
    fn snapshot(&self, fresh: bool) -> super::guard::Snapshot {
        // Natives run only on the script fiber, where `tick` calls this with
        // `fresh`; elsewhere the last sample counts while it is recent.
        if fresh { facts::sample(now_ms()) } else { facts::cached(now_ms()) }
    }
    fn blocked(&self) -> Option<Status> {
        if !vh::installed() {
            return Some(Status::NeedsViceHook);
        }
        match replay::state() {
            replay::State::Ready => None,
            replay::State::NotSeen if crate::weapons::preview3d::script_hook_on() => Some(Status::LoadSave),
            _ => Some(Status::Unsupported),
        }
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
    fn request(&self, mission: &Mission) -> Result<(), &'static str> {
        replay::request(mission.id)
    }
    fn story_starts(&self) -> u32 {
        replay::story_starts()
    }
    fn log(&self, line: String) {
        crate::log(line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
}
