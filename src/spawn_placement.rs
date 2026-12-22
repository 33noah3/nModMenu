//! Native-only placement for the World browser, guard formation and both vehicle paths.
//! In build 1794606036, GET_ENTITY_HEADING wraps at TAU (RVA 0x2084fa0).
//! GET_ENTITY_FORWARD_VECTOR reads the entity matrix's +Y row (0x5dab210).
pub(crate) const FORWARD: u64 = 0xA44F6468DBED263F;
pub(crate) const HEADING: u64 = 0x91D0AAF83DCF226A;
const HEIGHT: u64 = 0x5F709C16F2C4A451;
pub(crate) const GROUND: u64 = 0x9CE61954D5D63565;

type Vec3 = [f32; 3];
type Cells = [u64; 2];
#[derive(Clone, Copy, Debug)]
pub(crate) struct Placement {
    pub pos: Vec3,
    pub heading: f32,
    ped: Vec3,
    forward: [f32; 2],
    source: &'static str,
    ground: Option<f32>,
}

fn direction(raw: Option<Cells>, yaw: Option<f32>) -> Option<([f32; 2], f32, &'static str)> {
    if let Some([xy, _]) = raw {
        let x = f32::from_bits(xy as u32);
        let y = f32::from_bits((xy >> 32) as u32);
        let length = x.hypot(y);
        if (0.001..=1.01).contains(&length) {
            let h = (-x).atan2(y).rem_euclid(std::f32::consts::TAU);
            return Some(([x / length, y / length], h, "forward"));
        }
    }
    let h = yaw.filter(|v| v.is_finite())?;
    Some(([-h.sin(), h.cos()], h, "heading"))
}

#[repr(C, align(16))]
pub(crate) struct NativeVector([f32; 4]);

// ViceHook SDK types.h declares a 16-byte Vector3. Windows x64 passes this
// aggregate indirectly. Keep the spare lane initialized for the full ABI read.
impl From<Vec3> for NativeVector {
    fn from([x, y, z]: Vec3) -> Self {
        Self([x, y, z, 0.])
    }
}

// GET_GROUND_Z_AND_NORMAL_FOR_3D_COORD takes two vector cells then two pointers.
// Probe near the player first to avoid a roof or a bridge above the character.
pub(crate) fn probe([x, y, z]: Vec3, native: &impl Fn(u64, &[u64]) -> Option<Cells>) -> Option<f32> {
    for above in [0.75, 4.] {
        let mut ground = f32::NAN;
        let mut normal = NativeVector([0.; 4]);
        let args = [
            x.to_bits() as u64 | (y.to_bits() as u64) << 32,
            (z + above).to_bits() as u64,
            std::ptr::addr_of_mut!(ground) as u64,
            std::ptr::addr_of_mut!(normal) as u64,
        ];
        if native(GROUND, &args)?[0] as u32 != 0
            && ground.is_finite()
            && ground <= z + 0.75
            && ground >= -30000.
        {
            return Some(ground);
        }
    }
    None
}

pub(crate) fn query(
    ped: Cells,
    base: Vec3,
    distance: f32,
    side: f32,
    lift: f32,
    native: impl Fn(u64, &[u64]) -> Option<Cells>,
) -> Option<Placement> {
    let vec = native(FORWARD, &ped);
    let (forward, heading, source) = direction(vec, None)
        .or_else(|| direction(None, Some(f32::from_bits(native(HEADING, &ped)?[0] as u32))))?;
    let [fx, fy] = forward;
    let x = base[0] + distance * fx + side * fy;
    let y = base[1] + distance * fy - side * fx;
    let z = base[2];
    if [x, y, z].iter().any(|v| !v.is_finite() || v.abs() > 30000.) {
        return None;
    }
    let ground = probe([x, y, z], &native);
    let origin_z = match ground {
        Some(g) => g + lift,
        None => {
            let height = native(HEIGHT, &[ped[0], ped[1], 0])
                .map(|r| f32::from_bits(r[0] as u32))
                .filter(|v| v.is_finite() && *v >= 0. && *v <= 30000.)
                .unwrap_or(1.);
            // Ped origin is near the pelvis. Never use a camera or probe height.
            (z - height + lift).min(z + 0.5)
        }
    };
    if !origin_z.is_finite() || origin_z.abs() > 30000. {
        return None;
    }
    Some(Placement {
        pos: [x, y, origin_z],
        heading,
        ped: base,
        forward,
        source,
        ground,
    })
}

