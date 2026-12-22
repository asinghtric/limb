#![expect(unsafe_code, reason = "Win32 FFI declarations and wrappers live in this module")]

use core::ffi::{c_char, c_void};
use core::mem::{DropGuard, zeroed};
use core::ptr;
use core::sync::atomic::{AtomicBool, Ordering};

use crate::blur::quote_wide_path;

pub(crate) type Handle = *mut c_void;
pub(crate) type WndProc = unsafe extern "system" fn(Handle, u32, usize, isize) -> isize;
pub(crate) type ExceptionFilter = unsafe extern "system" fn(*const c_void) -> i32;
pub(crate) type GetWindowBandFn = unsafe extern "system" fn(Handle, *mut u32) -> i32;

pub(crate) const ERROR_ALREADY_EXISTS: u32 = 183;
pub(crate) const ERROR_SUCCESS: i32 = 0;
pub(crate) const REG_SZ: u32 = 1;
pub(crate) const REG_DWORD: u32 = 4;
pub(crate) const RRF_RT_REG_SZ: u32 = 0x0000_0002;
pub(crate) const RRF_RT_REG_DWORD: u32 = 0x0000_0010;
pub(crate) const QS_ALLINPUT: u32 = 0x04FF;
pub(crate) const WAIT_OBJECT_0: u32 = 0;
pub(crate) const INFINITE: u32 = u32::MAX;
pub(crate) const PM_REMOVE: u32 = 0x0001;
pub(crate) const WM_NULL: u32 = 0x0000;
pub(crate) const WM_DESTROY: u32 = 0x0002;
pub(crate) const WM_QUIT: u32 = 0x0012;
pub(crate) const WM_ENDSESSION: u32 = 0x0016;
pub(crate) const WM_SETTINGCHANGE: u32 = 0x001A;
pub(crate) const WM_DISPLAYCHANGE: u32 = 0x007E;
pub(crate) const WM_CONTEXTMENU: u32 = 0x007B;
pub(crate) const WM_INPUT: u32 = 0x00FF;
pub(crate) const WM_LBUTTONUP: u32 = 0x0202;
pub(crate) const WM_RBUTTONUP: u32 = 0x0205;
pub(crate) const WM_TRAY: u32 = 0x8001;
pub(crate) const WS_OVERLAPPEDWINDOW: u32 = 0x00CF_0000;
pub(crate) const WS_POPUP: u32 = 0x8000_0000;
pub(crate) const WS_EX_TOPMOST: u32 = 0x0000_0008;
pub(crate) const WS_EX_TRANSPARENT: u32 = 0x0000_0020;
pub(crate) const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
pub(crate) const WS_EX_LAYERED: u32 = 0x0008_0000;
pub(crate) const WS_EX_NOACTIVATE: u32 = 0x0800_0000;
pub(crate) const GWL_EXSTYLE: i32 = -20;
pub(crate) const GW_HWNDPREV: u32 = 3;
pub(crate) const GA_ROOT: u32 = 2;
pub(crate) const DWMWA_CLOAKED: u32 = 14;
pub(crate) const SWP_NOSIZE: u32 = 0x0001;
pub(crate) const SWP_NOMOVE: u32 = 0x0002;
pub(crate) const SWP_NOZORDER: u32 = 0x0004;
pub(crate) const SWP_NOACTIVATE: u32 = 0x0010;
pub(crate) const SWP_SHOWWINDOW: u32 = 0x0040;
pub(crate) const SWP_HIDEWINDOW: u32 = 0x0080;
pub(crate) const ULW_ALPHA: u32 = 0x0000_0002;
pub(crate) const AC_SRC_OVER: u8 = 0;
pub(crate) const AC_SRC_ALPHA: u8 = 1;
pub(crate) const CURSOR_SHOWING: u32 = 0x0000_0001;
pub(crate) const DI_NORMAL: u32 = 0x0003;
pub(crate) const BI_RGB: u32 = 0;
pub(crate) const DIB_RGB_COLORS: u32 = 0;
pub(crate) const SM_CXCURSOR: i32 = 13;
pub(crate) const SM_CXSMICON: i32 = 49;
pub(crate) const SM_CXVIRTUALSCREEN: i32 = 78;
pub(crate) const SM_CYVIRTUALSCREEN: i32 = 79;
pub(crate) const MONITOR_DEFAULTTOPRIMARY: u32 = 1;
pub(crate) const MONITOR_DEFAULTTONEAREST: u32 = 2;
pub(crate) const MDT_EFFECTIVE_DPI: i32 = 0;
pub(crate) const ENUM_CURRENT_SETTINGS: u32 = u32::MAX;
pub(crate) const HORZSIZE: i32 = 4;
pub(crate) const HORZRES: i32 = 8;
pub(crate) const SPI_SETCURSORS: u32 = 0x0057;
pub(crate) const IMAGE_CURSOR: u32 = 2;
pub(crate) const LR_LOADFROMFILE: u32 = 0x0010;
pub(crate) const RID_INPUT: u32 = 0x1000_0003;
pub(crate) const RIDEV_REMOVE: u32 = 0x0000_0001;
pub(crate) const RIDEV_INPUTSINK: u32 = 0x0000_0100;
pub(crate) const RIM_TYPEMOUSE: u32 = 0;
pub(crate) const MOUSE_MOVE_ABSOLUTE: u16 = 1;
pub(crate) const HSHELL_WINDOWACTIVATED: usize = 4;
pub(crate) const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
pub(crate) const PROCESS_POWER_THROTTLING: i32 = 4;
pub(crate) const POWER_THROTTLING_CURRENT_VERSION: u32 = 1;
pub(crate) const POWER_THROTTLING_IGNORE_TIMER_RESOLUTION: u32 = 0x4;
pub(crate) const TOKEN_QUERY: u32 = 0x0008;
pub(crate) const TOKEN_INTEGRITY_LEVEL: i32 = 25;
pub(crate) const THREAD_PRIORITY_ABOVE_NORMAL: i32 = 1;
pub(crate) const EXCEPTION_CONTINUE_SEARCH: i32 = 0;
pub(crate) const NIF_MESSAGE: u32 = 0x1;
pub(crate) const NIF_ICON: u32 = 0x2;
pub(crate) const NIF_TIP: u32 = 0x4;
pub(crate) const NIM_ADD: u32 = 0x0;
pub(crate) const NIM_DELETE: u32 = 0x2;
pub(crate) const MF_STRING: u32 = 0x0;
pub(crate) const TPM_RIGHTBUTTON: u32 = 0x0002;
pub(crate) const TPM_NONOTIFY: u32 = 0x0080;
pub(crate) const TPM_RETURNCMD: u32 = 0x0100;

