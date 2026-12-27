use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use super::config;
use super::input::{self, FREECAM_ACTIVE};
use super::win32::{
    self, GetClipCursor, GetCursorPos, POINT, RECT, VK_A, VK_D, VK_MENU, VK_S, VK_SHIFT, VK_W,
    XINPUT_GAMEPAD_LEFT_SHOULDER, XINPUT_GAMEPAD_LEFT_THUMB, XINPUT_GAMEPAD_RIGHT_SHOULDER,
};

const SECTOR_SIZE: f64 = 32.0;
const PITCH_LIMIT: f64 = 1.553_343; // ~89 deg
const MIN_SPEED: f64 = 0.5;
const MAX_SPEED: f64 = 500.0;
const POS_XY_LIMIT: f64 = 32_000.0;
const POS_Z_MIN: f64 = -2_000.0;
const POS_Z_MAX: f64 = 20_000.0;

/// Vertical field of view (degrees, f32) offset inside `camFrame`.
pub const OFF_CAM_FRAME_FOV: usize = 0x50;

/// Expanded world-bounds globals checked by `0x04a248b0` (validated before viewport build).
const RVA_WORLD_MIN: usize = 0x098c_1380;
const RVA_WORLD_MAX: usize = 0x098c_1390;

static NEED_INIT: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Default)]
struct PadSprintState {
    latched: bool,
    l3_was_down: bool,
}

struct FreecamState {
    pos: [f64; 3],
    yaw: f64,
    pitch: f64,
    /// Mouse-wheel multiplier applied uniformly to both `BaseSpeed` and `SprintSpeed`.
    wheel_scale: f64,
    last_cfg_base_speed: f64,
    pad_sprint: PadSprintState,
    last_qpc: i64,
    last_cursor: Option<POINT>,
}

static STATE: Mutex<FreecamState> = Mutex::new(FreecamState {
    pos: [0.0, 0.0, 0.0],
    yaw: std::f64::consts::FRAC_PI_2,
    pitch: 0.0,
    wheel_scale: 1.0,
    last_cfg_base_speed: -1.0,
    pad_sprint: PadSprintState { latched: false, l3_was_down: false },
    last_qpc: 0,
    last_cursor: None,
});

/// Toggles freecam on or off, hot-reloading `Freecam.ini` on toggle-on, and logs the transition.
pub fn toggle() -> bool {
    let was = FREECAM_ACTIVE.load(Ordering::Acquire);
    let now_on = !was;
    if now_on {
        let cfg = config::reload("toggle-on");
        // The reload already compared the base speed; a menu change still pending is covered by it.
        let _ = config::take_base_speed_change();
        {
            let mut st_guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let st = &mut *st_guard;
            if (st.last_cfg_base_speed - cfg.base_speed).abs() > 1e-6 {
                st.wheel_scale = 1.0;
                st.last_cfg_base_speed = cfg.base_speed;
            }
            st.pad_sprint = PadSprintState::default();
        }
        input::clear_motion();
        NEED_INIT.store(true, Ordering::Release);
        FREECAM_ACTIVE.store(true, Ordering::Release);
        super::log::log_info!(
            "Freecam: ON — WASD/Up/Down move, Mouse/RStick look, Shift/L3 fast, Alt slow, Wheel speed"
        );
    } else {
        FREECAM_ACTIVE.store(false, Ordering::Release);
        NEED_INIT.store(false, Ordering::Release);
        {
            let mut st_guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let st = &mut *st_guard;
            st.pad_sprint = PadSprintState::default();
        }
        input::clear_motion();
        super::log::log_info!("Freecam: OFF — returned to normal game camera");
    }
    now_on
}

/// Unpacks GTA VI's 32m-sector-encoded `camFrame + 0x30` row into world coordinates (X, Y, Z).
/// `row3[3]` holds `sector_x: i16` in bits 0..15 and `sector_y: i16` in bits 16..31.
pub fn unpack_pos(row3: [f32; 4]) -> [f64; 3] {
    let w_bits = row3[3].to_bits();
    let sec_x = (w_bits & 0xFFFF) as i16;
    let sec_y = (w_bits >> 16) as i16;
    [
        row3[0] as f64 + (sec_x as f64) * SECTOR_SIZE,
        row3[1] as f64 + (sec_y as f64) * SECTOR_SIZE,
        row3[2] as f64,
    ]
}

