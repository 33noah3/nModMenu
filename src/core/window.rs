use crate::core::binds::{Edges,Input};
use crate::{hook::*, ini, input_block, keys::*, log, menu::*, pad::*, render::*, sound, ui};
use std::{
    path::Path,
    sync::atomic::Ordering::*,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::ClientToScreen,
        System::{Com::*, LibraryLoader::*},
        UI::{HiDpi::*, WindowsAndMessaging::*},
    },
    core::*,
};

struct Window(HWND);
impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}
unsafe extern "system" fn proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_NCHITTEST && GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_NOACTIVATE.0 != 0 {
        return LRESULT(HTTRANSPARENT as isize);
    }
    if msg == WM_CLOSE {
        PostQuitMessage(0);
        return LRESULT(0);
    }
    DefWindowProcW(h, msg, w, l)
}
unsafe fn create(module: usize, live: bool) -> Result<Window> {
    let instance = HINSTANCE(module as _);
    let name = w!("ModMenu.Overlay.1");
    let class = WNDCLASSW {
        lpfnWndProc: Some(proc),
        hInstance: instance,
        lpszClassName: name,
        hCursor: LoadCursorW(None, IDC_ARROW)?,
        ..Default::default()
    };
    if RegisterClassW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
        return Err(Error::from_thread());
    }
    let (ex, style) = if live {
        (
            WS_EX_NOREDIRECTIONBITMAP
                | WS_EX_LAYERED
                | WS_EX_TRANSPARENT
                | WS_EX_NOACTIVATE
                | WS_EX_TOOLWINDOW
                | WS_EX_TOPMOST,
            WS_POPUP,
        )
    } else {
        (
            WINDOW_EX_STYLE::default(),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
        )
    };
    let window = Window(CreateWindowExW(
        ex,
        name,
        w!("Mods · Preview"),
        style,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        ui::W as i32 + 40,
        684,
        None,
        None,
        Some(instance),
        None,
    )?);
    if live {
        SetLayeredWindowAttributes(window.0, COLORREF(0), 255, LWA_ALPHA)?;
    }
    Ok(window)
}
unsafe fn animations() -> bool {
    let mut enabled = BOOL(0);
    SystemParametersInfoW(
        SPI_GETCLIENTAREAANIMATION,
        0,
        Some((&mut enabled as *mut BOOL).cast()),
        SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
    )
    .is_ok()
        && enabled.as_bool()
}
fn handle_key(m: &mut Menu, k: u32, toggle: u32) -> bool {
    if let Some(capture) = m.binds.capture.clone() {
        let before = m.clone();
        if !capture.pad {
            m.bind_press(k);
        }
        sync_binds(m);
        if m.live
            && let Some(cue) = sound::decide_cue(k, toggle, &before, m, false)
        {
            sound::play_cue(cue);
        }
        return false;
    }
    let pad_name = m.using_pad && m.typing() && crate::tabs::weapons::workbench_page(m.page);
    if !m.using_pad || pad_name {
        let before = m.clone();
        if pad_name && !matches!(k, ENTER | BACK) && k != toggle { return false; }
        if !(pad_name && k == toggle) && m.type_key(if pad_name && k == BACK { ESC } else { k }) {
            TYPING.store(m.typing(), Release);
            if m.live
                && let Some(cue) = sound::decide_cue(k, toggle, &before, m, false)
            {
                sound::play_cue(cue);
            }
            return false;
        }
    }
    if !m.using_pad {
        let before = m.live.then(|| m.clone());
        if m.fire(Input::Key(k), true) {
            if let Some(before) = before
                && let Some(cue) = sound::decide_bound_cue(&before, m, true, Input::Key(k))
            {
                sound::play_cue(cue);
            }
            return false;
        }
    }
    if k == toggle && !m.capturing_key && (!m.managing() || k!=DELETE) {
        if m.live {
            crate::tabs::on_overlay_closed();
            sound::play_cue(sound::Cue::Close);
        }
        return true;
    }
    let before = m.clone();
    let closed = m.press(k);
    if m.live {
        sync_binds(m);
        set_toggle_key(m.toggle_key);
        TYPING.store(m.typing(), Release);
        set_capturing(m.capturing_key);
        crate::tabs::after_key(m, k, closed);
        if let Some(cue) = sound::decide_cue(k, toggle, &before, m, closed) {
            sound::play_cue(cue);
        }
    }
    closed
}
unsafe fn session(
    m: &mut Menu,
    module: usize,
    pad_reader: &mut XInputReader,
    pad_tracker: &mut PadTracker,
    edges:&mut Edges,
    speedo: &mut Option<SpeedoWindow>,
) -> Result<()> {
    let live = m.live;
    if live {
        input_block::keep_blocking();
        sound::init(module);
        sound::play_cue(sound::Cue::Open);
        crate::core::update::on_session_start();
    }
    let window = create(module, live)?;
    let mut renderer: Option<Renderer> = None;
    let mut previous = None;
    let mut cached_menu_h: Option<f32> = None;
    let mut bounds = None;
    let mut repeat = Repeat::default();
    let start = Instant::now();
    let mut last_preview_frame = Instant::now();
    let mut next = 0;
    let mut check_at = 0;
    let mut save = ini::SaveTimer::default();
    let mut next_pad_check = 0u64;
    let mut retry = true;
    let mut msg = MSG::default();
    let mut visible = true;
    let mut animate = animations();
    let mut ox = 0f32;
    let mut oy = 0f32;
    let mut client_w = 0f32;
    let mut client_h = 0f32;
    let mut overlay_shown = false;
    loop {
        let frame_start = Instant::now();
        let time = start.elapsed().as_millis() as u64;
        if live {
            if !OPEN.load(Acquire) || front().is_none() {
                break;
            }
            input_block::keep_blocking();
            // Retry the shared ViceHook native gate while a session is open.
            if !sound::is_ready() {
                sound::init(module);
            }
        }
        // Read the actual settings before handling input queued during window creation.
        if live && time >= next {
            m.refresh();
            crate::tabs::poll_session(m);
            crate::core::update::poll_background();
            crate::core::update::sync_menu(m);
            if m.has_incomplete_bind_paths() {
                m.update_bind_paths();
            }
            next = time + 100;
        }
        if live && time >= next_pad_check {
            next_pad_check = time + 2000;
            if let Some((before, after)) = m.refresh_detected_pad() {
                crate::pad::log_style_change(before, after);
            }
        }
        if time >= check_at {
            check_at = time + 500;
            if let Some(r) = &renderer
                && let Err(e) = r.check()
            {
                if !retry {
                    return Err(e);
                }
                log(e);
                retry = false;
                renderer = None;
                previous = None;
            }
        }
        let before_dirty = m.dirty_stamp();
        let toggle = m.toggle_key;
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let k = msg.wParam.0 as u32;
            match msg.message {
                WM_QUIT => return Ok(()),
                WM_SETTINGCHANGE => animate = animations(),
                CAPTURE if live => {
                    m.using_pad = false;
                    let cue = if crate::tabs::capture_key(m, k) {
                        set_toggle_key(m.toggle_key);
                        sound::Cue::Change
                    } else if k == ESC {
                        sound::Cue::Back
                    } else {
                        sound::Cue::Error
                    };
                    sound::play_cue(cue);
                    TYPING.store(m.typing(), Release);
                    set_capturing(false);
                }
                ACTION if live => {
                    if msg.lParam.0 == 0 {
                        repeat.stop(k)
                    } else {
                        if !m.binds.capture.as_ref().is_some_and(|c| c.pad) {
                            m.using_pad = false;
                        }
                        if handle_key(m, k, toggle) {
                            return Ok(());
                        }
                        if m.binds.capture.is_some(){repeat=Repeat::default()}else{repeat.start(k, time)}
                    }
                }
                WM_KEYDOWN if !live
                    && (m.binds.capture.is_some() || NAV.contains(&k) || k == toggle || m.typing() && is_text_key(k))
                    && !modified() => {
                    if msg.lParam.0 & (1 << 30) == 0 {
                        if visible && m.binds.capture.is_some(){m.bind_press(k);continue}
                        if visible && m.type_key(k) {
                            continue;
                        }
                        if k == toggle || visible && m.press(k) {
                            visible = !visible;
                            repeat = Repeat::default();
                            if !visible {
                                renderer = None;
                                previous = None;
                                m.page = 0;
                                m.row = 0;
                                m.top = 0;
                            }
                        } else if visible {
                            repeat.start(k, time)
                        }
                    }
                }
                WM_KEYUP if !live => repeat.stop(k),

                _ => {
                    DispatchMessageW(&msg);
                }
            }
        }
        if live {
            for k in [1, 2, 4, 5, 6] {
                if edges.key(k, down(k)) {
                    if m.binds.capture.is_some() {
                        let before = m.binds.clone();
                        m.bind_press(k);
                        sync_binds(m);
                        if let Some(cue) = sound::decide_bind_cue(&before, &m.binds) {
                            sound::play_cue(cue);
                        }
                    } else {
                        let before = m.live.then(|| m.clone());
                        if m.fire(Input::Key(k), true)
                            && let Some(before) = before
                            && let Some(cue) = sound::decide_bound_cue(&before, m, true, Input::Key(k))
                        {
                            sound::play_cue(cue);
                        }
                    }
                }
            }
        }
        let mut preview_pad = input_block::XInputGamepad::default();
        if live {
            if let Some(pad) = pad_reader.poll() {
                let ev = pad_tracker.update(pad, m.pad_combo, time);
                let binds_before = m.binds.clone();
                if edges.pad(m,pad,true,true){
                    pad_tracker.reset_menu_edges(pad,m.pad_combo);
                    sync_binds(m);
                    if let Some(cue) = sound::decide_bind_cue(&binds_before, &m.binds) {
                        sound::play_cue(cue);
                    }
                }else if ev.toggle {
                    m.using_pad = true;
                    sound::play_cue(sound::Cue::Close);
                    return Ok(());
                } else {
                    preview_pad = pad;
                    for pk in ev.keys {
                        m.using_pad = true;
                        if handle_key(m, pk, m.toggle_key) {
                            return Ok(());
                        }
                    }
                }
            }
        }
        if m.binds.capture.is_some() || modified() || !live && front().is_none() {
            repeat = Repeat::default()
        }
        if let Some(k) = repeat.tick(time) {
            if handle_key(m, k, m.toggle_key) && live {
                return Ok(());
            }
        }
        if live {
            let preview_dt = last_preview_frame.elapsed().as_secs_f32() * 1000.;
            last_preview_frame = Instant::now();
            if crate::tabs::weapons::preview3d_frame(m, preview_dt, preview_pad) {
                previous = None;
            }
            if save.due(before_dirty != m.dirty_stamp(), time) {
                m.save();
            }
        }
        let changed = previous.as_ref() != Some(m);
        let mut scale = 1.;
        if live {
            let Some(game) = front() else { break };
            let mut rect = RECT::default();
            let mut p = POINT::default();
            GetClientRect(game, &mut rect)?;
            ClientToScreen(game, &mut p).ok()?;
            if rect.bottom < 100 || rect.right < 100 {
                break;
            }
            let menu_h = match cached_menu_h {
                Some(h) if !changed => h,
                _ => {
                    let h = ui::height(m);
                    cached_menu_h = Some(h);
                    h
                }
            };
            let base = (rect.bottom as f32 / 1080.).min(rect.right as f32 / 600.);
            scale = menu_scale(base, m.menu_scale, rect.right as f32, rect.bottom as f32, menu_h);
            // The live window covers the whole game client so the ESP layer can
            // draw anywhere; the menu layers are offset by the same 36/90 design margin.
            ox = (36. * base) as i32 as f32;
            oy = (90. * base) as i32 as f32;
            client_w = rect.right as f32;
            client_h = rect.bottom as f32;
            let b = (p.x, p.y, rect.right, rect.bottom);
            if bounds != Some(b) {
                SetWindowPos(
                    window.0,
                    Some(HWND_TOPMOST),
                    b.0,
                    b.1,
                    b.2,
                    b.3,
                    SWP_NOACTIVATE,
                )?;
                bounds = Some(b);
                previous = None;
            }
        }
        let overlays_active = live && crate::tabs::overlay_active(m);
        let full_paint = changed || previous.is_none();
        if visible && full_paint {
            let paint_start = Instant::now();
            let label = key_label(m.toggle_key);
            let overlays = if overlays_active {
                crate::tabs::overlay_layers(m, client_w, client_h)
            } else {
                Vec::new()
            };
            overlay_shown = !overlays.is_empty();
            let result = (|| -> Result<()> {
                if renderer.is_none() {
                    renderer = Some(Renderer::new(window.0)?)
                }
                if let Some(r) = &mut renderer {
                    if !live {
                        let mut rect = RECT::default();
                        GetClientRect(window.0, &mut rect)?;
                        client_w = rect.right.max(1) as f32;
                        client_h = rect.bottom.max(1) as f32;
                    }
                    r.paint(m, &label, scale, ox, oy, animate, overlays, (client_w, client_h))?
                }
                Ok(())
            })();
            if let Err(e) = result {
                log(&e);
                if !retry {
                    return Err(e);
                }
                retry = false;
                renderer = None;
                continue;
            }
            if live {
                crate::core::perf::record_ui_paint(paint_start.elapsed().as_micros() as u64);
            }
            previous = Some(m.clone());
            if !IsWindowVisible(window.0).as_bool() {
                let _ = ShowWindow(window.0, if live { SW_SHOWNOACTIVATE } else { SW_SHOW });
            }
        } else if visible && overlays_active && live {
            // Menu unchanged: redraw only changed dynamic overlay surfaces in place.
            if let Some(r) = &mut renderer {
                let update_start = Instant::now();
                let overlays = crate::tabs::overlay_layers(m, client_w, client_h);
                if overlays.is_empty() {
                    if overlay_shown {
                        overlay_shown = false;
                        previous = None;
                    }
                } else {
                    match r.update_overlays(&overlays) {
                        Ok(OverlayUpdate::Unchanged) => {
                            overlay_shown = true;
                        }
                        Ok(OverlayUpdate::Updated) => {
                            overlay_shown = true;
                            crate::core::perf::record_ui_paint(
                                update_start.elapsed().as_micros() as u64,
                            );
                        }
                        Ok(OverlayUpdate::NeedsFullPaint) => previous = None,
                        Err(e) => {
                            log(&e);
                            if !retry {
                                return Err(e);
                            }
                            retry = false;
                            renderer = None;
                            previous = None;
                        }
                    }
                }
            } else if renderer.is_none() {
                previous = None;
            }
            if !IsWindowVisible(window.0).as_bool() {
                let _ = ShowWindow(window.0, if live { SW_SHOWNOACTIVATE } else { SW_SHOW });
            }
        }
        if visible && !full_paint
            && let Some(r) = &mut renderer
            && let Err(e) = r.cleanup_expired()
        {
            log(&e);
            if !retry {
                return Err(e);
            }
            retry = false;
            renderer = None;
            previous = None;
        }
        if live {
            speedo_step(speedo, m, module, visible);
            crate::core::perf::record_ui_frame(frame_start.elapsed().as_micros() as u64);
            crate::core::perf::maybe_log();
        }
        std::thread::sleep(Duration::from_millis(8));
    }
    Ok(())
}
struct IdleOverlay {
    renderer: Renderer,
    window: Window,
    placed: Option<(i32, i32, i32, i32)>,
    shown: bool,
}