pub(crate) const IDI_APPLICATION: *const u16 = ptr::without_provenance(32512);
pub(crate) const HWND_TOPMOST: Handle = ptr::without_provenance_mut(usize::MAX);
pub(crate) const HKEY_CURRENT_USER: Handle = ptr::without_provenance_mut(usize::MAX - 0x7FFF_FFFE);
pub(crate) const DPI_AWARE_PER_MONITOR_V2: Handle = ptr::without_provenance_mut(usize::MAX - 3);

pub(crate) const STATIC_CURSOR_IDS: [u32; 14] = [
    32512, 32513, 32515, 32516, 32642, 32643, 32644, 32645, 32646, 32648, 32649, 32651, 32671,
    32672,
];

pub(crate) const STANDARD_CURSORS: [(u16, &str); 17] = [
    (32512, "Arrow"), (32513, "IBeam"), (32514, "Wait"), (32515, "Crosshair"),
    (32516, "UpArrow"), (32631, "NWPen"), (32642, "SizeNWSE"), (32643, "SizeNESW"),
    (32644, "SizeWE"), (32645, "SizeNS"), (32646, "SizeAll"), (32648, "No"),
    (32649, "Hand"), (32650, "AppStarting"), (32651, "Help"), (32671, "Pin"),
    (32672, "Person"),
];

pub(crate) const SHELL_OCCLUDER_CLASSES: [&str; 8] = [
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "Windows.UI.Core.CoreWindow",
    "XamlExplorerHostIslandWindow",
    "TopLevelWindowForOverflowXamlIsland",
    "Shell_InputSwitchTopLevelWindow",
    "MultitaskingViewFrame",
    "TaskManagerWindow",
];

pub(crate) static BLANK_ACTIVE: AtomicBool = AtomicBool::new(false);

#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct SendHandle(pub(crate) Handle);

// SAFETY: Win32 window, cursor, and event handles are process-wide OS tokens safe to share
// across threads when ownership and synchronization are enforced by the caller.
unsafe impl Send for SendHandle {}
// SAFETY: See `Send` invariant above.
unsafe impl Sync for SendHandle {}

impl SendHandle {
    pub(crate) const fn null() -> Self { Self(ptr::null_mut()) }
    pub(crate) fn is_null(self) -> bool { self.0.is_null() }
}

#[repr(C)] #[derive(Clone, Copy, Default)]
pub(crate) struct Point { pub(crate) x: i32, pub(crate) y: i32 }
#[repr(C)] #[derive(Clone, Copy, Default)]
pub(crate) struct Size { pub(crate) cx: i32, pub(crate) cy: i32 }
#[repr(C)] #[derive(Clone, Copy, Default)]
pub(crate) struct Rect { pub(crate) left: i32, pub(crate) top: i32, pub(crate) right: i32, pub(crate) bottom: i32 }
impl Rect { pub(crate) fn is_empty(self) -> bool { self.right <= self.left || self.bottom <= self.top } }

#[repr(C)] #[derive(Clone, Copy)]
pub(crate) struct BlendFunction {
    pub(crate) blend_op: u8,
    pub(crate) blend_flags: u8,
    pub(crate) source_constant_alpha: u8,
    pub(crate) alpha_format: u8,
}

#[repr(C)]
pub(crate) struct UpdateLayeredWindowInfo {
    pub(crate) cb_size: u32,
    pub(crate) hdc_dst: Handle,
    pub(crate) ppt_dst: *const Point,
    pub(crate) psize: *const Size,
    pub(crate) hdc_src: Handle,
    pub(crate) ppt_src: *const Point,
    pub(crate) cr_key: u32,
    pub(crate) pblend: *const BlendFunction,
    pub(crate) dw_flags: u32,
    pub(crate) prc_dirty: *const Rect,
}

#[repr(C)]
pub(crate) struct Msg {
    pub(crate) hwnd: Handle, pub(crate) message: u32, pub(crate) w_param: usize,
    pub(crate) l_param: isize, pub(crate) time: u32, pub(crate) pt: Point,
}

