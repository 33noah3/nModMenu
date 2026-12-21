pub(crate) mod config;
mod hooks;
pub(crate) mod log;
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
        if crate::is_module_loaded(w!("LongGunCarry.dll")) {
            log::log_info!("LongGunCarry.dll is already loaded; keeping built-in LongGunCarry disabled");
            return;
        }
        let cfg = config::init();
        log::log_info!(
            "LongGunCarry: initialized (Enabled={})",
            if cfg.enabled { 1 } else { 0 }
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
            log::log_info!("LongGunCarry: timed out waiting for game image; exiting worker");
            return;
        };

        if crate::is_module_loaded(w!("LongGunCarry.dll")) {
            log::log_info!("LongGunCarry.dll is already loaded; keeping built-in LongGunCarry disabled");
            return;
        }

        if !hooks::install_all(gm) {
            log::log_info!("LongGunCarry: hook installation aborted; exiting worker");
            return;
        }
        config::set_ready();

        log::log_info!(
            "LongGunCarry: ready (back-slung long guns concealed; held weapons vanilla) — currently {}",
            if config::is_enabled() { "ENABLED" } else { "DISABLED" }
        );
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
        config::set_enabled(true);
        assert_eq!(menu_get("Enabled"), Some(1.0));
        assert!(menu_set("Enabled", 0.0));
        assert_eq!(menu_get("Enabled"), Some(0.0));
        assert!(!menu_set("Enabled", 2.0));
        assert_eq!(menu_get("Enabled"), Some(0.0));
        config::set_enabled(false);
    }
}