/// Full-client transparent ESP overlay used while the menu is closed. It only
/// exists while a tab reports `overlay_active` and the game is foreground.
unsafe fn idle_overlay_step(idle: &mut Option<IdleOverlay>, m: &Menu, module: usize) {
    if !crate::tabs::overlay_active(m) {
        *idle = None;
        return;
    }
    let Some(game) = (unsafe { front() }) else {
        if let Some(o) = idle.as_mut()
            && o.shown
        {
            let _ = unsafe { ShowWindow(o.window.0, SW_HIDE) };
            o.shown = false;
        }
        return;
    };
    let mut rect = RECT::default();
    let mut p = POINT::default();
    let ok = unsafe {
        GetClientRect(game, &mut rect).is_ok()
            && rect.right >= 100
            && rect.bottom >= 100
            && ClientToScreen(game, &mut p).ok().is_ok()
    };
    if !ok {
        if let Some(o) = idle.as_mut()
            && o.shown
        {
            let _ = unsafe { ShowWindow(o.window.0, SW_HIDE) };
            o.shown = false;
        }
        return;
    }
    let w = rect.right as f32;
    let h = rect.bottom as f32;
    let layers = crate::tabs::overlay_layers(m, w, h);
    if layers.is_empty() {
        if let Some(o) = idle.as_mut()
            && o.shown
        {
            let _ = unsafe { ShowWindow(o.window.0, SW_HIDE) };
            o.shown = false;
        }
        return;
    }
    if idle.is_none() {
        match unsafe { create(module, true) } {
            Ok(window) => {
                let _ = unsafe { ShowWindow(window.0, SW_HIDE) };
                match unsafe { Renderer::new(window.0) } {
                    Ok(renderer) => {
                        *idle = Some(IdleOverlay {
                            renderer,
                            window,
                            placed: None,
                            shown: false,
                        });
                    }
                    Err(e) => {
                        log(&e);
                        return;
                    }
                }
            }
            Err(e) => {
                log(&e);
                return;
            }
        }
    }
    let Some(o) = idle.as_mut() else { return };
    let placed = (p.x, p.y, rect.right, rect.bottom);
    if o.placed != Some(placed) {
        if let Err(e) = unsafe {
            SetWindowPos(
                o.window.0,
                Some(HWND_TOPMOST),
                placed.0,
                placed.1,
                placed.2,
                placed.3,
                SWP_NOACTIVATE,
            )
        } {
            log(&e);
            *idle = None;
            return;
        }
        o.placed = Some(placed);
    }
    let paint_start = Instant::now();
    match unsafe { o.renderer.paint_overlay(layers) } {
        Ok(true) => {
            crate::core::perf::record_ui_paint(paint_start.elapsed().as_micros() as u64);
        }
        Ok(false) => {}
        Err(e) => {
            log(&e);
            *idle = None;
            return;
        }
    }
    if !o.shown {
        let _ = unsafe { ShowWindow(o.window.0, SW_SHOWNOACTIVATE) };
        o.shown = true;
    }
}

