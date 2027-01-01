//! Automatic backup of the story save folder, taken before every mission replay.
//! It only reads the game's save folder and only writes inside our own backup
//! folder: copy to a temporary name, verify (file list, sizes, contents), check
//! the source did not change meanwhile, then rename. The backup holds the last
//! saved state, not unsaved progress.
use std::{
    ffi::OsString,
    fs, io,
    io::Read,
    path::{Path, PathBuf},
    time::SystemTime,
};

/// Folder (inside our asset folder) that holds one timestamped folder per backup.
pub const BACKUPS_DIR: &str = "story-backups";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The folder with the runtime's data cannot be told.
    NoDataFolder,
    /// No `<data>/<title>/saves` folder was found.
    NoSaveFolder,
    /// More than one `<data>/<title>/saves` folder exists.
    Ambiguous,
    /// A file in the save folder could not be read.
    Unreadable(String),
    /// The save folder changed while it was copied, twice.
    Changed,
    /// The copy differs from the source.
    Mismatch(String),
    /// No free backup name.
    Collision,
    Io(String),
}

impl Error {
    pub fn code(&self) -> String {
        match self {
            Error::NoDataFolder => "no_data_folder".into(),
            Error::NoSaveFolder => "no_save_folder".into(),
            Error::Ambiguous => "ambiguous_save_folder".into(),
            Error::Unreadable(p) => format!("unreadable:{p}"),
            Error::Changed => "source_changed".into(),
            Error::Mismatch(p) => format!("mismatch:{p}"),
            Error::Collision => "name_collision".into(),
            Error::Io(e) => format!("io:{e}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Done {
    pub dir: PathBuf,
    pub files: usize,
    pub bytes: u64,
}

/// Darner's data folder and the saves folder of its active profile inside a title
/// folder, from the settings Darner itself reads (`%LOCALAPPDATA%\\darner\\data`
/// unless moved; the main profile keeps its saves directly in the title folder).
pub fn darner_saves(env: &dyn Fn(&str) -> Option<OsString>) -> Result<(PathBuf, PathBuf), Error> {
    let set = |name: &str| env(name).filter(|v| !v.is_empty());
    let data = match set("DARNER_DATA_DIR") {
        Some(dir) => dir.into(),
        None => Path::new(&set("LOCALAPPDATA").ok_or(Error::NoDataFolder)?).join("darner").join("data"),
    };
    Ok((data, profile_saves(set("DARNER_PROFILE"))?))
}

/// The same for Tequila Native: Tequila hands it the data folder and, unless the main
/// profile plays, the profile. `beside` is the folder next to the mods folder.
pub fn tequila_native_saves(env: &dyn Fn(&str) -> Option<OsString>, beside: PathBuf) -> Result<(PathBuf, PathBuf), Error> {
    let set = |name: &str| env(name).filter(|v| !v.is_empty());
    let profile = set("LARP_PROFILE").map(|p| p.to_string_lossy().trim().into());
    Ok((set("LARP_DATA_DIR").map_or(beside, Into::into), profile_saves(profile)?))
}

/// CNF keeps the saves of all users in one folder.
pub fn cnf_saves(env: &dyn Fn(&str) -> Option<OsString>) -> Result<PathBuf, Error> {
    let local = env("LOCALAPPDATA").filter(|v| !v.is_empty()).ok_or(Error::NoDataFolder)?;
    let saves = Path::new(&local).join("cnf").join("GameSave");
    if saves.is_dir() { Ok(saves) } else { Err(Error::NoSaveFolder) }
}

fn profile_saves(profile: Option<OsString>) -> Result<PathBuf, Error> {
    match profile.map(|p| p.to_string_lossy().into_owned()).as_deref() {
        None | Some("" | "main") => Ok("saves".into()),
        // The id becomes a path: only what the runtime hands out.
        Some(p) if p.len() <= 32 && p.bytes().all(|b| b.is_ascii_alphanumeric()) => Ok(Path::new("profiles").join(p).join("saves")),
        Some(_) => Err(Error::NoDataFolder),
    }
}

/// `<data>/<title>/<saves>`, which must be unambiguous: exactly one title folder
/// holding it. No title id is hard-coded.
pub fn find_saves(data: &Path, saves: &Path) -> Result<PathBuf, Error> {
    let rd = fs::read_dir(data).map_err(|_| Error::NoSaveFolder)?;
    let mut found = Vec::new();
    for e in rd.flatten() {
        let saves = e.path().join(saves);
        if e.file_type().is_ok_and(|t| t.is_dir()) && saves.is_dir() {
            found.push(saves);
        }
    }
    match found.len() {
        0 => Err(Error::NoSaveFolder),
        1 => Ok(found.remove(0)),
        _ => Err(Error::Ambiguous),
    }
}

/// Caches, temporary files and older backup folders are not part of the story save.
fn excluded(name: &str, dir: bool) -> bool {
    let n = name.to_ascii_lowercase();
    if dir {
        matches!(n.as_str(), "cache" | "temp" | "tmp") || n.contains("backup") || n.starts_with("saves.before")
    } else {
        n.ends_with(".tmp") || n.ends_with(".partial")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    rel: PathBuf,
    size: u64,
    modified: Option<SystemTime>,
}

fn scan(root: &Path) -> Result<Vec<Entry>, Error> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<Entry>) -> Result<(), Error> {
        let rd = fs::read_dir(dir).map_err(|e| Error::Unreadable(format!("{}: {e}", dir.display())))?;
        for e in rd {
            let e = e.map_err(|e| Error::Io(e.to_string()))?;
            let path = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            let meta = fs::symlink_metadata(&path).map_err(|e| Error::Unreadable(format!("{name}: {e}")))?;
            if meta.is_dir() {
                if !excluded(&name, true) {
                    walk(root, &path, out)?;
                }
            } else if meta.is_file() {
                if !excluded(&name, false) {
                    out.push(Entry {
                        rel: path.strip_prefix(root).unwrap_or(&path).to_path_buf(),
                        size: meta.len(),
                        modified: meta.modified().ok(),
                    });
                }
            } else {
                // Links and other special entries are not expected in a save folder.
                return Err(Error::Unreadable(format!("{name}: not a plain file")));
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(root, root, &mut out)?;
    out.sort_by(|a, b| a.rel.cmp(&b.rel));
    Ok(out)
}

fn same_content(a: &Path, b: &Path) -> io::Result<bool> {
    let (mut fa, mut fb) = (fs::File::open(a)?, fs::File::open(b)?);
    let (mut ba, mut bb) = (vec![0u8; 1 << 16], vec![0u8; 1 << 16]);
    loop {
        let na = read_full(&mut fa, &mut ba)?;
        let nb = read_full(&mut fb, &mut bb)?;
        if na != nb || ba[..na] != bb[..nb] {
            return Ok(false);
        }
        if na == 0 {
            return Ok(true);
        }
    }
}

fn read_full(f: &mut fs::File, buf: &mut [u8]) -> io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match f.read(&mut buf[n..])? {
            0 => break,
            k => n += k,
        }
    }
    Ok(n)
}

/// One copy attempt into the empty folder `tmp`; returns the copied list.
fn copy_and_verify(src: &Path, tmp: &Path, between: &mut dyn FnMut()) -> Result<Vec<Entry>, Error> {
    let before = scan(src)?;
    for e in &before {
        let to = tmp.join(&e.rel);
        if let Some(p) = to.parent() {
            fs::create_dir_all(p).map_err(|e| Error::Io(e.to_string()))?;
        }
        fs::copy(src.join(&e.rel), &to).map_err(|er| Error::Unreadable(format!("{}: {er}", e.rel.display())))?;
    }
    let copied = scan(tmp)?;
    let key = |v: &[Entry]| v.iter().map(|e| (e.rel.clone(), e.size)).collect::<Vec<_>>();
    if key(&copied) != key(&before) {
        return Err(Error::Mismatch("file list".into()));
    }
    for e in &before {
        match same_content(&src.join(&e.rel), &tmp.join(&e.rel)) {
            Ok(true) => {}
            Ok(false) => return Err(Error::Mismatch(e.rel.display().to_string())),
            Err(er) => return Err(Error::Unreadable(format!("{}: {er}", e.rel.display()))),
        }
    }
    between();
    if scan(src)? != before {
        return Err(Error::Changed);
    }
    Ok(before)
}

/// Backs `src` up into a new folder named `name` (or `name-2`, ...) inside
/// `dest_root`. `src` is never modified. Only a verified copy gets its final name.
pub fn run(src: &Path, dest_root: &Path, name: &str) -> Result<Done, Error> {
    run_with(src, dest_root, name, &mut |_| {})
}

/// `between(attempt)` runs after the copy was verified and before the source is
/// checked again (a test hook; a no-op in production).
fn run_with(src: &Path, dest_root: &Path, name: &str, between: &mut dyn FnMut(u32)) -> Result<Done, Error> {
    if !src.is_dir() {
        return Err(Error::NoSaveFolder);
    }
    fs::create_dir_all(dest_root).map_err(|e| Error::Io(e.to_string()))?;
    // A folder can never be copied into itself.
    if let (Ok(s), Ok(d)) = (src.canonicalize(), dest_root.canonicalize())
        && d.starts_with(&s)
    {
        return Err(Error::Io("backup folder inside the save folder".into()));
    }
    let mut last = Error::Collision;
    for attempt in 0..2 {
        let (tmp, fin) = free_names(dest_root, name)?;
        match copy_and_verify(src, &tmp, &mut || between(attempt)) {
            Ok(list) => {
                fs::rename(&tmp, &fin).map_err(|e| Error::Io(e.to_string()))?;
                return Ok(Done { dir: fin, files: list.len(), bytes: list.iter().map(|e| e.size).sum() });
            }
            Err(Error::Changed) if attempt == 0 => {
                last = Error::Changed;
                let _ = fs::remove_dir_all(&tmp);
            }
            Err(e) => {
                let _ = fs::remove_dir_all(&tmp);
                return Err(e);
            }
        }
    }
    Err(last)
}

/// Creates the (empty) temporary folder atomically and returns it with its final name.
fn free_names(dest_root: &Path, name: &str) -> Result<(PathBuf, PathBuf), Error> {
    for n in 1..=99u32 {
        let leaf = if n == 1 { name.to_string() } else { format!("{name}-{n}") };
        let fin = dest_root.join(&leaf);
        let tmp = dest_root.join(format!("{leaf}.partial"));
        if fin.exists() {
            continue;
        }
        match fs::create_dir(&tmp) {
            Ok(()) => return Ok((tmp, fin)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(Error::Io(e.to_string())),
        }
    }
    Err(Error::Collision)
}

/// `YYYYMMDD-HHMMSS` in UTC from a unix time (no date library needed).
pub fn stamp(unix_secs: u64) -> String {
    let (days, rem) = (unix_secs / 86_400, unix_secs % 86_400);
    // Civil-from-days (proleptic Gregorian), days since 1970-01-01.
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}{m:02}{d:02}-{:02}{:02}{:02}", rem / 3600, rem % 3600 / 60, rem % 60)
}

pub fn folder_name(unix_secs: u64) -> String {
    format!("story-{}", stamp(unix_secs))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Tmp(PathBuf);
    impl Tmp {
        fn new(tag: &str) -> Self {
            let p = std::env::temp_dir().join(format!("nmm-backup-{tag}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&p);
            fs::create_dir_all(&p).unwrap();
            Tmp(p)
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn put(root: &Path, rel: &str, data: &[u8]) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, data).unwrap();
    }

    /// Fake launcher: `root/data/AB12CD34/saves/...` plus siblings that must stay out.
    fn launcher(t: &Tmp) -> (PathBuf, PathBuf) {
        let root = t.0.join("launcher");
        let saves = root.join("data/AB12CD34/saves");
        put(&saves, "0009/guid/Player~1/v3/manifest", b"manifest-bytes");
        put(&saves, "0009/guid/Player~1/v3/0", &[7u8; 100_000]);
        put(&saves, "0009/guid/SARC0001~2/v1/1", b"x");
        put(&saves, "cache/junk", b"cache");
        put(&saves, "0009/guid/old.tmp", b"tmp");
        put(&root, "data/AB12CD34/saves-backup-v1-1/0", b"older backup");
        put(&root, "data/AB12CD34/storage/x", b"storage");
        (root, saves)
    }

    fn dump(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        scan_all(root, root)
    }
    fn scan_all(root: &Path, dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut v = Vec::new();
        for e in fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                v.extend(scan_all(root, &p));
            } else {
                v.push((p.strip_prefix(root).unwrap().to_path_buf(), fs::read(&p).unwrap()));
            }
        }
        v.sort();
        v
    }

    #[test]
    fn stamp_matches_known_dates() {
        assert_eq!(stamp(0), "19700101-000000");
        assert_eq!(stamp(1_000_000_000), "20010909-014640");
        assert_eq!(stamp(1_798_000_000), "20261223-042640");
        assert_eq!(folder_name(0), "story-19700101-000000");
    }

    #[test]
    fn finds_exactly_one_profile_and_refuses_otherwise() {
        let t = Tmp::new("find");
        let (root, saves) = launcher(&t);
        assert_eq!(find_saves(&root.join("data"), Path::new("saves")), Ok(saves));
        // A second profile folder with saves is ambiguous.
        put(&root, "data/EF56EF56/saves/a", b"a");
        assert_eq!(find_saves(&root.join("data"), Path::new("saves")), Err(Error::Ambiguous));
        // A data folder without any saves folder.
        let t2 = Tmp::new("find2");
        put(&t2.0, "data/AB12CD34/storage/x", b"x");
        assert_eq!(find_saves(&t2.0.join("data"), Path::new("saves")), Err(Error::NoSaveFolder));
        assert_eq!(find_saves(&t2.0.join("missing"), Path::new("saves")), Err(Error::NoSaveFolder));
    }

    #[test]
    fn darner_saves_follow_its_data_folder_and_profile() {
        let t = Tmp::new("darner");
        put(&t.0, "darner/data/AB12CD34/saves/a", b"main");
        put(&t.0, "darner/data/AB12CD34/profiles/p2/saves/a", b"second");
        let find = |profile: Option<&str>, moved: Option<&str>| {
            let (data, saves) = darner_saves(&|name| match name {
                "LOCALAPPDATA" => Some(t.0.clone().into()),
                "DARNER_PROFILE" => profile.map(Into::into),
                "DARNER_DATA_DIR" => moved.map(Into::into),
                _ => None,
            })?;
            find_saves(&data, &saves)
        };
        let title = t.0.join("darner").join("data").join("AB12CD34");
        for main in [None, Some(""), Some("main")] {
            assert_eq!(find(main, None), Ok(title.join("saves")));
        }
        assert_eq!(find(Some("p2"), Some("")), Ok(title.join("profiles").join("p2").join("saves")));
        assert_eq!(find(Some("p3"), None), Err(Error::NoSaveFolder));
        assert_eq!(find(Some(".."), None), Err(Error::NoDataFolder));
        let moved = t.0.join("elsewhere");
        put(&moved, "AB12CD34/saves/a", b"moved");
        assert_eq!(find(None, moved.to_str()), Ok(moved.join("AB12CD34").join("saves")));
        assert_eq!(darner_saves(&|_| None), Err(Error::NoDataFolder));
    }

    #[test]
    fn tequila_native_saves_follow_its_data_folder_and_profile() {
        let t = Tmp::new("tequila-native");
        put(&t.0, "data/AB12CD34/saves/a", b"main");
        put(&t.0, "moved/AB12CD34/profiles/p2/saves/a", b"second");
        let find = |profile: Option<&str>, given: Option<PathBuf>| {
            let env = |name: &str| match name {
                "LARP_PROFILE" => profile.map(Into::into),
                "LARP_DATA_DIR" => given.clone().map(Into::into),
                _ => None,
            };
            let (data, saves) = tequila_native_saves(&env, t.0.join("data"))?;
            find_saves(&data, &saves)
        };
        assert_eq!(find(None, None), Ok(t.0.join("data").join("AB12CD34").join("saves")));
        let moved = t.0.join("moved");
        let second = moved.join("AB12CD34").join("profiles").join("p2").join("saves");
        assert_eq!(find(Some("p2"), Some(moved.clone())), Ok(second));
        assert_eq!(find(Some("main"), Some(moved)), Err(Error::NoSaveFolder));
        assert_eq!(find(Some(".."), None), Err(Error::NoDataFolder));
    }

    #[test]
    fn cnf_saves_are_in_its_own_folder() {
        let t = Tmp::new("cnf");
        let env = |_: &str| Some(t.0.clone().into());
        assert_eq!(cnf_saves(&env), Err(Error::NoSaveFolder));
        put(&t.0, "cnf/GameSave/user/scid/a/v1/0", b"save");
        assert_eq!(cnf_saves(&env), Ok(t.0.join("cnf").join("GameSave")));
        assert_eq!(cnf_saves(&|_| None), Err(Error::NoDataFolder));
    }

    #[test]
    fn backup_copies_only_the_story_save_and_verifies() {
        let t = Tmp::new("ok");
        let (_root, saves) = launcher(&t);
        let before = dump(&saves);
        let dest = t.0.join("mods/nModMenu").join(BACKUPS_DIR);
        let done = run(&saves, &dest, "story-1").unwrap();
        assert_eq!(done.dir, dest.join("story-1"));
        assert_eq!((done.files, done.bytes), (3, 14 + 100_000 + 1));
        // Caches and temporary files are left out, the rest is byte-identical.
        let copy = dump(&done.dir);
        assert_eq!(copy.len(), 3);
        assert!(copy.iter().all(|c| before.contains(c)));
        assert!(!dest.join("story-1.partial").exists());
        // The source is untouched.
        assert_eq!(dump(&saves), before);
        assert!(saves.join("cache/junk").exists() && saves.join("0009/guid/old.tmp").exists());
    }

    #[test]
    fn name_collision_never_overwrites_an_existing_backup() {
        let t = Tmp::new("coll");
        let (_r, saves) = launcher(&t);
        let dest = t.0.join("b");
        let a = run(&saves, &dest, "story-1").unwrap();
        let before = dump(&a.dir);
        let b = run(&saves, &dest, "story-1").unwrap();
        assert_eq!(b.dir, dest.join("story-1-2"));
        assert_eq!(dump(&a.dir), before);
        // A leftover partial folder is skipped too.
        fs::create_dir_all(dest.join("story-2.partial")).unwrap();
        assert_eq!(run(&saves, &dest, "story-2").unwrap().dir, dest.join("story-2-2"));
    }

    #[test]
    fn unreadable_or_missing_source_is_refused_without_a_backup() {
        let t = Tmp::new("bad");
        let dest = t.0.join("b");
        assert_eq!(run(&t.0.join("nothing"), &dest, "s"), Err(Error::NoSaveFolder));
        // A source that is a file with a directory name inside: not a plain tree.
        let (_r, saves) = launcher(&t);
        // A locked file cannot be opened for reading on Windows; emulate with exclusive open.
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let lock = fs::OpenOptions::new().write(true).share_mode(0).open(saves.join("0009/guid/SARC0001~2/v1/1")).unwrap();
            let r = run(&saves, &dest, "s");
            assert!(matches!(r, Err(Error::Unreadable(_))), "{r:?}");
            drop(lock);
        }
        // No partial or final folder is left behind.
        assert!(!dest.join("s").exists() && !dest.join("s.partial").exists());
        assert!(run(&saves, &dest, "s").is_ok());
    }

    #[test]
    fn a_source_that_changed_during_the_copy_is_retried_once_then_refused() {
        let t = Tmp::new("chg");
        let (_r, saves) = launcher(&t);
        let dest = t.0.join("b");
        let target = saves.join("0009/guid/SARC0001~2/v1/1");
        // Changes during the first attempt only: the retry succeeds and holds the new bytes.
        let mut calls = Vec::new();
        let done = run_with(&saves, &dest, "chg", &mut |n| {
            calls.push(n);
            if n == 0 {
                fs::write(&target, b"changed-once").unwrap();
            }
        })
        .unwrap();
        assert_eq!(calls, [0, 1]);
        assert_eq!(fs::read(done.dir.join("0009/guid/SARC0001~2/v1/1")).unwrap(), b"changed-once");
        // Changes during both attempts: refused, nothing under the final or partial name.
        let mut k = 0u8;
        let r = run_with(&saves, &dest, "chg2", &mut |_| {
            k += 1;
            fs::write(&target, vec![b'z'; 20 + k as usize]).unwrap();
        });
        assert_eq!(r, Err(Error::Changed));
        assert!(!dest.join("chg2").exists() && !dest.join("chg2.partial").exists());
    }

    #[test]
    fn mismatching_copy_is_detected() {
        let t = Tmp::new("mm");
        let (_r, saves) = launcher(&t);
        let a = t.0.join("a");
        fs::create_dir_all(&a).unwrap();
        copy_and_verify(&saves, &a, &mut || {}).unwrap();
        // Same size, different bytes: content compare finds it.
        let f = "0009/guid/Player~1/v3/manifest";
        let mut bytes = fs::read(a.join(f)).unwrap();
        bytes[0] ^= 1;
        fs::write(a.join(f), bytes).unwrap();
        assert_eq!(same_content(&saves.join(f), &a.join(f)).unwrap(), false);
        assert_eq!(same_content(&saves.join("0009/guid/SARC0001~2/v1/1"), &a.join("0009/guid/SARC0001~2/v1/1")).unwrap(), true);
    }

    #[test]
    fn backup_folder_inside_the_save_folder_is_refused() {
        let t = Tmp::new("in");
        let (_r, saves) = launcher(&t);
        let r = run(&saves, &saves.join("mine"), "s");
        assert!(matches!(r, Err(Error::Io(_))), "{r:?}");
        assert!(!saves.join("mine/s").exists());
    }

    #[test]
    fn error_codes_are_log_friendly() {
        for e in [Error::NoDataFolder, Error::NoSaveFolder, Error::Ambiguous, Error::Changed, Error::Collision] {
            assert!(!e.code().contains(' '));
        }
    }
}
