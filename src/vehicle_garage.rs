//! Session controls run on the script fiber. Only explicit requests log.
use super::components;
use super::*;
use std::collections::VecDeque;
type Ref = [u64; 2];
#[path = "vehicle_owner.rs"]
pub mod owner;
use std::sync::atomic::AtomicU64;
use std::time::{Duration, Instant};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Tool {
    Primary,
    Secondary,
    Rainbow,
    Glow,
    Strip1,
    Strip2,
    Strip3,
    Strip4,
    Livery,
    Extras,
    Cabin,
    Dirt,
    Tank,
    Endless,
    Power,
    Boost,
    Horn,
    Drift,
    Limit,
    Max,
    SpawnMax,
    Claim,
    Theft,
    Wanted,
    Inspect,
    Save,
    Remove,
    Explode,
    Tyres,
    Belt,
    Bike,
    Route,
}
use Tool::*;
pub const ALL: [Tool; 32] = [
    Primary, Secondary, Rainbow, Glow, Strip1, Strip2, Strip3, Strip4, Livery, Extras, Cabin, Dirt,
    Tank, Endless, Power, Boost, Horn, Drift, Limit, Max, SpawnMax, Claim, Theft, Wanted,
    Inspect, Save, Remove, Explode, Tyres, Belt, Bike, Route,
];
const COLORS: [(&str, [u8; 3]); 12] = [
    ("Crimson", [225, 14, 39]),
    ("Amber", [255, 116, 8]),
    ("Lemon", [255, 233, 38]),
    ("Lime", [144, 255, 36]),
    ("Jade", [0, 176, 96]),
    ("Ice", [0, 235, 255]),
    ("Cobalt", [28, 72, 255]),
    ("Violet", [133, 30, 242]),
    ("Rose", [255, 44, 154]),
    ("Snow", [255; 3]),
    ("Graphite", [65; 3]),
    ("Ink", [4; 3]),
];
// Real body/accent paint recipe parts from the game's vehicle part catalogue
// (data.rpf 4709429e5ea758d5.zmt: _0x0CAEF606 entries in slot 0xFDB508CB
// Primary and 0x96853611 Secondary). Names are matched from the palette colour
// keys (joaat of the colour name) against the game's English text values.
pub struct PaintColour {
    pub name: &'static str,
    pub primary: u32,
    pub secondary: u32,
}
pub const PAINT_SLOT_PRIMARY: u32 = 0xFDB508CB;
pub const PAINT_SLOT_SECONDARY: u32 = 0x96853611;
pub const PAINTS: [PaintColour; 50] = [
    PaintColour { name: "Baby Blue", primary: 0x4ffaa0c6, secondary: 0xde5f4daf },
    PaintColour { name: "Baby Pink", primary: 0xa2045cd1, secondary: 0xa0616f47 },
    PaintColour { name: "Black", primary: 0xcd483452, secondary: 0x7d72166d },
    PaintColour { name: "Bright Blue", primary: 0xcbd40d20, secondary: 0x4ed6628b },
    PaintColour { name: "Bright Green", primary: 0xc80f0ffe, secondary: 0x0e47b955 },
    PaintColour { name: "Bright Orange", primary: 0xfdce9849, secondary: 0xae2f2dab },
    PaintColour { name: "Bright Red", primary: 0x28fca27b, secondary: 0x7f7b63bb },
    PaintColour { name: "Brown", primary: 0x959b9142, secondary: 0xbce8a442 },
    PaintColour { name: "Candy Red", primary: 0xd03471e1, secondary: 0xb729db02 },
    PaintColour { name: "Champagne", primary: 0x6e9ebe7f, secondary: 0x0c5512ca },
    PaintColour { name: "Classic Gold", primary: 0xafb08846, secondary: 0x48361ef9 },
    PaintColour { name: "Cream", primary: 0xe5fe758f, secondary: 0x199deefe },
    PaintColour { name: "Dark Beige", primary: 0x312f8625, secondary: 0xcd392579 },
    PaintColour { name: "Dark Blue", primary: 0xe0ce7beb, secondary: 0xc0ad5bb4 },
    PaintColour { name: "Dark Champagne", primary: 0xb1fcd15f, secondary: 0xa28fc36b },
    PaintColour { name: "Dark Green", primary: 0x13ac6127, secondary: 0xed4073a9 },
    PaintColour { name: "Dark Magenta", primary: 0xa9d2d2ce, secondary: 0x902b822d },
    PaintColour { name: "Dark Pink", primary: 0x4c748211, secondary: 0x2fff28c7 },
    PaintColour { name: "Dark Red", primary: 0xa50a3f46, secondary: 0x1116fbeb },
    PaintColour { name: "Dark Silver", primary: 0x40e49872, secondary: 0xe4b635f4 },
    PaintColour { name: "Denim Blue", primary: 0x6b8733fa, secondary: 0x676f3f29 },
    PaintColour { name: "Emerald Green", primary: 0x65e5c685, secondary: 0x99f53341 },
    PaintColour { name: "Faded Brown", primary: 0x90af56af, secondary: 0xa9dc6148 },
    PaintColour { name: "Forest Green", primary: 0x77744027, secondary: 0xdf14a1c3 },
    PaintColour { name: "Gunmetal", primary: 0xca2a1f20, secondary: 0xaabc8371 },
    PaintColour { name: "Harbor Blue", primary: 0x82e4a48e, secondary: 0x243d892f },
    PaintColour { name: "Harbor Grey", primary: 0xe99c8fa2, secondary: 0x0556a130 },
    PaintColour { name: "Hot Pink", primary: 0x666809c5, secondary: 0x824ce3fb },
    PaintColour { name: "Ice Green", primary: 0x6fae7f51, secondary: 0x9bc3691b },
    PaintColour { name: "Indigo", primary: 0x360cc493, secondary: 0x38edd550 },
    PaintColour { name: "Light Brown", primary: 0x4ef77445, secondary: 0xba08acb5 },
    PaintColour { name: "Light Turquoise", primary: 0xc8f9de8d, secondary: 0xc9bd661d },
    PaintColour { name: "Lime", primary: 0x191948e6, secondary: 0x642d30a9 },
    PaintColour { name: "Lime Green", primary: 0x0237f55a, secondary: 0xc219bcb6 },
    PaintColour { name: "Mahogany", primary: 0x23770bfb, secondary: 0xc141d669 },
    PaintColour { name: "Maroon", primary: 0x4d51534e, secondary: 0x23c534c5 },
    PaintColour { name: "Midnight Blue", primary: 0x88a79028, secondary: 0xb32eb152 },
    PaintColour { name: "Midnight Silver", primary: 0x8816e209, secondary: 0xa38ab2c4 },
    PaintColour { name: "Orange", primary: 0xf8cae7ec, secondary: 0x8bba92cc },
    PaintColour { name: "Pastel Beige", primary: 0xb73e115e, secondary: 0xfe3f2102 },
    PaintColour { name: "Racing Green", primary: 0xc46c1698, secondary: 0xf6728940 },
    PaintColour { name: "Rose Pink", primary: 0xeb9c716f, secondary: 0x559bebac },
    PaintColour { name: "Sea Green", primary: 0x4b777cae, secondary: 0xe4c98211 },
    PaintColour { name: "Sea Wash", primary: 0xc6f36797, secondary: 0x10e76cf8 },
    PaintColour { name: "Silver", primary: 0x0ce57bbb, secondary: 0xb2fca22a },
    PaintColour { name: "Steel Blue", primary: 0xa3397ba1, secondary: 0x70fb1252 },
    PaintColour { name: "Steel Grey", primary: 0x654eb661, secondary: 0x201d1cb3 },
    PaintColour { name: "Sunrise Orange", primary: 0x00a2cf66, secondary: 0x87f03261 },
    PaintColour { name: "Turquoise", primary: 0x9c98a383, secondary: 0x9a9c4d0b },
    PaintColour { name: "White", primary: 0x7607d92b, secondary: 0x9f1b818e },
];

/// Resolves a Primary/Secondary choice index to (name, part id, slot id).
pub fn paint_entry(tool: Tool, i: usize) -> Option<(&'static str, u32, u32)> {
    let c = PAINTS.get(i)?;
    match tool {
        Primary => Some((c.name, c.primary, PAINT_SLOT_PRIMARY)),
        Secondary => Some((c.name, c.secondary, PAINT_SLOT_SECONDARY)),
        _ => None,
    }
}