/// The speedometer dial in its own small window: topmost, click-through, no-activate, tool
/// window, independent of the menu window and its animations. The face is our own translucent
/// D2D circle; outside it the DComp surface is fully transparent.
///
/// No system blur: r5 tried ACCENT_ENABLE_ACRYLICBLURBEHIND (undocumented
/// SetWindowCompositionAttribute, see commit 5e9f570). Live, the acrylic filled the whole
/// rectangular window and SetWindowRgn did not clip it on this NOREDIRECTIONBITMAP/DComp
/// window, and no documented API clips system blur to a circle, so a clean circle wins.
pub(crate) struct SpeedoWindow {
    renderer: Renderer,
    window: Window,
    placed: (i32, i32, i32, i32),
    shown: bool,
}
impl Drop for SpeedoWindow {
    fn drop(&mut self) {
        log(format!("speedo: blur_window destroyed hwnd={:?}", self.window.0 .0));
    }
}

unsafe fn create_speedo(module: usize, b: (i32, i32, i32, i32)) -> Result<Window> {
    let instance = HINSTANCE(module as _);
    let name = w!("ModMenu.Speedo.1");
    let class = WNDCLASSW {
        lpfnWndProc: Some(proc),
        hInstance: instance,
        lpszClassName: name,
        ..Default::default()
    };
    if RegisterClassW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
        return Err(Error::from_thread());
    }
    let window = Window(CreateWindowExW(
        WS_EX_NOREDIRECTIONBITMAP
            | WS_EX_LAYERED
            | WS_EX_TRANSPARENT
            | WS_EX_NOACTIVATE
            | WS_EX_TOOLWINDOW
            | WS_EX_TOPMOST,
        name,
        w!("Mods · Speedometer"),
        WS_POPUP,
        b.0,
        b.1,
        b.2,
        b.3,
        None,
        None,
        Some(instance),
        None,
    )?);
    SetLayeredWindowAttributes(window.0, COLORREF(0), 255, LWA_ALPHA)?;
    Ok(window)
}