#[repr(C)]
pub(crate) struct WndClassW {
    pub(crate) style: u32, pub(crate) lpfn_wnd_proc: Option<WndProc>,
    pub(crate) cb_cls_extra: i32, pub(crate) cb_wnd_extra: i32,
    pub(crate) h_instance: Handle, pub(crate) h_icon: Handle, pub(crate) h_cursor: Handle,
    pub(crate) hbr_background: Handle, pub(crate) lpsz_menu_name: *const u16,
    pub(crate) lpsz_class_name: *const u16,
}

#[repr(C)]
pub(crate) struct CursorInfo {
    pub(crate) cb_size: u32, pub(crate) flags: u32,
    pub(crate) h_cursor: Handle, pub(crate) pt_screen_pos: Point,
}

#[repr(C)]
pub(crate) struct IconInfo {
    pub(crate) f_icon: i32, pub(crate) x_hotspot: u32, pub(crate) y_hotspot: u32,
    pub(crate) hbm_mask: Handle, pub(crate) hbm_color: Handle,
}

#[repr(C)]
pub(crate) struct Bitmap {
    pub(crate) kind: i32, pub(crate) width: i32, pub(crate) height: i32,
    pub(crate) width_bytes: i32, pub(crate) planes: u16, pub(crate) bits_pixel: u16,
    pub(crate) bits: Handle,
}

#[repr(C)]
pub(crate) struct BitmapInfoHeader {
    pub(crate) size: u32, pub(crate) width: i32, pub(crate) height: i32,
    pub(crate) planes: u16, pub(crate) bit_count: u16, pub(crate) compression: u32,
    pub(crate) size_image: u32, pub(crate) x_pels_per_meter: i32,
    pub(crate) y_pels_per_meter: i32, pub(crate) clr_used: u32, pub(crate) clr_important: u32,
}

#[repr(C)]
pub(crate) struct BitmapInfo { pub(crate) bmi_header: BitmapInfoHeader, pub(crate) bmi_colors: [u32; 1] }

#[repr(C)]
pub(crate) struct MonitorInfoExW {
    pub(crate) cb_size: u32, pub(crate) monitor: Rect, pub(crate) work: Rect,
    pub(crate) flags: u32, pub(crate) device: [u16; 32],
}

#[repr(C)]
pub(crate) struct DevModeW {
    pub(crate) device_name: [u16; 32], pub(crate) spec_version: u16,
    pub(crate) driver_version: u16, pub(crate) size: u16, pub(crate) driver_extra: u16,
    pub(crate) fields: u32, pub(crate) position: Point, pub(crate) display_orientation: u32,
    pub(crate) display_fixed_output: u32, pub(crate) color: i16, pub(crate) duplex: i16,
    pub(crate) y_resolution: i16, pub(crate) tt_option: i16, pub(crate) collate: i16,
    pub(crate) form_name: [u16; 32], pub(crate) log_pixels: u16, pub(crate) bits_per_pel: u32,
    pub(crate) pels_width: u32, pub(crate) pels_height: u32, pub(crate) display_flags: u32,
    pub(crate) display_frequency: u32, pub(crate) icm_method: u32, pub(crate) icm_intent: u32,
    pub(crate) media_type: u32, pub(crate) dither_type: u32, pub(crate) reserved1: u32,
    pub(crate) reserved2: u32, pub(crate) panning_width: u32, pub(crate) panning_height: u32,
}

#[repr(C)]
pub(crate) struct RawInputDevice {
    pub(crate) usage_page: u16, pub(crate) usage: u16, pub(crate) flags: u32, pub(crate) target: Handle,
}
#[repr(C)]
pub(crate) struct RawInputHeader {
    pub(crate) kind: u32, pub(crate) size: u32, pub(crate) device: Handle, pub(crate) w_param: usize,
}
#[repr(C)]
pub(crate) struct RawMouse {
    pub(crate) flags: u16, pub(crate) pad: u16, pub(crate) buttons: u32, pub(crate) raw_buttons: u32,
    pub(crate) last_x: i32, pub(crate) last_y: i32, pub(crate) extra_information: u32,
}
#[repr(C)]
pub(crate) struct RawInput { pub(crate) header: RawInputHeader, pub(crate) mouse: RawMouse }

#[repr(C)]
pub(crate) struct PowerThrottlingState {
    pub(crate) version: u32, pub(crate) control_mask: u32, pub(crate) state_mask: u32,
}

#[repr(C)]
struct TokenMandatoryLabel { sid: Handle, attributes: u32 }

#[repr(C)]
pub(crate) struct NotifyIconDataW {
    pub(crate) cb_size: u32,
    pub(crate) hwnd: Handle,
    pub(crate) u_id: u32,
    pub(crate) u_flags: u32,
    pub(crate) u_callback_message: u32,
    pub(crate) h_icon: Handle,
    pub(crate) sz_tip: [u16; 128],
    pub(crate) tail: [u8; 680],
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<NotifyIconDataW>() == 976);

