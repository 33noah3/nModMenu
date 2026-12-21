//! World visual filters (task Paket 1b): night vision, thermal vision,
//! blackout and a curated screen-filter list of timecycle modifiers.
//!
//! Native ids / approach per VISE (MIT). Every selected timecycle modifier
//! name was verified in the read-only common.rpf `timecycle_modifier_data`
//! XMLs of build 1.0.2.1:
//! - `cf4bf5c501bb6f60` holds the legacy screen modifiers
//!   (blackNwhite, CAMERA_secuirity, ph_night_vision, Underwater,
//!   underwater_deep, shades_pink, shades_yellow, scanline_cam, Duel,
//!   SunGlasses);
//! - `4807fc7014d87cbf` holds Access_HighContrast.
//!
//! The runtime scripts calls stay in `game.rs` (script fiber only).

/// GRAPHICS::SET_NIGHTVISION(bool) / GET_USINGNIGHTVISION() -> bool.
pub(crate) const NIGHTVISION: u64 = 0x2F40D851A5AE175E;
pub(crate) const GET_NIGHTVISION: u64 = 0x52ABE06D336CE110;
/// GRAPHICS::_SET_THERMAL_VISION_ACTIVE(bool) / GET_USINGSEETHROUGH() -> bool.
pub(crate) const THERMAL: u64 = 0xC9A1158E603136A2;
pub(crate) const GET_THERMAL: u64 = 0x0B15CA92A2856813;
/// GRAPHICS::DISABLE_LODLIGHTS, also documented as _DISABLE_FAR_ARTIFICIAL_LIGHTS.
/// Stub 0x03C07380 -> inner 0x03C350D0 (inverts the bool) -> 0x035D1F20 writes
/// byte [image + 0x6B526EC] (0 = far/artificial lights disabled, 1 = enabled).
pub(crate) const BLACKOUT: u64 = 0x953D811632D7B1D0;
pub(crate) const FAR_LIGHTS_RVA: usize = 0x6b526ec;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FilterDef {
    /// Engine timecycle modifier name (JOAAT32 hashed by the game).
    pub(crate) name: &'static str,
    /// English UI choice label (translated by the i18n TSV tables).
    pub(crate) label: &'static str,
}

/// Curated list; index 0 of the UI choice is always Off.
pub(crate) const FILTERS: [FilterDef; 11] = [
    FilterDef {
        name: "blackNwhite",
        label: "Black & White",
    },
    FilterDef {
        name: "CAMERA_secuirity",
        label: "Security Cam",
    },
    FilterDef {
        name: "ph_night_vision",
        label: "Night Vision Tint",
    },
    FilterDef {
        name: "Underwater",
        label: "Underwater",
    },
    FilterDef {
        name: "underwater_deep",
        label: "Deep Blue",
    },
    FilterDef {
        name: "shades_pink",
        label: "Pink",
    },
    FilterDef {
        name: "shades_yellow",
        label: "Yellow",
    },
    FilterDef {
        name: "scanline_cam",
        label: "Retro Lines",
    },
    FilterDef {
        name: "Duel",
        label: "Crimson",
    },
    FilterDef {
        name: "SunGlasses",
        label: "Warm Sun",
    },
    FilterDef {
        name: "Access_HighContrast",
        label: "High Contrast",
    },
];

pub(crate) const OFF_LABEL: &str = "Off";
pub(crate) const CHOICE_COUNT: usize = FILTERS.len() + 1;

pub(crate) const KEYS: [&str; 4] = ["NightVision", "ThermalVision", "Blackout", "ScreenFilter"];

pub(crate) fn joaat(s: &str) -> u32 {
    let mut h = 0u32;
    for b in s.bytes() {
        h = h
            .wrapping_add(b.to_ascii_lowercase() as u32)
            .wrapping_mul(1025);
        h ^= h >> 6
    }
    h = h.wrapping_mul(9);
    (h ^ (h >> 11)).wrapping_mul(32769)
}

pub(crate) fn choice_label(index: usize) -> &'static str {
    if index == 0 || index >= CHOICE_COUNT {
        OFF_LABEL
    } else {
        FILTERS[index - 1].label
    }
}

pub(crate) fn definition(index: usize) -> Option<FilterDef> {
    if index == 0 || index >= CHOICE_COUNT {
        None
    } else {
        Some(FILTERS[index - 1])
    }
}

pub(crate) fn modifier_hash(index: usize) -> Option<u32> {
    definition(index).map(|d| joaat(d.name))
}

