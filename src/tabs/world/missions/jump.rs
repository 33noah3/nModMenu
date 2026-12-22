//! The story-flow jump. NOT established: starting a mission means asking the
//! game's own story flow controller to advance to the mission's node. That needs
//! (1) a hook that runs code on the story VM thread, (2) the call offsets of the
//! controller functions inside the story scripts, and (3) a bounded lookup of the
//! controller object. None of the three is verified against build 1.0.2.1 yet, so
//! nothing is called and nothing is written: the guard keeps reporting
//! "controller not ready" and `request` refuses. Never replace this with a guess.
use super::{
    catalogue::Mission,
    start::{Jump, Progress},
};

/// No controller lookup is verified, so the controller is never ready.
pub fn controller_ready() -> Option<bool> {
    Some(false)
}

/// Asks the story controller to advance to the mission's first node
/// (`Mission.node`; `also` nodes are later parts of the same entry).
pub fn request(_mission: &Mission) -> Jump {
    Jump::Unavailable("no verified story-flow jump")
}

pub fn progress() -> Progress {
    Progress::Failed("no jump requested")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_a_verified_jump_nothing_is_started() {
        assert_eq!(controller_ready(), Some(false));
        assert_eq!(request(&super::super::catalogue::MISSIONS[0]), Jump::Unavailable("no verified story-flow jump"));
        assert_eq!(progress(), Progress::Failed("no jump requested"));
    }
}
