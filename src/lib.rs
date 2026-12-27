#![allow(non_snake_case, unsafe_op_in_unsafe_fn)]
mod body_pose;
mod clothing;
mod core;
mod first_person;
mod freecam;
mod gore;
pub mod i18n;
mod longgun;
mod physique;
mod player;
mod player_plus;
mod soft_body;
mod tabs;
pub mod thumbs;
#[cfg(test)]
mod tests;
mod spawn_placement;
mod speedo;
mod vehicle_preview;
mod vehicle_saved;
mod vehicle_tools;
mod wallet;
mod weapons;
pub use core::{hook, ini, input_block, keys, menu, pad, render, sound, ui, window};
pub(crate) use core::log::{DIR, asset_path, init_dir, is_module_loaded, log, log_tagged};
pub use window::preview;
use windows::Win32::{
    Foundation::*,
    System::Threading::*,
    UI::WindowsAndMessaging::{FindWindowW, GetWindowThreadProcessId},
};
unsafe extern "system" fn worker(p: *mut std::ffi::c_void) -> u32 {
    let dir_ok = init_dir(p as usize).is_some();
    let pid = GetCurrentProcessId();
    log(format!("ui: worker started (pid={pid}, dir_ok={dir_ok})"));
    let result = std::panic::catch_unwind(|| window::game(p as usize));
    hook::OPEN.store(false, std::sync::atomic::Ordering::Release);
    input_block::stop_blocking();
    match result {
        Err(_) => log("UI thread panic"),
        Ok(Err(e)) => log(format!("ui: worker error: {e}")),
        Ok(Ok(())) => log("ui: worker exited"),
    }
    0
}
/// Darner loads mods before it installs its own hooks and refuses to start
/// when a call it hooks (the camera update) is already redirected.
fn waits_for_game_window(program: &std::path::Path) -> bool {
    program.file_name().is_some_and(|name| name.eq_ignore_ascii_case("darner.exe"))
}
pub(crate) fn on_darner() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| waits_for_game_window(&std::env::current_exe().unwrap_or_default()))
}
unsafe extern "system" fn late_start(p: *mut std::ffi::c_void) -> u32 {
    init_dir(p as usize);
    log("start: Darner detected; waiting for the game window before hooking");
    while !game_window_exists() {
        Sleep(20);
    }
    log("start: game window found");
    start_all(HINSTANCE(p));
    0
}
/// The engine creates this window only once all of Darner's hooks are in.
unsafe fn game_window_exists() -> bool {
    let mut pid = 0;
    FindWindowW(windows::core::w!("sgaWindowClass"), None).is_ok_and(|window| {
        GetWindowThreadProcessId(window, Some(&mut pid));
        pid == GetCurrentProcessId()
    })
}
unsafe fn spawn(run: unsafe extern "system" fn(*mut std::ffi::c_void) -> u32, instance: HINSTANCE) {
    match CreateThread(None, 0, Some(run), Some(instance.0), THREAD_CREATION_FLAGS(0), None) {
        Ok(handle) => {
            let _ = CloseHandle(handle);
        }
        Err(e) => log(format!("ui: failed to create worker thread: {e}")),
    }
}
unsafe fn start_all(instance: HINSTANCE) {
    spawn(worker, instance);
    freecam::start(instance.0);
    longgun::start(instance.0);
    clothing::start(instance.0);
    first_person::start(instance.0);
}
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllMain(
    instance: HINSTANCE,
    reason: u32,
    _: *mut std::ffi::c_void,
) -> i32 {
    if reason == 1 {
        if on_darner() {
            spawn(late_start, instance);
        } else {
            start_all(instance);
        }
    } else if reason == 0 {
        soft_body::shutdown();
        crate::tabs::hud::hide::shutdown();
        player::shutdown();
        gore::shutdown();
        weapons::game::shutdown();
        weapons::preview3d::on_detach();
        player::hair::detach();
        crate::tabs::player::model_changer::shutdown();
        first_person::shutdown();
        input_block::uninstall();
        vehicle_preview::on_detach();
    }
    1
}
#[cfg(test)]
mod start_tests {
    #[test]
    fn only_darner_delays_the_start() {
        let waits = |p: &str| super::waits_for_game_window(std::path::Path::new(p));
        assert!(waits(r"C:\games\darner\native\Darner.exe"));
        assert!(!waits(r"C:\games\lmb\bin\larp-znver5.exe"));
        assert!(!waits(""));
    }
}