/// Packs world coordinates (X, Y, Z) into GTA VI's 32m-sector-encoded `camFrame + 0x30` row,
/// matching RAGE9's `vroundps(..., 3)` (truncate-toward-zero) convention.
pub fn pack_pos(pos: [f64; 3]) -> [f32; 4] {
    let wx = pos[0].clamp(-POS_XY_LIMIT, POS_XY_LIMIT);
    let wy = pos[1].clamp(-POS_XY_LIMIT, POS_XY_LIMIT);
    let wz = pos[2].clamp(POS_Z_MIN, POS_Z_MAX);
    let sec_x = (wx / SECTOR_SIZE).trunc().clamp(-32767.0, 32767.0) as i16;
    let sec_y = (wy / SECTOR_SIZE).trunc().clamp(-32767.0, 32767.0) as i16;
    let x_local = (wx - (sec_x as f64) * SECTOR_SIZE) as f32;
    let y_local = (wy - (sec_y as f64) * SECTOR_SIZE) as f32;
    let z = wz as f32;
    let w_bits = ((sec_x as u16) as u32) | (((sec_y as u16) as u32) << 16);
    [x_local, y_local, z, f32::from_bits(w_bits)]
}

unsafe fn clamp_to_world_bounds(base: usize, pos: &mut [f64; 3]) {
    if base == 0 {
        return;
    }
    let wmin = unsafe { ((base + RVA_WORLD_MIN) as *const [f32; 4]).read_unaligned() };
    let wmax = unsafe { ((base + RVA_WORLD_MAX) as *const [f32; 4]).read_unaligned() };
    for i in 0..3 {
        let lo = wmin[i] as f64;
        let hi = wmax[i] as f64;
        if lo.is_finite() && hi.is_finite() && hi - lo > 10.0 {
            pos[i] = pos[i].clamp(lo + 1.0, hi - 1.0);
        }
    }
}

/// Extracts `(yaw, pitch)` in radians from a Z-up right-handed `forward` unit vector.
pub fn yaw_pitch_from_forward(fwd: [f32; 3]) -> (f64, f64) {
    let fx = fwd[0] as f64;
    let fy = fwd[1] as f64;
    let fz = fwd[2] as f64;
    let len = (fx * fx + fy * fy + fz * fz).sqrt();
    if len < 1e-6 || !len.is_finite() {
        return (std::f64::consts::FRAC_PI_2, 0.0);
    }
    let nx = fx / len;
    let ny = fy / len;
    let nz = (fz / len).clamp(-1.0, 1.0);
    let yaw = ny.atan2(nx);
    let pitch = nz.asin().clamp(-PITCH_LIMIT, PITCH_LIMIT);
    (yaw, pitch)
}

/// Constructs an orthonormal Z-up right-handed `camFrame` basis `(right, forward, up)`.
/// Matches RAGE's `camFrame`: `row0 = right`, `row1 = forward`, `row2 = up` with `right x forward = up`.
pub fn basis_from_yaw_pitch(yaw: f64, pitch: f64) -> ([f32; 4], [f32; 4], [f32; 4]) {
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    let right = [sy as f32, (-cy) as f32, 0.0, 0.0];
    let forward = [(cp * cy) as f32, (cp * sy) as f32, sp as f32, 0.0];
    let up = [(-sp * cy) as f32, (-sp * sy) as f32, cp as f32, 0.0];
    (right, forward, up)
}

fn norm_stick(raw: i16, deadzone: f64) -> f64 {
    let dz = deadzone.clamp(0.0, 0.95);
    let v = (raw as f64 / 32767.0).clamp(-1.0, 1.0);
    let av = v.abs();
    if av <= dz {
        0.0
    } else {
        v.signum() * ((av - dz) / (1.0 - dz))
    }
}