impl Tool {
    pub fn label(self) -> &'static str {
        match self {
            Primary => "Body Color",
            Secondary => "Accent Color",
            Rainbow => "Cycle Body Color",
            Glow => "Underglow",
            Strip1 => "Strip 1",
            Strip2 => "Strip 2",
            Strip3 => "Strip 3",
            Strip4 => "Strip 4",
            Livery => "Body Design",
            Extras => "Extra Parts",
            Cabin => "Cabin Light",
            Dirt => "Cover in Dirt",
            Tank => "Fill Tanks",
            Endless => "Keep Tanks Full",
            Power => "Engine Power",
            Boost => "Speed Boost",
            Horn => "Boost on Horn",
            Drift => "Reduced Grip",
            Limit => "Speed Limit",
            Max => "Max Performance",
            SpawnMax => "Max Power on Spawn",
            Remove => "Delete Current Vehicle",
            Explode => "Explode Last Vehicle",
            Claim => "Mark Owned (session)",
            Theft => "Clean Stolen Vehicle",
            Wanted => "Affects Wanted Level",
            Inspect => "Inspect Garage (read-only)",
            Save => "Make It Mine (changes save)",
            Tyres => "Puncture Protection",
            Belt => "Seat Belt",
            Route => "Waypoint Driving",
            Bike => "Prevent Bike Falls",
        }
    }
    pub fn count(self) -> usize {
        match self {
            Primary => PAINTS.len(),
            Secondary => PAINTS.len(),
            Rainbow => 2,
            Glow => 12,
            Strip1 => 2,
            Strip2 => 2,
            Strip3 => 2,
            Strip4 => 2,
            Livery => 16,
            Extras => 15,
            Cabin => 2,
            Dirt => 0,
            Tank => 0,
            Endless => 2,
            Power => 4,
            Boost => 3,
            Horn => 2,
            Drift => 2,
            Limit => 5,
            Max | Remove | Explode => 0,
            SpawnMax => 2,
            Claim => 0,
            Theft => 0,
            Wanted => 2,
            Inspect | Save => 0,
            Tyres => 2,
            Belt => 2,
            Bike => 2,
            Route => 4,
        }
    }
    pub fn held(self) -> bool {
        matches!(self, SpawnMax | Rainbow | Horn | Endless)
    }
    /// Two-state Off/On rows render with the pill toggle widget. Multi-value
    /// choices (colours, Livery, Extras, Power, Boost, Limit, Route) keep the
    /// arrow cycler.
    pub fn switch(self) -> bool {
        matches!(
            self,
            Rainbow
                | Strip1
                | Strip2
                | Strip3
                | Strip4
                | Cabin
                | Endless
                | Horn
                | Drift
                | SpawnMax
                | Wanted
                | Tyres
                | Belt
                | Bike
        )
    }
    pub fn text(self, i: usize) -> String {
        match self {
            Primary => PAINTS.get(i).map_or("", |c| c.name).into(),
            Secondary => PAINTS.get(i).map_or("", |c| c.name).into(),
            Glow if i > 0 => COLORS[i - 1].0.into(),
            Route => ["Stop", "Slow", "Normal", "Fast"][i].into(),
            Livery => format!("#{}", i + 1),
            Extras => match i {
                0 => "Enable All".into(),
                14 => "Disable All".into(),
                _ => format!("Toggle {i}"),
            },
            Power => ["Normal", "125%", "150%", "200%"][i].into(),
            Boost => ["+10 m/s", "+20 m/s", "+30 m/s"][i].into(),
            Limit => ["0 km/h", "50 km/h", "80 km/h", "120 km/h", "200 km/h"][i].into(),
            _ => if i == 0 { "Off" } else { "On" }.into(),
        }
    }
    pub fn available(self) -> bool {
        match self {
            Inspect => owner::inspect_available(),
            Save => owner::save_available(),
            _ => MASK.load(Ordering::Acquire) & (1u64 << self as usize) != 0,
        }
    }
    fn natives(self) -> &'static [u64] {
        match self {
            Primary | Secondary | Glow | Livery => &[
                components::ADD_PART,
                components::REMOVE_PART,
                components::GET_MOD_SLOT,
            ],
            // Max Performance is native-only and never touches part slots or
            // unguarded visual/slot game routines.
            Max => &[
                POWER,
                MAX_SPEED,
                NAT_SET_VEHICLE_ENGINE_HEALTH,
                NAT_SET_VEHICLE_BODY_HEALTH,
                NAT_SET_VEHICLE_PETROL_TANK_HEALTH,
            ],
            Boost => &[SPEED, NAT_SET_VEHICLE_FORWARD_SPEED],
            Horn => &[SPEED, NAT_SET_VEHICLE_FORWARD_SPEED, CONTROL],
            Tyres => &[
                NAT_GET_VEHICLE_TYRES_CAN_BURST,
                NAT_SET_VEHICLE_TYRES_CAN_BURST,
            ],
            Belt => &[CONFIG, GET_CONFIG],
            Bike => &[KNOCK],
            Route => &[DRIVER, WAYPOINT, DESTINATION, CLEAR],
            Limit => &[MAX_SPEED],
            Power | SpawnMax => &[POWER],
            Remove => &[MISSION, DELETE],
            Explode => &[MISSION, NAT_GET_PLAYERS_LAST_VEHICLE, EXPLODE],
            Claim => &[OWNED],
            Theft => &[STOLEN, IS_STOLEN],
            Wanted => &[INFLUENCE],
            Cabin => &[LIGHT],
            Dirt => &[NAT_SET_VEHICLE_DIRT_LEVEL],
            Extras => &[],
            _ => &[],
        }
    }
}
// Native signatures from local ViceHook metadata.
const DRIVER: u64 = 0x8F49AC9944BF22DD;
const WAYPOINT: u64 = 0x3954A11BDFD4E440;
const DESTINATION: u64 = 0x3C0878C4D64CF2F8;
const CLEAR: u64 = 0xE9500D321E10C3ED;
type Trip = ([u64; 2], [u64; 2]);
static TRIP: Mutex<Option<Trip>> = Mutex::new(None);
fn valid_waypoint([x, y, z]: [f32; 3]) -> bool {
    x.abs() < 50000. && y.abs() < 50000. && (-1000.0..5000.0).contains(&z) && (x != 0. || y != 0.)
}
const MISSION: u64 = 0xB24B442EEC7E6F09;
const DELETE: u64 = 0x73B58F071DF56F62;
const EXPLODE: u64 = 0x13A896288A231261;
static SPAWN_POWER: AtomicBool = AtomicBool::new(false);
static MENU_SPAWNED: Mutex<Vec<[u64; 2]>> = Mutex::new(Vec::new());

fn record_spawned(v: [u64; 2]) {
    if v == [0, 0] {
        return;
    }
    let mut list = MENU_SPAWNED
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !list.contains(&v) {
        if list.len() >= 128 {
            list.remove(0);
        }
        list.push(v);
    }
}

pub(crate) fn is_menu_spawned(v: &[u64; 2]) -> bool {
    MENU_SPAWNED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .contains(v)
}

/// On 1.0.2.1 IS_ENTITY_A_MISSION_ENTITY is true for ordinary story, personal
/// and active vehicles too: the native only tests
/// `(entity_flags_at_0xe8 & 0x380000) == 0x180000` (a persistence class, not
/// "part of an active mission"). It therefore cannot reliably tell a real
/// mission vehicle from the player's normal car. The flag is logged as a
/// decision input and never used to refuse the action.
pub(crate) fn mission_vehicle_blocked(_v: &[u64; 2], _is_mission: bool) -> bool {
    false
}

pub(crate) unsafe fn on_spawn(v: [u64; 2]) -> Option<bool> {
    record_spawned(v);
    if !SPAWN_POWER.load(Ordering::Acquire) {
        return None;
    }
    Some(SpawnMax.available() && native_exists(POWER) && call1(POWER, v, fbits(2.0)))
}
const SPEED: u64 = 0x5ACC207E04945AEF;
const CONTROL: u64 = 0x6A8DA5B50C5DE432;
const CONFIG: u64 = 0x40BE3B9CE6EC01B3;
const GET_CONFIG: u64 = 0x376D4AEC811ACEE7;
const KNOCK: u64 = 0xE4B883B7859ACA96;
const MAX_SPEED: u64 = 0xD264EE6C33562751;
const POWER: u64 = 0xAD41E5E73182066B;
const OWNED: u64 = 0x12C6863A44A5C057;
const STOLEN: u64 = 0x200DA36593CD037E;
const IS_STOLEN: u64 = 0x14E9193CDDCCA2CF;
const INFLUENCE: u64 = 0x02AFE25D3E7BD0BF;
const LIGHT: u64 = 0x0A0EB658A09199B2;

// Read-only extension flag lookup used by IS_VEHICLE_STOLEN (0x4AA6DE0) and
// the owned/influence setters. It only reads memory; the setters above are
// the only writes.
#[link(name = "kernel32")]
unsafe extern "system" {
    fn ReadProcessMemory(
        process: *mut core::ffi::c_void,
        address: *const core::ffi::c_void,
        out: *mut core::ffi::c_void,
        size: usize,
        read: *mut usize,
    ) -> i32;
}
const EXT_LOOKUP: (usize, u64) = (0x4fc0920, 0x919b1863db726f50);
unsafe fn read_raw<const N: usize>(at: usize) -> Option<[u8; N]> {
    if !(0x10000..0x7fff_ffff_0000).contains(&at) {
        return None;
    }
    let mut bytes = [0u8; N];
    let mut n = 0usize;
    let ok = ReadProcessMemory(
        (-1isize) as _,
        at as _,
        bytes.as_mut_ptr().cast(),
        N,
        &mut n,
    );
    (ok != 0 && n == N).then_some(bytes)
}
unsafe fn ext_flags(id: u32) -> Option<u32> {
    let base = crate::sound::game_base();
    if base == 0 {
        return None;
    }
    let at = base.checked_add(EXT_LOOKUP.0)?;
    let bytes = read_raw::<64>(at)?;
    let fp = bytes
        .into_iter()
        .fold(0xcbf29ce484222325u64, |acc, b| {
            (acc ^ b as u64).wrapping_mul(0x100000001b3)
        });
    if fp != EXT_LOOKUP.1 {
        return None;
    }
    let lookup: unsafe extern "C" fn(u32) -> usize = std::mem::transmute(at);
    let ext = lookup(id);
    if ext == 0 {
        return None;
    }
    let raw = read_raw::<4>(ext.checked_add(0xe0)?)?;
    Some(u32::from_le_bytes(raw))
}

static MASK: AtomicU64 = AtomicU64::new(0);
static REQUESTS: Mutex<Vec<(Tool, usize)>> = Mutex::new(Vec::new());
/// Speed Boost row only picks a strength; the boost fires on the horn edge.
static BOOST_STRENGTH: AtomicU32 = AtomicU32::new(10);
/// Last read of the horn control while "Boost on Horn" is held on.
static HORN_DOWN: AtomicBool = AtomicBool::new(false);
/// Chosen Engine Power level (0 = stock/x1, 1..=3 = held per fiber tick).
static POWER_LEVEL: AtomicU32 = AtomicU32::new(0);
const POWER_MULTIPLIERS: [f32; 4] = [1.0, 1.25, 1.5, 2.0];
/// Bitmask of extra indices 0..=12 the current model carries; u32::MAX means
/// no vehicle/unknown yet.
static EXTRAS_HERE: AtomicU32 = AtomicU32::new(u32::MAX);
static EXTRAS_TICK: AtomicU32 = AtomicU32::new(0);

/// Validated Speed Boost choices: +10 / +20 / +30 m/s only. An out-of-range
/// index falls back to the smallest safe step rather than extrapolating.
fn boost_strength(i: usize) -> u32 {
    const STEPS: [u32; 3] = [10, 20, 30];
    STEPS.get(i).copied().unwrap_or(STEPS[0])
}

fn horn_fires(was_down: bool, down: bool) -> bool {
    down && !was_down
}

fn boost_target(speed: f32, strength: u32) -> Option<f32> {
    (0.0..90.).contains(&speed).then(|| (speed + strength as f32).min(90.))
}

