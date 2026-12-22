use super::*;

#[test]
fn contact_grace_and_hard_exit() {
    assert!(!hold(false, None, false));
    assert!(hold(true, None, false));
    assert!(hold(false, Some(150), false));
    assert!(!hold(false, Some(201), false));
    assert!(!hold(true, Some(1), true));
}

#[test]
fn independent_owners_in_every_order() {
    for state in 0u8..8 {
        for bit in [1, 2, 4] {
            let next = state ^ bit;
            assert_eq!(
                protected(next & 1 != 0, next & 2 != 0, next & 4 != 0),
                next != 0
            );
        }
    }
}

#[test]
fn missing_native_disables_surf() {
    assert!(available(|_| true));
    for missing in REQUIRED {
        assert!(!available(|h| h != missing));
    }
}