fn keyboard_motion(cfg: &config::Config) -> (f64, f64, f64, f64) {
    // Keyboard movement axes
    let mut move_fwd = 0.0f64;
    let mut move_right = 0.0f64;
    let mut move_up = 0.0f64;
    if win32::key_down(VK_W) { move_fwd += 1.0; }
    if win32::key_down(VK_S) { move_fwd -= 1.0; }
    if win32::key_down(VK_D) { move_right += 1.0; }
    if win32::key_down(VK_A) { move_right -= 1.0; }
    if any_key_down(&cfg.move_up_keys) { move_up += 1.0; }
    if any_key_down(&cfg.move_down_keys) { move_up -= 1.0; }

    let mut mult = 1.0f64;
    if win32::key_down(VK_SHIFT) { mult *= cfg.fast_mult; }
    if win32::key_down(VK_MENU) { mult *= cfg.slow_mult; }

    (move_fwd, move_right, move_up, mult)
}

// Axes are in gameplay-camera degrees (converted from GET_GAMEPLAY_CAM_ROT
// radians): yaw 0 faces +Y, 90 faces -X; pitch is rot.x.
fn motion_from_axes(yaw_deg: f32, pitch_deg: f32, fwd: f32, right: f32, up: f32, speed: f32) -> [f32; 3] {
    let yaw = std::f64::consts::FRAC_PI_2 + f64::from(yaw_deg).to_radians();
    let (r, f, _) = basis_from_yaw_pitch(yaw, f64::from(pitch_deg).to_radians());
    [
        (f[0] * fwd + r[0] * right) * speed,
        (f[1] * fwd + r[1] * right) * speed,
        (f[2] * fwd + up) * speed,
    ]
}

/// Keyboard and gamepad movement axes shared by Freecam and NoClip.
struct MoveInput {
    fwd: f64,
    right: f64,
    up: f64,
    mult: f64,
    pad_sprint: bool,
    pad_rx: f64,
    pad_ry: f64,
}

fn read_move_input(cfg: &config::Config, pad: &mut PadSprintState) -> MoveInput {
    let (mut move_fwd, mut move_right, mut move_up, mut mult) = keyboard_motion(cfg);
    let mut pad_sprint = false;
    let mut pad_rx = 0.0;
    let mut pad_ry = 0.0;
    // XInput gamepad controls (pad 0): LStick move, RStick look, RT/LT up/down, L3 sprint, RB/LB speed.
    if let Some(xs) = win32::xinput_get_state(0) {
        let gp = xs.Gamepad;
        let lx = norm_stick(gp.sThumbLX, cfg.pad_deadzone);
        let ly = norm_stick(gp.sThumbLY, cfg.pad_deadzone);
        let rx = norm_stick(gp.sThumbRX, cfg.pad_deadzone);
        let ry = norm_stick(gp.sThumbRY, cfg.pad_deadzone);
        let rt = (gp.bRightTrigger as f64) / 255.0;
        let lt = (gp.bLeftTrigger as f64) / 255.0;
        let l3_down = (gp.wButtons & XINPUT_GAMEPAD_LEFT_THUMB) != 0;
        let stick_moving = lx != 0.0 || ly != 0.0;
        pad_sprint = update_pad_sprint(
            cfg.sprint_toggle,
            l3_down,
            stick_moving,
            &mut pad.latched,
            &mut pad.l3_was_down,
        );
        pad_rx = rx;
        pad_ry = ry;
        move_right += lx;
        move_fwd += ly;
        if rt > 0.05 { move_up += rt; }
        if lt > 0.05 { move_up -= lt; }
        if (gp.wButtons & XINPUT_GAMEPAD_RIGHT_SHOULDER) != 0 { mult *= cfg.fast_mult; }
        if (gp.wButtons & XINPUT_GAMEPAD_LEFT_SHOULDER) != 0 { mult *= cfg.slow_mult; }
    } else {
        pad.latched = false;
        pad.l3_was_down = false;
    }
    MoveInput {
        fwd: move_fwd,
        right: move_right,
        up: move_up,
        mult,
        pad_sprint,
        pad_rx,
        pad_ry,
    }
}

fn move_speed(cfg: &config::Config, wheel_scale: f64, pad_sprint: bool, mult: f64) -> f64 {
    let raw_speed = if pad_sprint { cfg.sprint_speed } else { cfg.base_speed };
    (raw_speed * wheel_scale).clamp(MIN_SPEED, MAX_SPEED) * mult
}

fn scroll_wheel_scale(cfg: &config::Config, wheel_scale: &mut f64) {
    let wheel = input::take_wheel_delta();
    if wheel != 0 {
        let notches = wheel as f64 / 120.0;
        let min_scale = MIN_SPEED / cfg.base_speed.max(MIN_SPEED);
        let max_scale = MAX_SPEED / cfg.base_speed.max(MIN_SPEED);
        *wheel_scale = (*wheel_scale * 1.25f64.powf(notches)).clamp(min_scale, max_scale);
    }
}