pub(crate) fn label_for_hash(hash: u32) -> &'static str {
    FILTERS
        .iter()
        .find(|d| joaat(d.name) == hash)
        .map(|d| d.label)
        .unwrap_or("Screen Filter")
}

/// At most one of night vision / thermal vision may be active. Toggling one
/// switch turns the other one off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Vision {
    Night,
    Thermal,
}

pub(crate) fn toggle_vision(vision: Vision, night: bool, thermal: bool) -> (bool, bool) {
    match vision {
        Vision::Night => {
            let next = !night;
            (next, if next { false } else { thermal })
        }
        Vision::Thermal => {
            let next = !thermal;
            (if next { false } else { night }, next)
        }
    }
}

/// Sanitizes an arbitrary pair of persisted/restored switch values.
pub(crate) fn exclusive(night: bool, thermal: bool) -> (bool, bool) {
    if night { (true, false) } else { (false, thermal) }
}

/// Which owner holds the single script timecycle modifier slot. The screen
/// filter wins over the weather Rain/Snow module while it is active.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TimecycleOwner {
    None,
    Weather,
    ScreenFilter,
}

pub(crate) fn timecycle_owner(screen_filter: bool, weather_module: bool) -> TimecycleOwner {
    if screen_filter {
        TimecycleOwner::ScreenFilter
    } else if weather_module {
        TimecycleOwner::Weather
    } else {
        TimecycleOwner::None
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FilterSettings {
    pub(crate) night: bool,
    pub(crate) thermal: bool,
    pub(crate) blackout: bool,
    /// Index into the Screen Filter choice (0 = Off).
    pub(crate) screen: usize,
}

impl FilterSettings {
    pub(crate) fn values(self) -> [usize; 4] {
        [
            usize::from(self.night),
            usize::from(self.thermal),
            usize::from(self.blackout),
            self.screen,
        ]
    }
    pub(crate) fn from_values(v: [usize; 4]) -> Self {
        let (night, thermal) = exclusive(v[0] != 0, v[1] != 0);
        Self {
            night,
            thermal,
            blackout: v[2] != 0,
            screen: sanitize_screen(v[3]),
        }
    }
}

/// Accepts only an in-range numeric index; corrupt/out-of-range values are Off.
pub(crate) fn sanitize_screen(index: usize) -> usize {
    if index < CHOICE_COUNT { index } else { 0 }
}

fn parse_switch(value: &str) -> bool {
    match value.trim().to_ascii_lowercase().as_str() {
        "true" | "on" => true,
        "false" | "off" | "" => false,
        other => other.parse::<f64>().is_ok_and(|v| v != 0.0),
    }
}

/// Parses the `[World]` filter keys. Unknown keys are ignored; invalid values
/// fall back to Off. If both NightVision and ThermalVision are set, NightVision
/// wins so the UI and runtime stay consistent.
pub(crate) fn parse_ini(entries: &[(String, String)]) -> FilterSettings {
    let mut s = FilterSettings::default();
    for (key, value) in entries {
        let key = key.trim();
        if key.eq_ignore_ascii_case("NightVision") {
            s.night = parse_switch(value);
        } else if key.eq_ignore_ascii_case("ThermalVision") {
            s.thermal = parse_switch(value);
        } else if key.eq_ignore_ascii_case("Blackout") {
            s.blackout = parse_switch(value);
        } else if key.eq_ignore_ascii_case("ScreenFilter") {
            s.screen = value
                .trim()
                .parse::<usize>()
                .map(sanitize_screen)
                .unwrap_or(0);
        }
    }
    let (night, thermal) = exclusive(s.night, s.thermal);
    s.night = night;
    s.thermal = thermal;
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curated_names_and_hashes_match_build_data() {
        assert_eq!(CHOICE_COUNT, 12);
        assert_eq!(choice_label(0), "Off");
        assert_eq!(definition(0), None);
        for (i, d) in FILTERS.iter().enumerate() {
            assert_eq!(choice_label(i + 1), d.label);
            assert_eq!(definition(i + 1), Some(*d));
            assert_eq!(modifier_hash(i + 1), Some(joaat(d.name)));
            assert_eq!(label_for_hash(joaat(d.name)), d.label);
            assert_eq!(
                joaat(d.name),
                crate::vehicle_tools::garage::owner::joaat(d.name),
                "{}",
                d.name
            );
        }
        // Shared JOAAT32 values cross-checked against VISE's reverse-engineering
        // notes (underwater 0xA2663418, ph_night_vision 0xBA6F5E18).
        assert_eq!(modifier_hash(4), Some(0xA2663418)); // Underwater
        assert_eq!(joaat("ph_night_vision"), 0xBA6F5E18);
        assert_eq!(joaat("underwater"), 0xA2663418);
        assert_eq!(joaat("damage"), 0x431375E1);
    }

    #[test]
    fn choice_wraps_and_corrupt_screen_index_is_off() {
        assert_eq!(choice_label(CHOICE_COUNT), "Off");
        assert_eq!(choice_label(usize::MAX), "Off");
        assert_eq!(definition(CHOICE_COUNT), None);
        assert_eq!(definition(usize::MAX), None);
        assert_eq!(sanitize_screen(0), 0);
        assert_eq!(sanitize_screen(CHOICE_COUNT - 1), CHOICE_COUNT - 1);
        assert_eq!(sanitize_screen(CHOICE_COUNT), 0);
        assert_eq!(sanitize_screen(999), 0);
    }

    #[test]
    fn night_and_thermal_are_mutually_exclusive() {
        assert_eq!(toggle_vision(Vision::Night, false, false), (true, false));
        assert_eq!(toggle_vision(Vision::Night, true, false), (false, false));
        assert_eq!(toggle_vision(Vision::Thermal, false, false), (false, true));
        assert_eq!(toggle_vision(Vision::Thermal, false, true), (false, false));
        // Turning one on turns the other off.
        assert_eq!(toggle_vision(Vision::Thermal, true, false), (false, true));
        assert_eq!(toggle_vision(Vision::Night, false, true), (true, false));
        // Turning one off never turns the other on.
        assert_eq!(toggle_vision(Vision::Thermal, true, true), (true, false));
        assert_eq!(exclusive(true, true), (true, false));
        assert_eq!(exclusive(false, true), (false, true));
        assert_eq!(exclusive(false, false), (false, false));
    }

    #[test]
    fn screen_filter_wins_the_shared_timecycle_slot() {
        use TimecycleOwner::*;
        assert_eq!(timecycle_owner(false, false), None);
        assert_eq!(timecycle_owner(false, true), Weather);
        assert_eq!(timecycle_owner(true, false), ScreenFilter);
        assert_eq!(timecycle_owner(true, true), ScreenFilter);
    }

    #[test]
    fn ini_parser_round_trips_and_sanitizes() {
        let entries = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
            pairs
                .iter()
                .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                .collect()
        };
        let s = parse_ini(&entries(&[
            ("NightVision", "1"),
            ("ThermalVision", "0"),
            ("Blackout", "1"),
            ("ScreenFilter", "5"),
            ("Unknown", "9"),
        ]));
        assert_eq!(
            s,
            FilterSettings {
                night: true,
                thermal: false,
                blackout: true,
                screen: 5,
            }
        );
        assert_eq!(s.values(), [1, 0, 1, 5]);
        assert_eq!(FilterSettings::from_values(s.values()), s);
        // Both persisted on: NightVision wins.
        assert_eq!(
            parse_ini(&entries(&[("thermalvision", "1"), ("nightvision", "1")])),
            FilterSettings {
                night: true,
                thermal: false,
                blackout: false,
                screen: 0,
            }
        );
        // Invalid values fall back safely.
        assert_eq!(
            parse_ini(&entries(&[
                ("NightVision", "maybe"),
                ("ThermalVision", "true"),
                ("Blackout", "on"),
                ("ScreenFilter", "99"),
            ])),
            FilterSettings {
                night: false,
                thermal: true,
                blackout: true,
                screen: 0,
            }
        );
        assert_eq!(
            parse_ini(&entries(&[("ScreenFilter", "-1"), ("Blackout", "0")])),
            FilterSettings::default()
        );
        assert_eq!(
            FilterSettings::from_values([1, 1, 0, 99]),
            FilterSettings {
                night: true,
                thermal: false,
                blackout: false,
                screen: 0,
            }
        );
    }

    #[test]
    fn native_ids_and_far_lights_rva_are_the_verified_constants() {
        assert_eq!(NIGHTVISION, 0x2F40D851A5AE175E);
        assert_eq!(GET_NIGHTVISION, 0x52ABE06D336CE110);
        assert_eq!(THERMAL, 0xC9A1158E603136A2);
        assert_eq!(GET_THERMAL, 0x0B15CA92A2856813);
        assert_eq!(BLACKOUT, 0x953D811632D7B1D0);
        assert_eq!(FAR_LIGHTS_RVA, 0x6b526ec);
    }
}
