use std::ffi::c_void;
use std::mem::size_of;

use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;
use windows_sys::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTOPRIMARY,
};
use windows_sys::Win32::UI::HiDpi::{
    GetDpiForMonitor, SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, MDT_EFFECTIVE_DPI,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, FindWindowW, GetClassNameW, GetForegroundWindow, GetWindow, GetWindowLongPtrW,
    GetWindowRect, SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE, GWL_STYLE, GW_HWNDPREV,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WS_CAPTION,
    WS_EX_LAYOUTRTL, WS_EX_TOOLWINDOW, WS_MAXIMIZE,
};

use crate::{
    BAR_HEIGHT_LOGICAL, BAR_WIDTH_LOGICAL, FLYOUT_HEIGHT_LOGICAL, FLYOUT_WIDTH_LOGICAL,
};

/// RAII guard enforcing Per-Monitor V2 DPI awareness for physical-pixel Win32 queries.
pub(crate) struct PerMonitorDpiGuard {
    prev: DPI_AWARENESS_CONTEXT,
}

impl PerMonitorDpiGuard {
    pub(crate) fn enter() -> Self {
        let prev = unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)
        };
        Self { prev }
    }
}

impl Drop for PerMonitorDpiGuard {
    fn drop(&mut self) {
        if !self.prev.is_null() {
            unsafe {
                let _ = SetThreadDpiAwarenessContext(self.prev);
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RectPx {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl RectPx {
    pub const fn width(&self) -> i32 {
        self.right - self.left
    }

    pub const fn height(&self) -> i32 {
        self.bottom - self.top
    }

    pub const fn is_valid(&self) -> bool {
        self.right > self.left && self.bottom > self.top
    }

    pub const fn contains(&self, other: &RectPx) -> bool {
        self.left <= other.left
            && self.top <= other.top
            && self.right >= other.right
            && self.bottom >= other.bottom
    }
}

impl From<RECT> for RectPx {
    fn from(r: RECT) -> Self {
        Self {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TaskbarGeometry {
    pub monitor: RectPx,
    pub work: RectPx,
    pub taskbar: RectPx,
    pub tray_notify: RectPx,
    pub dpi_scale: f64,
    pub is_rtl: bool,
}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn is_rtl_ui_language() -> bool {
    let lang_id = unsafe { GetUserDefaultUILanguage() };
    let primary = lang_id & 0x03FF;
    matches!(primary, 0x01 | 0x0D | 0x20 | 0x29)
}

pub fn find_taskbar() -> HWND {
    let class = to_wide_null("Shell_TrayWnd");
    unsafe { FindWindowW(class.as_ptr(), std::ptr::null()) }
}

/// True when `upper` is in front of `lower`.
pub fn is_above(upper: HWND, lower: HWND) -> bool {
    let mut next = lower;
    // The window order can change during the walk, so it has an end.
    for _ in 0..1000 {
        next = unsafe { GetWindow(next, GW_HWNDPREV) };
        if next.is_null() || next == upper {
            break;
        }
    }
    !upper.is_null() && next == upper
}

/// Inspects real Windows taskbar (`Shell_TrayWnd` + `TrayNotifyWnd`), primary monitor
/// `rcMonitor` & `rcWork`, DPI scale, and RTL/LTR layout in true physical pixels.
pub fn probe_taskbar_geometry() -> TaskbarGeometry {
    let _dpi_guard = PerMonitorDpiGuard::enter();
    unsafe {
        let notify_cls = to_wide_null("TrayNotifyWnd");

        let tray_hwnd = find_taskbar();
        let hmon = if !tray_hwnd.is_null() {
            MonitorFromWindow(tray_hwnd, MONITOR_DEFAULTTOPRIMARY)
        } else {
            MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY)
        };

        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        let _ = GetMonitorInfoW(hmon, &mut mi);
        let monitor = RectPx::from(mi.rcMonitor);
        let work = RectPx::from(mi.rcWork);

        let mut dpi_x: u32 = 96;
        let mut dpi_y: u32 = 96;
        let _ = GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
        let dpi_scale = if dpi_x > 0 { dpi_x as f64 / 96.0 } else { 1.0 };

        let mut taskbar = RectPx {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        let mut tray_notify = RectPx {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };

        if !tray_hwnd.is_null() {
            let mut tr: RECT = std::mem::zeroed();
            if GetWindowRect(tray_hwnd, &mut tr) != 0 {
                taskbar = RectPx::from(tr);
            }
            let notify_hwnd = FindWindowExW(
                tray_hwnd,
                std::ptr::null_mut(),
                notify_cls.as_ptr(),
                std::ptr::null(),
            );
            if !notify_hwnd.is_null() {
                let mut nr: RECT = std::mem::zeroed();
                if GetWindowRect(notify_hwnd, &mut nr) != 0 {
                    tray_notify = RectPx::from(nr);
                }
            }
        }

        if !taskbar.is_valid() {
            taskbar = derive_taskbar_from_workarea(monitor, work, dpi_scale);
        }

        let monitor_center_x = monitor.left + monitor.width() / 2;
        let is_rtl = if tray_notify.is_valid() {
            tray_notify.left < monitor_center_x
        } else if !tray_hwnd.is_null() {
            let ex = GetWindowLongPtrW(tray_hwnd, GWL_EXSTYLE) as u32;
            (ex & WS_EX_LAYOUTRTL) != 0 || is_rtl_ui_language()
        } else {
            is_rtl_ui_language()
        };

        if !tray_notify.is_valid() {
            let est_w = (210.0 * dpi_scale).round() as i32;
            tray_notify = if is_rtl {
                RectPx {
                    left: taskbar.left,
                    top: taskbar.top,
                    right: (taskbar.left + est_w).min(taskbar.right),
                    bottom: taskbar.bottom,
                }
            } else {
                RectPx {
                    left: (taskbar.right - est_w).max(taskbar.left),
                    top: taskbar.top,
                    right: taskbar.right,
                    bottom: taskbar.bottom,
                }
            };
        }

        TaskbarGeometry {
            monitor,
            work,
            taskbar,
            tray_notify,
            dpi_scale,
            is_rtl,
        }
    }
}

fn derive_taskbar_from_workarea(monitor: RectPx, work: RectPx, dpi_scale: f64) -> RectPx {
    if monitor.bottom > work.bottom {
        RectPx {
            left: monitor.left,
            top: work.bottom,
            right: monitor.right,
            bottom: monitor.bottom,
        }
    } else if work.top > monitor.top {
        RectPx {
            left: monitor.left,
            top: monitor.top,
            right: monitor.right,
            bottom: work.top,
        }
    } else {
        let fallback_h = (48.0 * dpi_scale).round() as i32;
        RectPx {
            left: monitor.left,
            top: monitor.bottom - fallback_h,
            right: monitor.right,
            bottom: monitor.bottom,
        }
    }
}

/// Physical widget size. Windows 10 with small icons has a taskbar lower than the widget.
pub fn bar_size(geom: &TaskbarGeometry) -> (i32, i32) {
    let w = (BAR_WIDTH_LOGICAL * geom.dpi_scale).round() as i32;
    let h = (BAR_HEIGHT_LOGICAL * geom.dpi_scale).round() as i32;
    (w, h.min(geom.taskbar.height()))
}

/// The widget has no place on a vertical taskbar, nor while an auto-hide taskbar is slid away.
pub fn bar_fits(geom: &TaskbarGeometry, bar: &RectPx) -> bool {
    geom.taskbar.width() >= geom.taskbar.height()
        && geom.taskbar.contains(bar)
        && geom.monitor.contains(bar)
}

/// Computes physical `(x, y)` placing the inline Clear Glass widget vertically centered
/// inside the Windows Taskbar strip, beside the tray chevron.
pub fn compute_taskbar_bar_position(
    geom: &TaskbarGeometry,
    phys_w: i32,
    phys_h: i32,
    saved_offset_x: Option<i32>,
) -> (i32, i32) {
    let tb = geom.taskbar;
    let pad_x = (4.0 * geom.dpi_scale).round() as i32;
    let max_x = (tb.right - phys_w - pad_x).max(tb.left + pad_x);

    let raw_x = match saved_offset_x {
        Some(offset) => {
            if geom.is_rtl {
                tb.left.saturating_add(offset)
            } else {
                (tb.right - phys_w).saturating_sub(offset)
            }
        }
        None => {
            if geom.is_rtl {
                geom.tray_notify.right + (12.0 * geom.dpi_scale).round() as i32
            } else {
                geom.tray_notify.left - phys_w - (12.0 * geom.dpi_scale).round() as i32
            }
        }
    };

    let x = raw_x.clamp(tb.left + pad_x, max_x);
    let centered_y = tb.top + (tb.height() - phys_h) / 2;
    let max_y = (tb.bottom - phys_h).max(tb.top);
    let y = centered_y.clamp(tb.top, max_y);
    (x, y)
}

/// Converts a dragged physical `x` back into a taskbar-edge-relative horizontal offset.
pub fn bar_x_to_offset(geom: &TaskbarGeometry, x: i32, phys_w: i32) -> i32 {
    let tb = geom.taskbar;
    let pad_x = (4.0 * geom.dpi_scale).round() as i32;
    let max_x = (tb.right - phys_w - pad_x).max(tb.left + pad_x);
    let clamped_x = x.clamp(tb.left + pad_x, max_x);
    if geom.is_rtl {
        clamped_x - tb.left
    } else {
        tb.right - phys_w - clamped_x
    }
}

/// Logical flyout size, shorter where the screen is too low for all of it (it scrolls inside).
pub fn flyout_size(geom: &TaskbarGeometry) -> (f64, f64) {
    let room = |px: i32| (f64::from(px) / geom.dpi_scale).floor() - 24.0;
    (
        FLYOUT_WIDTH_LOGICAL.min(room(geom.work.width())),
        FLYOUT_HEIGHT_LOGICAL.min(room(geom.work.height())),
    )
}

/// Computes physical `(x, y)` for the Flyout anchored to the detected RTL/LTR tray side,
/// strictly clamped 100% inside `rcWork` using actual physical `(phys_w, phys_h)`.
pub fn compute_flyout_position(geom: &TaskbarGeometry, phys_w: i32, phys_h: i32) -> (i32, i32) {
    let w = geom.work;
    let margin = (12.0 * geom.dpi_scale).round() as i32;

    let min_x = w.left + margin;
    let max_x = (w.right - phys_w - margin).max(min_x);
    let raw_x = if geom.is_rtl { min_x } else { max_x };

    let min_y = w.top + margin;
    let max_y = (w.bottom - phys_h - margin).max(min_y);
    let taskbar_at_top = geom.taskbar.width() >= geom.taskbar.height()
        && geom.taskbar.top + geom.taskbar.bottom < geom.monitor.top + geom.monitor.bottom;
    let raw_y = if taskbar_at_top { min_y } else { max_y };

    (raw_x.clamp(min_x, max_x), raw_y.clamp(min_y, max_y))
}

/// Applies Win11 rounded corners + toolwindow style for the opaque dark Flyout.
pub fn apply_flyout_styles(hwnd: HWND) {
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as usize;
        let next = ex | WS_EX_TOOLWINDOW as usize;
        if next != ex {
            let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next as isize);
        }
        let pref: u32 = DWMWCP_ROUND as u32;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            &pref as *const u32 as *const c_void,
            size_of::<u32>() as u32,
        );
        let _ = SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
}

/// Start, search, task view and the desktop can cover the screen while the taskbar stays usable.
fn is_shell_window_class(name: &str) -> bool {
    matches!(
        name,
        "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "Progman"
            | "WorkerW"
            | "Windows.UI.Core.CoreWindow"
            | "XamlExplorerHostIslandWindow"
            | "MultitaskingViewFrame"
            | "ForegroundStaging"
    )
}

fn covers_taskbar_monitor(window: &RectPx, style: u32, monitor: &RectPx) -> bool {
    // With an auto-hide taskbar a maximized window fills the screen too, but is not fullscreen.
    let maximized = style & WS_MAXIMIZE != 0 && style & WS_CAPTION == WS_CAPTION;
    !maximized && window.contains(monitor)
}

/// No foreground window at all (lock screen, a window just closing) is not another window.
pub fn is_foreground(hwnd: HWND) -> bool {
    let fg = unsafe { GetForegroundWindow() };
    fg.is_null() || fg == hwnd
}

/// True if a fullscreen app or game covers the monitor the taskbar is on.
pub fn is_fullscreen_foreground(monitor: &RectPx) -> bool {
    let _dpi_guard = PerMonitorDpiGuard::enter();
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_null() {
            return false;
        }
        let mut cls = [0u16; 64];
        let len = GetClassNameW(fg, cls.as_mut_ptr(), cls.len() as i32).max(0) as usize;
        if is_shell_window_class(&String::from_utf16_lossy(&cls[..len])) {
            return false;
        }
        let mut wr: RECT = std::mem::zeroed();
        if GetWindowRect(fg, &mut wr) == 0 {
            return false;
        }
        let style = GetWindowLongPtrW(fg, GWL_STYLE) as u32;
        covers_taskbar_monitor(&RectPx::from(wr), style, monitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_geom(is_rtl: bool, dpi_scale: f64) -> TaskbarGeometry {
        let w = (1920.0 * dpi_scale).round() as i32;
        let h = (1080.0 * dpi_scale).round() as i32;
        let tb_h = (48.0 * dpi_scale).round() as i32;
        let tray_w = (220.0 * dpi_scale).round() as i32;
        let taskbar = RectPx {
            left: 0,
            top: h - tb_h,
            right: w,
            bottom: h,
        };
        let tray_notify = if is_rtl {
            RectPx {
                left: 0,
                top: taskbar.top,
                right: tray_w,
                bottom: h,
            }
        } else {
            RectPx {
                left: w - tray_w,
                top: taskbar.top,
                right: w,
                bottom: h,
            }
        };
        TaskbarGeometry {
            monitor: RectPx {
                left: 0,
                top: 0,
                right: w,
                bottom: h,
            },
            work: RectPx {
                left: 0,
                top: 0,
                right: w,
                bottom: h - tb_h,
            },
            taskbar,
            tray_notify,
            dpi_scale,
            is_rtl,
        }
    }

    const SCALES: [f64; 7] = [1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0];

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RectPx {
        RectPx { left, top, right, bottom }
    }

    fn placed(geom: &TaskbarGeometry, offset: Option<i32>) -> RectPx {
        let (w, h) = bar_size(geom);
        let (x, y) = compute_taskbar_bar_position(geom, w, h, offset);
        rect(x, y, x + w, y + h)
    }

    fn placed_flyout(geom: &TaskbarGeometry) -> RectPx {
        let (w, h) = flyout_size(geom);
        let (w, h) = ((w * geom.dpi_scale).round() as i32, (h * geom.dpi_scale).round() as i32);
        let (x, y) = compute_flyout_position(geom, w, h);
        rect(x, y, x + w, y + h)
    }

    #[test]
    fn taskbar_bar_stays_inside_taskbar_ltr_and_rtl() {
        for scale in SCALES {
            for rtl in [false, true] {
                let geom = sample_geom(rtl, scale);
                let bar = placed(&geom, None);
                assert!(bar_fits(&geom, &bar), "{scale} {rtl} {bar:?}");
                let clear = if rtl {
                    bar.left >= geom.tray_notify.right
                } else {
                    bar.right <= geom.tray_notify.left
                };
                assert!(clear, "covers the tray icons at {scale}");
            }
        }
    }

    #[test]
    fn any_saved_offset_keeps_the_bar_on_the_taskbar() {
        for offset in [i32::MIN, -500, 0, 300, 5_000, i32::MAX] {
            for rtl in [false, true] {
                let geom = sample_geom(rtl, 1.0);
                assert!(bar_fits(&geom, &placed(&geom, Some(offset))), "{offset}");
            }
        }
    }

    #[test]
    fn small_icon_taskbar_shrinks_the_bar() {
        let mut geom = sample_geom(false, 1.0);
        geom.taskbar.top = geom.taskbar.bottom - 30;
        assert_eq!(bar_size(&geom), (248, 30));
        assert!(bar_fits(&geom, &placed(&geom, None)));
    }

    #[test]
    fn hidden_and_vertical_taskbars_have_no_widget() {
        let mut slid_away = sample_geom(false, 1.0);
        slid_away.taskbar = rect(0, 1078, 1920, 1126);
        slid_away.tray_notify = rect(1700, 1078, 1920, 1126);
        assert!(!bar_fits(&slid_away, &placed(&slid_away, None)));

        let mut left_edge = sample_geom(false, 1.0);
        left_edge.taskbar = rect(0, 0, 62, 1080);
        assert!(!bar_fits(&left_edge, &placed(&left_edge, None)));
    }

    #[test]
    fn second_monitor_with_negative_coordinates_works() {
        let mut geom = sample_geom(false, 1.0);
        for r in [&mut geom.monitor, &mut geom.work, &mut geom.taskbar, &mut geom.tray_notify] {
            r.left -= 1920;
            r.right -= 1920;
            r.top -= 300;
            r.bottom -= 300;
        }
        assert!(bar_fits(&geom, &placed(&geom, None)));
        assert!(geom.work.contains(&placed_flyout(&geom)));
    }

    #[test]
    fn flyout_fits_low_and_scaled_screens() {
        for (w, h) in [(1920, 1080), (1366, 768), (1280, 720), (3840, 2160), (1080, 1920)] {
            for scale in SCALES {
                let mut geom = sample_geom(false, scale);
                let top = h - (48.0 * scale) as i32;
                geom.monitor = rect(0, 0, w, h);
                geom.work = rect(0, 0, w, top);
                geom.taskbar = rect(0, top, w, h);
                assert!(geom.work.contains(&placed_flyout(&geom)), "{w}x{h} at {scale}");
            }
        }
    }

    #[test]
    fn flyout_opens_next_to_a_top_taskbar() {
        let mut geom = sample_geom(false, 1.0);
        geom.taskbar = rect(0, 0, 1920, 48);
        geom.work = rect(0, 48, 1920, 1080);
        assert_eq!(placed_flyout(&geom).top, 60);
        // Auto-hide leaves the work area at full size.
        geom.work = geom.monitor;
        assert_eq!(placed_flyout(&geom).top, 12);
    }

    #[test]
    fn flyout_opens_on_the_tray_side() {
        assert_eq!(placed_flyout(&sample_geom(true, 1.0)).left, 12);
        assert_eq!(placed_flyout(&sample_geom(false, 1.0)).right, 1908);
    }

    #[test]
    fn offset_roundtrip_is_consistent() {
        for rtl in [false, true] {
            let geom = sample_geom(rtl, 1.5);
            let (x, _) = compute_taskbar_bar_position(&geom, 372, 51, Some(350));
            assert_eq!(bar_x_to_offset(&geom, x, 372), 350);
        }
    }

    #[test]
    fn missing_taskbar_is_guessed_from_the_work_area() {
        let monitor = rect(0, 0, 1920, 1080);
        let guess = |work| derive_taskbar_from_workarea(monitor, work, 1.0);
        assert_eq!(guess(rect(0, 0, 1920, 1032)), rect(0, 1032, 1920, 1080));
        assert_eq!(guess(rect(0, 48, 1920, 1080)), rect(0, 0, 1920, 48));
        assert_eq!(guess(monitor), rect(0, 1032, 1920, 1080));
    }

    #[test]
    fn only_fullscreen_on_the_taskbar_monitor_hides_the_widget() {
        let main = rect(0, 0, 1920, 1080);
        let popup = 0x9000_0000; // WS_POPUP | WS_VISIBLE
        assert!(covers_taskbar_monitor(&main, popup, &main));
        assert!(!covers_taskbar_monitor(&rect(1920, 0, 3840, 1080), popup, &main));
        assert!(!covers_taskbar_monitor(&rect(0, 0, 1920, 1032), popup, &main));
        let maximized = popup | WS_MAXIMIZE | WS_CAPTION;
        assert!(!covers_taskbar_monitor(&rect(-8, -8, 1928, 1088), maximized, &main));
    }

    #[test]
    fn start_menu_does_not_count_as_fullscreen() {
        assert!(is_shell_window_class("Windows.UI.Core.CoreWindow"));
        assert!(is_shell_window_class("Shell_TrayWnd"));
        assert!(!is_shell_window_class("UnityWndClass"));
        assert!(!is_shell_window_class(""));
    }
}