#[link(name = "kernel32")]
unsafe extern "system" {
    pub(crate) fn GetModuleHandleW(name: *const u16) -> Handle;
    pub(crate) fn GetProcAddress(module: Handle, proc_name: *const c_char) -> *mut c_void;
    pub(crate) fn GetModuleFileNameW(module: Handle, buf: *mut u16, size: u32) -> u32;
    pub(crate) fn CreateMutexW(attrs: *const c_void, owner: i32, name: *const u16) -> Handle;
    pub(crate) fn CreateEventW(attrs: *const c_void, manual: i32, init: i32, name: *const u16) -> Handle;
    pub(crate) fn SetEvent(event: Handle) -> i32;
    pub(crate) fn WaitForSingleObject(handle: Handle, ms: u32) -> u32;
    pub(crate) fn CloseHandle(obj: Handle) -> i32;
    pub(crate) fn GetLastError() -> u32;
    pub(crate) fn GetCurrentProcess() -> Handle;
    pub(crate) fn GetCurrentThread() -> Handle;
    pub(crate) fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
    pub(crate) fn SetThreadPriority(thread: Handle, prio: i32) -> i32;
    pub(crate) fn SetProcessInformation(proc_h: Handle, class: i32, info: *const c_void, size: u32) -> i32;
    pub(crate) fn SetUnhandledExceptionFilter(filter: Option<ExceptionFilter>) -> Option<ExceptionFilter>;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    pub(crate) fn RegSetKeyValueW(key: Handle, sub: *const u16, val: *const u16, ty: u32, data: *const c_void, cb: u32) -> i32;
    pub(crate) fn RegGetValueW(key: Handle, sub: *const u16, val: *const u16, flags: u32, ty: *mut u32, data: Handle, cb: *mut u32) -> i32;
    fn OpenProcessToken(proc_h: Handle, access: u32, tok: *mut Handle) -> i32;
    fn GetTokenInformation(tok: Handle, class: i32, info: Handle, len: u32, ret: *mut u32) -> i32;
    fn GetSidSubAuthorityCount(sid: Handle) -> *mut u8;
    fn GetSidSubAuthority(sid: Handle, idx: u32) -> *mut u32;
}

#[link(name = "dwmapi")]
unsafe extern "system" {
    fn DwmGetWindowAttribute(hwnd: Handle, attr: u32, val: *mut c_void, cb: u32) -> i32;
}

#[link(name = "shcore")]
unsafe extern "system" {
    pub(crate) fn GetDpiForMonitor(mon: Handle, ty: i32, dpi_x: *mut u32, dpi_y: *mut u32) -> i32;
}

#[link(name = "winmm")]
unsafe extern "system" {
    fn timeBeginPeriod(ms: u32) -> u32;
    fn timeEndPeriod(ms: u32) -> u32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    pub(crate) fn CreateCompatibleDC(hdc: Handle) -> Handle;
    fn CreateDCW(driver: *const u16, device: *const u16, port: *const u16, dm: *const c_void) -> Handle;
    pub(crate) fn DeleteDC(hdc: Handle) -> i32;
    fn CreateDIBSection(hdc: Handle, bmi: *const BitmapInfo, usage: u32, bits: *mut Handle, sec: Handle, off: u32) -> Handle;
    pub(crate) fn SelectObject(hdc: Handle, obj: Handle) -> Handle;
    pub(crate) fn DeleteObject(obj: Handle) -> i32;
    pub(crate) fn GetObjectW(obj: Handle, cb: i32, pv: Handle) -> i32;
    fn GetDeviceCaps(hdc: Handle, idx: i32) -> i32;
    pub(crate) fn GdiFlush() -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    pub(crate) fn SetProcessDpiAwarenessContext(val: Handle) -> i32;
    pub(crate) fn RegisterClassW(wc: *const WndClassW) -> u16;
    pub(crate) fn UnregisterClassW(cls: *const u16, inst: Handle) -> i32;
    pub(crate) fn CreateWindowExW(ex: u32, cls: *const u16, title: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32, parent: Handle, menu: Handle, inst: Handle, param: Handle) -> Handle;
    pub(crate) fn DestroyWindow(hwnd: Handle) -> i32;
    pub(crate) fn SetWindowPos(hwnd: Handle, after: Handle, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
    pub(crate) fn GetWindow(hwnd: Handle, cmd: u32) -> Handle;
    pub(crate) fn GetWindowLongW(hwnd: Handle, idx: i32) -> i32;
    fn GetWindowRect(hwnd: Handle, rect: *mut Rect) -> i32;
    fn IsWindowVisible(hwnd: Handle) -> i32;
    fn FindWindowExW(parent: Handle, after: Handle, cls: *const u16, title: *const u16) -> Handle;
    fn WindowFromPoint(pt: Point) -> Handle;
    fn GetAncestor(hwnd: Handle, flags: u32) -> Handle;
    pub(crate) fn DefWindowProcW(hwnd: Handle, msg: u32, wp: usize, lp: isize) -> isize;
    pub(crate) fn PostQuitMessage(code: i32);
    pub(crate) fn PeekMessageW(msg: *mut Msg, hwnd: Handle, min: u32, max: u32, remove: u32) -> i32;
    pub(crate) fn TranslateMessage(msg: *const Msg) -> i32;
    pub(crate) fn DispatchMessageW(msg: *const Msg) -> isize;
    pub(crate) fn MsgWaitForMultipleObjects(count: u32, handles: *const Handle, all: i32, ms: u32, mask: u32) -> u32;
    pub(crate) fn UpdateLayeredWindowIndirect(hwnd: Handle, info: *const UpdateLayeredWindowInfo) -> i32;
    fn GetCursorInfo(ci: *mut CursorInfo) -> i32;
    pub(crate) fn GetIconInfo(icon: Handle, ii: *mut IconInfo) -> i32;
    pub(crate) fn DrawIconEx(hdc: Handle, x: i32, y: i32, icon: Handle, cx: i32, cy: i32, step: u32, br: Handle, flags: u32) -> i32;
    pub(crate) fn LoadCursorW(inst: Handle, name: *const u16) -> Handle;
    pub(crate) fn LoadImageW(inst: Handle, name: *const u16, kind: u32, cx: i32, cy: i32, flags: u32) -> Handle;
    pub(crate) fn CopyImage(h: Handle, kind: u32, cx: i32, cy: i32, flags: u32) -> Handle;
    pub(crate) fn DestroyCursor(cur: Handle) -> i32;
    pub(crate) fn CreateCursor(inst: Handle, xh: i32, yh: i32, w: i32, h: i32, and_p: *const u8, xor_p: *const u8) -> Handle;
    pub(crate) fn SetSystemCursor(cur: Handle, id: u32) -> i32;
    fn SystemParametersInfoW(action: u32, param: u32, pv: Handle, win_ini: u32) -> i32;
    pub(crate) fn GetSystemMetrics(idx: i32) -> i32;
    pub(crate) fn GetSystemMetricsForDpi(idx: i32, dpi: u32) -> i32;
    pub(crate) fn MonitorFromPoint(pt: Point, flags: u32) -> Handle;
    fn GetMonitorInfoW(mon: Handle, mi: *mut MonitorInfoExW) -> i32;
    fn EnumDisplaySettingsW(dev: *const u16, mode: u32, dm: *mut DevModeW) -> i32;
    pub(crate) fn GetForegroundWindow() -> Handle;
    pub(crate) fn GetWindowThreadProcessId(hwnd: Handle, pid: *mut u32) -> u32;
    pub(crate) fn RegisterRawInputDevices(devs: *const RawInputDevice, num: u32, cb: u32) -> i32;
    pub(crate) fn GetRawInputData(h: Handle, cmd: u32, data: Handle, cb: *mut u32, hdr: u32) -> u32;
    pub(crate) fn RegisterWindowMessageW(name: *const u16) -> u32;
    pub(crate) fn RegisterShellHookWindow(hwnd: Handle) -> i32;
    pub(crate) fn DeregisterShellHookWindow(hwnd: Handle) -> i32;
    pub(crate) fn PtInRect(rect: *const Rect, pt: Point) -> i32;
    pub(crate) fn InflateRect(rect: *mut Rect, dx: i32, dy: i32) -> i32;
    pub(crate) fn IntersectRect(dst: *mut Rect, a: *const Rect, b: *const Rect) -> i32;
    pub(crate) fn UnionRect(dst: *mut Rect, a: *const Rect, b: *const Rect) -> i32;
    pub(crate) fn LoadIconW(inst: Handle, name: *const u16) -> Handle;
    pub(crate) fn CreateIconFromResourceEx(bits: *mut u8, size: u32, icon: i32, ver: u32, cx: i32, cy: i32, flags: u32) -> Handle;
    pub(crate) fn DestroyIcon(icon: Handle) -> i32;
    pub(crate) fn CreatePopupMenu() -> Handle;
    pub(crate) fn AppendMenuW(menu: Handle, flags: u32, id: usize, item: *const u16) -> i32;
    pub(crate) fn TrackPopupMenu(menu: Handle, flags: u32, x: i32, y: i32, res: i32, hwnd: Handle, r: *const Rect) -> i32;
    pub(crate) fn DestroyMenu(menu: Handle) -> i32;
    pub(crate) fn GetCursorPos(pt: *mut Point) -> i32;
    pub(crate) fn SetForegroundWindow(hwnd: Handle) -> i32;
    pub(crate) fn PostMessageW(hwnd: Handle, msg: u32, wp: usize, lp: isize) -> i32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    pub(crate) fn Shell_NotifyIconW(msg: u32, data: *const NotifyIconDataW) -> i32;
}

pub(crate) fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(core::iter::once(0)).collect()
}