/// True when the current vehicle model lists at least one extra part in the
/// toggle range (0..=12), for the UI Not Available state.
pub fn extras_supported_here() -> bool {
    let mask = EXTRAS_HERE.load(Ordering::Acquire);
    mask == u32::MAX || mask != 0
}
pub(super) unsafe fn init() {
    owner::init();
    if CAP_MASK.load(Ordering::Acquire) & CAP_BASE == 0 {
        return;
    }
    let mut mask = 0u64;
    for t in ALL {
        let ok = match t {
            Inspect => owner::inspect_available(),
            Save => owner::save_available(),
            _ => t.natives().iter().all(|&h| native_exists(h)) && components::supported(t),
        };
        if ok {
            mask |= 1u64 << t as usize
        }
    }
    MASK.store(mask, Ordering::Release);
    log(format!(
        "vehicle_garage: ready mask=0x{mask:016x} glow={} livery={} extras={} cabin={} dirt={} glow_styles={} strips=removed_from_ui",
        Glow.available(),
        Livery.available(),
        Extras.available(),
        Cabin.available(),
        Dirt.available(),
        Glow.count().saturating_sub(1),
    ))
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OwnershipRoute {
    Inspect,
    Save,
    Native(Tool),
}

/// Which request channel an Ownership page tool uses. Pure mapping shared by
/// dispatch and unit tests so every Ownership row is known to send a request.
pub fn ownership_route(t: Tool) -> Option<OwnershipRoute> {
    match t {
        Inspect => Some(OwnershipRoute::Inspect),
        Save => Some(OwnershipRoute::Save),
        Claim | Theft | Wanted | Remove | Explode => Some(OwnershipRoute::Native(t)),
        _ => None,
    }
}

pub fn request(t: Tool, i: usize) {
    if !t.available() || i >= t.count().max(1) {
        let hint = match t {
            Primary | Secondary => " hint=recipe_paint_native_missing",
            Rainbow => " hint=recipe_paint_cycle_not_confirmed_safe_disabled",
            Glow => " hint=underglow_style_out_of_range",
            Livery => " hint=livery_index_out_of_range_or_no_liveries",
            Extras => " hint=extras_index_out_of_range",
            Strip1 | Strip2 | Strip3 | Strip4 => {
                " hint=individual_strip_parts_not_in_build_use_underglow_styles"
            }
            _ => "",
        };
        log(format!(
            "Vehicles/{t:?} path={} value={i} result=rejected(not available for this model or value){hint}",
            path_name(t)
        ));
        return;
    }
    if matches!(t, Strip1 | Strip2 | Strip3 | Strip4) {
        log(format!(
            "Vehicles/{t:?} path=unavailable value={i} result=not available (this build has no individual strip parts; pick an Underglow style)"
        ));
        return;
    }
    match ownership_route(t) {
        Some(OwnershipRoute::Inspect) => owner::request_inspect(),
        Some(OwnershipRoute::Save) => owner::request_save(),
        _ => REQUESTS.lock().unwrap().push((t, i)),
    }
}
/// Stops every held garage effect and an active waypoint drive after clearing older queued
/// garage requests. Returns how many stop requests were queued for the script fiber.
pub fn reset_defaults() -> usize {
    SPAWN_POWER.store(false, Ordering::Release);
    BOOST_STRENGTH.store(boost_strength(0), Ordering::Release);
    HORN_DOWN.store(false, Ordering::Release);
    let held = [Rainbow, Horn, Endless];
    let mut stops = Vec::new();
    {
        let mut state = HOLDS.lock().unwrap_or_else(|e| e.into_inner());
        for (slot, t) in held.into_iter().enumerate() {
            if state.active & (1 << slot) != 0 {
                state.active &= !(1 << slot);
                stops.push(t);
            }
            state.last[slot] = None;
        }
        state.phase = 0;
    }
    let route_active = TRIP
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_some();
    let mut requests = REQUESTS.lock().unwrap_or_else(|e| e.into_inner());
    requests.clear();
    let mut queued = 0usize;
    for t in stops {
        requests.push((t, 0));
        queued += 1;
    }
    if route_active {
        requests.push((Route, 0));
        queued += 1;
    }
    queued
}

fn path_name(t: Tool) -> &'static str {
    match t {
        Route => "waypoint+drive/clear",
        Primary | Secondary => "paint_slot+mod_item_fit+remove+slot_readback+visual_rebuild",
        Rainbow => "recipe_paint_cycle_unavailable(disabled)",
        Glow => "underglow_parts+slot_readback+visual_rebuild",
        Strip1 | Strip2 | Strip3 | Strip4 => "unavailable(no_individual_strip_parts)",
        Livery => "livery_slot+mod_item_fit+remove+slot_readback+visual_rebuild",
        Extras => "extras_mask+model_extra_check+visual_rebuild",
        Max => "native:SET_VEHICLE_CHEAT_POWER_INCREASE+SET_VEHICLE_MAX_SPEED+health",
        Tank | Endless => "fuel_component+fill",
        Drift => "reduce_grip",
        Power => "native:SET_VEHICLE_CHEAT_POWER_INCREASE",
        Cabin => "native:SET_VEHICLE_INTERIORLIGHT+visual_rebuild",
        _ => "native",
    }
}

/// Short, stable UI strings for Make It Mine preflight refusals. These are the
/// exact English source keys stored in every i18n TSV.
pub const STATUS_MSG_LIST: [&str; 6] = [
    "Garage full: free a garage spot first",
    "Get in a vehicle as driver first",
    "Must be in the driver seat",
    "Mission vehicle cannot be changed",
    "Vehicle is already your active personal car",
    "Make It Mine failed: see ModMenu.log",
];

const LIVERY_SLOT: u32 = 0x805D8F10;
const GLOW_NAMES: [&str; 3] = ["front", "back", "side"];
/// Safe native-only Max Performance parameters. No part slots (especially not
/// Suspension 0xE6DE018F) and no unguarded internal slot/visual routines.
const MAX_PERF_POWER_MULT: f32 = 2.0;
const MAX_PERF_SPEED_MPS: f32 = 60.0;

unsafe fn max_health(v: [u64; 2], hash: u64) -> Option<f32> {
    if !native_exists(hash) {
        return None;
    }
    call_native(hash, &v)
        .map(|r| f32::from_bits(r[0] as u32))
        .filter(|x| x.is_finite())
}

fn max_fmt(value: Option<f32>) -> String {
    value
        .map(|x| format!("{x:.3}"))
        .unwrap_or_else(|| "n/a".into())
}

/// Horn edge handler. On foot it is a no-op (the toggle itself still arms in
/// the request path). In a vehicle it boosts once per horn press using the
/// currently stored boost strength; it only returns a message on fire/error.
unsafe fn run_horn() -> Option<String> {
    let Some(v) = current_vehicle() else {
        HORN_DOWN.store(false, Ordering::Release);
        return None;
    };
    let down = match call_native(CONTROL, &[0, 0x63A0D258]) {
        Some(r) => r[0] as u8 != 0,
        None => {
            HORN_DOWN.store(false, Ordering::Release);
            return Some("failed step=horn_control_native".into());
        }
    };
    let was_down = HORN_DOWN.swap(down, Ordering::AcqRel);
    if !horn_fires(was_down, down) {
        return None;
    }
    let speed = match call_native(SPEED, &v) {
        Some(r) => f32::from_bits(r[0] as u32),
        None => return Some("failed step=horn_speed_native".into()),
    };
    let strength = BOOST_STRENGTH.load(Ordering::Acquire);
    let Some(target) = boost_target(speed, strength) else {
        return None;
    };
    if call_native(
        NAT_SET_VEHICLE_FORWARD_SPEED,
        &[v[0], v[1], fbits(target), 0],
    )
    .is_none()
    {
        return Some("failed step=horn_boost_native".into());
    }
    let speed_after = call_native(SPEED, &v)
        .map(|r| f32::from_bits(r[0] as u32))
        .filter(|x| x.is_finite())
        .map(|x| format!("{x:.2}"))
        .unwrap_or_else(|| "n/a".into());
    Some(format!(
        "boosted strength=+{strength} speed={speed:.2} target={target:.2} speed_after={speed_after}"
    ))
}

// Maximum frames (fiber ticks) a visual/mod-slot job waits for the game's
// deferred mod-item readback before logging the final outcome.
const VISUAL_WAIT_TICKS: u8 = 30;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum VisualKind {
    Paint,
    Glow,
    Livery,
    Extras,
}

fn visual_kind(t: Tool) -> Option<VisualKind> {
    match t {
        Primary | Secondary => Some(VisualKind::Paint),
        Glow => Some(VisualKind::Glow),
        Livery => Some(VisualKind::Livery),
        Extras => Some(VisualKind::Extras),
        _ => None,
    }
}
struct SlotCheck {
    slot: u32,
    before: Option<u32>,
    want: Option<u32>,
}
struct VisualJob {
    tool: Tool,
    value: usize,
    kind: VisualKind,
    checks: Vec<SlotCheck>,
    old_defs: Vec<usize>,
    label: String,
    extra_before: u32,
    extra_expected: u32,
    extra_avail: u32,
    extra_action: String,
    waits: u8,
}
static VISUAL_QUEUE: Mutex<VecDeque<(Tool, usize)>> = Mutex::new(VecDeque::new());
static VISUAL_JOB: Mutex<Option<VisualJob>> = Mutex::new(None);

fn visual_job(tool: Tool, value: usize, kind: VisualKind) -> VisualJob {
    VisualJob {
        tool,
        value,
        kind,
        checks: Vec::new(),
        old_defs: Vec::new(),
        label: String::new(),
        extra_before: 0,
        extra_expected: 0,
        extra_avail: 0,
        extra_action: String::new(),
        waits: 0,
    }
}
fn opt_item(v: Option<u32>) -> String {
    v.map_or_else(|| "none".into(), |x| format!("0x{x:08x}"))
}

unsafe fn start_visual_job(t: Tool, i: usize) -> Result<VisualJob, String> {
    let v = current_vehicle().ok_or_else(|| "step=current_vehicle".to_string())?;
    match t {
        Primary | Secondary => {
            let (name, part, slot) = paint_entry(t, i)
                .ok_or_else(|| format!("step=paint_index tool={t:?} index={i}"))?;
            let mut job = visual_job(t, i, VisualKind::Paint);
            job.label = name.into();
            let before = components::slot_item(v, slot);
            if before != Some(part) {
                if let Some(old) = before {
                    let def = components::fitted_part_def(v, old)?;
                    if def != 0 {
                        job.old_defs.push(def);
                    }
                }
                components::mutate_slot(v, slot, Some(part))?;
            }
            job.checks.push(SlotCheck {
                slot,
                before,
                want: Some(part),
            });
            Ok(job)
        }
        Glow => {
            if i > 11 {
                return Err(format!("step=underglow_index value={i} max=11"));
            }
            let mut job = visual_job(t, i, VisualKind::Glow);
            for (s, &slot) in components::UNDERGLOW_SLOTS.iter().enumerate() {
                let want = if i == 0 {
                    None
                } else {
                    Some(components::UNDERGLOW_PARTS[s][i - 1])
                };
                let before = components::slot_item(v, slot);
                if before != want {
                    if let Some(old) = before {
                        let def = components::fitted_part_def(v, old)?;
                        if def != 0 {
                            job.old_defs.push(def);
                        }
                    }
                    components::mutate_slot(v, slot, want)?;
                }
                job.checks.push(SlotCheck {
                    slot,
                    before,
                    want,
                });
            }
            Ok(job)
        }
        Livery => {
            let items = components::slot_parts(v, LIVERY_SLOT)?;
            if items.is_empty() {
                return Err(format!(
                    "step=no_liveries_on_model slot=0x{LIVERY_SLOT:08x} slot_parts=0"
                ));
            }
            let Some(&item) = items.get(i) else {
                return Err(format!("step=livery_index value={i} available={}", items.len()));
            };
            let mut job = visual_job(t, i, VisualKind::Livery);
            job.label = format!("available={}", items.len());
            let before = components::slot_item(v, LIVERY_SLOT);
            if before != Some(item) {
                if let Some(old) = before {
                    let def = components::fitted_part_def(v, old)?;
                    if def != 0 {
                        job.old_defs.push(def);
                    }
                }
                components::mutate_slot(v, LIVERY_SLOT, Some(item))?;
            }
            job.checks.push(SlotCheck {
                slot: LIVERY_SLOT,
                before,
                want: Some(item),
            });
            Ok(job)
        }
        Extras => {
            if i > 14 {
                return Err(format!("step=extras_index value={i} max=14"));
            }
            let avail = components::extras_available_mask(v)?;
            EXTRAS_HERE.store(avail, Ordering::Release);
            if avail == 0 {
                return Err("step=no_extras_on_model available=0x0000".into());
            }
            let before = components::read_extra_mask(v)?;
            let expected = match i {
                0 => before | avail,
                14 => before & !avail,
                _ => {
                    let bit = (i - 1) as u32;
                    if avail & (1 << bit) == 0 {
                        return Err(format!(
                            "step=extra_not_on_model bit={bit} available=0x{avail:04x}"
                        ));
                    }
                    before ^ (1 << bit)
                }
            };
            if i == 0 {
                for bit in 0..=12u32 {
                    if avail & (1 << bit) != 0 {
                        components::set_extra_bit(v, bit, true)?;
                    }
                }
            } else if i == 14 {
                for bit in 0..=12u32 {
                    if avail & (1 << bit) != 0 {
                        components::set_extra_bit(v, bit, false)?;
                    }
                }
            } else {
                let bit = (i - 1) as u32;
                components::set_extra_bit(v, bit, expected & (1 << bit) != 0)?;
            }
            let mut job = visual_job(t, i, VisualKind::Extras);
            job.extra_before = before;
            job.extra_expected = expected;
            job.extra_avail = avail;
            job.extra_action = match i {
                0 => "enable_all".into(),
                14 => "disable_all".into(),
                n => format!("toggle={} on={}", n - 1, expected & (1 << (n - 1)) != 0),
            };
            Ok(job)
        }
        _ => Err(format!("step=unexpected_visual_tool tool={t:?}")),
    }
}

