#![expect(unsafe_code, reason = "Cursor rasterization and layered-window GDI calls live here")]

use core::ffi::c_void;
use core::mem::DropGuard;
use core::ptr;
use core::sync::atomic::Ordering;

use crate::blur::{
    BlendTarget, CopyCmd, MAX_CURSOR_DIM, ScaledSprite, Sprite, blend_copies_into_bgra,
    extract_alpha_bgra,
};
use crate::win::{
    self, AC_SRC_ALPHA, AC_SRC_OVER, BLANK_ACTIVE, BlendFunction, CopyImage, CreateCompatibleDC,
    CreateWindowExW, DI_NORMAL, DeleteDC, DeleteObject, DeregisterShellHookWindow, DestroyCursor,
    DestroyWindow, DibSurface, DrawIconEx, GW_HWNDPREV, GdiFlush, GetIconInfo, GetObjectW,
    GetWindow, HKEY_CURRENT_USER, HWND_TOPMOST, Handle, IMAGE_CURSOR, InflateRect, IntersectRect,
    LR_LOADFROMFILE, LoadCursorW, LoadImageW, MONITOR_DEFAULTTONEAREST, MonitorFromPoint, Point,
    RIDEV_INPUTSINK, RIDEV_REMOVE, RRF_RT_REG_SZ, RawInputDevice, Rect, RegGetValueW,
    RegisterRawInputDevices, RegisterShellHookWindow, RegisterWindowMessageW, SWP_HIDEWINDOW,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SelectObject,
    SetWindowPos, Size, ULW_ALPHA, UnionRect, UpdateLayeredWindowIndirect, UpdateLayeredWindowInfo,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    is_visible_uncloaked, monitor_info, wide, window_intersects, zeroed_pod,
};

const MAX_SPRITES: usize = 16;

struct SpriteEntry {
    handle: Handle,
    size: u32,
    sprite: Sprite,
}

struct EmptyEntry {
    handle: Handle,
    time_ms: f64,
}

pub(crate) struct SpriteCache {
    entries: Vec<SpriteEntry>,
    empties: Vec<EmptyEntry>,
    last_idx: Option<usize>,
    next_id: u32,
    black_buf: Vec<u8>,
    white_buf: Vec<u8>,
}

impl SpriteCache {
    pub(crate) fn new() -> Self {
        Self {
            entries: Vec::with_capacity(MAX_SPRITES),
            empties: Vec::with_capacity(MAX_SPRITES),
            last_idx: None,
            next_id: 0,
            black_buf: Vec::new(),
            white_buf: Vec::new(),
        }
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.empties.clear();
        self.last_idx = None;
    }

    pub(crate) fn last(&self) -> Option<&Sprite> {
        self.entries.get(self.last_idx?).map(|entry| &entry.sprite)
    }

    pub(crate) fn is_empty_cursor(&mut self, handle: Handle, now_ms: f64) -> bool {
        let Some(pos) = self.empties.iter().position(|e| e.handle == handle) else {
            return false;
        };
        if self.empties.get(pos).is_some_and(|e| now_ms - e.time_ms >= 2000.0) {
            let _old = self.empties.swap_remove(pos);
            return false;
        }
        true
    }

    pub(crate) fn resolve(&mut self, handle: Handle, size: u32, now_ms: f64) -> bool {
        if let Some(pos) = self.entries.iter().position(|e| e.handle == handle && e.size == size) {
            self.last_idx = Some(pos);
            return true;
        }
        if self.is_empty_cursor(handle, now_ms) {
            return false;
        }
        let hidden_before = BLANK_ACTIVE.load(Ordering::Acquire);
        let (maybe_sprite, empty) = grab_cursor_sprite(
            handle,
            size,
            &mut self.next_id,
            &mut self.black_buf,
            &mut self.white_buf,
        );
        if let Some(sprite) = maybe_sprite
            && !BLANK_ACTIVE.load(Ordering::Acquire)
        {
            if self.entries.len() == MAX_SPRITES {
                self.clear();
            }
            let idx = self.entries.len();
            self.entries.push(SpriteEntry { handle, size, sprite });
            self.last_idx = Some(idx);
            return true;
        }
        if empty && !hidden_before && !BLANK_ACTIVE.load(Ordering::Acquire) {
            if self.empties.len() == MAX_SPRITES {
                self.empties.clear();
            }
            self.empties.push(EmptyEntry { handle, time_ms: now_ms });
        }
        false
    }
}

