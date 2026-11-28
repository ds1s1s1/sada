use std::ffi::c_void;
use std::mem::size_of;

use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;
use windows_sys::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DWMWCP_ROUND,
};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTOPRIMARY,
};
use windows_sys::Win32::UI::HiDpi::{
    GetDpiForMonitor, SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, MDT_EFFECTIVE_DPI,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, FindWindowW, GetClassNameW, GetForegroundWindow, GetWindowLongPtrW,
    GetWindowRect, SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE, HWND_TOPMOST, SWP_FRAMECHANGED,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WS_EX_LAYOUTRTL, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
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

/// Inspects real Windows taskbar (`Shell_TrayWnd` + `TrayNotifyWnd`), primary monitor
/// `rcMonitor` & `rcWork`, DPI scale, and RTL/LTR layout in true physical pixels.
pub fn probe_taskbar_geometry() -> TaskbarGeometry {
    let _dpi_guard = PerMonitorDpiGuard::enter();
    unsafe {
        let tray_cls = to_wide_null("Shell_TrayWnd");
        let notify_cls = to_wide_null("TrayNotifyWnd");

        let tray_hwnd = FindWindowW(tray_cls.as_ptr(), std::ptr::null());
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
                tb.left + offset
            } else {
                tb.right - phys_w - offset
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
    let taskbar_at_top = geom.taskbar.bottom <= w.top + 4;
    let raw_y = if taskbar_at_top { min_y } else { max_y };

    (raw_x.clamp(min_x, max_x), raw_y.clamp(min_y, max_y))
}

/// Applies non-activating topmost toolwindow styles for the inline taskbar widget.
pub fn apply_inline_taskbar_styles(hwnd: HWND) {
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as usize;
        let next = ex | WS_EX_TOOLWINDOW as usize | WS_EX_NOACTIVATE as usize | WS_EX_TOPMOST as usize;
        if next != ex {
            let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next as isize);
        }
        let pref: u32 = DWMWCP_DONOTROUND as u32;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            &pref as *const u32 as *const c_void,
            size_of::<u32>() as u32,
        );
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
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

/// Re-asserts topmost z-order for the inline taskbar widget without stealing focus.
pub fn keep_bar_topmost(hwnd: HWND) {
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

/// Returns true if a non-shell foreground window covers its entire monitor (fullscreen app/game).
pub fn is_fullscreen_foreground() -> bool {
    let _dpi_guard = PerMonitorDpiGuard::enter();
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_null() {
            return false;
        }
        let mut cls = [0u16; 64];
        let len = GetClassNameW(fg, cls.as_mut_ptr(), cls.len() as i32);
        if len > 0 {
            let name = String::from_utf16_lossy(&cls[..len as usize]);
            if matches!(
                name.as_str(),
                "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "Progman" | "WorkerW"
            ) {
                return false;
            }
        }
        let mut wr: RECT = std::mem::zeroed();
        if GetWindowRect(fg, &mut wr) == 0 {
            return false;
        }
        let hmon = MonitorFromWindow(fg, MONITOR_DEFAULTTOPRIMARY);
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(hmon, &mut mi) == 0 {
            return false;
        }
        let mr = mi.rcMonitor;
        wr.left <= mr.left && wr.top <= mr.top && wr.right >= mr.right && wr.bottom >= mr.bottom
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

    #[test]
    fn taskbar_bar_stays_inside_taskbar_ltr_and_rtl() {
        for (rtl, scale) in [(false, 1.0), (true, 1.0), (false, 2.0), (true, 1.5)] {
            let geom = sample_geom(rtl, scale);
            let pw = (248.0 * scale).round() as i32;
            let ph = (34.0 * scale).round() as i32;
            let (x, y) = compute_taskbar_bar_position(&geom, pw, ph, None);
            assert!(x >= geom.taskbar.left);
            assert!(x + pw <= geom.taskbar.right);
            assert!(y >= geom.taskbar.top);
            assert!(y + ph <= geom.taskbar.bottom);
        }
    }

    #[test]
    fn flyout_always_clamped_inside_work_area() {
        for (rtl, scale) in [(false, 1.0), (true, 1.0), (false, 2.0), (true, 2.0)] {
            let geom = sample_geom(rtl, scale);
            let pw = (384.0 * scale).round() as i32;
            let ph = (584.0 * scale).round() as i32;
            let (x, y) = compute_flyout_position(&geom, pw, ph);
            assert!(x >= geom.work.left);
            assert!(x + pw <= geom.work.right);
            assert!(y >= geom.work.top);
            assert!(y + ph <= geom.work.bottom);
        }
    }

    #[test]
    fn offset_roundtrip_is_consistent() {
        let geom = sample_geom(false, 1.5);
        let pw = 372;
        let offset = 350;
        let (x, _) = compute_taskbar_bar_position(&geom, pw, 51, Some(offset));
        assert_eq!(bar_x_to_offset(&geom, x, pw), offset);
    }
}