unsafe fn finish_visual_job(job: &VisualJob) -> String {
    let Some(v) = current_vehicle() else {
        return "failed step=current_vehicle".into();
    };
    let mut readable = Vec::new();
    let mut all_match = true;
    for check in &job.checks {
        let got = components::slot_item(v, check.slot);
        let matched = got == check.want;
        all_match &= matched;
        readable.push((check, got, matched));
    }
    let mut extras_match = true;
    let mut extras_read = job.extra_expected;
    if job.kind == VisualKind::Extras {
        match components::read_extra_mask(v) {
            Ok(got) => {
                extras_read = got;
                extras_match = got == job.extra_expected;
            }
            Err(_) => extras_match = false,
        }
    }
    let mut vis = String::new();
    let mut vis_ok = true;
    for &def in &job.old_defs {
        if let Err(e) = components::visual_remove(v, def) {
            vis = format!("visual_failed({e})");
            vis_ok = false;
            break;
        }
    }
    if vis_ok {
        match components::visual_rebuild(v) {
            Ok(detail) => vis = detail,
            Err(e) => {
                vis = format!("visual_failed({e})");
                vis_ok = false;
            }
        }
    }
    match job.kind {
        VisualKind::Paint => {
            let (c, got, matched) = readable[0];
            let body = format!(
                "name=\"{}\" slot=0x{:08x} before={} part={} readback={} match={} {}",
                job.label,
                c.slot,
                opt_item(c.before),
                opt_item(c.want),
                opt_item(got),
                matched,
                vis
            );
            if matched && vis_ok {
                body
            } else {
                format!(
                    "failed step={} {body}",
                    if !matched { "paint_readback" } else { "visual_rebuild" }
                )
            }
        }
        VisualKind::Livery => {
            let (c, got, matched) = readable[0];
            let body = format!(
                "design={} {} slot=0x{:08x} before={} item={} readback={} match={} {}",
                job.value + 1,
                job.label,
                c.slot,
                opt_item(c.before),
                opt_item(c.want),
                opt_item(got),
                matched,
                vis
            );
            if matched && vis_ok {
                body
            } else {
                format!(
                    "failed step={} {body}",
                    if !matched { "livery_readback" } else { "visual_rebuild" }
                )
            }
        }
        VisualKind::Glow => {
            let parts: Vec<String> = readable
                .iter()
                .enumerate()
                .map(|(s, (c, got, matched))| {
                    format!(
                        "{} slot=0x{:08x} before={} item={} readback={} match={}",
                        GLOW_NAMES[s],
                        c.slot,
                        opt_item(c.before),
                        opt_item(c.want),
                        opt_item(*got),
                        matched
                    )
                })
                .collect();
            let body = format!("style={} {} {}", job.value, parts.join("; "), vis);
            if all_match && vis_ok {
                body
            } else {
                format!(
                    "failed step={} {body}",
                    if !all_match { "underglow_readback" } else { "visual_rebuild" }
                )
            }
        }
        VisualKind::Extras => {
            let body = format!(
                "action={} extras=0x{:04x}->0x{:04x} available=0x{:04x} readback=0x{:04x} match={} {}",
                job.extra_action,
                job.extra_before,
                job.extra_expected,
                job.extra_avail,
                extras_read,
                extras_match,
                vis
            );
            if extras_match && vis_ok {
                body
            } else {
                format!(
                    "failed step={} {body}",
                    if !extras_match {
                        "extras_readback"
                    } else {
                        "visual_rebuild"
                    }
                )
            }
        }
    }
}

unsafe fn tick_visual_job() {
    let mut active = VISUAL_JOB.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(job) = active.as_mut() {
        // Mod-item add/remove updates the canonical fitted list on the next
        // game frame; wait at least one tick, then poll until the game's own
        // slot getter (and extra state for Extras) agrees with the request.
        if job.waits == 0 {
            job.waits = 1;
            return;
        }
        let checks_ok = if let Some(v) = current_vehicle() {
            let slots_ok = job
                .checks
                .iter()
                .all(|c| components::slot_item(v, c.slot) == c.want);
            let extras_ok = job.kind != VisualKind::Extras
                || components::read_extra_mask(v).ok() == Some(job.extra_expected);
            slots_ok && extras_ok
        } else {
            true
        };
        if !checks_ok && job.waits < VISUAL_WAIT_TICKS {
            job.waits += 1;
            return;
        }
        let t = job.tool;
        let i = job.value;
        let line = finish_visual_job(job);
        *active = None;
        drop(active);
        log(format!(
            "Vehicles/{t:?} path={} value={i} result={line}",
            path_name(t)
        ));
        return;
    }
    drop(active);
    let next = VISUAL_QUEUE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .pop_front();
    if let Some((t, i)) = next {
        match start_visual_job(t, i) {
            Ok(job) => {
                *VISUAL_JOB.lock().unwrap_or_else(|e| e.into_inner()) = Some(job);
            }
            Err(e) => log(format!(
                "Vehicles/{t:?} path={} value={i} result=failed {e}",
                path_name(t)
            )),
        }
    }
}

fn refresh_extras_capability() {
    let n = EXTRAS_TICK.fetch_add(1, Ordering::AcqRel);
    if n % 4 != 0 {
        return;
    }
    let mask = unsafe {
        match current_vehicle() {
            Some(v) => components::extras_available_mask(v).unwrap_or(u32::MAX),
            None => u32::MAX,
        }
    };
    EXTRAS_HERE.store(mask, Ordering::Release);
}

unsafe fn tick_power_hold() {
    let level = POWER_LEVEL.load(Ordering::Acquire);
    if level == 0 || level > 3 {
        return;
    }
    if let Some(v) = current_vehicle() {
        let mult = POWER_MULTIPLIERS[level as usize];
        let _ = call_native(POWER, &[v[0], v[1], fbits(mult)]);
    }
}

const CLEAR_TASKS: u64 = 0x834CDF67555CB075;

struct DeleteJob {
    v: Ref,
    stage: u8,
    tries: u8,
    next: Instant,
    was_in: bool,
    is_mission: bool,
}
static DELETE_JOB: Mutex<Option<DeleteJob>> = Mutex::new(None);

unsafe fn start_remove_job(v: Ref, is_mission: bool) -> Option<String> {
    let ped = match call_native(NAT_PLAYER_PED_ID, &[]) {
        Some(p) if entity_exists(p) => p,
        _ => return Some("failed step=player_ped_native".into()),
    };
    let was_in = current_vehicle() == Some(v);
    for seat in [-1i64, 0, 1, 2, 3, 4, 5, 6, 7] {
        if let Some(p) = call_native(DRIVER, &[v[0], v[1], seat as u64])
            && entity_exists(p)
        {
            let _ = call_native(CLEAR_TASKS, &[p[0], p[1], 0, 0]);
        }
    }
    let _ = ped;
    let now = Instant::now();
    *DELETE_JOB.lock().unwrap_or_else(|e| e.into_inner()) = Some(DeleteJob {
        v,
        stage: 0,
        tries: 0,
        next: now,
        was_in,
        is_mission,
    });
    None
}

unsafe fn tick_delete_job() {
    let mut line = None;
    {
        let mut guard = DELETE_JOB.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let mut finish = false;
        if let Some(job) = guard.as_mut() {
            if now >= job.next {
                match job.stage {
                    0 => {
                        if job.was_in {
                            if let Some(ped) = call_native(NAT_PLAYER_PED_ID, &[])
                                && entity_exists(ped)
                            {
                                if let Some(off) = call_native(
                                    NAT_GET_OFFSET_FROM_ENTITY_IN_WORLD_COORDS,
                                    &[job.v[0], job.v[1], pack_xy(-2.5, 0.0), fbits(0.0)],
                                ) {
                                    let [x, y, z] = unpack_vec3(off);
                                    if [x, y, z].iter().all(|v| v.is_finite()) {
                                        let _ = call_native(
                                            NAT_SET_ENTITY_COORDS,
                                            &[
                                                ped[0],
                                                ped[1],
                                                pack_xy(x, y),
                                                fbits(z),
                                                0,
                                                0,
                                                0,
                                                0,
                                                0,
                                            ],
                                        );
                                    }
                                }
                            }
                        }
                        job.stage = 1;
                        job.next = now + Duration::from_millis(150);
                    }
                    _ => {
                        let mut target = job.v;
                        let called = call_native(
                            DELETE,
                            &[(&mut target as *mut [u64; 2]) as u64],
                        )
                        .is_some();
                        job.tries = job.tries.saturating_add(1);
                        let exists = entity_exists(job.v);
                        if !exists {
                            line = Some(format!(
                                "Vehicles/Remove path=native:DELETE_VEHICLE value=0 result=deleted called={called} tries={} was_in={} mission_flag={} decision=allow readback=exists:false",
                                job.tries, job.was_in, job.is_mission
                            ));
                            finish = true;
                        } else if job.tries >= 10 {
                            line = Some(format!(
                                "Vehicles/Remove path=native:DELETE_VEHICLE value=0 result=still_exists called={called} tries={} was_in={} mission_flag={} decision=allow readback=exists:true",
                                job.tries, job.was_in, job.is_mission
                            ));
                            finish = true;
                        } else {
                            job.next = now + Duration::from_millis(100);
                        }
                    }
                }
            }
        }
        if finish {
            *guard = None;
        }
    }
    if let Some(line) = line {
        log(line);
    }
}

// Tracker slot approach per VISE (MIT), delayed check approach per Kerosene (MIT).
// Trackers are fitted parts, independent of the theft bit and mission HUD markers.
// The slot query returns the installed item at +0x20 (RVA 0x1244e28).
// Removal matches this same field at 0x3d1e9c5. Never swap a preset.
pub(crate) const TRACKER_SLOT: u64 = 0x8C57_0222;
pub(crate) const TRACKER_SLOT_U32: u32 = 0x8C57_0222;
/// All five tracker tier item hashes (VISE / Kerosene MIT, 1.0.2.1 verified).
pub(crate) const TRACKER_ITEM_HASHES: [u32; 5] = [
    0x8BC8_BE8D,
    0x3A40_2C7E,
    0xBCD8_A25F,
    0x2147_F71C,
    0x6CFD_DD3E,
];
const GET_WANTED: u64 = 0xF674_0262_543A_CD06;

pub(crate) fn is_tracker_item(hash: u32) -> bool {
    TRACKER_ITEM_HASHES.contains(&hash)
}

/// True for the tracker slot hash or any of the five tracker item hashes.
pub(crate) fn is_tracker_part(hash: u32) -> bool {
    hash == TRACKER_SLOT_U32 || is_tracker_item(hash)
}

