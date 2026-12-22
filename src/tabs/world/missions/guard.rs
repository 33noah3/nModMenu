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
    Unknown,
}

impl Refusal {
    pub const ALL: [Refusal; 9] = [
        Self::Layout,
        Self::MissionActive,
        Self::Cutscene,
        Self::PlayerDown,
        Self::Loading,
        Self::SwappedModel,
        Self::WrongProtagonist,
        Self::SaveInProgress,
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
    ];
    for (v, why) in bad {
        match v {
            Some(false) => {}
            Some(true) => return Err(why),
            None => return Err(Refusal::Unknown),
        }
    }
    match s.right_protagonist {
        Some(true) => Ok(()),
        Some(false) => Err(Refusal::WrongProtagonist),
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
        }
    }
    #[test]
    fn default_snapshot_refuses_and_good_one_passes() {
        assert_eq!(check(&Snapshot::default()), Err(Refusal::Layout));
        assert_eq!(check(&good()), Ok(()));
    }
    #[test]
    fn every_refusal_reason_is_reachable_and_unknown_fails_closed() {
        let cases: [(fn(&mut Snapshot), Refusal); 8] = [
            (|s| s.layout_ok = Some(false), Refusal::Layout),
            (|s| s.mission_active = Some(true), Refusal::MissionActive),
            (|s| s.cutscene = Some(true), Refusal::Cutscene),
            (|s| s.player_down = Some(true), Refusal::PlayerDown),
            (|s| s.loading = Some(true), Refusal::Loading),
            (|s| s.swapped_model = Some(true), Refusal::SwappedModel),
            (|s| s.right_protagonist = Some(false), Refusal::WrongProtagonist),
            (|s| s.save_in_progress = Some(true), Refusal::SaveInProgress),
        ];
        for (set, want) in cases {
            let mut s = good();
            set(&mut s);
            assert_eq!(check(&s), Err(want));
        }
        let unknowns: [fn(&mut Snapshot); 7] = [
            |s| s.mission_active = None,
            |s| s.cutscene = None,
            |s| s.player_down = None,
            |s| s.loading = None,
            |s| s.swapped_model = None,
            |s| s.right_protagonist = None,
            |s| s.save_in_progress = None,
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
    fn refusal_texts_are_distinct() {
        let mut t: Vec<_> = Refusal::ALL.iter().map(|r| r.text()).collect();
        t.sort();
        t.dedup();
        assert_eq!(t.len(), Refusal::ALL.len());
    }
}