/// # Safety
/// Caller must ensure an all-zero bit pattern is valid for `T`.
pub(crate) unsafe fn zeroed_pod<T>() -> T {
    // SAFETY: Caller upholds all-zero validity for `T`.
    unsafe { zeroed() }
}

pub(crate) struct Event(SendHandle);
impl Event {
    pub(crate) fn create() -> Option<Self> {
        // SAFETY: Creates an unnamed auto-reset unsignaled event.
        let h = unsafe { CreateEventW(ptr::null(), 0, 0, ptr::null()) };
        (!h.is_null()).then_some(Self(SendHandle(h)))
    }
    pub(crate) fn signal(&self) {
        // SAFETY: `self.0` is a live owned event handle.
        let _ok = unsafe { SetEvent(self.0.0) };
    }
    pub(crate) fn wait(&self, ms: u32) -> u32 {
        // SAFETY: `self.0` is a live owned event handle.
        unsafe { WaitForSingleObject(self.0.0, ms) }
    }
    pub(crate) fn raw(&self) -> Handle { self.0.0 }
}
impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: Uniquely owned handle.
        let _ok = unsafe { CloseHandle(self.0.0) };
    }
}

pub(crate) struct TimerGuard { high: bool }
impl TimerGuard {
    pub(crate) const fn new() -> Self { Self { high: false } }
    pub(crate) fn set(&mut self, enable: bool) {
        if enable == self.high { return; }
        // SAFETY: Paired `timeBeginPeriod(1)` / `timeEndPeriod(1)` calls via `Drop`.
        let _res = if enable { unsafe { timeBeginPeriod(1) } } else { unsafe { timeEndPeriod(1) } };
        self.high = enable;
    }
}
impl Drop for TimerGuard { fn drop(&mut self) { self.set(false); } }