/// One UI-loop step of the speedometer window. `show` is false while the menu is hidden;
/// off/not in a vehicle/game not foreground also hide it. Switching the speedometer off
/// destroys the window.
pub(crate) unsafe fn speedo_step(sw: &mut Option<SpeedoWindow>, m: &Menu, module: usize, show: bool) {
    if !m.tabs.hud.speedometer {
        *sw = None;
        return;
    }
    let hide = |sw: &mut Option<SpeedoWindow>| {
        if let Some(o) = sw.as_mut()
            && o.shown
        {
            let _ = unsafe { ShowWindow(o.window.0, SW_HIDE) };
            o.shown = false;
        }
    };
    let Some(game) = (if show { front() } else { None }) else { return hide(sw) };
    let mut rect = RECT::default();
    let mut p = POINT::default();
    if GetClientRect(game, &mut rect).is_err()
        || rect.right < 100
        || rect.bottom < 100
        || !ClientToScreen(game, &mut p).as_bool()
    {
        return hide(sw);
    }
    let Some(mut layer) = crate::tabs::hud::speedo_layer(m, rect.right as f32, rect.bottom as f32) else {
        return hide(sw);
    };
    let b = (p.x + layer.x as i32, p.y + layer.y as i32, layer.w as i32, layer.h as i32);
    // Window-local now: the window itself sits at the layer position.
    layer.x = 0.;
    layer.y = 0.;
    if sw.is_none() {
        let made = create_speedo(module, b)
            .and_then(|window| Ok((Renderer::new(window.0)?, window)));
        match made {
            Ok((renderer, window)) => {
                log(format!(
                    "speedo: blur_window mode=none clip=none hwnd={:?} rect={},{} {}x{} result=ok err=",
                    window.0 .0, b.0, b.1, b.2, b.3
                ));
                *sw = Some(SpeedoWindow { renderer, window, placed: b, shown: false });
            }
            Err(e) => {
                log(format!("speedo: blur_window mode=none clip=none hwnd=0 result=fail err={e}"));
                return;
            }
        }
    }
    let Some(o) = sw.as_mut() else { return };
    if o.placed != b {
        if let Err(e) = SetWindowPos(o.window.0, Some(HWND_TOPMOST), b.0, b.1, b.2, b.3, SWP_NOACTIVATE) {
            log(format!("speedo: blur_window move failed err={e}"));
            *sw = None;
            return;
        }
        o.placed = b;
    }
    if let Err(e) = o.renderer.paint_overlay(vec![layer]) {
        log(format!("speedo: blur_window paint failed err={e}"));
        *sw = None;
        return;
    }
    if !o.shown {
        let _ = ShowWindow(o.window.0, SW_SHOWNOACTIVATE);
        o.shown = true;
    }
}