struct NoClipInputState {
    pad_sprint: PadSprintState,
    wheel_scale: f64,
    last_cfg_base_speed: f64,
}

static NOCLIP_STATE: Mutex<NoClipInputState> = Mutex::new(NoClipInputState {
    pad_sprint: PadSprintState { latched: false, l3_was_down: false },
    wheel_scale: 1.0,
    last_cfg_base_speed: -1.0,
});

pub(crate) fn reset_noclip_input() {
    let mut st = NOCLIP_STATE.lock().unwrap_or_else(|e| e.into_inner());
    st.pad_sprint = PadSprintState::default();
    input::clear_motion();
}

// Same keyboard/gamepad layout, deadzone, sprint toggle, fast/slow modifiers,
// up/down keys and speed values as Freecam, using the gameplay camera axes.
pub(crate) fn noclip_motion(yaw_deg: f32, pitch_deg: f32, starting: bool) -> [f32; 3] {
    if !input::is_game_foreground() || FREECAM_ACTIVE.load(Ordering::Acquire) {
        let mut st = NOCLIP_STATE.lock().unwrap_or_else(|e| e.into_inner());
        st.pad_sprint = PadSprintState::default();
        return [0.; 3];
    }
    let cfg = config::noclip_snapshot();
    let mut st = NOCLIP_STATE.lock().unwrap_or_else(|e| e.into_inner());
    if starting {
        st.pad_sprint = PadSprintState::default();
        input::clear_motion();
    }
    if (st.last_cfg_base_speed - cfg.base_speed).abs() > 1e-6 {
        st.wheel_scale = 1.0;
        st.last_cfg_base_speed = cfg.base_speed;
    }
    scroll_wheel_scale(&cfg, &mut st.wheel_scale);
    let input_frame = read_move_input(&cfg, &mut st.pad_sprint);
    let speed = move_speed(&cfg, st.wheel_scale, input_frame.pad_sprint, input_frame.mult);
    motion_from_axes(
        yaw_deg,
        pitch_deg,
        input_frame.fwd as f32,
        input_frame.right as f32,
        input_frame.up as f32,
        speed as f32,
    )
}

/// Right-stick look passed to the game camera while NoClip blocks walk input.
pub(crate) fn noclip_pad_look_axes() -> (f32, f32) {
    if !input::is_game_foreground() {
        return (0.0, 0.0);
    }
    let cfg = config::noclip_snapshot();
    let Some(xs) = win32::xinput_get_state(0) else {
        return (0.0, 0.0);
    };
    let rx = norm_stick(xs.Gamepad.sThumbRX, cfg.pad_deadzone);
    let ry = norm_stick(xs.Gamepad.sThumbRY, cfg.pad_deadzone);
    let scale = (cfg.pad_sens_deg / 135.0).clamp(0.05, 4.0);
    let y_sign = if cfg.invert_y { -1.0 } else { 1.0 };
    ((rx * scale) as f32, (ry * scale * y_sign) as f32)
}

fn any_key_down(keys: &[i32]) -> bool {
    keys.iter().any(|&vk| win32::key_down(vk))
}

/// Updates gamepad L3 sprint state and returns whether sprint speed is active this tick.
/// - `sprint_toggle == true`: clicking L3 latches sprint until the left stick returns to center
///   (or clicking L3 again cancels it), matching in-game sprint behavior.
/// - `sprint_toggle == false`: sprint is active only while L3 is held.
pub fn update_pad_sprint(
    sprint_toggle: bool,
    l3_down: bool,
    stick_moving: bool,
    latched: &mut bool,
    l3_was_down: &mut bool,
) -> bool {
    let sprinting = if sprint_toggle {
        if l3_down && !*l3_was_down {
            *latched = !*latched;
        }
        if !stick_moving && !l3_down {
            *latched = false;
        }
        *latched
    } else {
        *latched = false;
        l3_down
    };
    *l3_was_down = l3_down;
    sprinting
}