pub(crate) struct DibSurface {
    pub(crate) bitmap: Handle,
    bits: *mut u8,
    byte_len: usize,
}
impl DibSurface {
    pub(crate) fn create(hdc: Handle, width: i32, height: i32) -> Option<Self> {
        let byte_len = usize::try_from(width).ok()?.checked_mul(usize::try_from(height).ok()?)?.checked_mul(4)?;
        let bmi = BitmapInfo {
            bmi_header: BitmapInfoHeader {
                size: u32::try_from(size_of::<BitmapInfoHeader>()).ok()?,
                width, height: -height, planes: 1, bit_count: 32, compression: BI_RGB,
                size_image: 0, x_pels_per_meter: 0, y_pels_per_meter: 0, clr_used: 0, clr_important: 0,
            },
            bmi_colors: [0],
        };
        let mut raw_bits: Handle = ptr::null_mut();
        // SAFETY: `bmi` is initialized; `raw_bits` receives the DIB buffer.
        let bitmap = unsafe { CreateDIBSection(hdc, &raw const bmi, DIB_RGB_COLORS, &raw mut raw_bits, ptr::null_mut(), 0) };
        if bitmap.is_null() || raw_bits.is_null() {
            if !bitmap.is_null() {
                // SAFETY: `bitmap` is not selected into any DC.
                let _d = unsafe { DeleteObject(bitmap) };
            }
            return None;
        }
        Some(Self { bitmap, bits: raw_bits.cast::<u8>(), byte_len })
    }
    pub(crate) fn as_bytes_mut(&mut self) -> &mut [u8] {
        // SAFETY: `CreateDIBSection` allocated `byte_len` contiguous bytes valid until `Drop`.
        unsafe { core::slice::from_raw_parts_mut(self.bits, self.byte_len) }
    }
}
impl Drop for DibSurface {
    fn drop(&mut self) {
        // SAFETY: Owner deselects this bitmap before dropping `DibSurface`.
        let _d = unsafe { DeleteObject(self.bitmap) };
    }
}

pub(crate) fn boost_current_thread() {
    // SAFETY: Raises current thread priority.
    let _p = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL) };
}

pub(crate) fn reload_cursors() {
    // SAFETY: `SPI_SETCURSORS` reloads the active Windows cursor scheme.
    let _ok = unsafe { SystemParametersInfoW(SPI_SETCURSORS, 0, ptr::null_mut(), 0) };
}

pub(crate) fn reg_get_u32(subkey: &str, name: &str) -> Option<u32> {
    let (sk, nm) = (wide(subkey), wide(name));
    let (mut value, mut cb) = (0u32, u32::try_from(size_of::<u32>()).unwrap_or(4));
    // SAFETY: Reading a single REG_DWORD into stack variable `value`.
    let status = unsafe { RegGetValueW(HKEY_CURRENT_USER, sk.as_ptr(), nm.as_ptr(), RRF_RT_REG_DWORD, ptr::null_mut(), (&raw mut value).cast::<c_void>(), &raw mut cb) };
    (status == ERROR_SUCCESS).then_some(value)
}

pub(crate) fn set_blank(on: bool) {
    BLANK_ACTIVE.store(on, Ordering::SeqCst);
    let (sk, nm, val) = (wide("Software\\LIMB"), wide("CursorsHidden"), u32::from(on));
    let cb = u32::try_from(size_of::<u32>()).unwrap_or(4);
    // SAFETY: NUL-terminated UTF-16 strings and 4-byte REG_DWORD payload.
    let _s = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, sk.as_ptr(), nm.as_ptr(), REG_DWORD, (&raw const val).cast::<c_void>(), cb) };
}

pub(crate) fn pointer_base_size() -> u32 {
    reg_get_u32("Control Panel\\Cursors", "CursorBaseSize")
        .filter(|v| (32..=256).contains(v))
        .unwrap_or(32)
}

pub(crate) fn monitor_info(mon: Handle) -> Option<MonitorInfoExW> {
    // SAFETY: `MonitorInfoExW` is a valid all-zero POD struct.
    let mut mi: MonitorInfoExW = unsafe { zeroed_pod() };
    mi.cb_size = u32::try_from(size_of::<MonitorInfoExW>()).ok()?;
    // SAFETY: `mi.cb_size` matches `sizeof(MONITORINFOEXW)`.
    (unsafe { GetMonitorInfoW(mon, &raw mut mi) } != 0).then_some(mi)
}

pub(crate) fn monitor_refresh_hz(mon: Handle) -> i32 {
    let Some(mi) = monitor_info(mon) else { return 60 };
    // SAFETY: `DevModeW` is a valid all-zero POD struct.
    let mut dm: DevModeW = unsafe { zeroed_pod() };
    dm.size = u16::try_from(size_of::<DevModeW>()).unwrap_or(0);
    // SAFETY: `mi.device` is NUL-terminated UTF-16 and `dm.size` matches `sizeof(DEVMODEW)`.
    let ok = unsafe { EnumDisplaySettingsW(mi.device.as_ptr(), ENUM_CURRENT_SETTINGS, &raw mut dm) };
    if ok != 0 && dm.display_frequency > 1 { i32::try_from(dm.display_frequency).unwrap_or(60) } else { 60 }
}