// Keep the workshop's slot_item sentinel checks, but distinguish a known
// empty slot (0) from an invalid reference or a returned slot key.
fn tracker_readback(item: u32) -> Option<u32> {
    (item != u32::MAX && u64::from(item) != TRACKER_SLOT).then_some(item)
}

// --- Spawn tracker removal job ------------------------------------------------
// Spawned vehicles inherit a factory preset's tracker part in the tracker slot
// (police presets, many high-end cars). Each ModMenu spawn queues one bounded
// job that polls GET_MOD_SLOT(TRACKER) on the script fiber, removes the tracker
// through REMOVE_PART when seen, confirms the slot reads 0, and keeps late looks
// inside a short fixed window to catch trackers fitted during initialization.
const TRACKER_FIRST_DELAY: Duration = Duration::from_millis(150);
const TRACKER_RETRY_DELAY: Duration = Duration::from_millis(250);
const TRACKER_LOOK_OFFSETS: [Duration; 4] = [
    Duration::from_millis(150),
    Duration::from_millis(500),
    Duration::from_millis(1500),
    Duration::from_millis(3000),
];
const TRACKER_HARD_TIMEOUT: Duration = Duration::from_millis(4500);
const TRACKER_MAX_REMOVES: u8 = 4;
const TRACKER_MAX_JOBS: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TrackerProbe {
    Fitted(u32),
    Empty,
    Unavailable,
    NoNative,
    Gone,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TrackerOutcome {
    None,
    Removed,
    Unconfirmed,
    Gone,
}

impl TrackerOutcome {
    fn as_str(self) -> &'static str {
        match self {
            TrackerOutcome::None => "none",
            TrackerOutcome::Removed => "removed",
            TrackerOutcome::Unconfirmed => "unconfirmed",
            TrackerOutcome::Gone => "gone",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum TrackerStep {
    Remove(u32),
    Wait,
    Finish(TrackerOutcome),
}

#[derive(Clone, Copy)]
struct TrackerJob {
    vehicle: Ref,
    model: u64,
    source: &'static str,
    spawned_at: Instant,
    next_at: Instant,
    look_index: usize,
    remove_attempts: u8,
    saw_tracker: bool,
    awaiting_verify: bool,
    last_item: Option<u32>,
    removed_item: Option<u32>,
    checks: u16,
    reason: &'static str,
}

static TRACKER_JOBS: Mutex<Vec<TrackerJob>> = Mutex::new(Vec::new());

fn tracker_job(vehicle: Ref, model: u64, source: &'static str, now: Instant) -> TrackerJob {
    TrackerJob {
        vehicle,
        model,
        source,
        spawned_at: now,
        next_at: now + TRACKER_FIRST_DELAY,
        look_index: 0,
        remove_attempts: 0,
        saw_tracker: false,
        awaiting_verify: false,
        last_item: None,
        removed_item: None,
        checks: 0,
        reason: "pending",
    }
}

/// Queue a bounded tracker-removal job for a vehicle ModMenu just spawned.
/// Safe to call from the script fiber after spawn (only touches job state; all
/// native calls happen later in `tick_tracker_jobs`, outside every lock).
pub(crate) fn queue_tracker_removal(vehicle: Ref, model: u64, source: &'static str) {
    if vehicle == [0, 0] {
        return;
    }
    let job = tracker_job(vehicle, model, source, Instant::now());
    let mut jobs = TRACKER_JOBS.lock().unwrap_or_else(|e| e.into_inner());
    jobs.retain(|old| old.vehicle != vehicle);
    if jobs.len() >= TRACKER_MAX_JOBS {
        jobs.remove(0);
    }
    jobs.push(job);
}

fn tracker_finish(job: &mut TrackerJob, reason: &'static str) -> TrackerStep {
    job.reason = reason;
    let outcome = if !job.awaiting_verify && job.last_item == Some(0) {
        if job.remove_attempts > 0 || job.saw_tracker {
            TrackerOutcome::Removed
        } else {
            TrackerOutcome::None
        }
    } else {
        TrackerOutcome::Unconfirmed
    };
    TrackerStep::Finish(outcome)
}

/// Pure tracker job state machine: given one probe result, decide whether to
/// remove, wait for the next bounded check, or finish with a final outcome.
fn tracker_step(job: &mut TrackerJob, probe: TrackerProbe, now: Instant) -> TrackerStep {
    job.checks = job.checks.saturating_add(1);
    let elapsed = now
        .checked_duration_since(job.spawned_at)
        .unwrap_or_default();
    if probe == TrackerProbe::Gone {
        job.reason = "entity_gone";
        return TrackerStep::Finish(TrackerOutcome::Gone);
    }
    if probe == TrackerProbe::NoNative {
        job.reason = "get_mod_slot_missing";
        return TrackerStep::Finish(TrackerOutcome::Unconfirmed);
    }
    if elapsed >= TRACKER_HARD_TIMEOUT {
        return tracker_finish(job, "timeout");
    }
    match probe {
        TrackerProbe::Fitted(item) => {
            job.saw_tracker = true;
            job.last_item = Some(item);
            job.removed_item.get_or_insert(item);
            if job.remove_attempts >= TRACKER_MAX_REMOVES {
                job.reason = "max_removes";
                return TrackerStep::Finish(TrackerOutcome::Unconfirmed);
            }
            job.remove_attempts += 1;
            job.awaiting_verify = true;
            job.next_at = now + TRACKER_RETRY_DELAY;
            TrackerStep::Remove(item)
        }
        TrackerProbe::Empty => {
            job.last_item = Some(0);
            job.awaiting_verify = false;
            while job.look_index < TRACKER_LOOK_OFFSETS.len() {
                let offset = TRACKER_LOOK_OFFSETS[job.look_index];
                job.look_index += 1;
                if offset > elapsed {
                    job.next_at = job.spawned_at + offset;
                    return TrackerStep::Wait;
                }
            }
            if job.remove_attempts > 0 || job.saw_tracker {
                job.reason = "confirmed_clean";
                TrackerStep::Finish(TrackerOutcome::Removed)
            } else {
                job.reason = "clean_window";
                TrackerStep::Finish(TrackerOutcome::None)
            }
        }
        TrackerProbe::Unavailable => {
            job.last_item = None;
            if job.awaiting_verify {
                if elapsed + TRACKER_RETRY_DELAY < TRACKER_HARD_TIMEOUT {
                    job.next_at = now + TRACKER_RETRY_DELAY;
                    return TrackerStep::Wait;
                }
                job.reason = "readback_unavailable_after_remove";
                return TrackerStep::Finish(TrackerOutcome::Unconfirmed);
            }
            while job.look_index < TRACKER_LOOK_OFFSETS.len() {
                let offset = TRACKER_LOOK_OFFSETS[job.look_index];
                job.look_index += 1;
                if offset > elapsed {
                    job.next_at = job.spawned_at + offset;
                    return TrackerStep::Wait;
                }
            }
            let reason = if job.remove_attempts > 0 {
                "readback_unavailable_after_remove"
            } else {
                "readback_unavailable"
            };
            job.reason = reason;
            TrackerStep::Finish(TrackerOutcome::Unconfirmed)
        }
        TrackerProbe::NoNative | TrackerProbe::Gone => unreachable!(),
    }
}

impl TrackerJob {
    fn line(&self, outcome: TrackerOutcome) -> String {
        let item = self
            .removed_item
            .map_or_else(|| "none".into(), |h| format!("0x{h:08x}"));
        let last = match self.last_item {
            None => "unknown".into(),
            Some(0) => "none".into(),
            Some(h) => format!("0x{h:08x}"),
        };
        format!(
            "Vehicles/Tracker {} source={} model=0x{:016x} entity=0x{:x}:0x{:x} item={} last_item={} removes={} checks={} reason={}",
            outcome.as_str(),
            self.source,
            self.model,
            self.vehicle[0],
            self.vehicle[1],
            item,
            last,
            self.remove_attempts,
            self.checks,
            self.reason,
        )
    }

    fn finish_line(&mut self, outcome: TrackerOutcome) -> String {
        self.line(outcome)
    }
}

unsafe fn probe_tracker_slot(vehicle: Ref) -> TrackerProbe {
    if !entity_exists(vehicle) {
        return TrackerProbe::Gone;
    }
    if !native_exists(components::GET_MOD_SLOT) {
        return TrackerProbe::NoNative;
    }
    match call_native(
        components::GET_MOD_SLOT,
        &[vehicle[0], vehicle[1], TRACKER_SLOT],
    ) {
        Some(r) => match tracker_readback(r[0] as u32) {
            Some(0) => TrackerProbe::Empty,
            Some(item) => TrackerProbe::Fitted(item),
            None => TrackerProbe::Unavailable,
        },
        None => TrackerProbe::Unavailable,
    }
}

/// Strip the fitted tracker item, all known tracker tier hashes, and the tracker
/// slot hash via REMOVE_PART (the same call set VISE/Kerosene use). Only tracker
/// parts are touched; stolen/wanted flags are never modified here.
unsafe fn remove_tracker_parts(vehicle: Ref, seen: Option<u32>) -> bool {
    if !entity_exists(vehicle) || !native_exists(components::REMOVE_PART) {
        return false;
    }
    let mut targets: Vec<u32> = Vec::with_capacity(TRACKER_ITEM_HASHES.len() + 2);
    if let Some(item) = seen.filter(|&h| h != 0 && h != u32::MAX) {
        targets.push(item);
    }
    for hash in TRACKER_ITEM_HASHES {
        if !targets.contains(&hash) {
            targets.push(hash);
        }
    }
    if !targets.contains(&TRACKER_SLOT_U32) {
        targets.push(TRACKER_SLOT_U32);
    }
    let mut ok = false;
    for item in targets {
        if call_native(
            components::REMOVE_PART,
            &[vehicle[0], vehicle[1], u64::from(item)],
        )
        .is_some()
        {
            ok = true;
        }
    }
    ok
}

// One bounded step per job per fiber tick. No mutex is held across native calls.
unsafe fn tick_tracker_jobs() {
    let now = Instant::now();
    let jobs = {
        let mut guard = TRACKER_JOBS.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_empty() {
            return;
        }
        std::mem::take(&mut *guard)
    };
    let mut kept = Vec::new();
    let mut lines = Vec::new();
    for mut job in jobs {
        if now < job.next_at {
            kept.push(job);
            continue;
        }
        let probe = probe_tracker_slot(job.vehicle);
        match tracker_step(&mut job, probe, now) {
            TrackerStep::Wait => kept.push(job),
            TrackerStep::Remove(item) => {
                if native_exists(components::REMOVE_PART) {
                    let _ = remove_tracker_parts(job.vehicle, Some(item));
                    kept.push(job);
                } else {
                    job.reason = "remove_part_missing";
                    lines.push(job.finish_line(TrackerOutcome::Unconfirmed));
                }
            }
            TrackerStep::Finish(outcome) => lines.push(job.finish_line(outcome)),
        }
    }
    if !kept.is_empty() {
        let mut guard = TRACKER_JOBS.lock().unwrap_or_else(|e| e.into_inner());
        kept.append(&mut guard);
        *guard = kept;
    }
    for line in lines {
        log(line);
    }
}

#[derive(Clone, Copy, Default)]
struct TheftState {
    stolen: Option<bool>,
    tracker: Option<u32>,
    wanted: Option<u32>,
}

impl TheftState {
    fn theft_evidence(self) -> bool {
        self.stolen == Some(true) || self.tracker.is_some_and(|item| item != 0)
    }

    fn result(self, after: Self) -> &'static str {
        if after.stolen != Some(false) || after.tracker != Some(0) {
            "partial"
        } else if !self.theft_evidence() {
            if self.stolen == Some(false) && self.tracker == Some(0) {
                "already_clean"
            } else {
                "partial"
            }
        } else if after.wanted == Some(0) {
            "ok"
        } else {
            "partial"
        }
    }

    unsafe fn read(vehicle: Ref, ped: Ref) -> Self {
        let mut state = Self::default();
        if entity_exists(vehicle) {
            state.stolen = call_native(IS_STOLEN, &vehicle).map(|r| r[0] as u8 != 0);
            if native_exists(components::GET_MOD_SLOT) {
                state.tracker = call_native(
                    components::GET_MOD_SLOT,
                    &[vehicle[0], vehicle[1], TRACKER_SLOT],
                ).and_then(|r| tracker_readback(r[0] as u32));
            }
        }
        // GET_PLAYER_WANTED_LEVEL resolves the two-cell ped at 0x3e885d8.
        // Player's UI value can echo a pending request before it runs.
        if native_exists(GET_WANTED) && call_native(NAT_PLAYER_PED_ID, &[]) == Some(ped) {
            state.wanted = call_native(GET_WANTED, &ped).map(|r| r[0] as u32).filter(|&v| v <= 6);
        }
        state
    }
}

struct CleanJob {
    vehicle: Ref,
    ped: Ref,
    before: TheftState,
    check_at: Instant,
    remove_called: bool,
    wanted_requested: bool,
}

static CLEAN_JOBS: Mutex<Vec<CleanJob>> = Mutex::new(Vec::new());
static CLEAN_STATUS: Mutex<Option<(Instant, &'static str)>> = Mutex::new(None);

fn clean_status(message: &'static str) {
    *CLEAN_STATUS.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), message));
}

