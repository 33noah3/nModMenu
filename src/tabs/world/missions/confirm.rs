//! Two-step confirmation: the second press on the same mission within the
//! window confirms; anything else (other mission, too late) re-arms.

pub const WINDOW_MS: u64 = 4000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Armed,
    Confirmed,
}

#[derive(Default)]
pub struct Confirm {
    armed: Option<(usize, u64)>,
}

impl Confirm {
    pub const fn new() -> Self {
        Self { armed: None }
    }
    pub fn press(&mut self, mission: usize, now_ms: u64) -> Step {
        match self.armed.take() {
            Some((id, at)) if id == mission && now_ms.saturating_sub(at) <= WINDOW_MS => Step::Confirmed,
            _ => {
                self.armed = Some((mission, now_ms));
                Step::Armed
            }
        }
    }
    pub fn clear(&mut self) {
        self.armed = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn second_press_in_window_confirms_once() {
        let mut c = Confirm::new();
        assert_eq!(c.press(3, 1000), Step::Armed);
        assert_eq!(c.press(3, 1000 + WINDOW_MS), Step::Confirmed);
        assert_eq!(c.press(3, 1000 + WINDOW_MS), Step::Armed);
    }
    #[test]
    fn timeout_other_mission_and_clear_rearm() {
        let mut c = Confirm::new();
        assert_eq!(c.press(3, 0), Step::Armed);
        assert_eq!(c.press(3, WINDOW_MS + 1), Step::Armed);
        assert_eq!(c.press(4, WINDOW_MS + 2), Step::Armed);
        c.clear();
        assert_eq!(c.press(4, WINDOW_MS + 3), Step::Armed);
    }
}