fn load_cursor_at_size(handle: Handle, size: i32) -> Handle {
    for (id, name) in win::STANDARD_CURSORS {
        let res_id = ptr::without_provenance::<u16>(usize::from(id));
        // SAFETY: Compares against the shared system cursor handle (not destroyed).
        if unsafe { LoadCursorW(ptr::null_mut(), res_id) } != handle {
            continue;
        }
        let (sk, nm) = (wide("Control Panel\\Cursors"), wide(name));
        let (mut path, mut cb) = ([0u16; 260], 520u32);
        // SAFETY: Reads cursor scheme path into stack buffer `path`.
        let ok = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER, sk.as_ptr(), nm.as_ptr(), RRF_RT_REG_SZ,
                ptr::null_mut(), path.as_mut_ptr().cast::<c_void>(), &raw mut cb,
            )
        };
        let mut loaded = ptr::null_mut();
        if ok == win::ERROR_SUCCESS && path.first().copied().unwrap_or(0) != 0 {
            // SAFETY: Loads an owned cursor copy from the scheme file.
            loaded = unsafe { LoadImageW(ptr::null_mut(), path.as_ptr(), IMAGE_CURSOR, size, size, LR_LOADFROMFILE) };
        }
        if loaded.is_null() {
            // SAFETY: Loads an owned cursor copy from Windows' built-in cursor resource.
            loaded = unsafe { LoadImageW(ptr::null_mut(), res_id, IMAGE_CURSOR, size, size, 0) };
        }
        if !loaded.is_null() {
            return loaded;
        }
        break;
    }
    // SAFETY: Creates an owned resized copy of a non-standard cursor.
    unsafe { CopyImage(handle, IMAGE_CURSOR, size, size, 0) }
}

fn inspect_cursor(handle: Handle) -> Option<(i32, i32, u32, u32)> {
    // SAFETY: `IconInfo` is a valid all-zero POD struct.
    let mut info: win::IconInfo = unsafe { zeroed_pod() };
    // SAFETY: `handle` comes from `GetCursorInfo` or our owned copy.
    if unsafe { GetIconInfo(handle, &raw mut info) } == 0 {
        return None;
    }
    let _mask = DropGuard::new(info.hbm_mask, |bm| {
        if !bm.is_null() {
            // SAFETY: `GetIconInfo` returns owned bitmaps callers must delete.
            let _d = unsafe { DeleteObject(bm) };
        }
    });
    let _color = DropGuard::new(info.hbm_color, |bm| {
        if !bm.is_null() {
            // SAFETY: `GetIconInfo` returns owned bitmaps callers must delete.
            let _d = unsafe { DeleteObject(bm) };
        }
    });
    let target = if info.hbm_color.is_null() { info.hbm_mask } else { info.hbm_color };
    if target.is_null() {
        return None;
    }
    // SAFETY: `Bitmap` is a valid all-zero POD struct.
    let mut bm: win::Bitmap = unsafe { zeroed_pod() };
    let cb = i32::try_from(size_of::<win::Bitmap>()).ok()?;
    // SAFETY: `target` is a valid non-null HBITMAP.
    if unsafe { GetObjectW(target, cb, (&raw mut bm).cast::<c_void>()) } <= 0 {
        return None;
    }
    let logical_h = if info.hbm_color.is_null() { bm.height / 2 } else { bm.height };
    Some((bm.width, logical_h, info.x_hotspot, info.y_hotspot))
}