// No static description above the row (user rule); only the short result after pressing.
pub fn clean_subtitle() -> Option<&'static str> {
    CLEAN_STATUS.lock().unwrap_or_else(|e| e.into_inner())
        .filter(|(at, _)| at.elapsed() < Duration::from_secs(6))
        .map(|(_, message)| message)
}

fn tracker_text(item: Option<u32>) -> String {
    match item {
        None => "unknown".into(),
        Some(0) => "none".into(),
        Some(hash) => format!("{hash:#010x}"),
    }
}

impl CleanJob {
    fn line(&self, after: TheftState) -> String {
        let b = self.before;
        let value = |x: Option<u32>| x.map_or_else(|| "unknown".into(), |n| n.to_string());
        format!(
            "vehicles: clean_stolen stolen={}->{} tracker={}->{} wanted={}->{} result={} path=stolen_flag+tracker_slot+player remove_called={} wanted_requested={}",
            value(b.stolen.map(u32::from)), value(after.stolen.map(u32::from)),
            tracker_text(b.tracker), tracker_text(after.tracker),
            value(b.wanted), value(after.wanted), b.result(after),
            self.remove_called, self.wanted_requested,
        )
    }
}

unsafe fn start_clean() {
    let (Some(vehicle), Some(ped)) = (current_vehicle(), call_native(NAT_PLAYER_PED_ID, &[])) else {
        clean_status("Get in a vehicle first");
        log("vehicles: clean_stolen stolen=unknown->unknown tracker=unknown->unknown wanted=unknown->unknown result=no_vehicle path=current_vehicle");
        return;
    };
    let before = TheftState::read(vehicle, ped);
    let _ = call_native(STOLEN, &[vehicle[0], vehicle[1], 0]);
    let remove_called = before.tracker.is_some_and(|item| {
        item != 0 && native_exists(components::REMOVE_PART)
            && call_native(components::REMOVE_PART, &[vehicle[0], vehicle[1], u64::from(item)]).is_some()
    });
    // Player exposes one combined heat/wanted clear, not a per-crime edit.
    // Avoid clearing unrelated stars when there is no evidence on this car.
    let wanted_requested = before.theft_evidence() && crate::player::can_wanted();
    if wanted_requested {
        crate::player::set_wanted_level(0);
    }
    // Let Player consume the queue and the vehicle finish its part update.
    // The follow-up is read-only and always refers to the original handles.
    CLEAN_JOBS.lock().unwrap_or_else(|e| e.into_inner()).push(CleanJob {
        vehicle, ped, before, remove_called, wanted_requested,
        check_at: Instant::now() + Duration::from_millis(1500),
    });
}

unsafe fn check_clean_jobs() {
    let now = Instant::now();
    CLEAN_JOBS.lock().unwrap_or_else(|e| e.into_inner()).retain(|job| {
        if now < job.check_at {
            return true;
        }
        let after = TheftState::read(job.vehicle, job.ped);
        clean_status(match job.before.result(after) {
            "ok" => "Vehicle cleaned",
            "already_clean" => "Vehicle already clean",
            _ if after.tracker != Some(0) => "Tracker removal unconfirmed",
            _ => "Vehicle cleanup incomplete",
        });
        log(job.line(after));
        false
    });
}

unsafe fn run(t: Tool, i: usize) -> Option<String> {
    if t == SpawnMax {
        SPAWN_POWER.store(i != 0, Ordering::Release);
        return Some("spawn preference set".into());
    }
    // Boost and Horn work (or arm) on foot too; they do not require a vehicle.
    if t == Boost {
        let strength = boost_strength(i);
        BOOST_STRENGTH.store(strength, Ordering::Release);
        return Some(format!("strength +{strength} m/s, honk to boost"));
    }
    if t == Horn {
        return run_horn();
    }
    if t == Route && i == 0 {
        let mut trip = TRIP.lock().unwrap_or_else(|e| e.into_inner());
        let Some((ped, _vehicle)) = *trip else {
            return Some("no matching route".into());
        };
        if call_native(CLEAR, &[ped[0], ped[1], 0, 0]).is_none() {
            return Some("failed step=clear_tasks_native".into());
        }
        *trip = None;
        return Some("clear tasks called".into());
    }
    let v = if t == Explode {
        let last = match call_native(NAT_GET_PLAYERS_LAST_VEHICLE, &[]) {
            Some(last) => last,
            None => return Some("failed step=last_vehicle_native".into()),
        };
        if !entity_exists(last) {
            return Some("failed step=last_vehicle_missing".into());
        }
        last
    } else {
        match current_vehicle() {
            Some(v) => v,
            None => return Some("failed step=current_vehicle".into()),
        }
    };
    let yes = i as u64;
    let (hash, arg) = match t {
        Route => {
            let ped = match call_native(NAT_PLAYER_PED_ID, &[]) {
                Some(p) => p,
                None => return Some("failed step=player_ped_native".into()),
            };
            if !entity_exists(ped) {
                return Some("failed step=player_ped_missing".into());
            }
            let driver = match call_native(DRIVER, &[v[0], v[1], u64::MAX]) {
                Some(d) => d,
                None => return Some("failed step=driver_native".into()),
            };
            if driver != ped {
                return Some("driver required".into());
            }
            let mut trip = TRIP.lock().unwrap();
            let active = match call_native(WAYPOINT, &[]) {
                Some(r) => r[0] as u8,
                None => return Some("failed step=waypoint_native".into()),
            };
            if active != 1 {
                return Some("set a waypoint first".into());
            }
            let point = match call_native(DESTINATION, &[]) {
                Some(r) => unpack_vec3(r),
                None => return Some("failed step=destination_native".into()),
            };
            if !valid_waypoint(point) {
                return Some(format!("failed step=waypoint_invalid point={point:?}"));
            }
            return match components::drive(ped, v, point, [0., 10., 18., 30.][i]) {
                Ok(detail) => {
                    *trip = Some((ped, v));
                    Some(format!("route requested to {point:?} {detail}"))
                }
                Err(e) => Some(format!("failed {e}")),
            };
        }
        Belt | Bike => {
            let p = call_native(NAT_PLAYER_PED_ID, &[])?;
            if !entity_exists(p) {
                return None;
            }
            if t == Bike {
                call_native(KNOCK, &[p[0], p[1], yes])?;
                return Some("called".into());
            }
            call_native(CONFIG, &[p[0], p[1], 32, 1 - yes])?;
            return Some(format!(
                "flag32={}",
                call_native(GET_CONFIG, &[p[0], p[1], 32])?[0] as u8
            ));
        }
        Primary | Secondary | Glow | Livery | Extras => {
            return Some("failed step=visual_tool_requires_queue".into());
        }
        Max => {
            let mult = MAX_PERF_POWER_MULT;
            let power_called = call_native(POWER, &[v[0], v[1], fbits(mult)]).is_some();
            let power_rb = components::power_readback(v);
            let speed_supported = native_exists(MAX_SPEED);
            let speed_called = speed_supported
                && call_native(MAX_SPEED, &[v[0], v[1], fbits(MAX_PERF_SPEED_MPS)]).is_some();
            let health_bits = fbits(1.0);
            let mut health_called = 0u8;
            for hash in [
                NAT_SET_VEHICLE_ENGINE_HEALTH,
                NAT_SET_VEHICLE_BODY_HEALTH,
                NAT_SET_VEHICLE_PETROL_TANK_HEALTH,
            ] {
                if call_native(hash, &[v[0], v[1], health_bits]).is_some() {
                    health_called += 1;
                }
            }
            let (engine_rb, body_rb, petrol_rb) = (
                max_health(v, NAT_GET_VEHICLE_ENGINE_HEALTH),
                max_health(v, NAT_GET_VEHICLE_BODY_HEALTH),
                max_health(v, NAT_GET_VEHICLE_PETROL_TANK_HEALTH),
            );
            let power_detail = match power_rb {
                Ok(rb) => format!(
                    "readback={rb:.3} match={}",
                    (rb - mult).abs() <= 0.01
                ),
                Err(e) => format!("readback=failed({e}) match=unknown"),
            };
            let speed_detail = if !speed_supported {
                "max_speed=missing".to_string()
            } else {
                format!(
                    "max_speed_called={speed_called} requested={MAX_PERF_SPEED_MPS:.2}"
                )
            };
            let health_detail = format!(
                "health_called={health_called}/3 health_readback={}/{}/{}",
                max_fmt(engine_rb),
                max_fmt(body_rb),
                max_fmt(petrol_rb)
            );
            let body = format!(
                "native=SET_VEHICLE_CHEAT_POWER_INCREASE requested={mult:.2} called={power_called} {power_detail}; {speed_detail}; {health_detail}"
            );
            let step = if !power_called {
                Some("power_native")
            } else if speed_supported && !speed_called {
                Some("max_speed_native")
            } else if health_called != 3 {
                Some("health_native")
            } else {
                None
            };
            return Some(match step {
                Some(step) => format!("failed step={step} {body}"),
                None => format!("ok {body}"),
            });
        }
        Remove => {
            let is_mission = call_native(MISSION, &v).is_some_and(|r| r[0] as u8 != 0);
            let blocked = mission_vehicle_blocked(&v, is_mission);
            if blocked {
                return Some(format!(
                    "mission vehicle skipped mission_flag={is_mission} decision=block"
                ));
            }
            return match start_remove_job(v, is_mission) {
                Some(e) => Some(e),
                None => None,
            };
        }
        Explode => {
            let is_mission = call_native(MISSION, &v).is_some_and(|r| r[0] as u8 != 0);
            let blocked = mission_vehicle_blocked(&v, is_mission);
            if blocked {
                return Some(format!(
                    "mission vehicle skipped mission_flag={is_mission} decision=block"
                ));
            }
            let ped = call_native(NAT_PLAYER_PED_ID, &[])?;
            if !entity_exists(ped)
                || call_native(NAT_IS_PED_IN_ANY_VEHICLE, &[ped[0], ped[1], 0, 0, 0])?[0] as u8 != 0
            {
                return Some(format!(
                    "requires player on foot mission_flag={is_mission} decision=allow"
                ));
            }
            let called = call_native(EXPLODE, &[v[0], v[1], 1, 0, 0, 0]).is_some();
            return Some(format!(
                "called={called} native=EXPLODE_VEHICLE(0x13A896288A231261) mission_flag={is_mission} decision=allow readback=exists:{}",
                entity_exists(v)
            ));
        }
        Tyres => (NAT_SET_VEHICLE_TYRES_CAN_BURST, 1 - yes),
        Theft => return None, // handled by the deferred clean job
        Claim => (OWNED, 1),
        Wanted => (INFLUENCE, yes),
        Limit => (MAX_SPEED, fbits([0., 50., 80., 120., 200.][i] / 3.6)),
        Power => {
            let idx = i.min(3);
            let mult = POWER_MULTIPLIERS[idx];
            POWER_LEVEL.store(idx as u32, Ordering::Release);
            let called = call_native(POWER, &[v[0], v[1], fbits(mult)]).is_some();
            let mode = if idx == 0 { "stock_reset" } else { "held_per_tick" };
            return Some(match components::power_readback(v) {
                Ok(rb) => format!(
                    "native=SET_VEHICLE_CHEAT_POWER_INCREASE requested={mult:.2} mode={mode} called={called} readback={rb:.3} match={}",
                    called && (rb - mult).abs() <= 0.01
                ),
                Err(e) => format!(
                    "native=SET_VEHICLE_CHEAT_POWER_INCREASE requested={mult:.2} mode={mode} called={called} readback=failed({e})"
                ),
            });
        }
        Cabin => {
            let on = i != 0;
            let called = call_native(LIGHT, &[v[0], v[1], u64::from(on)]).is_some();
            if !called {
                return Some(
                    "failed step=interiorlight_native native=SET_VEHICLE_INTERIORLIGHT(0x0A0EB658A09199B2)"
                        .into(),
                );
            }
            let state = components::interior_light_state(v);
            let visual = components::visual_rebuild(v);
            let vis_ok = visual.is_ok();
            let vis = match visual {
                Ok(detail) => detail,
                Err(e) => format!("visual_failed({e})"),
            };
            let state_ok = state.as_ref().is_ok_and(|&got| got == on);
            let body = match state {
                Ok(got) => format!(
                    "native=SET_VEHICLE_INTERIORLIGHT(0x0A0EB658A09199B2) on={on} called=true event=0xbd3f844b readback={got} match={} {vis}",
                    got == on
                ),
                Err(e) => format!(
                    "native=SET_VEHICLE_INTERIORLIGHT(0x0A0EB658A09199B2) on={on} called=true event=0xbd3f844b readback=failed({e}) {vis}"
                ),
            };
            return Some(if state_ok && vis_ok {
                body
            } else {
                format!(
                    "failed step={} {body}",
                    if !state_ok {
                        "cabin_readback"
                    } else {
                        "visual_rebuild"
                    }
                )
            });
        }
        Dirt => {
            let level = 1.0f32;
            let called = call_native(
                NAT_SET_VEHICLE_DIRT_LEVEL,
                &[v[0], v[1], fbits(level)],
            )
            .is_some();
            let readback = components::dirt_readback(v);
            return Some(match (called, readback) {
                (false, _) => format!(
                    "path=native:SET_VEHICLE_DIRT_LEVEL(0x116EA2F58A73CB9F) requested={level:.3} native=failed readback=n/a"
                ),
                (true, Ok(rb)) => format!(
                    "path=native:SET_VEHICLE_DIRT_LEVEL(0x116EA2F58A73CB9F) requested={level:.3} native=ok readback={rb:.3}"
                ),
                (true, Err(e)) => format!(
                    "path=native:SET_VEHICLE_DIRT_LEVEL(0x116EA2F58A73CB9F) requested={level:.3} native=ok readback=unavailable({e})"
                ),
            });
        }
        Inspect | Save => return None,
        _ => {
            return Some(match components::apply(t, v, i, [0, 0, 0]) {
                Ok(detail) => detail,
                Err(e) => format!("failed {e}"),
            });
        }
    };
    call_native(hash, &[v[0], v[1], arg])?;
    let getter = match t {
        Tyres => NAT_GET_VEHICLE_TYRES_CAN_BURST,
        Claim | Wanted => {
            // No script getter native exists in this build for these two
            // flags. Read the raw extension flags word the setters update;
            // never infer an effect from a successful call.
            let field = components::entity_id(v)
                .and_then(|id| ext_flags(id));
            return Some(match (t, field) {
                (Claim, Some(flags)) => format!(
                    "readback=unavailable(no getter native) field_e0=0x{flags:x} bit1={}",
                    u8::from(flags & 2 != 0)
                ),
                (Wanted, Some(flags)) => format!(
                    "readback=unavailable(no getter native) field_e0=0x{flags:x} bit6={}",
                    u8::from(flags & 0x40 != 0)
                ),
                _ => "readback=unavailable(no getter native)".into(),
            });
        }
        _ => return Some("called".into()),
    };
    Some(format!("readback={}", call_native(getter, &v)?[0] as u32))
}

