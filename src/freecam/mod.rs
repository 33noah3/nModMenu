mod camera;
pub(crate) use camera::{noclip_motion, noclip_pad_look_axes, reset_noclip_input};
pub(crate) mod config;
mod hooks;
mod input;
pub(crate) mod log;
mod win32;

use std::ffi::c_void;
use windows::core::w;

use win32::{CloseHandle, CreateThread, DWORD, Sleep};

pub fn is_ready() -> bool {
    config::is_ready()
}

/// Whether the input lock has to hold the player. Only where the runtime replaces the controls:
/// they never reach the pad hooks here, which do it under LARP.
pub(crate) fn holds_player() -> bool {
    crate::runtime().replaces_controls()
        && input::FREECAM_ACTIVE.load(std::sync::atomic::Ordering::Acquire)
        && config::freeze_player_input()
}

pub fn menu_get(key: &str) -> Option<f64> {
    config::menu_get(key)
}

pub fn menu_set(key: &str, value: f64) -> bool {
    config::menu_set(key, value)
}

pub fn noclip_menu_get(key: &str) -> Option<f64> {
    config::noclip_menu_get(key)
}

pub fn noclip_menu_set(key: &str, value: f64) -> bool {
    config::noclip_menu_set(key, value)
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
        if crate::is_module_loaded(w!("Freecam.dll")) {
            log::log_info!("Freecam.dll is already loaded; keeping built-in freecam disabled");
            return;
        }
        let _cfg = config::init();
        let _noclip_cfg = config::init_noclip();
        log::log_info!("Freecam: initialized");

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
            log::log_info!("Freecam: timed out waiting for game image; exiting worker");
            return;
        };

        if crate::is_module_loaded(w!("Freecam.dll")) {
            log::log_info!("Freecam.dll is already loaded; keeping built-in freecam disabled");
            return;
        }

        if !hooks::install_all(gm) {
            log::log_info!("Freecam: hook installation aborted; exiting worker");
            return;
        }
        config::set_ready();

        log::log_info!("Freecam: ready (toggle via ModMenu; edit [Freecam] in ModMenu.ini to customize)");

        // Raw-mouse hook attachment + menu toggle-request loop (16 ms poll).
        loop {
            if input::is_game_foreground() {
                input::ensure_getmsg_hook();
            }
            // The menu never toggles on its own thread; it leaves a request for this loop,
            // which only acts on a difference.
            if let Some(target) = config::take_active_request() {
                if target != input::FREECAM_ACTIVE.load(std::sync::atomic::Ordering::Acquire) {
                    camera::toggle();
                }
            }
            crate::input_block::follow_freecam();
            unsafe { Sleep(16) };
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
        assert!(menu_set("BaseSpeed", 9.0));
        assert_eq!(menu_get("BaseSpeed"), Some(9.0));
        assert!(!menu_set("BaseSpeed", 0.1));
        assert_eq!(menu_get("BaseSpeed"), Some(9.0));
        assert!(!menu_set("Nope", 1.0));
        assert_eq!(menu_get("Nope"), None);
    }
}
