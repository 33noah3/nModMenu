//! Start safety check. Every fact is `Option<bool>`: `None` means "could not be
//! established", which refuses just like a bad value (fail closed).

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    /// Signatures and layout of this build were verified.
    pub layout_ok: Option<bool>,
    pub mission_active: Option<bool>,
    pub cutscene: Option<bool>,
    /// Player dead or arrested.
    pub player_down: Option<bool>,
    pub loading: Option<bool>,
    pub swapped_model: Option<bool>,
    pub right_protagonist: Option<bool>,
    pub save_in_progress: Option<bool>,
    /// ViceHook: an autosave is queued or being written.
    pub autosave_running: Option<bool>,
    /// ViceHook: story flow controller running, ticking and not busy.
    pub controller_ready: Option<bool>,
    /// Within the 30 s after a mission or jump ended (or not observed long enough).
    pub cooldown: Option<bool>,
}

impl Snapshot {
    /// Nothing known; refuses.
    pub const EMPTY: Snapshot = Snapshot {
        layout_ok: None,
        mission_active: None,
        cutscene: None,
        player_down: None,
        loading: None,
        swapped_model: None,
        right_protagonist: None,
        save_in_progress: None,
        autosave_running: None,
        controller_ready: None,
        cooldown: None,
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    Layout,
    MissionActive,
    Cutscene,
    PlayerDown,
    Loading,
    SwappedModel,
    WrongProtagonist,
    SaveInProgress,
    AutosaveRunning,
    ControllerNotReady,
    Cooldown,
    Unknown,
}

impl Refusal {
    pub const ALL: [Refusal; 12] = [
        Self::Layout,
        Self::MissionActive,
        Self::Cutscene,
        Self::PlayerDown,
        Self::Loading,
        Self::SwappedModel,
        Self::WrongProtagonist,
        Self::SaveInProgress,
        Self::AutosaveRunning,
        Self::ControllerNotReady,
        Self::Cooldown,
        Self::Unknown,
    ];
    /// Short status shown on the mission page; also the i18n source string.
    pub fn text(self) -> &'static str {
        match self {
            Self::Layout => "Game build not recognised",
            Self::MissionActive => "A mission is active",
            Self::Cutscene => "A cutscene is playing",
            Self::PlayerDown => "Player is down",
            Self::Loading => "Game is loading",
            Self::SwappedModel => "Swapped model is active",
            Self::WrongProtagonist => "Wrong protagonist",
            Self::SaveInProgress => "Saving in progress",
            Self::AutosaveRunning => "Autosave running",
            Self::ControllerNotReady => "Story controller not ready",
            // Base of the live "Ready in N s" status (see `facts::countdown_text`).
            Self::Cooldown => "Ready in",
            Self::Unknown => "Game state unknown",
        }
    }
}

/// `Ok` only when every fact is known and safe.
pub fn check(s: &Snapshot) -> Result<(), Refusal> {
    if s.layout_ok != Some(true) {
        return Err(Refusal::Layout);
    }
    let bad = [
        (s.mission_active, Refusal::MissionActive),
        (s.cutscene, Refusal::Cutscene),
        (s.player_down, Refusal::PlayerDown),
        (s.loading, Refusal::Loading),
        (s.swapped_model, Refusal::SwappedModel),
        (s.save_in_progress, Refusal::SaveInProgress),
        (s.autosave_running, Refusal::AutosaveRunning),
    ];
    // Can only refuse as its own reason; unknown still refuses.
    match s.controller_ready {
        Some(true) => {}
        Some(false) => return Err(Refusal::ControllerNotReady),
        None => return Err(Refusal::Unknown),
    }
    for (v, why) in bad {
        match v {
            Some(false) => {}
            Some(true) => return Err(why),
            None => return Err(Refusal::Unknown),
        }
    }
    match s.right_protagonist {
        Some(true) => {}
        Some(false) => return Err(Refusal::WrongProtagonist),
        None => return Err(Refusal::Unknown),
    }
    // Last: a mission, cutscene or load shows as such before a countdown does.
    match s.cooldown {
        Some(false) => Ok(()),
        Some(true) => Err(Refusal::Cooldown),
        None => Err(Refusal::Unknown),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn good() -> Snapshot {
        Snapshot {
            layout_ok: Some(true),
            mission_active: Some(false),
            cutscene: Some(false),
            player_down: Some(false),
            loading: Some(false),
            swapped_model: Some(false),
            right_protagonist: Some(true),
            save_in_progress: Some(false),
            autosave_running: Some(false),
            controller_ready: Some(true),
            cooldown: Some(false),
        }
    }
    #[test]
    fn default_snapshot_refuses_and_good_one_passes() {
        assert_eq!(check(&Snapshot::default()), Err(Refusal::Layout));
        assert_eq!(check(&good()), Ok(()));
    }
    #[test]
    fn every_refusal_reason_is_reachable_and_unknown_fails_closed() {
        let cases: [(fn(&mut Snapshot), Refusal); 11] = [
            (|s| s.layout_ok = Some(false), Refusal::Layout),
            (|s| s.mission_active = Some(true), Refusal::MissionActive),
            (|s| s.cutscene = Some(true), Refusal::Cutscene),
            (|s| s.player_down = Some(true), Refusal::PlayerDown),
            (|s| s.loading = Some(true), Refusal::Loading),
            (|s| s.swapped_model = Some(true), Refusal::SwappedModel),
            (|s| s.right_protagonist = Some(false), Refusal::WrongProtagonist),
            (|s| s.save_in_progress = Some(true), Refusal::SaveInProgress),
            (|s| s.autosave_running = Some(true), Refusal::AutosaveRunning),
            (|s| s.controller_ready = Some(false), Refusal::ControllerNotReady),
            (|s| s.cooldown = Some(true), Refusal::Cooldown),
        ];
        for (set, want) in cases {
            let mut s = good();
            set(&mut s);
            assert_eq!(check(&s), Err(want));
        }
        let unknowns: [fn(&mut Snapshot); 10] = [
            |s| s.mission_active = None,
            |s| s.cutscene = None,
            |s| s.player_down = None,
            |s| s.loading = None,
            |s| s.swapped_model = None,
            |s| s.right_protagonist = None,
            |s| s.save_in_progress = None,
            |s| s.autosave_running = None,
            |s| s.controller_ready = None,
            |s| s.cooldown = None,
        ];
        for set in unknowns {
            let mut s = good();
            set(&mut s);
            assert_eq!(check(&s), Err(Refusal::Unknown));
        }
        let mut s = good();
        s.layout_ok = None;
        assert_eq!(check(&s), Err(Refusal::Layout));
    }
    #[test]
    fn the_wait_is_reported_last_so_other_reasons_show_first() {
        let mut s = good();
        s.cooldown = Some(true);
        assert_eq!(check(&s), Err(Refusal::Cooldown));
        s.mission_active = Some(true);
        assert_eq!(check(&s), Err(Refusal::MissionActive));
        s.mission_active = Some(false);
        s.right_protagonist = Some(false);
        assert_eq!(check(&s), Err(Refusal::WrongProtagonist));
        s.right_protagonist = Some(true);
        s.controller_ready = Some(false);
        assert_eq!(check(&s), Err(Refusal::ControllerNotReady));
    }
    #[test]
    fn refusal_texts_are_distinct() {
        let mut t: Vec<_> = Refusal::ALL.iter().map(|r| r.text()).collect();
        t.sort();
        t.dedup();
        assert_eq!(t.len(), Refusal::ALL.len());
    }
}