#[derive(Default)]
struct Holds {
    active: u32,
    last: [Option<Instant>; 3],
    phase: usize,
}
static HOLDS: Mutex<Holds> = Mutex::new(Holds {
    active: 0,
    last: [None; 3],
    phase: 0,
});
pub(super) unsafe fn tick() {
    owner::tick();
    tick_tracker_jobs();
    tick_delete_job();
    check_clean_jobs();
    tick_power_hold();
    refresh_extras_capability();
    let mut state = HOLDS.lock().unwrap();
    let requests = std::mem::take(&mut *REQUESTS.lock().unwrap());
    let now = Instant::now();
    let held = [Rainbow, Horn, Endless];
    for (t, i) in requests {
        if t == Theft {
            start_clean();
            continue;
        }
        if visual_kind(t).is_some() {
            VISUAL_QUEUE
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push_back((t, i));
            continue;
        }
        if t == Remove {
            let Some(v) = current_vehicle() else {
                log(format!(
                    "Vehicles/Remove path=native:DELETE_VEHICLE value={i} result=failed step=current_vehicle"
                ));
                continue;
            };
            let is_mission = call_native(MISSION, &v).is_some_and(|r| r[0] as u8 != 0);
            if mission_vehicle_blocked(&v, is_mission) {
                log(format!(
                    "Vehicles/Remove path=native:DELETE_VEHICLE value={i} result=mission vehicle skipped mission_flag={is_mission} decision=block"
                ));
                continue;
            }
            if let Some(e) = start_remove_job(v, is_mission) {
                log(format!(
                    "Vehicles/Remove path=native:DELETE_VEHICLE value={i} result=failed {e} mission_flag={is_mission} decision=allow"
                ));
            }
            continue;
        }
        let result = if let Some(slot) = held.iter().position(|&x| x == t) {
            state.last[slot] = Some(now);
            if i == 0 {
                state.active &= !(1 << slot);
                if t == Horn {
                    HORN_DOWN.store(false, Ordering::Release);
                }
                Some("stopped".into())
            } else {
                state.active |= 1 << slot;
                run(t, i).or_else(|| {
                    Some(if t == Horn {
                        "armed (honk in a vehicle to boost)".into()
                    } else {
                        "waiting for compatible vehicle".into()
                    })
                })
            }
        } else {
            run(t, i)
        };
        let path = path_name(t);
        log(format!(
            "Vehicles/{t:?} path={path} value={i} result={}",
            result.as_deref().unwrap_or("failed or unavailable")
        ));
    }
    for (slot, t) in held.into_iter().enumerate() {
        if state.active & (1 << slot) == 0
            || state.last[slot].is_some_and(|last| {
                now.duration_since(last) < Duration::from_millis([220, 80, 1500][slot])
            })
        {
            continue;
        }
        state.last[slot] = Some(now);
        if t == Rainbow {
            state.phase = (state.phase + 1) % 9;
        }
        let result = run(t, if t == Rainbow { state.phase } else { 1 });
        if t == Horn {
            // Held Horn polling only reports a fire or error, never no-ops.
            if let Some(msg) = result {
                log(format!(
                    "Vehicles/Horn path={} value=1 result={msg}",
                    path_name(t)
                ));
            }
        }
    }
    drop(state);
    tick_visual_job();
}

#[test]
fn clean_vehicle_requires_evidence_and_checks_all_three_results() {
    assert_eq!(tracker_readback(u32::MAX), None);
    assert_eq!(tracker_readback(TRACKER_SLOT as u32), None);
    assert_eq!(tracker_readback(0), Some(0));
    assert_eq!(tracker_readback(0x3a402c7e), Some(0x3a402c7e));
    let clean = TheftState { stolen: Some(false), tracker: Some(0), wanted: Some(0) };
    let tracked = TheftState { tracker: Some(0x3a402c7e), wanted: Some(3), ..clean };
    assert!(tracked.theft_evidence());
    assert!(TheftState { stolen: Some(true), ..clean }.theft_evidence());
    assert!(!clean.theft_evidence());
    assert!(!TheftState::default().theft_evidence());
    assert_eq!(clean.result(clean), "already_clean");
    assert_eq!(tracked.result(clean), "ok");
    for failed in [
        TheftState { tracker: None, ..clean },
        TheftState { tracker: tracked.tracker, ..clean },
        TheftState { stolen: Some(true), ..clean },
        TheftState { wanted: Some(1), ..clean },
        TheftState { wanted: None, ..clean },
    ] {
        assert_eq!(tracked.result(failed), "partial");
    }
    let job = CleanJob {
        vehicle: [1, 0], ped: [2, 0], before: tracked, check_at: Instant::now(),
        remove_called: true, wanted_requested: true,
    };
    assert!(job.line(clean).starts_with(
        "vehicles: clean_stolen stolen=0->0 tracker=0x3a402c7e->none wanted=3->0 result=ok "
    ));
}

#[test]
fn visual_tools_use_deferred_job_and_power_levels_match_labels() {
    assert_eq!(visual_kind(Primary), Some(VisualKind::Paint));
    assert_eq!(visual_kind(Secondary), Some(VisualKind::Paint));
    assert_eq!(visual_kind(Glow), Some(VisualKind::Glow));
    assert_eq!(visual_kind(Livery), Some(VisualKind::Livery));
    assert_eq!(visual_kind(Extras), Some(VisualKind::Extras));
    for t in [Max, Tank, Endless, Power, Boost, Horn, Drift, Limit, Cabin, Dirt, Tyres, Belt, Bike, Route] {
        assert_eq!(visual_kind(t), None, "{t:?}");
    }
    assert_eq!(POWER_MULTIPLIERS, [1.0, 1.25, 1.5, 2.0]);
    assert_eq!(Power.text(0), "Normal");
    assert_eq!(Power.text(3), "200%");
}