fn cursor_fallback_delta(prev: &mut Option<POINT>) -> (i32, i32) {
    // Only use GetCursorPos fallback when the cursor is NOT centre-clipped (1x1 ClipCursor).
    let mut clip = RECT::default();
    if unsafe { GetClipCursor(&mut clip) } != 0
        && (clip.right - clip.left) <= 4
        && (clip.bottom - clip.top) <= 4
    {
        *prev = None;
        return (0, 0);
    }
    let mut pt = POINT::default();
    if unsafe { GetCursorPos(&mut pt) } == 0 {
        return (0, 0);
    }
    let delta = match *prev {
        Some(p) => (pt.x - p.x, pt.y - p.y),
        None => (0, 0),
    };
    *prev = Some(pt);
    delta
}

/// Applies the freecam pose (and optional configured FOV) to `cam_frame`.
/// Called from `UPDATE_CACHED_FRAME_SITE` when `HairFix = true`, or from `VIEWPORT_FROM_FRAME`
/// when `HairFix = false`.
pub unsafe fn apply_to_cam_frame(cam_frame: *mut u8, game_base: usize) {
    if !FREECAM_ACTIVE.load(Ordering::Acquire) || cam_frame.is_null() {
        return;
    }
    let now = win32::qpc_now();
    let cfg = config::snapshot();
    let mut st_guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let st = &mut *st_guard;

    // A live BaseSpeed change from the menu resets the wheel scale, exactly like toggle-on.
    if let Some(base_speed) = config::take_base_speed_change() {
        if (st.last_cfg_base_speed - base_speed).abs() > 1e-6 {
            st.wheel_scale = 1.0;
            st.last_cfg_base_speed = base_speed;
        }
    }

    // First frame after toggling ON: seed position and orientation from the live game camera.
    if NEED_INIT.swap(false, Ordering::AcqRel) {
        let row1 = unsafe { (cam_frame.add(0x10) as *const [f32; 4]).read_unaligned() };
        let row3 = unsafe { (cam_frame.add(0x30) as *const [f32; 4]).read_unaligned() };
        let pos = unpack_pos(row3);
        let non_origin = (pos[0].abs() + pos[1].abs() + pos[2].abs()) > 1e-4;
        if non_origin && pos.iter().all(|v| v.is_finite()) && row1[..3].iter().all(|v| v.is_finite()) {
            let (yaw, pitch) = yaw_pitch_from_forward([row1[0], row1[1], row1[2]]);
            st.pos = pos;
            st.yaw = yaw;
            st.pitch = pitch;
            st.last_qpc = now;
            st.last_cursor = None;
            input::clear_motion();
            super::log::log_info!(
                "Freecam: anchored at world pos=({:.2}, {:.2}, {:.2}) yaw={:.1}deg pitch={:.1}deg speed={:.1}m/s",
                pos[0],
                pos[1],
                pos[2],
                yaw.to_degrees(),
                pitch.to_degrees(),
                (cfg.base_speed * st.wheel_scale).clamp(MIN_SPEED, MAX_SPEED)
            );
        } else {
            // Invalid/uninitialized frame (e.g. loading screen): retry next tick.
            NEED_INIT.store(true, Ordering::Release);
            return;
        }
    }

    let dt = if st.last_qpc == 0 {
        0.0
    } else {
        ((now.saturating_sub(st.last_qpc)) as f64 / win32::qpc_freq()).clamp(0.0, 0.1)
    };
    st.last_qpc = now;

    // Only process user input while the game window is in the foreground.
    if input::is_game_foreground() {
        // Mouse wheel adjusts the shared wheel multiplier for both BaseSpeed and SprintSpeed.
        scroll_wheel_scale(&cfg, &mut st.wheel_scale);

        // Mouse look: prefer raw WM_INPUT deltas; fall back to unclipped cursor delta if pad-only mode.
        let (mut dx, mut dy) = input::take_raw_motion();
        if dx == 0 && dy == 0 && !input::raw_input_recent(now) && !input::raw_mouse_hooked() {
            let (cdx, cdy) = cursor_fallback_delta(&mut st.last_cursor);
            dx = cdx;
            dy = cdy;
        } else {
            st.last_cursor = None;
        }

        let mouse_sens_rad = cfg.mouse_sens_deg.to_radians();
        let pad_sens_rad = cfg.pad_sens_deg.to_radians();
        let y_sign = if cfg.invert_y { -1.0 } else { 1.0 };

        st.yaw -= (dx as f64) * mouse_sens_rad;
        st.pitch = (st.pitch - y_sign * (dy as f64) * mouse_sens_rad).clamp(-PITCH_LIMIT, PITCH_LIMIT);

        let move_input = read_move_input(&cfg, &mut st.pad_sprint);

        st.yaw -= move_input.pad_rx * pad_sens_rad * dt;
        st.pitch = (st.pitch + y_sign * move_input.pad_ry * pad_sens_rad * dt)
            .clamp(-PITCH_LIMIT, PITCH_LIMIT);

        // Normalize yaw to [-pi, pi]
        if st.yaw > std::f64::consts::PI {
            st.yaw -= std::f64::consts::TAU;
        } else if st.yaw < -std::f64::consts::PI {
            st.yaw += std::f64::consts::TAU;
        }

        let (right, forward, _up) = basis_from_yaw_pitch(st.yaw, st.pitch);
        let step = move_speed(&cfg, st.wheel_scale, move_input.pad_sprint, move_input.mult) * dt;
        st.pos[0] = (st.pos[0]
            + (forward[0] as f64 * move_input.fwd + right[0] as f64 * move_input.right) * step)
            .clamp(-POS_XY_LIMIT, POS_XY_LIMIT);
        st.pos[1] = (st.pos[1]
            + (forward[1] as f64 * move_input.fwd + right[1] as f64 * move_input.right) * step)
            .clamp(-POS_XY_LIMIT, POS_XY_LIMIT);
        st.pos[2] = (st.pos[2]
            + (forward[2] as f64 * move_input.fwd + move_input.up) * step)
            .clamp(POS_Z_MIN, POS_Z_MAX);
        unsafe { clamp_to_world_bounds(game_base, &mut st.pos) };
    } else {
        input::clear_motion();
        st.last_cursor = None;
        st.pad_sprint = PadSprintState::default();
    }

    let (right, forward, up) = basis_from_yaw_pitch(st.yaw, st.pitch);
    let packed_pos = pack_pos(st.pos);

    unsafe {
        (cam_frame.add(0x00) as *mut [f32; 4]).write_unaligned(right);
        (cam_frame.add(0x10) as *mut [f32; 4]).write_unaligned(forward);
        (cam_frame.add(0x20) as *mut [f32; 4]).write_unaligned(up);
        (cam_frame.add(0x30) as *mut [f32; 4]).write_unaligned(packed_pos);
        if let Some(fov) = cfg.fov_deg {
            (cam_frame.add(OFF_CAM_FRAME_FOV) as *mut f32).write_unaligned(fov);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sector_pack_roundtrip() {
        for pos in [
            [0.0, 0.0, 10.5],
            [1234.56, -4321.25, 88.75],
            [-16.0, 16.0, -5.0],
            [15000.125, -14999.875, 500.0],
        ] {
            let packed = pack_pos(pos);
            let unpacked = unpack_pos(packed);
            assert!((unpacked[0] - pos[0]).abs() < 1e-3, "{pos:?} -> {unpacked:?}");
            assert!((unpacked[1] - pos[1]).abs() < 1e-3, "{pos:?} -> {unpacked:?}");
            assert!((unpacked[2] - pos[2]).abs() < 1e-3, "{pos:?} -> {unpacked:?}");
            // Local coordinates stay within (-32, 32) under truncate-toward-zero packing
            assert!(packed[0].abs() < 32.01 && packed[1].abs() < 32.01);
        }
    }

    #[test]
    fn shared_move_speed_matches_freecam_config_defaults() {
        let cfg = config::Config::default();
        assert_eq!(move_speed(&cfg, 1.0, false, 1.0), 5.0);
        assert_eq!(move_speed(&cfg, 1.0, true, 1.0), 20.0);
        assert_eq!(move_speed(&cfg, 1.0, false, 4.0), 20.0);
        assert_eq!(move_speed(&cfg, 1.0, false, 0.25), 1.25);
        assert_eq!(move_speed(&cfg, 2.0, true, 1.0), 40.0);
    }

    #[test]
    fn noclip_axes_follow_gameplay_camera() {
        let close = |a: [f32; 3], b: [f32; 3]| {
            (0..3).all(|i| (a[i] - b[i]).abs() < 1e-5)
        };
        // yaw 0 faces +Y (north), yaw 90 faces -X (west).
        assert!(close(motion_from_axes(0., 0., 1., 0., 0., 5.), [0., 5., 0.]));
        assert!(close(motion_from_axes(90., 0., 1., 0., 0., 5.), [-5., 0., 0.]));
        // strafe right at yaw 0 is +X.
        assert!(close(motion_from_axes(0., 0., 0., 1., 0., 5.), [5., 0., 0.]));
        // pitch 90 up and Ctrl down.
        assert!(close(motion_from_axes(0., 90., 1., 0., 0., 5.), [0., 0., 5.]));
        assert!(close(motion_from_axes(0., 0., 0., 0., -1., 5.), [0., 0., -5.]));
        let diag = motion_from_axes(45., 0., 1., 0., 0., 1.);
        let h = std::f32::consts::FRAC_1_SQRT_2;
        assert!(close(diag, [-h, h, 0.]));
    }

    #[test]
    fn pad_sprint_latch_and_hold() {
        let mut latched = false;
        let mut was = false;

        // Toggle mode: push stick + click L3 -> latches sprint even after L3 is released
        assert!(update_pad_sprint(true, true, true, &mut latched, &mut was));
        assert!(update_pad_sprint(true, false, true, &mut latched, &mut was));
        assert!(latched);
        // Releasing left stick to center automatically unlatches sprint
        assert!(!update_pad_sprint(true, false, false, &mut latched, &mut was));
        assert!(!latched);

        // Toggle mode: clicking L3 again while moving cancels sprint
        assert!(update_pad_sprint(true, true, true, &mut latched, &mut was));
        assert!(update_pad_sprint(true, false, true, &mut latched, &mut was));
        assert!(!update_pad_sprint(true, true, true, &mut latched, &mut was));
        assert!(!update_pad_sprint(true, false, true, &mut latched, &mut was));

        // Toggle mode: pressing L3 slightly before pushing stick stays latched once stick moves
        assert!(update_pad_sprint(true, true, false, &mut latched, &mut was));
        assert!(update_pad_sprint(true, true, true, &mut latched, &mut was));
        assert!(update_pad_sprint(true, false, true, &mut latched, &mut was));
        assert!(!update_pad_sprint(true, false, false, &mut latched, &mut was));

        // Hold mode: only active while L3 is held down
        assert!(update_pad_sprint(false, true, true, &mut latched, &mut was));
        assert!(!update_pad_sprint(false, false, true, &mut latched, &mut was));
    }

    #[test]
    fn basis_is_orthonormal_right_handed() {
        for &yaw in &[-2.5, -1.0, 0.0, 0.7, std::f64::consts::FRAC_PI_2, 2.8] {
            for &pitch in &[-1.2, -0.4, 0.0, 0.4, 1.2] {
                let (r, f, u) = basis_from_yaw_pitch(yaw, pitch);
                let dot = |a: [f32; 4], b: [f32; 4]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
                assert!((dot(r, r) - 1.0).abs() < 1e-5);
                assert!((dot(f, f) - 1.0).abs() < 1e-5);
                assert!((dot(u, u) - 1.0).abs() < 1e-5);
                assert!(dot(r, f).abs() < 1e-5);
                assert!(dot(r, u).abs() < 1e-5);
                assert!(dot(f, u).abs() < 1e-5);
                // right x forward == up
                let cx = r[1] * f[2] - r[2] * f[1];
                let cy = r[2] * f[0] - r[0] * f[2];
                let cz = r[0] * f[1] - r[1] * f[0];
                assert!((cx - u[0]).abs() < 1e-5);
                assert!((cy - u[1]).abs() < 1e-5);
                assert!((cz - u[2]).abs() < 1e-5);
                // Roundtrip yaw/pitch
                let (y2, p2) = yaw_pitch_from_forward([f[0], f[1], f[2]]);
                let (r2, f2, u2) = basis_from_yaw_pitch(y2, p2);
                assert!((f[0] - f2[0]).abs() < 1e-5 && (f[1] - f2[1]).abs() < 1e-5 && (f[2] - f2[2]).abs() < 1e-5);
                assert!((r[0] - r2[0]).abs() < 1e-5 && (u[2] - u2[2]).abs() < 1e-5);
            }
        }
    }
}