fn grab_cursor_sprite(
    handle: Handle,
    target_size: u32,
    next_id: &mut u32,
    black_buf: &mut Vec<u8>,
    white_buf: &mut Vec<u8>,
) -> (Option<Sprite>, bool) {
    let Ok(target_i32) = i32::try_from(target_size.clamp(16, MAX_CURSOR_DIM)) else {
        return (None, false);
    };
    let Some((mut w, mut h, mut hx, mut hy)) = inspect_cursor(handle) else {
        return (None, false);
    };
    let sized = if w == target_i32 { ptr::null_mut() } else { load_cursor_at_size(handle, target_i32) };
    let _sized_g = DropGuard::new(sized, |cur| {
        if !cur.is_null() {
            // SAFETY: Owned cursor returned by `LoadImageW` or `CopyImage`.
            let _d = unsafe { DestroyCursor(cur) };
        }
    });
    let draw_h = if !sized.is_null() && let Some((sw, sh, shx, shy)) = inspect_cursor(sized) {
        w = sw; h = sh; hx = shx; hy = shy;
        sized
    } else {
        handle
    };
    if w <= 0 || h <= 0 || w > 256 || h > 256 {
        return (None, false);
    }
    // SAFETY: Creates a memory DC compatible with the primary screen format.
    let mem_dc = unsafe { CreateCompatibleDC(ptr::null_mut()) };
    if mem_dc.is_null() {
        return (None, false);
    }
    let _dc_g = DropGuard::new(mem_dc, |dc| {
        // SAFETY: Owned memory DC.
        let _d = unsafe { DeleteDC(dc) };
    });
    let Some(mut dib) = DibSurface::create(mem_dc, w, h) else {
        return (None, false);
    };
    // SAFETY: Both `mem_dc` and `dib.bitmap` are valid.
    let prev = unsafe { SelectObject(mem_dc, dib.bitmap) };
    if prev.is_null() {
        return (None, false);
    }
    let _restore = DropGuard::new(prev, |old| {
        // SAFETY: Deselect DIB before `dib` and `mem_dc` drop.
        let _r = unsafe { SelectObject(mem_dc, old) };
    });

    dib.as_bytes_mut().fill(0x00);
    // SAFETY: `mem_dc` holds a valid `w x h` DIB.
    if unsafe { DrawIconEx(mem_dc, 0, 0, draw_h, w, h, 0, ptr::null_mut(), DI_NORMAL) } == 0 {
        return (None, false);
    }
    // SAFETY: Flushes GDI before reading DIB bytes directly.
    let _f1 = unsafe { GdiFlush() };
    black_buf.clear();
    black_buf.extend_from_slice(dib.as_bytes_mut());

    dib.as_bytes_mut().fill(0xFF);
    // SAFETY: `mem_dc` holds a valid `w x h` DIB.
    if unsafe { DrawIconEx(mem_dc, 0, 0, draw_h, w, h, 0, ptr::null_mut(), DI_NORMAL) } == 0 {
        return (None, false);
    }
    // SAFETY: Flushes GDI before reading DIB bytes directly.
    let _f2 = unsafe { GdiFlush() };
    white_buf.clear();
    white_buf.extend_from_slice(dib.as_bytes_mut());

    let mut pixels = Vec::new();
    if !extract_alpha_bgra(black_buf, white_buf, &mut pixels) {
        return (None, true);
    }
    let (Ok(wu), Ok(hu)) = (u32::try_from(w), u32::try_from(h)) else {
        return (None, false);
    };
    *next_id = next_id.wrapping_add(1).max(1);
    (Some(Sprite { id: *next_id, width: wu, height: hu, hot_x: hx.min(wu), hot_y: hy.min(hu), pixels }), false)
}

pub(crate) struct Overlay {
    pub(crate) hwnd: Handle,
    mem_dc: Handle,
    old_bitmap: Handle,
    surface: Option<DibSurface>,
    canvas_w: i32,
    canvas_h: i32,
    placed: bool,
    pub(crate) shown: bool,
    blocked_frames: u32,
    win: Rect,
    inked: Rect,
}