pub unsafe fn game(module: usize) -> Result<()> {
    if crate::init_dir(module).is_none() {
        let err = Error::from_thread();
        log(format!("ui: init_dir failed: {err}"));
        return Err(err);
    }
    if let Err(e) = CoInitializeEx(None, COINIT_MULTITHREADED).ok() {
        if e.code() == RPC_E_CHANGED_MODE {
            log(format!("ui: CoInitializeEx returned RPC_E_CHANGED_MODE ({e}); continuing"));
        } else {
            log(format!("ui: CoInitializeEx failed: {e}"));
            return Err(e);
        }
    }
    SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    input_block::install();
    let mut msg = MSG::default();
    let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
    let mut m = Menu::fake();
    m.live = true;
    m.load_settings();
    m.detected_pad = crate::pad::detect_connected_pad();
    log(format!(
        "ui: ready (ToggleKey={} [vk={}], ControllerOpen={}, Language={}, ButtonIcons={}, PadStyle={})",
        key_ini_name(m.toggle_key),
        m.toggle_key,
        m.pad_combo.ini_value(),
        m.language.code(),
        m.button_icons.ini_value(),
        m.pad_style().label()
    ));
    crate::tabs::init_menu(&mut m);
    let mut held = down(m.toggle_key);
    let mut pressed_logged = false;
    let mut pad_reader = XInputReader::default();
    let mut pad_tracker = PadTracker::default();
    let mut edges=Edges::default();
    for k in 1..=254{edges.key(k,down(k));}
    let outer_start = Instant::now();
    let mut capture_ticks = 0u32;
    let mut idle: Option<IdleOverlay> = None;
    let mut speedo: Option<SpeedoWindow> = None;
    loop {
        std::thread::sleep(Duration::from_millis(16));
        capture_ticks = capture_ticks.wrapping_add(1);
        if capture_ticks % 12 == 0 {
            crate::tabs::poll_idle();
            crate::core::perf::maybe_log();
        }
        let pressed = down(m.toggle_key);
        if pressed && !pressed_logged {
            pressed_logged = true;
            log(format!(
                "ui: toggle key {} [vk={}] seen pressed (raw high bit set)",
                key_ini_name(m.toggle_key),
                m.toggle_key
            ));
        }
        let kb_edge = pressed && !held;
        held = pressed;
        let mut pad_edge = false;
        let mut pad_snap = None;
        if let Some(pad) = pad_reader.poll() {
            let ev = pad_tracker.update(
                pad,
                m.pad_combo,
                outer_start.elapsed().as_millis() as u64,
            );
            pad_edge = ev.toggle;
            pad_snap = Some(pad);
        }
        let ready=!RUNNING.load(Acquire)&&front().is_some()&&!kb_edge&&!pad_edge;
        if let Some(pad)=pad_snap{edges.pad(&mut m,pad,ready,false);}
        for index in 0..m.binds.rows.len(){
            if let Some(k)=m.binds.rows[index].key && edges.key(k,down(k)) && ready{
                m.fire(Input::Key(k),false);
            }
        }
        if crate::tabs::needs_fiber(&m) {
            // ESP must also work before the menu has ever been opened (persisted
            // mode or a closed-menu hotkey), so start the shared server fiber here.
            sound::init(module);
        }
        if !kb_edge && !pad_edge {
            idle_overlay_step(&mut idle, &m, module);
            speedo_step(&mut speedo, &m, module, true);
            continue;
        }
        let in_front = front().is_some();
        if RUNNING.load(Acquire) || !in_front {
            log(format!(
                "ui: toggle edge ignored (running={}, foreground={in_front})",
                RUNNING.load(Acquire)
            ));
            continue;
        }
        if kb_edge && !pad_edge && modified() {
            log("ui: toggle edge ignored (modifier key held)");
            continue;
        }
        while PeekMessageW(&mut msg, None, ACTION, ACTION, PM_REMOVE).as_bool() {}
        while PeekMessageW(&mut msg, None, CAPTURE, CAPTURE, PM_REMOVE).as_bool() {}
        // Reopen where the menu was closed (session-only): keep page, row, scroll
        // and back-navigation path; only cancel key capture and re-clamp the cursor.
        m.prepare_open();
        if let Some((before, after)) = m.refresh_detected_pad() {
            crate::pad::log_style_change(before, after);
        }
        m.using_pad = pad_edge && !kb_edge;
        if let Some(pad) = pad_snap {
            pad_tracker.reset_menu_edges(pad, m.pad_combo);
        }
        m.update_bind_paths();
        crate::tabs::on_open(&mut m);
        TYPING.store(m.typing(), Release);
        log(format!(
            "ui: menu opening (trigger={}, toggle={} [vk={}])",
            if kb_edge && pad_edge {
                "keyboard+pad"
            } else if kb_edge {
                "keyboard"
            } else {
                "pad"
            },
            key_ini_name(m.toggle_key),
            m.toggle_key
        ));
        sync_binds(&m);
        for k in [1,2,4,5,6]{edges.key(k,down(k));}
        idle = None;
        if let Err(e) = start(module, m.toggle_key) {
            log(format!("ui: hook start failed: {e}"));
            continue;
        }
        let result = session(&mut m, module, &mut pad_reader, &mut pad_tracker,
            &mut edges, &mut speedo);
        m.binds.capture=None;
        for k in 1..=254{edges.key(k,down(k));}
        crate::tabs::on_overlay_closed();
        input_block::stop_blocking();
        set_capturing(false);
        OPEN.store(false, Release);
        m.capturing_key = false;
        m.save();
        held = down(m.toggle_key);
        if let Some(pad) = pad_reader.poll() {
            pad_tracker.reset_menu_edges(pad, m.pad_combo);
        }
        crate::tabs::on_session_end();
        match result {
            Ok(()) => log("ui: menu closed"),
            Err(e) => log(format!("ui: menu session error: {e}")),
        }
    }
}
pub fn preview() -> Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let mut args = std::env::args_os().skip(1);
        if let Some(arg) = args.next() {
            if arg == "--shots"
                && let Some(dir) = args.next()
            {
                return shots(Path::new(&dir));
            }
            return Err(Error::from(E_INVALIDARG));
        }
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let mut m = Menu::fake();
        crate::tabs::init_menu(&mut m);
        let mut pad_reader = XInputReader::default();
        let mut pad_tracker = PadTracker::default();
        session(
            &mut m,
            GetModuleHandleW(None)?.0 as usize,
            &mut pad_reader,
            &mut pad_tracker,
            &mut Edges::default(),
            &mut None,
        )
    }
}

/// Final overlay scale: screen scale x menu size, shrunk so the menu (placed at 36/90 px
/// design offsets) always fits inside the game window.
pub fn menu_scale(base: f32, size: crate::menu::MenuScale, w: f32, h: f32, menu_h: f32) -> f32 {
    let fit = ((w - 36. * base) / ui::W).min((h - 90. * base) / menu_h);
    (base * size.factor()).min(fit).max(0.2)
}
