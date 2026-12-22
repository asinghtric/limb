#![cfg_attr(not(test), windows_subsystem = "windows")]

mod blur;
mod overlay;
mod tray;
mod win;

#[expect(unsafe_code, reason = "Entry loop, wnd_proc, crash handler, and cursor-swap threads call Win32")]
mod engine {
    use core::ffi::c_void;
    use core::ptr;
    use core::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicUsize, Ordering};
    use std::collections::VecDeque;
    use std::mem::DropGuard;
    use std::sync::{Arc, Mutex, MutexGuard};
    use std::thread;
    use std::time::Instant;

    use crate::blur::{
        COPY_BUF, CopyCmd, DRAW_SPEED_CM, HIDE_SPEED_CM, HIDE_WHEN_FAST, HOLD_MS, MAX_CURSOR_DIM,
        MAX_SAMPLES, SHOW_WINDOW_MS, Sample, ScaledSprite, TRAIL_MS, build_copies, dist_samples,
        prepare_scaled_sprite, round_i32,
    };
    use crate::overlay::{Overlay, SpriteCache};
    use crate::tray::Tray;
    use crate::win::{
        self, BLANK_ACTIVE, CreateCursor, DefWindowProcW, DestroyCursor, DispatchMessageW,
        EXCEPTION_CONTINUE_SEARCH, Event, GetCurrentProcess, GetDpiForMonitor,
        GetForegroundWindow, GetModuleHandleW, GetRawInputData, GetSystemMetrics,
        GetSystemMetricsForDpi, GetWindowBandFn, HSHELL_WINDOWACTIVATED, Handle, INFINITE,
        MDT_EFFECTIVE_DPI, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY,
        MOUSE_MOVE_ABSOLUTE, MonitorFromPoint, Msg, MsgWaitForMultipleObjects, PM_REMOVE,
        PeekMessageW, Point, PostQuitMessage, PtInRect, QS_ALLINPUT, RID_INPUT, RIM_TYPEMOUSE,
        RawInput, RawInputHeader, Rect, RegisterClassW, SM_CXCURSOR, SM_CXVIRTUALSCREEN,
        SM_CYVIRTUALSCREEN, STATIC_CURSOR_IDS, SendHandle, SetEvent, SetSystemCursor,
        SetUnhandledExceptionFilter, TranslateMessage, UnregisterClassW, WAIT_OBJECT_0,
        WM_DESTROY, WM_DISPLAYCHANGE, WM_ENDSESSION, WM_INPUT, WM_QUIT, WM_SETTINGCHANGE,
        WndClassW, zeroed_pod,
    };

    static SHELL_HOOK_MSG: AtomicUsize = AtomicUsize::new(0);
    static MON_STALE: AtomicBool = AtomicBool::new(false);
    static SPRITES_STALE: AtomicBool = AtomicBool::new(false);
    static RECHECK_FRONT: AtomicBool = AtomicBool::new(false);
    static MOUSE_WAKE_HANDLE: AtomicUsize = AtomicUsize::new(0);

    struct SharedState {
        hist: VecDeque<Sample>,
        cur_handle: SendHandle,
        cur_visible: bool,
        hide_wanted: bool,
        picture_of: SendHandle,
        mon_cursor: u32,
    }

    struct Shared {
        start: Instant,
        gate: Mutex<SharedState>,
        moved: Event,
        mouse_wake: Event,
        hide_changed: Event,
        stop: AtomicBool,
        drawing: AtomicBool,
        draw_failed: AtomicBool,
        overlay_blocked: AtomicBool,
        mon_gap_ms: AtomicI32,
        own_integrity: i32,
        own_band: AtomicU32,
    }

    impl Shared {
        fn now_ms(&self) -> f64 { self.start.elapsed().as_secs_f64() * 1000.0 }
        fn lock_gate(&self) -> MutexGuard<'_, SharedState> {
            self.gate.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
        }
    }

    struct SamplerState {
        mon_rect: Rect,
        last_front: Handle,
        last_pt: Point,
        pointer_size: u32,
        main_dpi: u32,
        main_px_per_cm: f64,
        hide_px_per_cm: f64,
        jump_w: i32,
        jump_h: i32,
        last_move_ms: f64,
        last_fast_ms: f64,
        last_drawn_ms: f64,
        last_look_ms: f64,
        crossed_ms: Option<f64>,
        admin_front: bool,
        fast_enough: bool,
    }

    impl SamplerState {
        fn new() -> Self {
            Self {
                mon_rect: Rect::default(),
                last_front: ptr::null_mut(),
                last_pt: Point { x: i32::MIN, y: i32::MIN },
                pointer_size: 0,
                main_dpi: 96,
                main_px_per_cm: 0.0,
                hide_px_per_cm: 38.0,
                jump_w: 1536,
                jump_h: 864,
                last_move_ms: 0.0,
                last_fast_ms: 0.0,
                last_drawn_ms: 0.0,
                last_look_ms: -1000.0,
                crossed_ms: None,
                admin_front: false,
                fast_enough: false,
            }
        }

        fn check_foreground(&mut self, now_ms: f64, own_integrity: i32) {
            if RECHECK_FRONT.swap(false, Ordering::AcqRel) || now_ms - self.last_look_ms >= 500.0 {
                self.last_look_ms = now_ms;
                // SAFETY: Returns current foreground window handle or NULL.
                let front = unsafe { GetForegroundWindow() };
                if front != self.last_front {
                    self.last_front = front;
                    self.admin_front = win::higher_rights_foreground(front, own_integrity);
                }
            }
        }

        fn track_monitor(&mut self, ci: Option<(Handle, Point)>, now_ms: f64, stale: bool, shared: &Shared) -> (bool, u32) {
            let Some((_, pt)) = ci else { return (false, 32) };
            let mut resized = false;
            if pt.x != self.last_pt.x || pt.y != self.last_pt.y {
                if self.pointer_size != 0 && now_ms - self.last_move_ms >= 1000.0 {
                    let size = win::pointer_base_size();
                    resized = size != self.pointer_size;
                    self.pointer_size = size;
                }
                self.last_pt = pt;
            }
            // SAFETY: `self.mon_rect` is an initialized `RECT`.
            let new_mon = stale || resized || unsafe { PtInRect(&raw const self.mon_rect, pt) } == 0;
            if !new_mon {
                return (false, 32);
            }
            // SAFETY: Valid flag returns enclosing monitor.
            let mon = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
            if let Some(mi) = win::monitor_info(mon) {
                self.mon_rect = mi.monitor;
            }
            let (mut dpi, mut dpi_vert) = (96u32, 96u32);
            // SAFETY: Writes monitor DPI into stack locals.
            let _hr = unsafe { GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &raw mut dpi, &raw mut dpi_vert) };
            if stale || self.pointer_size == 0 {
                self.pointer_size = win::pointer_base_size();
            }
            // SAFETY: Reads base cursor width and virtual desktop dimensions.
            let (base_cur, vw, vh) = unsafe {
                (GetSystemMetricsForDpi(SM_CXCURSOR, dpi), GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN))
            };
            self.jump_w = vw.saturating_mul(2) / 5;
            self.jump_h = vh.saturating_mul(2) / 5;
            let mon_cursor = (self.pointer_size.saturating_mul(u32::try_from(base_cur).unwrap_or(32).max(16)) / 32)
                .clamp(16, MAX_CURSOR_DIM);
            if stale || self.main_px_per_cm <= 0.0 {
                // SAFETY: Returns primary monitor handle.
                let main_mon = unsafe { MonitorFromPoint(Point::default(), MONITOR_DEFAULTTOPRIMARY) };
                let (mut mdpi, mut mdpi_v) = (96u32, 96u32);
                // SAFETY: Writes primary monitor DPI into stack locals.
                let _mhr = unsafe { GetDpiForMonitor(main_mon, MDT_EFFECTIVE_DPI, &raw mut mdpi, &raw mut mdpi_v) };
                self.main_dpi = mdpi.max(1);
                self.main_px_per_cm = win::pixels_per_cm(main_mon, self.main_dpi);
            }
            self.hide_px_per_cm = self.main_px_per_cm * f64::from(dpi) / f64::from(self.main_dpi);
            shared.mon_gap_ms.store((500 / win::monitor_refresh_hz(mon).max(1)).max(3), Ordering::Release);
            (true, mon_cursor)
        }
    }

    /// # Safety
    /// Must only be invoked by Windows as the registered `WNDCLASSW` callback.
    unsafe extern "system" fn wnd_proc(hwnd: Handle, msg: u32, wp: usize, lp: isize) -> isize {
        let shell_msg = SHELL_HOOK_MSG.load(Ordering::Acquire);
        if shell_msg != 0 && usize::try_from(msg).ok() == Some(shell_msg) && (wp & 0x7FFF) == HSHELL_WINDOWACTIVATED {
            RECHECK_FRONT.store(true, Ordering::Release);
            signal_mouse_wake();
            return 0;
        }
        match msg {
            WM_INPUT if raw_mouse_moved(lp) => signal_mouse_wake(),
            WM_SETTINGCHANGE | WM_DISPLAYCHANGE => {
                MON_STALE.store(true, Ordering::Release);
                SPRITES_STALE.store(true, Ordering::Release);
            }
            WM_ENDSESSION if wp != 0 && BLANK_ACTIVE.load(Ordering::Acquire) => {
                win::reload_cursors();
                win::set_blank(false);
            }
            WM_DESTROY => {
                // SAFETY: Exits render loop cleanly.
                unsafe { PostQuitMessage(0) };
                return 0;
            }
            _ => {}
        }
        // SAFETY: Forward unhandled messages (including WM_INPUT cleanup) to Windows.
        unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
    }

    fn signal_mouse_wake() {
        let addr = MOUSE_WAKE_HANDLE.load(Ordering::Acquire);
        if addr != 0 {
            // SAFETY: Event handle remains live until `MOUSE_WAKE_HANDLE` is cleared before drop.
            let _ok = unsafe { SetEvent(ptr::without_provenance_mut(addr)) };
        }
    }

    fn raw_mouse_moved(l_param: isize) -> bool {
        let h_raw = ptr::without_provenance_mut::<c_void>(l_param.cast_unsigned());
        let (Ok(hdr), Ok(mut sz)) = (u32::try_from(size_of::<RawInputHeader>()), u32::try_from(size_of::<RawInput>())) else {
            return false;
        };
        // SAFETY: `RawInput` is a valid all-zero POD struct.
        let mut raw: RawInput = unsafe { zeroed_pod() };
        // SAFETY: `raw` is properly sized and aligned for mouse `RAWINPUT` data.
        let read = unsafe {
            GetRawInputData(h_raw, RID_INPUT, (&raw mut raw).cast::<c_void>(), &raw mut sz, hdr)
        };
        read != u32::MAX
            && raw.header.kind == RIM_TYPEMOUSE
            && (raw.mouse.last_x != 0 || raw.mouse.last_y != 0 || (raw.mouse.flags & MOUSE_MOVE_ABSOLUTE) != 0)
    }

    /// # Safety
    /// Registered via `SetUnhandledExceptionFilter` and invoked only by Windows SEH.
    unsafe extern "system" fn crash_filter(_info: *const c_void) -> i32 {
        if BLANK_ACTIVE.load(Ordering::Acquire) {
            win::reload_cursors();
        }
        EXCEPTION_CONTINUE_SEARCH
    }

    fn sampler_loop(shared: &Shared, own_hwnd: SendHandle, get_band: Option<GetWindowBandFn>) {
        win::boost_current_thread();
        let shell_classes: Vec<Vec<u16>> = win::SHELL_OCCLUDER_CLASSES.iter().map(|c| win::wide(c)).collect();
        let (mut st, mut timer) = (SamplerState::new(), win::TimerGuard::new());

        while !shared.stop.load(Ordering::Acquire) {
            let now_ms = shared.now_ms();
            st.check_foreground(now_ms, shared.own_integrity);
            let ci = win::query_cursor();
            let stale = ci.is_some() && MON_STALE.swap(false, Ordering::AcqRel);
            let (new_mon, mon_cursor) = st.track_monitor(ci, now_ms, stale, shared);

            let (mut want_hide, changed, cur_pt, was_hidden) =
                sample_step(shared, &mut st, ci, new_mon, mon_cursor, now_ms);

            if want_hide
                && let Some(pt) = cur_pt
                && win::is_occluded_by_higher_band(pt, own_hwnd.0, win::opt_band(shared.own_band.load(Ordering::Acquire)), get_band, &shell_classes)
            {
                want_hide = false;
                st.last_fast_ms = 0.0;
            }
            if want_hide != was_hidden {
                shared.lock_gate().hide_wanted = want_hide;
                shared.hide_changed.signal();
            }
            let draw_now = st.fast_enough || want_hide;
            shared.drawing.store(draw_now, Ordering::Release);
            if (changed || want_hide != was_hidden) && draw_now {
                st.last_drawn_ms = now_ms;
                shared.moved.signal();
            }

            let after = shared.now_ms();
            if after - st.last_drawn_ms < TRAIL_MS + 40.0 || want_hide {
                timer.set(true);
                let _w = shared.mouse_wake.wait(if want_hide { 2 } else { 10 });
            } else {
                timer.set(false);
                if st.fast_enough {
                    st.fast_enough = false;
                    shared.drawing.store(false, Ordering::Release);
                    st.crossed_ms = None;
                }
                let poll = if st.admin_front { if after - st.last_move_ms < 1000.0 { 10 } else { 100 } } else { INFINITE };
                let _w = shared.mouse_wake.wait(poll);
            }
        }
    }

    fn sample_step(
        shared: &Shared,
        st: &mut SamplerState,
        ci: Option<(Handle, Point)>,
        new_mon: bool,
        mon_cursor: u32,
        now_ms: f64,
    ) -> (bool, bool, Option<Point>, bool) {
        let mut guard = shared.lock_gate();
        let was_hidden = guard.hide_wanted;
        let Some((h_cursor, pt)) = ci else {
            guard.cur_visible = false;
            guard.hist.clear();
            return (false, false, None, was_hidden);
        };
        guard.cur_visible = true;
        if !BLANK_ACTIVE.load(Ordering::Acquire) {
            guard.cur_handle = SendHandle(h_cursor);
        }
        let changed = guard.hist.back().is_none_or(|p| p.pos_x != pt.x || p.pos_y != pt.y);
        let jumped = changed && guard.hist.back().is_some_and(|p| {
            pt.x.saturating_sub(p.pos_x).saturating_abs() > st.jump_w
                || pt.y.saturating_sub(p.pos_y).saturating_abs() > st.jump_h
        });
        if new_mon {
            guard.hist.clear();
            guard.mon_cursor = mon_cursor;
        } else if jumped {
            guard.hist.clear();
        }
        let sample = Sample { pos_x: pt.x, pos_y: pt.y, time_ms: now_ms };
        if let Some(last) = guard.hist.back_mut() && changed && (now_ms - last.time_ms) < 1.0 {
            *last = sample;
        } else if changed || guard.hist.back().is_none_or(|l| now_ms - l.time_ms >= 4.0) {
            if guard.hist.len() == MAX_SAMPLES {
                let _old = guard.hist.pop_front();
            }
            guard.hist.push_back(sample);
        }
        if changed {
            if now_ms - st.last_move_ms >= 1000.0 {
                st.last_look_ms = -1000.0;
            }
            st.last_move_ms = now_ms;
        }
        while guard.hist.len() > 1 && guard.hist.front().is_some_and(|o| now_ms - o.time_ms > TRAIL_MS) {
            let _old = guard.hist.pop_front();
        }
        let want_hide = eval_speed(shared, st, &guard.hist, now_ms, was_hidden);
        (want_hide, changed, Some(pt), was_hidden)
    }

    fn eval_speed(shared: &Shared, st: &mut SamplerState, hist: &VecDeque<Sample>, now_ms: f64, was_hidden: bool) -> bool {
        let (Some(&first), Some(&last)) = (hist.front(), hist.back()) else { return false };
        let dt = last.time_ms - first.time_ms;
        let mut recent_idx = hist.len().saturating_sub(1);
        while recent_idx > 0 && hist.get(recent_idx.saturating_sub(1)).is_some_and(|c| now_ms - c.time_ms <= SHOW_WINDOW_MS) {
            recent_idx -= 1;
        }
        let (mut path, mut recent_path, mut prev) = (0.0f64, 0.0f64, first);
        for (idx, &cur) in hist.iter().enumerate().skip(1) {
            let seg = dist_samples(prev, cur);
            path += seg;
            if idx > recent_idx {
                recent_path += seg;
            }
            prev = cur;
        }
        let speed = if dt >= 4.0 { path * 1000.0 / dt } else { 0.0 };
        let draw_at = f64::from(DRAW_SPEED_CM) * st.hide_px_per_cm * if st.fast_enough { 0.5 } else { 1.0 };
        let want_draw = hist.len() > 1 && (DRAW_SPEED_CM == 0 || (dt >= 4.0 && speed >= draw_at));
        if want_draw == st.fast_enough
            || hist.len() < 2
            || DRAW_SPEED_CM == 0
            || st.crossed_ms.is_some_and(|s| now_ms - s >= 16.0)
        {
            st.crossed_ms = None;
            st.fast_enough = want_draw;
        } else if st.crossed_ms.is_none() {
            st.crossed_ms = Some(now_ms);
        }

        if !HIDE_WHEN_FAST || shared.draw_failed.load(Ordering::Acquire) || shared.overlay_blocked.load(Ordering::Acquire) {
            return false;
        }
        let mut hide = was_hidden;
        if dt >= 8.0 {
            let hide_at = f64::from(HIDE_SPEED_CM) * st.hide_px_per_cm;
            let window_ms = now_ms - hist.get(recent_idx).map_or(first.time_ms, |p| p.time_ms);
            let recent_speed = if window_ms >= 4.0 { recent_path * 1000.0 / window_ms } else { speed };
            if speed > hide_at {
                hide = true;
                st.last_fast_ms = now_ms;
            } else if hide && recent_speed < hide_at * 0.5 && now_ms - st.last_fast_ms > HOLD_MS {
                hide = false;
            }
        }
        if hide && now_ms - st.last_move_ms > HOLD_MS + SHOW_WINDOW_MS {
            hide = false;
        }
        hide
    }

    fn hider_loop(shared: &Shared) {
        let (and_mask, xor_mask) = ([0xFFu8; 128], [0u8; 128]);
        while !shared.stop.load(Ordering::Acquire) {
            let (want, cur, pic) = {
                let g = shared.lock_gate();
                (g.hide_wanted, g.cur_handle, g.picture_of)
            };
            let is_blank = BLANK_ACTIVE.load(Ordering::Acquire);
            if want && !is_blank && !cur.is_null() && pic == cur {
                win::set_blank(true);
                for id in STATIC_CURSOR_IDS {
                    // SAFETY: 128-byte AND/XOR masks for a 32x32 1-bpp transparent cursor.
                    let blank = unsafe { CreateCursor(ptr::null_mut(), 0, 0, 32, 32, and_mask.as_ptr(), xor_mask.as_ptr()) };
                    // SAFETY: System takes ownership on success; destroy on failure.
                    if !blank.is_null() && unsafe { SetSystemCursor(blank, id) } == 0 {
                        // SAFETY: Call failed, so we still own `blank`.
                        let _d = unsafe { DestroyCursor(blank) };
                    }
                }
            } else if !want && is_blank {
                win::reload_cursors();
                win::set_blank(false);
            }
            let _w = shared.hide_changed.wait(INFINITE);
        }
        if BLANK_ACTIVE.load(Ordering::Acquire) {
            win::reload_cursors();
            win::set_blank(false);
        }
    }

    fn hide_overlay(shared: &Shared, overlay: &mut Overlay) {
        overlay.show(false);
        shared.overlay_blocked.store(false, Ordering::Release);
    }

    fn render_frame(
        shared: &Shared,
        overlay: &mut Overlay,
        sprites: &mut SpriteCache,
        scaled: &mut ScaledSprite,
        samples_buf: &mut Vec<Sample>,
        copies_buf: &mut Vec<CopyCmd>,
    ) -> bool {
        let (visible, handle, size) = {
            let g = shared.lock_gate();
            samples_buf.clear();
            let (a, b) = g.hist.as_slices();
            samples_buf.extend_from_slice(a);
            samples_buf.extend_from_slice(b);
            (g.cur_visible, g.cur_handle, g.mon_cursor)
        };
        if !visible || samples_buf.len() < 2 || !shared.drawing.load(Ordering::Acquire) {
            hide_overlay(shared, overlay);
            return false;
        }
        if SPRITES_STALE.swap(false, Ordering::AcqRel) && !BLANK_ACTIVE.load(Ordering::Acquire) {
            sprites.clear();
            *scaled = ScaledSprite::default();
        }
        let now_ms = shared.now_ms();
        let resolved = if BLANK_ACTIVE.load(Ordering::Acquire) {
            false
        } else if sprites.is_empty_cursor(handle.0, now_ms) {
            hide_overlay(shared, overlay);
            return false;
        } else {
            sprites.resolve(handle.0, size, now_ms)
        };
        if resolved {
            let mut g = shared.lock_gate();
            if g.picture_of != handle {
                g.picture_of = handle;
                shared.hide_changed.signal();
            }
        }
        let Some(sprite) = sprites.last() else {
            hide_overlay(shared, overlay);
            return false;
        };
        let Some((bounds, sw, sh)) = build_copies(samples_buf, now_ms, size, sprite, copies_buf) else {
            hide_overlay(shared, overlay);
            return false;
        };
        let Some(&last_pt) = samples_buf.last() else {
            hide_overlay(shared, overlay);
            return false;
        };
        if !prepare_scaled_sprite(sprite, sw, sh, scaled) {
            hide_overlay(shared, overlay);
            return false;
        }
        let frame = Rect {
            left: bounds.left,
            top: bounds.top,
            right: bounds.left.saturating_add(bounds.width),
            bottom: bounds.top.saturating_add(bounds.height),
        };
        let (ok, blocked) = overlay.paint(scaled, copies_buf, frame, Point { x: last_pt.pos_x, y: last_pt.pos_y });
        shared.draw_failed.store(!ok, Ordering::Release);
        shared.overlay_blocked.store(blocked, Ordering::Release);
        if blocked {
            let mut g = shared.lock_gate();
            if g.hide_wanted {
                g.hide_wanted = false;
                shared.hide_changed.signal();
            }
        }
        if !ok {
            overlay.show(false);
        }
        ok
    }

    fn render_loop(shared: &Shared, overlay: &mut Overlay) {
        let (mut sprites, mut scaled) = (SpriteCache::new(), ScaledSprite::default());
        let (mut samples_buf, mut copies_buf) = (Vec::with_capacity(MAX_SAMPLES), Vec::with_capacity(COPY_BUF));
        let (mut last_draw, mut trimmed, mut pending) = (-1000.0f64, true, false);
        let handles = [shared.moved.raw()];

        while !shared.stop.load(Ordering::Acquire) {
            let gap = f64::from(shared.mon_gap_ms.load(Ordering::Acquire).max(3));
            let wait = gap - (shared.now_ms() - last_draw);
            let timeout = if pending || overlay.shown {
                if wait > 0.0 { u32::try_from(round_i32(wait.ceil()).max(0)).unwrap_or(0) } else { 0 }
            } else if trimmed {
                INFINITE
            } else {
                1500
            };
            // SAFETY: Waits for `moved` or queued messages on the render thread.
            let res = unsafe { MsgWaitForMultipleObjects(1, handles.as_ptr(), 0, timeout, QS_ALLINPUT) };
            if res == WAIT_OBJECT_0 + 1 {
                if !pump_messages() {
                    break;
                }
                continue;
            }
            if res == WAIT_OBJECT_0 {
                pending = true;
            }
            if !pending && !overlay.shown {
                overlay.shrink();
                overlay.release_canvas();
                scaled = ScaledSprite::default();
                trimmed = true;
                continue;
            }
            if shared.now_ms() - last_draw < gap {
                continue;
            }
            pending = false;
            if render_frame(shared, overlay, &mut sprites, &mut scaled, &mut samples_buf, &mut copies_buf) {
                last_draw = shared.now_ms();
                trimmed = false;
            }
        }
    }

    fn pump_messages() -> bool {
        // SAFETY: `Msg` is a valid all-zero POD struct.
        let mut msg: Msg = unsafe { zeroed_pod() };
        // SAFETY: Drains all queued messages on the render thread.
        while unsafe { PeekMessageW(&raw mut msg, ptr::null_mut(), 0, 0, PM_REMOVE) } != 0 {
            if msg.message == WM_QUIT {
                return false;
            }
            // SAFETY: `msg` was populated by `PeekMessageW`.
            unsafe {
                let _t = TranslateMessage(&raw const msg);
                let _d = DispatchMessageW(&raw const msg);
            }
        }
        true
    }

    pub(crate) fn run() {
        let Some(mutex) = win::acquire_single_instance() else { return };
        let _mutex_g = DropGuard::new(mutex, |h| {
            // SAFETY: Owned for process lifetime.
            let _c = unsafe { win::CloseHandle(h) };
        });
        // SAFETY: Must run before window creation or cursor queries.
        let _dpi = unsafe { win::SetProcessDpiAwarenessContext(win::DPI_AWARE_PER_MONITOR_V2) };
        if win::reg_get_u32("Software\\LIMB", "CursorsHidden").is_some_and(|v| v != 0) {
            win::reload_cursors();
            win::set_blank(false);
        }
        // SAFETY: Restores cursors on fatal exceptions.
        let prev_filter = unsafe { SetUnhandledExceptionFilter(Some(crash_filter)) };
        let _filter_g = DropGuard::new(prev_filter, |p| {
            // SAFETY: Restores previous exception filter on clean exit.
            let _old = unsafe { SetUnhandledExceptionFilter(p) };
        });
        win::disable_timer_throttling();
        win::register_autostart();

        let (Some(moved), Some(mouse_wake), Some(hide_changed)) =
            (Event::create(), Event::create(), Event::create())
        else {
            return;
        };
        let shared = Arc::new(Shared {
            start: Instant::now(),
            gate: Mutex::new(SharedState {
                hist: VecDeque::with_capacity(MAX_SAMPLES),
                cur_handle: SendHandle::null(),
                cur_visible: false,
                hide_wanted: false,
                picture_of: SendHandle::null(),
                mon_cursor: 32,
            }),
            moved, mouse_wake, hide_changed,
            stop: AtomicBool::new(false),
            drawing: AtomicBool::new(false),
            draw_failed: AtomicBool::new(false),
            overlay_blocked: AtomicBool::new(false),
            mon_gap_ms: AtomicI32::new(7),
            // SAFETY: Queries own process integrity level.
            own_integrity: win::process_integrity(unsafe { GetCurrentProcess() }),
            own_band: AtomicU32::new(0),
        });

        let class_name = win::wide("LIMB_CursorBlurOverlay");
        // SAFETY: Null returns current executable `HINSTANCE`.
        let h_instance = unsafe { GetModuleHandleW(ptr::null()) };
        let wc = WndClassW {
            style: 0, lpfn_wnd_proc: Some(wnd_proc), cb_cls_extra: 0, cb_wnd_extra: 0,
            h_instance, h_icon: ptr::null_mut(), h_cursor: ptr::null_mut(),
            hbr_background: ptr::null_mut(), lpsz_menu_name: ptr::null(),
            lpsz_class_name: class_name.as_ptr(),
        };
        // SAFETY: `wc` and `class_name` outlive registration.
        if unsafe { RegisterClassW(&raw const wc) } == 0 {
            return;
        }
        let _class_g = DropGuard::new((), |()| {
            // SAFETY: `overlay` drops before this guard runs.
            let _u = unsafe { UnregisterClassW(class_name.as_ptr(), h_instance) };
        });
        let Some((mut overlay, shell_msg)) = Overlay::create(&class_name, h_instance) else { return };
        SHELL_HOOK_MSG.store(shell_msg, Ordering::Release);
        let _tray = Tray::create(h_instance);

        let get_band = win::load_get_window_band();
        shared.own_band.store(win::window_band(overlay.hwnd, get_band).unwrap_or(0), Ordering::Release);
        let own_hwnd = SendHandle(overlay.hwnd);
        win::boost_current_thread();
        MOUSE_WAKE_HANDLE.store(shared.mouse_wake.raw().addr(), Ordering::Release);
        let _wake_g = DropGuard::new((), |()| MOUSE_WAKE_HANDLE.store(0, Ordering::Release));

        let (s_sh, h_sh) = (Arc::clone(&shared), Arc::clone(&shared));
        let sampler = thread::Builder::new().spawn(move || sampler_loop(&s_sh, own_hwnd, get_band));
        let hider = thread::Builder::new().spawn(move || hider_loop(&h_sh));

        render_loop(&shared, &mut overlay);

        shared.stop.store(true, Ordering::Release);
        shared.mouse_wake.signal();
        shared.moved.signal();
        shared.hide_changed.signal();
        if let Ok(h) = sampler { let _j = h.join(); }
        if let Ok(h) = hider { let _j = h.join(); }
        if BLANK_ACTIVE.load(Ordering::Acquire) {
            win::reload_cursors();
            win::set_blank(false);
        }
    }
}

fn main() {
    engine::run();
}