impl Overlay {
    pub(crate) fn create(class_name: &[u16], h_instance: Handle) -> Option<(Self, usize)> {
        let title = wide("");
        let ex = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE;
        // SAFETY: Class was registered on this thread with `h_instance`.
        let hwnd = unsafe { CreateWindowExW(ex, class_name.as_ptr(), title.as_ptr(), WS_POPUP, 0, 0, 1, 1, ptr::null_mut(), ptr::null_mut(), h_instance, ptr::null_mut()) };
        if hwnd.is_null() {
            return None;
        }
        let hwnd_g = DropGuard::new(hwnd, |w| {
            // SAFETY: Owned window handle.
            let _d = unsafe { DestroyWindow(w) };
        });
        // SAFETY: Memory DC compatible with primary screen format.
        let mem_dc = unsafe { CreateCompatibleDC(ptr::null_mut()) };
        if mem_dc.is_null() {
            return None;
        }
        let mem_g = DropGuard::new(mem_dc, |dc| {
            // SAFETY: Owned memory DC.
            let _d = unsafe { DeleteDC(dc) };
        });
        if !listen_to_mouse(hwnd, true) {
            return None;
        }
        let shell_name = wide("SHELLHOOK");
        // SAFETY: Registers the shell hook broadcast message.
        let shell_msg = unsafe { RegisterWindowMessageW(shell_name.as_ptr()) };
        // SAFETY: Registers `hwnd` to receive shell activation notifications.
        let _hook = unsafe { RegisterShellHookWindow(hwnd) };
        Some((
            Self {
                hwnd: DropGuard::dismiss(hwnd_g),
                mem_dc: DropGuard::dismiss(mem_g),
                old_bitmap: ptr::null_mut(),
                surface: None,
                canvas_w: 0,
                canvas_h: 0,
                placed: false,
                shown: false,
                blocked_frames: 0,
                win: Rect::default(),
                inked: Rect::default(),
            },
            usize::try_from(shell_msg).unwrap_or(0),
        ))
    }

    pub(crate) fn release_canvas(&mut self) {
        if self.surface.is_some() {
            // SAFETY: Deselect DIB before `self.surface` drops and deletes it.
            let _r = unsafe { SelectObject(self.mem_dc, self.old_bitmap) };
            self.surface = None;
            self.old_bitmap = ptr::null_mut();
        }
        self.canvas_w = 0;
        self.canvas_h = 0;
        self.inked = Rect::default();
    }

    fn ensure_canvas(&mut self, w: i32, h: i32) -> bool {
        if self.surface.is_some() && w <= self.canvas_w && h <= self.canvas_h {
            return true;
        }
        let nw = ((w.saturating_add(127)) / 128).saturating_mul(128).max(self.canvas_w);
        let nh = ((h.saturating_add(127)) / 128).saturating_mul(128).max(self.canvas_h);
        self.release_canvas();
        let Some(dib) = DibSurface::create(self.mem_dc, nw, nh) else { return false };
        // SAFETY: Both `mem_dc` and `dib.bitmap` are valid.
        let old = unsafe { SelectObject(self.mem_dc, dib.bitmap) };
        if old.is_null() {
            return false;
        }
        self.old_bitmap = old;
        self.surface = Some(dib);
        self.canvas_w = nw;
        self.canvas_h = nh;
        true
    }

    fn wipe_inked(&mut self) {
        if self.inked.is_empty() {
            return;
        }
        let (Ok(cw), Some(dib)) = (usize::try_from(self.canvas_w), self.surface.as_mut()) else {
            self.inked = Rect::default();
            return;
        };
        let (Ok(top), Ok(bottom), Ok(left), Ok(right)) = (
            usize::try_from(self.inked.top.max(0)),
            usize::try_from(self.inked.bottom.max(0)),
            usize::try_from(self.inked.left.max(0)),
            usize::try_from(self.inked.right.max(0)),
        ) else {
            self.inked = Rect::default();
            return;
        };
        let (stride, row_len) = (cw.saturating_mul(4), right.saturating_sub(left).saturating_mul(4));
        let bytes = dib.as_bytes_mut();
        for row in top..bottom {
            let start = row.saturating_mul(stride).saturating_add(left.saturating_mul(4));
            if let Some(slice) = bytes.get_mut(start..start.saturating_add(row_len)) {
                slice.fill(0);
            }
        }
        self.inked = Rect::default();
    }

