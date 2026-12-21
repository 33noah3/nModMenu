use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
};
use windows::Win32::{Foundation::*, System::Threading::GetCurrentProcessId};

pub static DIR: OnceLock<PathBuf> = OnceLock::new();
static LOG_LOCK: Mutex<()> = Mutex::new(());
static START_QPC: OnceLock<i64> = OnceLock::new();
static QPC_FREQ: OnceLock<f64> = OnceLock::new();

fn qpc_now() -> i64 {
    let mut v = 0i64;
    unsafe {
        let _ = windows::Win32::System::Performance::QueryPerformanceCounter(&mut v);
    }
    v
}

fn qpc_freq() -> f64 {
    *QPC_FREQ.get_or_init(|| {
        let mut f = 1i64;
        unsafe {
            let _ = windows::Win32::System::Performance::QueryPerformanceFrequency(&mut f);
        }
        if f > 0 { f as f64 } else { 1.0 }
    })
}

pub fn init_dir(module: usize) -> Option<&'static PathBuf> {
    let _ = START_QPC.get_or_init(qpc_now);
    if let Some(d) = DIR.get() {
        return Some(d);
    }
    let mut path = vec![0u16; 4096];
    let len = unsafe {
        windows::Win32::System::LibraryLoader::GetModuleFileNameW(
            Some(HMODULE(module as _)),
            &mut path,
        )
    } as usize;
    if len == 0 || len >= path.len() {
        return None;
    }
    let mut dir = PathBuf::from(String::from_utf16_lossy(&path[..len]));
    dir.pop();
    let _ = DIR.set(dir);
    DIR.get()
}

/// Asset folder name next to the DLL (`nModMenu/`).
pub const ASSET_DIR: &str = "nModMenu";
/// Legacy asset folder name kept readable for existing installations.
pub const LEGACY_ASSET_DIR: &str = "ModMenu";

/// Resolves an asset file or directory relative to the DLL directory.
/// Prefers `nModMenu\<rel>` and falls back to the legacy `ModMenu\<rel>`
/// folder when only the legacy path exists. Returns the preferred
/// `nModMenu\<rel>` path when neither exists.
pub(crate) fn resolve_asset(root: &Path, rel: &str) -> PathBuf {
    let preferred = root.join(ASSET_DIR).join(rel);
    if preferred.exists() {
        return preferred;
    }
    let legacy = root.join(LEGACY_ASSET_DIR).join(rel);
    if legacy.exists() {
        return legacy;
    }
    preferred
}

/// Resolves an asset file or directory next to the loaded DLL.
pub fn asset_path(rel: &str) -> Option<PathBuf> {
    DIR.get().map(|root| resolve_asset(root, rel))
}

pub fn is_module_loaded(name: windows::core::PCWSTR) -> bool {
    unsafe { windows::Win32::System::LibraryLoader::GetModuleHandleW(name).is_ok() }
}

pub fn log(msg: impl std::fmt::Display) {
    let Some(d) = DIR.get() else { return };
    let _guard = LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(d.join("ModMenu.log"))
    {
        let _ = writeln!(f, "{msg}");
    }
}

pub fn log_tagged(tag: &str, msg: &str) {
    let Some(d) = DIR.get() else { return };
    let start = *START_QPC.get_or_init(qpc_now);
    let elapsed_ms = ((qpc_now().saturating_sub(start)) as f64 / qpc_freq() * 1000.0) as u64;
    let pid = unsafe { GetCurrentProcessId() };
    let _guard = LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(d.join("ModMenu.log"))
    {
        let _ = writeln!(f, "[{tag}] [pid={pid} +{elapsed_ms:>7}ms] {msg}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asset_path_prefers_nmodmenu_and_falls_back_to_legacy_folder() {
        let root = std::env::temp_dir().join(format!("nmodmenu-assets-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join(LEGACY_ASSET_DIR)).unwrap();
        std::fs::write(root.join(LEGACY_ASSET_DIR).join("loading.pcm"), b"legacy").unwrap();

        // Legacy folder is read while no nModMenu asset exists.
        assert_eq!(
            resolve_asset(&root, "loading.pcm"),
            root.join(LEGACY_ASSET_DIR).join("loading.pcm")
        );
        // Missing assets resolve to the preferred nModMenu folder.
        assert_eq!(
            resolve_asset(&root, "weapons/thumbs.pak"),
            root.join(ASSET_DIR).join("weapons/thumbs.pak")
        );

        // Once the new folder has the asset it wins over the legacy copy.
        std::fs::create_dir_all(root.join(ASSET_DIR)).unwrap();
        std::fs::write(root.join(ASSET_DIR).join("loading.pcm"), b"new").unwrap();
        assert_eq!(
            resolve_asset(&root, "loading.pcm"),
            root.join(ASSET_DIR).join("loading.pcm")
        );

        // Directory lookups use the same preference and fallback.
        assert_eq!(
            resolve_asset(&root, "vehicles"),
            root.join(ASSET_DIR).join("vehicles")
        );
        std::fs::create_dir_all(root.join(LEGACY_ASSET_DIR).join("vehicles")).unwrap();
        assert_eq!(
            resolve_asset(&root, "vehicles"),
            root.join(LEGACY_ASSET_DIR).join("vehicles")
        );
        std::fs::create_dir_all(root.join(ASSET_DIR).join("vehicles")).unwrap();
        assert_eq!(
            resolve_asset(&root, "vehicles"),
            root.join(ASSET_DIR).join("vehicles")
        );

        let _ = std::fs::remove_dir_all(&root);
    }
}
