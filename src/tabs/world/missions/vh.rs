//! ViceHook's `autosaveRunning` export (SDK 0.29.2), the one fact the start guard
//! needs from it. It is looked up by name, so an older ViceHook only switches the
//! replay off.
use std::{ffi::c_int, sync::OnceLock};
use windows::{
    Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress},
    core::{s, w},
};

type Autosave = unsafe extern "C-unwind" fn() -> c_int;

fn export() -> Option<Autosave> {
    static EXPORT: OnceLock<Option<Autosave>> = OnceLock::new();
    if let Some(found) = EXPORT.get() {
        return *found;
    }
    // No ViceHook module yet: ask again next time (nothing is cached).
    let vh = unsafe { GetModuleHandleW(w!("ViceHook.dll")) }.ok()?;
    *EXPORT.get_or_init(|| unsafe {
        GetProcAddress(vh, s!("autosaveRunning")).map(|f| std::mem::transmute::<_, Autosave>(f))
    })
}

/// The loaded ViceHook has the export. It also lets the menu watch the game before
/// any Missions page was ever opened.
pub fn installed() -> bool {
    export().is_some()
}

/// Script fiber: an autosave is queued or being written; `None` = cannot tell.
pub fn autosave_running() -> Option<bool> {
    fact(unsafe { export()?() })
}

fn fact(answer: c_int) -> Option<bool> {
    match answer {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_answer_or_no_vicehook_stays_unknown() {
        assert_eq!([0, 1, -1, 7].map(fact), [Some(false), Some(true), None, None]);
        // The test process has no ViceHook.
        assert!(!installed());
        assert_eq!(autosave_running(), None);
    }
}