pub(crate) fn pixels_per_cm(mon: Handle, dpi: u32) -> f64 {
    let fallback = (f64::from(dpi) / 2.54).max(20.0);
    let Some(mi) = monitor_info(mon) else { return fallback };
    let driver = wide("DISPLAY");
    // SAFETY: Queries physical monitor dimensions for `mi.device`.
    let dc = unsafe { CreateDCW(driver.as_ptr(), mi.device.as_ptr(), ptr::null(), ptr::null()) };
    if dc.is_null() { return fallback; }
    let _g = DropGuard::new(dc, |h| {
        // SAFETY: `h` was created by `CreateDCW`.
        let _d = unsafe { DeleteDC(h) };
    });
    // SAFETY: `dc` is a valid display DC.
    let (mm, px) = unsafe { (GetDeviceCaps(dc, HORZSIZE), GetDeviceCaps(dc, HORZRES)) };
    if (150..=2500).contains(&mm) && px >= 320 { f64::from(px) / (f64::from(mm) / 10.0) } else { fallback }
}

pub(crate) fn query_cursor() -> Option<(Handle, Point)> {
    // SAFETY: `CursorInfo` is a valid all-zero POD struct.
    let mut ci: CursorInfo = unsafe { zeroed_pod() };
    ci.cb_size = u32::try_from(size_of::<CursorInfo>()).ok()?;
    // SAFETY: `ci.cb_size` matches `sizeof(CURSORINFO)`.
    if unsafe { GetCursorInfo(&raw mut ci) } == 0 || (ci.flags & CURSOR_SHOWING) == 0 || ci.h_cursor.is_null() {
        return None;
    }
    Some((ci.h_cursor, ci.pt_screen_pos))
}

pub(crate) fn load_get_window_band() -> Option<GetWindowBandFn> {
    let name = wide("user32.dll");
    // SAFETY: `user32.dll` is linked and stays loaded for the process lifetime.
    let module = unsafe { GetModuleHandleW(name.as_ptr()) };
    if module.is_null() { return None; }
    // SAFETY: Queries `user32!GetWindowBand` export with a C string literal.
    let proc_ptr = unsafe { GetProcAddress(module, c"GetWindowBand".as_ptr()) };
    if proc_ptr.is_null() { return None; }
    // SAFETY: `GetWindowBand` has signature `BOOL WINAPI (HWND, PDWORD)`.
    Some(unsafe { core::mem::transmute::<*mut c_void, GetWindowBandFn>(proc_ptr) })
}

pub(crate) fn window_band(hwnd: Handle, get_band: Option<GetWindowBandFn>) -> Option<u32> {
    let func = get_band?;
    let mut band = 0u32;
    // SAFETY: `func` matches `BOOL WINAPI GetWindowBand(HWND, PDWORD)`.
    (unsafe { func(hwnd, &raw mut band) } != 0).then_some(band)
}

pub(crate) fn opt_band(raw: u32) -> Option<u32> { (raw != 0).then_some(raw) }

pub(crate) fn is_visible_uncloaked(hwnd: Handle) -> bool {
    // SAFETY: Queries visibility of a live window handle.
    if unsafe { IsWindowVisible(hwnd) } == 0 { return false; }
    let (mut cloaked, cb) = (0u32, u32::try_from(size_of::<u32>()).unwrap_or(4));
    // SAFETY: Writes 4-byte `DWMWA_CLOAKED` bitmask into `cloaked`.
    let hr = unsafe { DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&raw mut cloaked).cast::<c_void>(), cb) };
    !(hr == 0 && cloaked != 0)
}

pub(crate) fn window_intersects(hwnd: Handle, region: Rect) -> bool {
    let mut bounds = Rect::default();
    // SAFETY: `bounds` is a valid stack `RECT`.
    if unsafe { GetWindowRect(hwnd, &raw mut bounds) } == 0 || bounds.is_empty() { return false; }
    let mut overlap = Rect::default();
    // SAFETY: All three pointers reference valid stack `RECT` values.
    unsafe { IntersectRect(&raw mut overlap, &raw const bounds, &raw const region) != 0 }
}

fn window_contains_point(hwnd: Handle, pt: Point) -> bool {
    let mut bounds = Rect::default();
    // SAFETY: `bounds` is a valid stack `RECT`.
    if unsafe { GetWindowRect(hwnd, &raw mut bounds) } == 0 || bounds.is_empty() { return false; }
    // SAFETY: `bounds` is initialized above.
    unsafe { PtInRect(&raw const bounds, pt) != 0 }
}

pub(crate) fn is_occluded_by_higher_band(
    pt: Point,
    own_hwnd: Handle,
    own_band: Option<u32>,
    get_band: Option<GetWindowBandFn>,
    shell_classes: &[Vec<u16>],
) -> bool {
    // SAFETY: `WindowFromPoint` skips WS_EX_TRANSPARENT windows.
    let hit = unsafe { WindowFromPoint(pt) };
    if !hit.is_null() {
        // SAFETY: Resolves the top-level ancestor of `hit`.
        let root = unsafe { GetAncestor(hit, GA_ROOT) };
        if !root.is_null() && root != own_hwnd && is_visible_uncloaked(root)
            && let (Some(mine), Some(theirs)) = (own_band, window_band(root, get_band))
            && theirs > mine
        {
            return true;
        }
    }
    shell_classes.iter().any(|cls| {
        let mut cur: Handle = ptr::null_mut();
        loop {
            // SAFETY: `cls` is NUL-terminated UTF-16.
            let found = unsafe { FindWindowExW(ptr::null_mut(), cur, cls.as_ptr(), ptr::null()) };
            if found.is_null() { return false; }
            cur = found;
            if found == own_hwnd || !is_visible_uncloaked(found) { continue; }
            // SAFETY: Queries extended style flags on the live window handle.
            let ex = unsafe { GetWindowLongW(found, GWL_EXSTYLE) }.cast_unsigned();
            if (ex & WS_EX_TRANSPARENT) != 0 || !window_contains_point(found, pt) { continue; }
            match (own_band, window_band(found, get_band)) {
                (Some(mine), Some(theirs)) if theirs > mine => return true,
                (None, _) | (_, None) => return true,
                _ => {}
            }
        }
    })
}

