#![expect(unsafe_code, reason = "System tray window, icon, and popup menu Win32 FFI lives here")]

use core::ptr;
use core::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use crate::win::{
    AppendMenuW, CreateIconFromResourceEx, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyIcon, DestroyMenu, DestroyWindow, GetCursorPos, GetSystemMetrics, Handle,
    IDI_APPLICATION, LoadIconW, MF_STRING, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE,
    NotifyIconDataW, Point, PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW,
    SM_CXSMICON, SetForegroundWindow, Shell_NotifyIconW, TPM_NONOTIFY, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, TrackPopupMenu, UnregisterClassW, WM_CONTEXTMENU, WM_LBUTTONUP, WM_NULL,
    WM_RBUTTONUP, WM_TRAY, WS_OVERLAPPEDWINDOW, WndClassW, wide, zeroed_pod,
};

const TRAY_ID: u32 = 1;
const LOGO_ICO: &[u8] = include_bytes!("app/logo.ico");

static TASKBAR_CREATED_MSG: AtomicU32 = AtomicU32::new(0);
static TRAY_ICON: AtomicUsize = AtomicUsize::new(0);

pub(crate) struct Tray {
    hwnd: Handle,
    icon: Handle,
    owns_icon: bool,
    h_instance: Handle,
    class_name: Vec<u16>,
}

impl Tray {
    pub(crate) fn create(h_instance: Handle) -> Option<Self> {
        let logo_icon = load_logo_icon();
        // SAFETY: Falls back to shared stock icon if embedded logo fails to decode.
        let icon = logo_icon.unwrap_or_else(|| unsafe { LoadIconW(ptr::null_mut(), IDI_APPLICATION) });
        let class_name = wide("LIMB_TrayIcon");
        let wc = WndClassW {
            style: 0,
            lpfn_wnd_proc: Some(tray_wnd_proc),
            cb_cls_extra: 0,
            cb_wnd_extra: 0,
            h_instance,
            h_icon: ptr::null_mut(),
            h_cursor: ptr::null_mut(),
            hbr_background: ptr::null_mut(),
            lpsz_menu_name: ptr::null(),
            lpsz_class_name: class_name.as_ptr(),
        };
        // SAFETY: `wc` and `class_name` stay alive during registration.
        if unsafe { RegisterClassW(&raw const wc) } == 0 {
            return None;
        }
        let title = wide("LIMB");
        // SAFETY: Class was registered above on this thread.
        let hwnd = unsafe {
            CreateWindowExW(0, class_name.as_ptr(), title.as_ptr(), WS_OVERLAPPEDWINDOW, 0, 0, 0, 0, ptr::null_mut(), ptr::null_mut(), h_instance, ptr::null_mut())
        };
        if hwnd.is_null() {
            // SAFETY: Unregister class on failed window creation.
            let _u = unsafe { UnregisterClassW(class_name.as_ptr(), h_instance) };
            return None;
        }
        let taskbar_name = wide("TaskbarCreated");
        // SAFETY: Registers Explorer-restart broadcast message.
        TASKBAR_CREATED_MSG.store(unsafe { RegisterWindowMessageW(taskbar_name.as_ptr()) }, Ordering::Release);
        TRAY_ICON.store(icon.addr(), Ordering::Release);
        let tray = Self { hwnd, icon, owns_icon: logo_icon.is_some(), h_instance, class_name };
        add_tray_icon(hwnd, icon).then_some(tray)
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        let data = notify_data(self.hwnd, self.icon);
        // SAFETY: Removes tray icon; absent icon is harmless on exit.
        let _r = unsafe { Shell_NotifyIconW(NIM_DELETE, &raw const data) };
        TASKBAR_CREATED_MSG.store(0, Ordering::Release);
        TRAY_ICON.store(0, Ordering::Release);
        if self.owns_icon {
            // SAFETY: Owned icon created in `load_logo_icon`.
            let _d = unsafe { DestroyIcon(self.icon) };
        }
        // SAFETY: Owned hidden window and class created in `Tray::create`.
        unsafe {
            let _w = DestroyWindow(self.hwnd);
            let _u = UnregisterClassW(self.class_name.as_ptr(), self.h_instance);
        }
    }
}

fn pick_icon_image(ico: &[u8], target: u32) -> Option<&[u8]> {
    let count = u16::from_le_bytes(ico.get(4..6)?.try_into().ok()?);
    let mut best: Option<(u32, &[u8])> = None;
    for i in 0..usize::from(count) {
        let entry = ico.get(i.saturating_mul(16).saturating_add(6)..i.saturating_mul(16).saturating_add(22))?;
        let raw_w = *entry.first()?;
        let width = if raw_w == 0 { 256 } else { u32::from(raw_w) };
        let len = usize::try_from(u32::from_le_bytes(entry.get(8..12)?.try_into().ok()?)).ok()?;
        let start = usize::try_from(u32::from_le_bytes(entry.get(12..16)?.try_into().ok()?)).ok()?;
        let data = ico.get(start..start.checked_add(len)?)?;
        let better = best.is_none_or(|(cur, _)| match (cur >= target, width >= target) {
            (true, true) => width < cur,
            (false, true) => true,
            (false, false) => width > cur,
            (true, false) => false,
        });
        if better {
            best = Some((width, data));
        }
    }
    best.map(|(_, data)| data)
}