    fn update_layered(&mut self, dirty: Option<Rect>) -> bool {
        let dst = Point { x: self.win.left, y: self.win.top };
        let size = Size { cx: self.win.right.saturating_sub(self.win.left), cy: self.win.bottom.saturating_sub(self.win.top) };
        let src = Point::default();
        let blend = BlendFunction { blend_op: AC_SRC_OVER, blend_flags: 0, source_constant_alpha: 255, alpha_format: AC_SRC_ALPHA };
        let dirty_rect = dirty.unwrap_or_default();
        let Ok(cb_size) = u32::try_from(size_of::<UpdateLayeredWindowInfo>()) else { return false };
        let info = UpdateLayeredWindowInfo {
            cb_size,
            hdc_dst: ptr::null_mut(),
            ppt_dst: &raw const dst,
            psize: &raw const size,
            hdc_src: self.mem_dc,
            ppt_src: &raw const src,
            cr_key: 0,
            pblend: &raw const blend,
            dw_flags: ULW_ALPHA,
            prc_dirty: if dirty.is_some() { &raw const dirty_rect } else { ptr::null() },
        };
        // SAFETY: All pointers in `info` remain valid for the duration of the call.
        let ok = unsafe { UpdateLayeredWindowIndirect(self.hwnd, &raw const info) } != 0;
        if !ok {
            self.placed = false;
        }
        ok
    }

    pub(crate) fn show(&mut self, visible: bool) {
        if self.shown == visible {
            return;
        }
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE
            | if visible { SWP_SHOWWINDOW } else { SWP_HIDEWINDOW | SWP_NOZORDER };
        // SAFETY: `self.hwnd` is owned by this thread.
        let _pos = unsafe { SetWindowPos(self.hwnd, HWND_TOPMOST, 0, 0, 0, 0, flags) };
        self.shown = visible;
        if !visible {
            self.blocked_frames = 0;
        }
    }