pub(crate) fn process_integrity(process: Handle) -> i32 {
    let mut token: Handle = ptr::null_mut();
    // SAFETY: Opens target token with `TOKEN_QUERY`.
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &raw mut token) } == 0 { return -1; }
    let _g = DropGuard::new(token, |tok| {
        // SAFETY: `tok` is owned by this scope.
        let _c = unsafe { CloseHandle(tok) };
    });
    let (mut buf, mut ret) = ([0u64; 12], 0u32);
    let len = u32::try_from(size_of_val(&buf)).unwrap_or(0);
    // SAFETY: `buf` is 8-byte aligned and 96 bytes (>= TOKEN_MANDATORY_LABEL + SECURITY_MAX_SID_SIZE).
    if unsafe { GetTokenInformation(token, TOKEN_INTEGRITY_LEVEL, buf.as_mut_ptr().cast::<c_void>(), len, &raw mut ret) } == 0 {
        return -1;
    }
    // SAFETY: `GetTokenInformation` wrote a valid `TOKEN_MANDATORY_LABEL` at start of `buf`.
    let label = unsafe { buf.as_ptr().cast::<TokenMandatoryLabel>().read() };
    if label.sid.is_null() { return -1; }
    // SAFETY: `label.sid` points inside `buf`.
    let count_ptr = unsafe { GetSidSubAuthorityCount(label.sid) };
    if count_ptr.is_null() { return -1; }
    // SAFETY: Reads the SID sub-authority count byte.
    let Some(last_idx) = (unsafe { *count_ptr }).checked_sub(1) else { return -1; };
    // SAFETY: `last_idx < count`.
    let rid_ptr = unsafe { GetSidSubAuthority(label.sid, u32::from(last_idx)) };
    if rid_ptr.is_null() { return -1; }
    // SAFETY: Verified non-null above.
    i32::try_from(unsafe { *rid_ptr }).unwrap_or(-1)
}

pub(crate) fn higher_rights_foreground(hwnd: Handle, own_integrity: i32) -> bool {
    if hwnd.is_null() { return false; }
    let mut pid = 0u32;
    // SAFETY: Reads owning PID of foreground window.
    if unsafe { GetWindowThreadProcessId(hwnd, &raw mut pid) } == 0 || pid == 0 { return false; }
    // SAFETY: Least-privilege query handle for integrity inspection.
    let proc_h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if proc_h.is_null() { return true; }
    let _g = DropGuard::new(proc_h, |h| {
        // SAFETY: `h` was opened by `OpenProcess`.
        let _c = unsafe { CloseHandle(h) };
    });
    let level = process_integrity(proc_h);
    level < 0 || level > own_integrity
}

pub(crate) fn disable_timer_throttling() {
    let state = PowerThrottlingState {
        version: POWER_THROTTLING_CURRENT_VERSION,
        control_mask: POWER_THROTTLING_IGNORE_TIMER_RESOLUTION,
        state_mask: 0,
    };
    let cb = u32::try_from(size_of::<PowerThrottlingState>()).unwrap_or(12);
    // SAFETY: `state` is initialized and matches `cb`.
    let _ok = unsafe { SetProcessInformation(GetCurrentProcess(), PROCESS_POWER_THROTTLING, (&raw const state).cast::<c_void>(), cb) };
}

pub(crate) fn register_autostart() {
    let Some(exe) = current_exe_wide() else { return };
    let quoted = quote_wide_path(&exe);
    let (sk, nm) = (wide("Software\\Microsoft\\Windows\\CurrentVersion\\Run"), wide("LIMB"));
    let Some(cb) = quoted.len().checked_mul(2).and_then(|b| u32::try_from(b).ok()) else { return };
    // SAFETY: NUL-terminated UTF-16 strings and exact byte length.
    let _s = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, sk.as_ptr(), nm.as_ptr(), REG_SZ, quoted.as_ptr().cast::<c_void>(), cb) };
}

fn current_exe_wide() -> Option<Vec<u16>> {
    let mut cap = 260usize;
    while cap <= 32_768 {
        let mut buf = vec![0u16; cap];
        let cap_u32 = u32::try_from(buf.len()).ok()?;
        // SAFETY: Null module queries the current executable path into `buf`.
        let written = usize::try_from(unsafe { GetModuleFileNameW(ptr::null_mut(), buf.as_mut_ptr(), cap_u32) }).ok()?;
        if written == 0 { return None; }
        if written < buf.len().saturating_sub(1) {
            buf.truncate(written);
            return Some(buf);
        }
        cap = cap.checked_mul(2)?;
    }
    None
}

pub(crate) fn acquire_single_instance() -> Option<Handle> {
    let name = wide("Local\\LIMB_CursorMotionBlur_SingleInstance");
    // SAFETY: NUL-terminated UTF-16 mutex name.
    let mutex = unsafe { CreateMutexW(ptr::null(), 0, name.as_ptr()) };
    if mutex.is_null() { return None; }
    // SAFETY: Checked immediately after `CreateMutexW`.
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        // SAFETY: Owned handle returned above.
        let _c = unsafe { CloseHandle(mutex) };
        return None;
    }
    Some(mutex)
}