#[test]
fn max_performance_is_native_only_and_never_uses_suspension_slot() {
    assert_eq!(
        path_name(Max),
        "native:SET_VEHICLE_CHEAT_POWER_INCREASE+SET_VEHICLE_MAX_SPEED+health"
    );
    let natives = Max.natives();
    assert!(natives.contains(&POWER));
    assert!(natives.contains(&MAX_SPEED));
    assert!(natives.contains(&NAT_SET_VEHICLE_ENGINE_HEALTH));
    assert!(natives.contains(&NAT_SET_VEHICLE_BODY_HEALTH));
    assert!(natives.contains(&NAT_SET_VEHICLE_PETROL_TANK_HEALTH));
    assert!(!natives.contains(&0xE6DE_018F));
    assert_eq!(visual_kind(Max), None);
    assert!(components::supported(Max));
    assert_eq!(MAX_PERF_POWER_MULT, 2.0);
    assert!((10.0..=120.0).contains(&MAX_PERF_SPEED_MPS));
}

#[test]
fn boost_strengths_are_validated_and_boost_clamps_below_ninety() {
    assert_eq!(boost_strength(0), 10);
    assert_eq!(boost_strength(1), 20);
    assert_eq!(boost_strength(2), 30);
    assert_eq!(boost_strength(3), 10);
    assert_eq!(boost_strength(usize::MAX), 10);
    assert_eq!(boost_target(10.0, 20), Some(30.0));
    assert_eq!(boost_target(75.0, 30), Some(90.0));
    assert_eq!(boost_target(89.9, 30), Some(90.0));
    assert_eq!(boost_target(90.0, 10), None);
    assert_eq!(boost_target(-1.0, 10), None);
    assert_eq!(boost_target(f32::NAN, 10), None);
    assert!(!horn_fires(false, false));
    assert!(horn_fires(false, true));
    assert!(!horn_fires(true, true));
    assert!(!horn_fires(true, false));
}

#[test]
fn route_requires_finite_destination() {
    assert!(valid_waypoint([1., -5., 0.]));
    for point in [
        [0.; 3],
        [f32::NAN, 1., 2.],
        [1., 2., f32::INFINITY],
        [1., 50001., 3.],
    ] {
        assert!(!valid_waypoint(point));
    }
}
#[test]
fn menu_spawned_handles_and_mission_flag_do_not_block_actions() {
    let tracked = [0x1234_5678_9abc_def0, 0x0fed_cba9_8765_4321];
    let story = [0x0bad_f00d_dead_beef, 0x0011_2233_4455_6677];
    record_spawned(tracked);
    assert!(is_menu_spawned(&tracked));
    assert!(!is_menu_spawned(&story));
    // The mission-entity flag cannot tell a mission car from an ordinary
    // story/personal vehicle in 1.0.2.1, so it never blocks the action.
    for (v, flag) in [(tracked, true), (tracked, false), (story, true), (story, false)] {
        assert!(!mission_vehicle_blocked(&v, flag));
    }
}

#[test]
fn tracker_job_removes_tracker_and_confirms_over_bounded_window() {
    let base = Instant::now();
    let at = |ms| base + Duration::from_millis(ms);
    let mut job = tracker_job([0x11, 0x22], 0xB6D4_DCD1_E5AC_CBE0, "vehicles", base);
    assert_eq!(
        tracker_step(&mut job, TrackerProbe::Fitted(0x3A40_2C7E), at(150)),
        TrackerStep::Remove(0x3A40_2C7E)
    );
    assert_eq!(job.remove_attempts, 1);
    assert!(job.awaiting_verify);
    assert!(job.saw_tracker);
    // After removal the readback confirms empty, then late looks stay inside the window.
    assert_eq!(tracker_step(&mut job, TrackerProbe::Empty, at(400)), TrackerStep::Wait);
    assert_eq!(job.next_at, at(500));
    assert_eq!(tracker_step(&mut job, TrackerProbe::Empty, at(500)), TrackerStep::Wait);
    assert_eq!(job.next_at, at(1500));
    assert_eq!(tracker_step(&mut job, TrackerProbe::Empty, at(1500)), TrackerStep::Wait);
    assert_eq!(job.next_at, at(3000));
    assert_eq!(
        tracker_step(&mut job, TrackerProbe::Empty, at(3000)),
        TrackerStep::Finish(TrackerOutcome::Removed)
    );
    assert_eq!(job.reason, "confirmed_clean");
    assert_eq!(job.checks, 5);
    let line = job.line(TrackerOutcome::Removed);
    assert!(line.starts_with("Vehicles/Tracker removed source=vehicles model=0x"));
    assert!(line.contains("entity=0x11:0x22"));
    assert!(line.contains("item=0x3a402c7e"));
    assert!(line.contains("last_item=none"));
    assert!(line.contains("removes=1"));
    assert!(line.contains("checks=5"));
}

#[test]
fn tracker_job_reports_none_when_clean_across_window_and_catches_late_fit() {
    let base = Instant::now();
    let at = |ms| base + Duration::from_millis(ms);
    let mut clean = tracker_job([1, 2], 0xABCD, "saved", base);
    assert_eq!(tracker_step(&mut clean, TrackerProbe::Empty, at(150)), TrackerStep::Wait);
    assert_eq!(tracker_step(&mut clean, TrackerProbe::Empty, at(500)), TrackerStep::Wait);
    assert_eq!(tracker_step(&mut clean, TrackerProbe::Empty, at(1500)), TrackerStep::Wait);
    assert_eq!(
        tracker_step(&mut clean, TrackerProbe::Empty, at(3000)),
        TrackerStep::Finish(TrackerOutcome::None)
    );
    assert_eq!(clean.reason, "clean_window");
    assert!(!clean.saw_tracker);
    assert!(clean.line(TrackerOutcome::None).starts_with("Vehicles/Tracker none "));

    let mut late = tracker_job([3, 4], 0x1234, "sandbox", base);
    assert_eq!(tracker_step(&mut late, TrackerProbe::Empty, at(150)), TrackerStep::Wait);
    assert_eq!(tracker_step(&mut late, TrackerProbe::Empty, at(500)), TrackerStep::Wait);
    assert_eq!(tracker_step(&mut late, TrackerProbe::Empty, at(1500)), TrackerStep::Wait);
    assert_eq!(
        tracker_step(&mut late, TrackerProbe::Fitted(0x8BC8_BE8D), at(3000)),
        TrackerStep::Remove(0x8BC8_BE8D)
    );
    assert_eq!(late.next_at, at(3250));
    assert_eq!(
        tracker_step(&mut late, TrackerProbe::Empty, at(3250)),
        TrackerStep::Finish(TrackerOutcome::Removed)
    );
}

#[test]
fn tracker_job_retries_are_bounded_and_unconfirmed_outcomes_are_clear() {
    let base = Instant::now();
    let at = |ms| base + Duration::from_millis(ms);
    let mut stuck = tracker_job([5, 6], 0x55, "vehicles", base);
    for attempt in 1..=4u8 {
        let ms = 150 + u64::from(attempt - 1) * 250;
        assert_eq!(
            tracker_step(&mut stuck, TrackerProbe::Fitted(0xBCD8_A25F), at(ms)),
            TrackerStep::Remove(0xBCD8_A25F)
        );
        assert_eq!(stuck.remove_attempts, attempt);
    }
    assert_eq!(
        tracker_step(&mut stuck, TrackerProbe::Fitted(0xBCD8_A25F), at(1150)),
        TrackerStep::Finish(TrackerOutcome::Unconfirmed)
    );
    assert_eq!(stuck.reason, "max_removes");
    assert!(stuck.line(TrackerOutcome::Unconfirmed).starts_with("Vehicles/Tracker unconfirmed "));

    let mut gone = tracker_job([7, 8], 0x77, "preview", base);
    assert_eq!(
        tracker_step(&mut gone, TrackerProbe::Gone, at(150)),
        TrackerStep::Finish(TrackerOutcome::Gone)
    );
    assert_eq!(gone.reason, "entity_gone");

    let mut no_native = tracker_job([9, 10], 0x99, "vehicles", base);
    assert_eq!(
        tracker_step(&mut no_native, TrackerProbe::NoNative, at(150)),
        TrackerStep::Finish(TrackerOutcome::Unconfirmed)
    );
    assert_eq!(no_native.reason, "get_mod_slot_missing");

    let mut unavailable = tracker_job([11, 12], 0xAA, "vehicles", base);
    assert_eq!(tracker_step(&mut unavailable, TrackerProbe::Unavailable, at(150)), TrackerStep::Wait);
    assert_eq!(tracker_step(&mut unavailable, TrackerProbe::Unavailable, at(500)), TrackerStep::Wait);
    assert_eq!(tracker_step(&mut unavailable, TrackerProbe::Unavailable, at(1500)), TrackerStep::Wait);
    assert_eq!(
        tracker_step(&mut unavailable, TrackerProbe::Unavailable, at(3000)),
        TrackerStep::Finish(TrackerOutcome::Unconfirmed)
    );
    assert_eq!(unavailable.reason, "readback_unavailable");
}

#[test]
fn tracker_job_hard_timeout_and_tracker_hashes_are_bounded() {
    let base = Instant::now();
    let at = |ms| base + Duration::from_millis(ms);
    let mut job = tracker_job([13, 14], 0xBB, "vehicles", base);
    assert_eq!(
        tracker_step(&mut job, TrackerProbe::Fitted(0x3A40_2C7E), at(150)),
        TrackerStep::Remove(0x3A40_2C7E)
    );
    assert_eq!(
        tracker_step(&mut job, TrackerProbe::Empty, at(4600)),
        TrackerStep::Finish(TrackerOutcome::Unconfirmed)
    );
    assert_eq!(job.reason, "timeout");

    for hash in [
        0x8BC8_BE8D,
        0x3A40_2C7E,
        0xBCD8_A25F,
        0x2147_F71C,
        0x6CFD_DD3E,
    ] {
        assert!(is_tracker_item(hash));
        assert!(is_tracker_part(hash));
    }
    assert!(is_tracker_part(TRACKER_SLOT_U32));
    assert!(!is_tracker_item(TRACKER_SLOT_U32));
    assert!(!is_tracker_part(0x1234_5678));
}

#[test]
fn underglow_tables_have_eleven_distinct_styles_per_slot() {
    use std::collections::HashSet;
    assert_eq!(components::UNDERGLOW_SLOTS.len(), 3);
    assert_eq!(components::UNDERGLOW_PARTS.len(), 3);
    for row in components::UNDERGLOW_PARTS {
        assert_eq!(row.len(), 11);
        let set: HashSet<u32> = row.into_iter().collect();
        assert_eq!(set.len(), 11);
    }
    assert_eq!(Glow.count(), 12);
    let mut labels = HashSet::new();
    for i in 0..Glow.count() {
        assert!(labels.insert(Glow.text(i)));
    }
    assert_eq!(Glow.text(0), "Off");
}

#[test]
fn workshop_capability_bits() {
    assert!(ALL.len() <= u64::BITS as usize);
    for (i, t) in ALL.iter().enumerate() {
        assert_eq!(i, *t as usize)
    }
    assert!(!Inspect.available());
    assert!(!Save.available());
}
