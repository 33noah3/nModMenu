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
    log(format!("ui: worker started (pid={pid}, dir_ok={dir_ok}, runtime={})", runtime().name()));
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
/// What runs the game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Runtime {
    /// Any LARP build, Tequila Classic included: a program of its own that maps the game.
    Larp,
    Darner,
    /// The game as a Windows program that starts in Tequila's library.
    TequilaNative,
    /// A program of its own that maps the game. Mods get in through a separate loader.
    Cnf,
}
impl Runtime {
    fn name(self) -> &'static str {
        match self {
            Runtime::Larp => "LARP",
            Runtime::Darner => "Darner",
            Runtime::TequilaNative => "Tequila Native",
            Runtime::Cnf => "CNF",
        }
    }
    /// It loads mods before it installs its own hooks and refuses to start when a
    /// call it hooks (the camera update) is already redirected.
    fn hooks_after_mods(self) -> bool {
        matches!(self, Runtime::Darner | Runtime::TequilaNative)
    }
    /// It replaces the game's controls: what a mod does to pad and keys counts only
    /// through the library behind the game's GameInput import, and the game's own pad
    /// readers are never called.
    pub(crate) fn replaces_controls(self) -> bool {
        matches!(self, Runtime::Darner | Runtime::TequilaNative)
    }
    /// The freecam holds the player with the input lock and leaves the mouse look's call
    /// sites alone. Under CNF a keyboard mod feeds the game past the pad hooks and wants them.
    pub(crate) fn freecam_locks_input(self) -> bool {
        self != Runtime::Larp
    }
}
pub(crate) const TEQUILA_LIBRARY: windows::core::PCWSTR = windows::core::w!("tequila_native.dll");
/// `SizeOfImage` of build 1.0.2.1.
const TITLE_IMAGE_SIZE: u32 = 0x0b06_d000;
/// Tequila Native shows mods the path of its Classic program while it loads them, so there
/// only its library tells: Classic never loads it, and there the game is not the program.
fn detect(program: &std::path::Path, program_size: u32, tequila_library: bool) -> Runtime {
    if tequila_library && program_size >= TITLE_IMAGE_SIZE {
        Runtime::TequilaNative
    } else if program.file_name().is_some_and(|name| name.eq_ignore_ascii_case("darner.exe")) {
        Runtime::Darner
    } else if program.file_name().is_some_and(|name| name.eq_ignore_ascii_case("cnf.exe")) {
        Runtime::Cnf
    } else {
        Runtime::Larp
    }
}
pub(crate) fn runtime() -> Runtime {
    static RUNTIME: std::sync::OnceLock<Runtime> = std::sync::OnceLock::new();
    *RUNTIME.get_or_init(|| {
        let size = unsafe { program_image_size() };
        detect(&std::env::current_exe().unwrap_or_default(), size, is_module_loaded(TEQUILA_LIBRARY))
    })
}
unsafe fn program_image_size() -> u32 {
    let Ok(program) = windows::Win32::System::LibraryLoader::GetModuleHandleW(None) else { return 0 };
    // Windows started this program, so its headers are valid.
    let base = program.0 as usize;
    let pe = base + ((base + 0x3c) as *const u32).read_unaligned() as usize;
    ((pe + 0x50) as *const u32).read_unaligned()
}
/// The game's own image size for the size in its mapped header. Tequila Native appends
/// sections to the game and states the larger size once its mods are loaded.
pub(crate) fn title_image_size(header: u32) -> u32 {
    own_image_size(runtime(), header)
}
fn own_image_size(runtime: Runtime, header: u32) -> u32 {
    if runtime == Runtime::TequilaNative { header.min(TITLE_IMAGE_SIZE) } else { header }
}
unsafe extern "system" fn late_start(p: *mut std::ffi::c_void) -> u32 {
    init_dir(p as usize);
    let (name, pid) = (runtime().name(), GetCurrentProcessId());
    log(format!("start: {name} detected (pid={pid}); waiting for the game window before hooking"));
    let since = std::time::Instant::now();
    while !game_window_exists() {
        Sleep(20);
    }
    log(format!("start: game window found after {} ms; hooks go in now", since.elapsed().as_millis()));
    start_all(HINSTANCE(p));
    0
}
/// The engine creates this window only once all of the runtime's hooks are in.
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
        if runtime().hooks_after_mods() {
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
    use super::{Runtime, TITLE_IMAGE_SIZE, detect, own_image_size};
    /// The size of a program that only loads the game.
    const LOADER: u32 = 0x0300_0000;

    #[test]
    fn runtime_is_told_by_program_and_library() {
        let at = |p: &str, size, library| detect(std::path::Path::new(p), size, library);
        assert_eq!(at(r"C:\games\darner\native\Darner.exe", TITLE_IMAGE_SIZE, false), Runtime::Darner);
        assert_eq!(at(r"C:\games\lmb\bin\larp-znver5.exe", LOADER, false), Runtime::Larp);
        assert_eq!(at(r"C:\games\cnf\bin\cnf.exe", LOADER, false), Runtime::Cnf);
        assert_eq!(at("", 0, false), Runtime::Larp);
        // Tequila names the Classic program while Native loads its mods, and its own afterwards.
        for path in [r"C:\games\tequila\tequila.exe", r"C:\games\tequila\native\tequila.exe"] {
            assert_eq!(at(path, LOADER, false), Runtime::Larp);
            assert_eq!(at(path, TITLE_IMAGE_SIZE, true), Runtime::TequilaNative);
            assert_eq!(at(path, 0x0b07_3000, true), Runtime::TequilaNative);
        }
        // Folder names say nothing, nor does the library in a program that is not the game.
        assert_eq!(at(r"C:\native\tequila_native\tequila.exe", LOADER, false), Runtime::Larp);
        assert_eq!(at(r"C:\games\tequila\tequila.exe", LOADER, true), Runtime::Larp);
    }

    #[test]
    fn only_darner_and_tequila_native_are_hooked_late() {
        for runtime in [Runtime::Larp, Runtime::Cnf] {
            assert!(!runtime.hooks_after_mods() && !runtime.replaces_controls());
            assert_eq!(runtime.freecam_locks_input(), runtime == Runtime::Cnf);
        }
        for runtime in [Runtime::Darner, Runtime::TequilaNative] {
            assert!(runtime.hooks_after_mods() && runtime.replaces_controls() && runtime.freecam_locks_input());
        }
    }

    #[test]
    fn appended_sections_count_only_in_tequila_native() {
        assert_eq!(own_image_size(Runtime::TequilaNative, 0x0b07_3000), TITLE_IMAGE_SIZE);
        assert_eq!(own_image_size(Runtime::TequilaNative, TITLE_IMAGE_SIZE), TITLE_IMAGE_SIZE);
        // Another build stays another build.
        assert_eq!(own_image_size(Runtime::TequilaNative, 0x0abc_e3a0), 0x0abc_e3a0);
        for runtime in [Runtime::Larp, Runtime::Darner, Runtime::Cnf] {
            assert_eq!(own_image_size(runtime, 0x0b07_3000), 0x0b07_3000);
        }
    }
}
