pub(crate) mod config;
mod details;
mod hooks;
pub(crate) mod log;
pub(crate) mod metadata;
mod win32;

use std::ffi::c_void;
use windows::core::w;

use win32::{CloseHandle, CreateThread, DWORD, Sleep};

pub fn is_ready() -> bool {
    config::is_ready()
}

pub fn menu_get(key: &str) -> Option<f64> {
    config::menu_get(key)
}

pub fn menu_set(key: &str, value: f64) -> bool {
    config::menu_set(key, value)
}

pub unsafe fn start(hmodule: *mut c_void) {
    let thread = unsafe {
        CreateThread(
            std::ptr::null_mut(),
            0,
            worker_main,
            hmodule,
            0,
            std::ptr::null_mut(),
        )
    };
    if !thread.is_null() {
        unsafe { CloseHandle(thread) };
    }
}

unsafe extern "system" fn worker_main(param: *mut c_void) -> DWORD {
    let _ = std::panic::catch_unwind(|| {
        crate::init_dir(param as usize);
        if crate::is_module_loaded(w!("ClothingHider.dll")) {
            log::log_info!("ClothingHider.dll is already loaded; keeping built-in ClothingHider disabled");
            return;
        }
        let cfg = config::init();
        log::log_info!(
            "ClothingHider: initialized (Enabled={} IncludeNpcs={})",
            if cfg.enabled { 1 } else { 0 },
            if cfg.include_npcs { 1 } else { 0 }
        );

        // Poll up to 60 seconds (3000 x 20 ms) for game_scarlett_master.exe to map.
        let mut game = None;
        for _ in 0..3000 {
            if let Some(gm) = hooks::find_game_module() {
                game = Some(gm);
                break;
            }
            unsafe { Sleep(20) };
        }

        let Some(gm) = game else {
            log::log_info!("ClothingHider: timed out waiting for game image; exiting worker");
            return;
        };

        if crate::is_module_loaded(w!("ClothingHider.dll")) {
            log::log_info!("ClothingHider.dll is already loaded; keeping built-in ClothingHider disabled");
            return;
        }

        if !hooks::install_all(gm) {
            log::log_info!("ClothingHider: hook installation aborted; exiting worker");
            return;
        }
        config::set_ready();

        let mut worker = hooks::Worker::default();
        loop {
            worker.refresh(&cfg);
            unsafe { Sleep(80) };
        }
    });
    0
}

#[cfg(test)]
mod menu_tests {
    use super::*;

    #[test]
    fn ready_starts_false_and_wrapper_forwards_keys_and_values() {
        let _g = config::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        assert!(!is_ready());
        for key in ["Enabled", "HideHat", "HideGlasses", "IncludeNpcs"] {
            assert!(menu_set(key, 1.0), "{key}");
            assert_eq!(menu_get(key), Some(1.0), "{key}");
            assert!(!menu_set(key, 2.0), "{key}");
            assert_eq!(menu_get(key), Some(1.0), "{key}");
            assert!(menu_set(key, 0.0), "{key}");
            assert_eq!(menu_get(key), Some(0.0), "{key}");
        }
    }
}
