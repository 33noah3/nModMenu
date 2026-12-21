//! Fiber simulations with thread-local native results.
use super::*;
use std::cell::RefCell;
#[derive(Default)]
struct World {
    driving: bool,
    free: bool,
    loaded: bool,
    moved: Option<Entity>,
    at: Option<Pos>,
    missing: Option<u64>,
    seated: bool,
}
thread_local! {static WORLD:RefCell<Option<World>>=const{RefCell::new(None)};}
fn world<T>(f: impl FnOnce(&mut World) -> T) -> T {
    WORLD.with_borrow_mut(|w| f(w.as_mut().unwrap()))
}
pub fn enabled() -> bool {
    WORLD.with_borrow(|w| w.is_some())
}
pub fn exists(h: u64) -> bool {
    world(|w| w.missing != Some(h))
}
pub fn floor() -> Option<f32> {
    world(|w| w.loaded.then_some(10.))
}
const PED: Entity = [7, 8];
const CAR: Entity = [9, 10];
const ORIGIN: Pos = [100., 200., 11.];
fn packed([x, y, z]: Pos) -> Entity {
    [pack_xy(x, y), fbits(z)]
}
pub fn call(hash: u64, args: &[u64]) -> Option<Entity> {
    Some(world(|w| match hash {
        NAT_PLAYER_PED_ID => PED,
        NAT_DOES_ENTITY_EXIST | ACTIVE | SNAP => [1, 0],
        NAT_IS_PED_IN_ANY_VEHICLE => [w.driving as u64, 0],
        NAT_GET_VEHICLE_PED_IS_USING | NAT_GET_PLAYERS_LAST_VEHICLE => CAR,
        DRIVER => {
            if w.seated || w.driving {
                PED
            } else {
                [55, 0]
            }
        }
        FREE => [w.free as u64, 0],
        SEAT => {
            assert_eq!(args, &[7, 8, 9, 10, u64::MAX]);
            w.seated = true;
            [0, 0]
        }
        NAT_GET_ENTITY_COORDS => packed(w.at.unwrap_or(ORIGIN)),
        NAT_GET_OFFSET_FROM_ENTITY_IN_WORLD_COORDS => packed([97., 200., 11.]),
        WAYPOINT => packed([3., 4., 0.]),
        COLLISION | FOCUS | CLEAR => [0, 0],
        MOVE => {
            w.moved = Some([args[0], args[1]]);
            w.at = Some(unpack_vec3([args[2], args[3]]));
            [0, 0]
        }
        _ => panic!("unexpected native {hash:x}"),
    }))
}
fn init(w: World) -> Job {
    WORLD.set(Some(w));
    Job::default()
}
#[test]
fn no_move_until_ground_and_driver_keeps_vehicle() {
    let mut job = init(World {
        driving: true,
        ..Default::default()
    });
    unsafe {
        assert_eq!(job.step(Action::Waypoint), Ok(false));
        world(|w| {
            assert!(w.moved.is_none());
            w.loaded = true
        });
        assert_eq!(job.step(Action::Waypoint), Ok(true));
        assert_eq!(job.read, Some([3., 4., 11.5]));
        assert_eq!(world(|w| w.moved), Some(CAR));
        job.previous = job.from;
        assert_eq!(job.step(Action::Back), Ok(true));
        assert_eq!(job.read, Some(ORIGIN));
    }
}
#[test]
fn timeout_and_missing_collision_fail_closed() {
    let mut job = init(World::default());
    unsafe {
        for _ in 0..180 {
            assert_eq!(job.step(Action::Waypoint), Ok(false))
        }
        assert_eq!(job.step(Action::Waypoint), Err("ground timeout"));
        world(|w| w.missing = Some(COLLISION));
        assert!(job.step(Action::Waypoint).is_err());
        assert_eq!(world(|w| w.moved), None);
    }
}
#[test]
fn preset_ground_probe_snaps_ped_and_vehicle_to_floor() {
    let place: &'static crate::tabs::teleport::locations::Place = Box::leak(Box::new(
        crate::tabs::teleport::locations::Place {
            id: "L1",
            pos: [3., 4., 0.],
            region: "R",
            district: "D",
            category: "C",
            flags: "",
            name: "Test Place",
            detail: "D".into(),
        },
    ));
    for (driving, expected_z) in [(false, 11.0), (true, 11.5)] {
        let mut job = init(World {
            driving,
            ..Default::default()
        });
        unsafe {
            assert_eq!(job.step(Action::Preset(place)), Ok(false));
            world(|w| {
                assert!(w.moved.is_none());
                w.loaded = true
            });
            assert_eq!(job.step(Action::Preset(place)), Ok(true));
            assert_eq!(job.read, Some([3., 4., expected_z]));
            assert_eq!(world(|w| w.moved), Some(if driving { CAR } else { PED }));
            assert_eq!(job.path, if driving { "preset/vehicle" } else { "preset/ped" });
        }
    }
}

#[test]
fn never_replace_occupied_driver() {
    for free in [false, true] {
        let mut job = init(World {
            free,
            loaded: true,
            ..Default::default()
        });
        assert_eq!(unsafe { job.step(Action::Last) }, Ok(true));
        assert_eq!(world(|w| w.seated), free);
        assert_eq!(world(|w| w.moved), (!free).then_some(PED));
    }
}