    fn raise_if_covered_in_band(&mut self) -> bool {
        let mut prev = self.hwnd;
        let mut covered = false;
        for _ in 0..16 {
            // SAFETY: Walks preceding Z-order siblings in our own window band.
            let next = unsafe { GetWindow(prev, GW_HWNDPREV) };
            if next.is_null() {
                break;
            }
            prev = next;
            if is_visible_uncloaked(next) && window_intersects(next, self.win) {
                covered = true;
                break;
            }
        }
        if !covered {
            self.blocked_frames = 0;
            return false;
        }
        // SAFETY: Promotes our click-through overlay within its own band.
        let _r = unsafe { SetWindowPos(self.hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
        // SAFETY: Checks whether a sibling still sits ahead of our overlay.
        let top = unsafe { GetWindow(self.hwnd, GW_HWNDPREV) };
        let still = !top.is_null() && is_visible_uncloaked(top) && window_intersects(top, self.win);
        self.blocked_frames = if still { self.blocked_frames.saturating_add(1) } else { 0 };
        self.blocked_frames >= 2
    }

    pub(crate) fn shrink(&mut self) {
        if !self.placed || self.surface.is_none() || self.shown {
            return;
        }
        self.wipe_inked();
        self.win.right = self.win.left.saturating_add(1);
        self.win.bottom = self.win.top.saturating_add(1);
        let _ok = self.update_layered(None);
    }

    pub(crate) fn paint(&mut self, scaled: &ScaledSprite, copies: &[CopyCmd], frame: Rect, anchor: Point) -> (bool, bool) {
        let need_place = self.surface.is_none() || !self.placed
            || frame.left < self.win.left || frame.top < self.win.top
            || frame.right > self.win.right || frame.bottom > self.win.bottom;
        let prev_inked = self.inked;

        if need_place {
            // SAFETY: Queries monitor enclosing `anchor`.
            let mon = unsafe { MonitorFromPoint(anchor, MONITOR_DEFAULTTONEAREST) };
            let Some(mi) = monitor_info(mon) else { return (false, false) };
            let mut mon_rect = mi.monitor;
            let hw = mon_rect.right.saturating_sub(mon_rect.left) / 4;
            let hh = mon_rect.bottom.saturating_sub(mon_rect.top) / 4;
            let margin = i32::try_from(scaled.width.max(scaled.height)).unwrap_or(64);
            let mut target = Rect {
                left: anchor.x.saturating_sub(hw),
                top: anchor.y.saturating_sub(hh),
                right: anchor.x.saturating_add(hw),
                bottom: anchor.y.saturating_add(hh),
            };
            // SAFETY: Valid stack `RECT` pointers.
            unsafe {
                let _i = InflateRect(&raw mut mon_rect, margin, margin);
                let _n = IntersectRect(&raw mut target, &raw const target, &raw const mon_rect);
                let _u = UnionRect(&raw mut target, &raw const target, &raw const frame);
            }
            if self.placed
                && target.right.saturating_sub(target.left) == self.win.right.saturating_sub(self.win.left)
                && target.bottom.saturating_sub(target.top) == self.win.bottom.saturating_sub(self.win.top)
            {
                target.right = target.right.saturating_add(1);
            }
            if !self.ensure_canvas(target.right.saturating_sub(target.left), target.bottom.saturating_sub(target.top)) {
                return (false, false);
            }
            self.win = target;
        }

        self.wipe_inked();
        let (base_x, base_y) = (frame.left.saturating_sub(self.win.left), frame.top.saturating_sub(self.win.top));
        let (frame_w, frame_h) = (frame.right.saturating_sub(frame.left), frame.bottom.saturating_sub(frame.top));
        let Ok(canvas_w) = usize::try_from(self.canvas_w) else { return (false, false) };
        if let Some(dib) = self.surface.as_mut() {
            blend_copies_into_bgra(dib.as_bytes_mut(), BlendTarget { canvas_w, frame_w, frame_h, base_x, base_y }, scaled, copies);
        }
        let curr_ink = Rect { left: base_x, top: base_y, right: base_x.saturating_add(frame_w), bottom: base_y.saturating_add(frame_h) };
        let mut dirty = Rect::default();
        // SAFETY: Valid stack `RECT` pointers.
        let _u = unsafe { UnionRect(&raw mut dirty, &raw const prev_inked, &raw const curr_ink) };
        self.inked = curr_ink;
        if !self.update_layered((!need_place).then_some(dirty)) {
            return (false, false);
        }
        self.placed = true;
        self.show(true);
        (true, self.raise_if_covered_in_band())
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        self.show(false);
        self.shrink();
        // SAFETY: Clean up shell hook before destroying `hwnd`.
        let _u = unsafe { DeregisterShellHookWindow(self.hwnd) };
        let _m = listen_to_mouse(self.hwnd, false);
        self.release_canvas();
        // SAFETY: Owned handles created in `Overlay::create`.
        unsafe {
            let _dc = DeleteDC(self.mem_dc);
            let _w = DestroyWindow(self.hwnd);
        }
    }
}

fn listen_to_mouse(hwnd: Handle, enable: bool) -> bool {
    let device = RawInputDevice {
        usage_page: 1,
        usage: 2,
        flags: if enable { RIDEV_INPUTSINK } else { RIDEV_REMOVE },
        target: if enable { hwnd } else { ptr::null_mut() },
    };
    let Ok(cb) = u32::try_from(size_of::<RawInputDevice>()) else { return false };
    // SAFETY: Registers or removes the mouse raw-input sink device.
    unsafe { RegisterRawInputDevices(&raw const device, 1, cb) != 0 }
}