fn load_logo_icon() -> Option<Handle> {
    // SAFETY: Queries system notification-area icon width.
    let target = u32::try_from(unsafe { GetSystemMetrics(SM_CXSMICON) }).unwrap_or(32).max(16);
    let data = pick_icon_image(LOGO_ICO, target)?;
    let size = u32::try_from(data.len()).ok()?;
    // SAFETY: `data` is one complete icon image inside embedded `LOGO_ICO`.
    let icon = unsafe { CreateIconFromResourceEx(data.as_ptr().cast_mut(), size, 1, 0x0003_0000, 0, 0, 0) };
    (!icon.is_null()).then_some(icon)
}

fn notify_data(hwnd: Handle, h_icon: Handle) -> NotifyIconDataW {
    // SAFETY: `NotifyIconDataW` is a valid all-zero POD struct.
    let mut data: NotifyIconDataW = unsafe { zeroed_pod() };
    data.cb_size = u32::try_from(size_of::<NotifyIconDataW>()).unwrap_or(0);
    data.hwnd = hwnd;
    data.u_id = TRAY_ID;
    data.u_flags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    data.u_callback_message = WM_TRAY;
    data.h_icon = h_icon;
    let tip: Vec<u16> = "LIMB".encode_utf16().collect();
    if let Some(dst) = data.sz_tip.get_mut(..tip.len()) {
        dst.copy_from_slice(&tip);
    }
    data
}

fn add_tray_icon(hwnd: Handle, h_icon: Handle) -> bool {
    let data = notify_data(hwnd, h_icon);
    // SAFETY: `data` is initialized with matching `cb_size`.
    unsafe { Shell_NotifyIconW(NIM_ADD, &raw const data) != 0 }
}

/// # Safety
/// Must only be invoked by Windows as the registered `WNDCLASSW` callback.
unsafe extern "system" fn tray_wnd_proc(hwnd: Handle, msg: u32, w_param: usize, l_param: isize) -> isize {
    let taskbar_msg = TASKBAR_CREATED_MSG.load(Ordering::Acquire);
    let icon_addr = TRAY_ICON.load(Ordering::Acquire);
    if taskbar_msg != 0 && msg == taskbar_msg && icon_addr != 0 {
        let _ok = add_tray_icon(hwnd, ptr::without_provenance_mut(icon_addr));
        return 0;
    }
    if msg == WM_TRAY && usize::try_from(TRAY_ID).ok() == Some(w_param) {
        if matches!(u32::try_from(l_param.cast_unsigned()), Ok(WM_CONTEXTMENU | WM_RBUTTONUP | WM_LBUTTONUP)) {
            show_tray_menu(hwnd);
        }
        return 0;
    }
    // SAFETY: Forward unhandled messages to default OS behavior.
    unsafe { DefWindowProcW(hwnd, msg, w_param, l_param) }
}

fn show_tray_menu(hwnd: Handle) {
    // SAFETY: Creates a temporary popup menu handle.
    let menu = unsafe { CreatePopupMenu() };
    if menu.is_null() {
        return;
    }
    let exit_text = wide("Exit");
    let mut pt = Point::default();
    // SAFETY: `menu` is valid and `exit_text` is NUL-terminated for the call.
    let appended = unsafe { AppendMenuW(menu, MF_STRING, 1, exit_text.as_ptr()) } != 0;
    // SAFETY: `pt` is a valid out pointer.
    let got_pt = unsafe { GetCursorPos(&raw mut pt) } != 0;
    if appended && got_pt {
        // SAFETY: Foreground ownership ensures clicking outside dismisses the menu.
        let _fg = unsafe { SetForegroundWindow(hwnd) };
        // SAFETY: `TPM_RETURNCMD` returns the chosen item ID directly.
        let cmd = unsafe { TrackPopupMenu(menu, TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY, pt.x, pt.y, 0, hwnd, ptr::null()) };
        // SAFETY: Required by `TrackPopupMenu` docs to finalize dismissal.
        let _pm = unsafe { PostMessageW(hwnd, WM_NULL, 0, 0) };
        if cmd != 0 {
            // SAFETY: Posts `WM_QUIT` to terminate the render loop cleanly.
            unsafe { PostQuitMessage(0) };
        }
    }
    // SAFETY: Menu handle is owned and no longer needed.
    let _d = unsafe { DestroyMenu(menu) };
}

#[cfg(test)]
mod tests {
    use super::{LOGO_ICO, pick_icon_image};

    fn png_width(data: &[u8]) -> Option<u32> {
        Some(u32::from_be_bytes(data.get(16..20)?.try_into().ok()?))
    }

    #[test]
    fn logo_ico_picks_matching_png_size() {
        for target in [16u32, 20, 24, 32, 48, 64, 256] {
            let data = pick_icon_image(LOGO_ICO, target);
            assert!(data.is_some());
            if let Some(data) = data {
                assert!(data.starts_with(b"\x89PNG\r\n\x1a\n"));
                assert_eq!(png_width(data), Some(target));
            }
        }
        assert_eq!(pick_icon_image(LOGO_ICO, 28).and_then(png_width), Some(32));
    }
}