pub(crate) fn ped_bottom(
    model: u64,
    native: impl Fn(u64, &[u64]) -> Option<Cells>,
) -> Option<f32> {
    let mut min = NativeVector([f32::NAN; 4]);
    let mut max = NativeVector([f32::NAN; 4]);
    native(
        0x2FAB_5818_2347_222A,
        &[
            model,
            std::ptr::addr_of_mut!(min) as u64,
            std::ptr::addr_of_mut!(max) as u64,
        ],
    )?;
    let xyz = |v: NativeVector| [v.0[0], v.0[1], v.0[2]];
    let dims = (xyz(min), xyz(max));
    crate::tabs::world::esp::ped_dims_plausible(dims.0, dims.1)
        .then(|| bottom_extent(dims.0))
}

fn bottom_extent(min: Vec3) -> f32 {
    (-min[2]).max(0.)
}

pub(crate) fn vehicle_offsets(dims: Option<(Vec3, Vec3)>) -> (f32, f32) {
    let Some((min, max)) = dims else {
        return (7., 0.45);
    };
    // Use the full extent from the model origin, including asymmetric trailers.
    let reach = min[1].abs().max(max[1].abs());
    ((reach + 3.5).max(5.), bottom_extent(min))
}

fn xyz([x, y, z]: Vec3) -> String {
    format!("({x:.3},{y:.3},{z:.3})")
}
impl Placement {
    pub(crate) fn report(&self, readback: Option<Vec3>) -> String {
        let [fx, fy] = self.forward;
        let final_pos = readback.filter(|p| p.iter().all(|v| v.is_finite()));
        let angle = final_pos.and_then(|p| {
            let dx = p[0] - self.ped[0];
            let dy = p[1] - self.ped[1];
            (dx.hypot(dy) > 0.001)
                .then(|| (fx * dy - fy * dx).atan2(fx * dx + fy * dy).to_degrees())
        });
        let value = |v: Option<f32>| v.map_or_else(|| "failed".into(), |x| format!("{x:.3}"));
        format!(
            "ped={} heading={:.4} forward=({fx:.4},{fy:.4}) target={} ground={} final={} angle_to_forward={} source={} heading_unit=rad",
            xyz(self.ped),
            self.heading,
            xyz(self.pos),
            value(self.ground),
            final_pos.map_or_else(|| "failed".into(), xyz),
            value(angle),
            self.source
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn float(v: f32) -> Cells {
        [v.to_bits() as u64, 0]
    }
    fn vector(x: f32, y: f32) -> Cells {
        [float(x)[0] | (float(y)[0] << 32), 0]
    }
    #[test]
    fn ped_bottom_requires_root_relative_human_bounds() {
        let measure = |z: f32| {
            ped_bottom(42, |_, args| {
                assert_eq!(args[0], 42);
                unsafe {
                    *(args[1] as *mut NativeVector) = [-0.3, -0.2, z].into();
                    *(args[2] as *mut NativeVector) = [0.3, 0.2, 0.9].into();
                }
                Some([0; 2])
            })
        };
        assert_eq!(measure(-0.85), Some(0.85));
        assert_eq!(measure(0.), None);
        assert_eq!(measure(f32::NAN), None);
        assert_eq!(ped_bottom(42, |_, _| None), None);
    }

    #[test]
    fn vehicle_origin_sits_one_bottom_extent_above_ground() {
        let (distance, lift) = vehicle_offsets(Some(([-1., -3., -0.8], [1., 2., 1.])));
        let p = query(
            [1, 2],
            [5., 7., 6.],
            distance,
            0.,
            lift,
            |h, args| match h {
                FORWARD => Some(vector(0., 1.)),
                GROUND => {
                    unsafe { *(args[2] as *mut f32) = 4. };
                    Some([1, 0])
                }
                _ => None,
            },
        )
        .unwrap();
        assert_eq!(p.pos, [5., 13.5, 4.8]);
        assert_eq!(NativeVector::from(p.pos).0, [5., 13.5, 4.8, 0.]);
        assert!(p.report(Some(p.pos)).contains("angle_to_forward=0.000"));
    }
    #[test]
    fn cardinal_headings_in_radians_and_missing_ground() {
        for (degrees, expected) in [
            (0f32, [10., 23.]),
            (90., [7., 20.]),
            (180., [10., 17.]),
            (270., [13., 20.]),
        ] {
            let p = query([1, 2], [10., 20., 30.], 3., 0., 0., |h, args| match h {
                FORWARD => Some([0; 2]),
                HEADING => Some(float(degrees.to_radians())),
                HEIGHT => {
                    assert_eq!(args, [1, 2, 0]);
                    Some(float(0.85))
                }
                _ => None,
            })
            .unwrap();
            assert!(
                (p.pos[0] - expected[0]).abs() < 0.0001 && (p.pos[1] - expected[1]).abs() < 0.0001
            );
            assert!((p.pos[2] - 29.15).abs() < 0.0001);
            assert_eq!(p.source, "heading");
        }
    }
    #[test]
    fn vector_wins_is_normalized_and_probe_uses_target_xy() {
        let p = query([1, 2], [10., 20., 30.], 3., 0., 0., |h, args| match h {
            FORWARD => Some(vector(-0.6, 0.)),
            GROUND => {
                assert_eq!(args[0], vector(7., 20.)[0]);
                assert!(f32::from_bits(args[1] as u32) > 30.);
                assert_eq!(args[3] % 16, 0);
                unsafe { *(args[2] as *mut f32) = 28.5 };
                Some([1, 0])
            }
            _ => panic!("unexpected native {h:x}"),
        })
        .unwrap();
        assert_eq!(p.pos, [7., 20., 28.5]);
        assert!((p.heading - std::f32::consts::FRAC_PI_2).abs() < 0.0001);
        assert!(
            p.report(Some([10., 23., 29.]))
                .contains("angle_to_forward=-90.000")
        );
    }
    #[test]
    fn asymmetric_vehicle_and_roof_fallback() {
        let (dist, lift) = vehicle_offsets(Some(([-1., -8., -1.], [1., 2., 2.])));
        assert_eq!((dist, lift), (11.5, 1.));
        let p = query([1, 2], [0., 0., 10.], dist, 0., lift, |h, args| match h {
            FORWARD => Some(vector(0., 1.)),
            GROUND => {
                unsafe { *(args[2] as *mut f32) = 13. };
                Some([1, 0])
            }
            HEIGHT => Some(float(f32::NAN)),
            _ => None,
        })
        .unwrap();
        assert_eq!(p.ground, None);
        assert_eq!(p.pos, [0., 11.5, 10.]);
        assert_eq!(vehicle_offsets(None), (7., 0.45));
    }
    #[test]
    fn invalid_orientation_fails_and_guard_spacing_uses_right_axis() {
        assert!(direction(Some(vector(f32::NAN, 0.)), Some(f32::NAN)).is_none());
        let p = query([1, 2], [10., 20., 30.], 3., 1.5, 0., |h, _| {
            (h == FORWARD).then_some(vector(-1., 0.))
        })
        .unwrap();
        assert_eq!(p.pos, [7., 21.5, 29.]);
    }
}
