use std::ffi::c_void;
use std::mem::size_of;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Manager};
use windows::Win32::Graphics::GdiPlus::{
    FontStyleRegular, GdipAddPathArc, GdipClosePathFigure,
    GdipCreateFont, GdipCreateFontFamilyFromName, GdipCreateFromHDC, GdipCreatePath,
    GdipCreateSolidFill, GdipCreateStringFormat, GdipDeleteBrush, GdipDeleteFont,
    GdipDeleteFontFamily, GdipDeleteGraphics, GdipDeletePath, GdipDeleteStringFormat,
    GdipDrawPath, GdipDrawString, GdipFillEllipse, GdipFillPath,
    GdipFillPolygon, GdipFillRectangle, GdipSetPixelOffsetMode, GdipSetSmoothingMode,
    GdipSetStringFormatAlign, GdipSetStringFormatFlags, GdipSetStringFormatLineAlign,
    GdipSetStringFormatTrimming, GdipSetTextRenderingHint, GdiplusShutdown, GdiplusStartup,
    GdiplusStartupInput, GpBrush, GpFont, GpFontFamily, GpGraphics, GpPath,
    GpSolidFill, GpStringFormat, PixelOffsetModeHighQuality, SmoothingModeAntiAlias,
    StringAlignmentCenter, StringAlignmentNear, StringFormatFlagsNoWrap,
    StringTrimmingEllipsisCharacter, TextRenderingHintAntiAliasGridFit, UnitPixel,
};
use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC,
    RGBQUAD, ReleaseDC, SelectObject,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
const WM_MOUSELEAVE: u32 = 0x02A3;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CS_DBLCLKS, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    GetWindowRect, LoadCursorW, MSG, PostMessageW, PostQuitMessage, RegisterClassExW, SW_HIDE,
    SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos, TranslateMessage,
    ULW_ALPHA, UpdateLayeredWindow, WM_APP, WM_CLOSE, WM_DESTROY, WM_LBUTTONDBLCLK,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WNDCLASSEXW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, HWND_TOPMOST, IDC_HAND,
};

use crate::window_fx::{bar_x_to_offset, compute_taskbar_bar_position, probe_taskbar_geometry};
use crate::{BAR_HEIGHT_LOGICAL, BAR_WIDTH_LOGICAL};

const WM_APP_SYNC: u32 = WM_APP + 1;
const WM_APP_REPOS: u32 = WM_APP + 2;

#[derive(Debug, Clone, PartialEq)]
pub struct BarRenderState {
    pub visible: bool,
    pub title: String,
    pub is_playing: bool,
    pub accent_argb: u32,
    pub peak: f32,
    pub master_volume: f32,
    pub master_muted: bool,
    pub is_rtl_lang: bool,
    pub bar_offset_x: Option<i32>,
    pub active_app_id: Option<String>,
}

impl Default for BarRenderState {
    fn default() -> Self {
        Self {
            visible: true,
            title: "Sada · Ready".to_string(),
            is_playing: false,
            accent_argb: 0xFFE6B95E,
            peak: 0.0,
            master_volume: 1.0,
            master_muted: false,
            is_rtl_lang: false,
            bar_offset_x: None,
            active_app_id: None,
        }
    }
}

pub struct NativeBarHandle {
    hwnd: AtomicIsize,
    state: Arc<Mutex<BarRenderState>>,
}

impl NativeBarHandle {
    pub fn new(initial: BarRenderState) -> Arc<Self> {
        Arc::new(Self {
            hwnd: AtomicIsize::new(0),
            state: Arc::new(Mutex::new(initial)),
        })
    }

    pub fn update_state(&self, next: BarRenderState) {
        let changed = if let Ok(mut g) = self.state.lock() {
            if *g == next {
                false
            } else {
                *g = next;
                true
            }
        } else {
            false
        };
        if changed {
            let raw = self.hwnd.load(Ordering::Relaxed);
            if raw != 0 {
                unsafe {
                    let _ = PostMessageW(raw as HWND, WM_APP_SYNC, 0, 0);
                }
            }
        }
    }

    pub fn reposition(&self) {
        let raw = self.hwnd.load(Ordering::Relaxed);
        if raw != 0 {
            unsafe {
                let _ = PostMessageW(raw as HWND, WM_APP_REPOS, 0, 0);
            }
        }
    }

    pub fn keep_topmost(&self) {
        let raw = self.hwnd.load(Ordering::Relaxed);
        if raw != 0 {
            unsafe {
                let _ = SetWindowPos(
                    raw as HWND,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
    }

    pub fn close(&self) {
        let raw = self.hwnd.load(Ordering::Relaxed);
        if raw != 0 {
            unsafe {
                let _ = PostMessageW(raw as HWND, WM_CLOSE, 0, 0);
            }
        }
    }
}

struct WindowCtx {
    app: AppHandle,
    bar: Arc<NativeBarHandle>,
    hovered: bool,
    hover_btn: i32, // 0=none, 1=prev, 2=play, 3=next
    tracking_leave: bool,
    dragging: bool,
    drag_moved: bool,
    drag_start_screen_x: i32,
    drag_last_screen_x: i32,
    vol_toast_until: Option<Instant>,
    dpi_scale: f64,
    phys_w: i32,
    phys_h: i32,
}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn parse_hex_argb(hex: &str) -> u32 {
    let clean = hex.trim().trim_start_matches('#');
    if clean.len() == 6 {
        if let Ok(rgb) = u32::from_str_radix(clean, 16) {
            return 0xFF00_0000 | rgb;
        }
    }
    0xFFE6_B95E
}

pub fn spawn_native_bar(app: AppHandle, bar: Arc<NativeBarHandle>) {
    std::thread::spawn(move || {
        unsafe {
            let mut token: usize = 0;
            let input = GdiplusStartupInput {
                GdiplusVersion: 1,
                ..Default::default()
            };
            let _ = GdiplusStartup(&mut token, &input, std::ptr::null_mut());

            let hinst = GetModuleHandleW(std::ptr::null());
            let cls_name = to_wide_null("SadaTaskbarBarWnd");
            let wc = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style: CS_DBLCLKS,
                lpfnWndProc: Some(bar_wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinst,
                hIcon: std::ptr::null_mut(),
                hCursor: LoadCursorW(std::ptr::null_mut(), IDC_HAND),
                hbrBackground: std::ptr::null_mut(),
                lpszMenuName: std::ptr::null(),
                lpszClassName: cls_name.as_ptr(),
                hIconSm: std::ptr::null_mut(),
            };
            RegisterClassExW(&wc);

            let geom = probe_taskbar_geometry();
            let phys_w = (BAR_WIDTH_LOGICAL * geom.dpi_scale).round() as i32;
            let phys_h = (BAR_HEIGHT_LOGICAL * geom.dpi_scale).round() as i32;
            let offset_x = bar.state.lock().ok().and_then(|s| s.bar_offset_x);
            let (x, y) = compute_taskbar_bar_position(&geom, phys_w, phys_h, offset_x);

            let ctx = Box::new(WindowCtx {
                app,
                bar: bar.clone(),
                hovered: false,
                hover_btn: 0,
                tracking_leave: false,
                dragging: false,
                drag_moved: false,
                drag_start_screen_x: 0,
                drag_last_screen_x: 0,
                vol_toast_until: None,
                dpi_scale: geom.dpi_scale,
                phys_w,
                phys_h,
            });
            let ctx_ptr = Box::into_raw(ctx);

            let title = to_wide_null("Sada Bar");
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
                cls_name.as_ptr(),
                title.as_ptr(),
                WS_POPUP,
                x,
                y,
                phys_w,
                phys_h,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                hinst,
                ctx_ptr as *const c_void,
            );

            if !hwnd.is_null() {
                bar.hwnd.store(hwnd as isize, Ordering::SeqCst);
                let visible = bar.state.lock().map(|s| s.visible).unwrap_or(true);
                render_layered(hwnd, &*ctx_ptr);
                if visible {
                    windows_sys::Win32::UI::WindowsAndMessaging::ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                }

                let mut msg: MSG = std::mem::zeroed();
                while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            } else {
                drop(Box::from_raw(ctx_ptr));
            }

            bar.hwnd.store(0, Ordering::SeqCst);
            if token != 0 {
                GdiplusShutdown(token);
            }
        }
    });
}

fn hit_test_button(ctx: &WindowCtx, x: i32) -> i32 {
    let s = ctx.dpi_scale as f32;
    let right = ctx.phys_w as f32;
    // Rightmost 3 buttons: Next, Play/Pause, Prev (each ~22px logical)
    let btn_w = 22.0 * s;
    let pad_r = 8.0 * s;
    let fx = x as f32;
    if fx >= right - pad_r - btn_w && fx <= right - pad_r {
        return 3; // Next
    }
    if fx >= right - pad_r - btn_w * 2.0 && fx < right - pad_r - btn_w {
        return 2; // Play/Pause
    }
    if fx >= right - pad_r - btn_w * 3.0 && fx < right - pad_r - btn_w * 2.0 {
        return 1; // Prev
    }
    0
}

unsafe extern "system" fn bar_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CREATESTRUCTW, GWLP_USERDATA, GetWindowLongPtrW, SetWindowLongPtrW, ShowWindow, WM_CREATE,
    };

    if msg == WM_CREATE {
        let cs = &*(lparam as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
        return 0;
    }

    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WindowCtx;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let ctx = &mut *ptr;

    match msg {
        WM_APP_SYNC => {
            let visible = ctx.bar.state.lock().map(|s| s.visible).unwrap_or(true);
            ShowWindow(hwnd, if visible { SW_SHOWNOACTIVATE } else { SW_HIDE });
            if visible {
                render_layered(hwnd, ctx);
            }
            0
        }
        WM_APP_REPOS => {
            let geom = probe_taskbar_geometry();
            ctx.dpi_scale = geom.dpi_scale;
            ctx.phys_w = (BAR_WIDTH_LOGICAL * geom.dpi_scale).round() as i32;
            ctx.phys_h = (BAR_HEIGHT_LOGICAL * geom.dpi_scale).round() as i32;
            let offset_x = ctx.bar.state.lock().ok().and_then(|s| s.bar_offset_x);
            let (x, y) = compute_taskbar_bar_position(&geom, ctx.phys_w, ctx.phys_h, offset_x);
            SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                x,
                y,
                ctx.phys_w,
                ctx.phys_h,
                SWP_NOACTIVATE,
            );
            render_layered(hwnd, ctx);
            0
        }
        WM_MOUSEMOVE => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            if !ctx.tracking_leave {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                TrackMouseEvent(&mut tme);
                ctx.tracking_leave = true;
            }
            if ctx.dragging {
                let mut pt = POINT { x: 0, y: 0 };
                windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut pt);
                let dx = pt.x - ctx.drag_last_screen_x;
                if (pt.x - ctx.drag_start_screen_x).abs() >= 4 {
                    ctx.drag_moved = true;
                }
                if dx != 0 && ctx.drag_moved {
                    ctx.drag_last_screen_x = pt.x;
                    let geom = probe_taskbar_geometry();
                    let mut wr: RECT = std::mem::zeroed();
                    if GetWindowRect(hwnd, &mut wr) != 0 {
                        let pad_x = (4.0 * geom.dpi_scale).round() as i32;
                        let max_x = (geom.taskbar.right - ctx.phys_w - pad_x)
                            .max(geom.taskbar.left + pad_x);
                        let next_x = (wr.left + dx).clamp(geom.taskbar.left + pad_x, max_x);
                        let centered_y = geom.taskbar.top + (geom.taskbar.height() - ctx.phys_h) / 2;
                        let max_y = (geom.taskbar.bottom - ctx.phys_h).max(geom.taskbar.top);
                        let next_y = centered_y.clamp(geom.taskbar.top, max_y);
                        SetWindowPos(
                            hwnd,
                            HWND_TOPMOST,
                            next_x,
                            next_y,
                            ctx.phys_w,
                            ctx.phys_h,
                            SWP_NOACTIVATE,
                        );
                    }
                }
                return 0;
            }
            let btn = hit_test_button(ctx, x);
            if !ctx.hovered || ctx.hover_btn != btn {
                ctx.hovered = true;
                ctx.hover_btn = btn;
                render_layered(hwnd, ctx);
            }
            0
        }
        WM_MOUSELEAVE => {
            ctx.tracking_leave = false;
            ctx.hovered = false;
            ctx.hover_btn = 0;
            render_layered(hwnd, ctx);
            0
        }
        WM_LBUTTONDOWN => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let btn = hit_test_button(ctx, x);
            if btn != 0 {
                let app_id = ctx.bar.state.lock().ok().and_then(|s| s.active_app_id.clone());
                match btn {
                    1 => { crate::smtc::media_previous(app_id.as_deref()); }
                    2 => { crate::smtc::media_play_pause(app_id.as_deref()); }
                    3 => { crate::smtc::media_next(app_id.as_deref()); }
                    _ => {}
                }
                let app = ctx.app.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(80));
                    let c = app.state::<crate::AppController>();
                    c.emit_snapshot(&app);
                });
                return 0;
            }
            let mut pt = POINT { x: 0, y: 0 };
            windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut pt);
            ctx.dragging = true;
            ctx.drag_moved = false;
            ctx.drag_start_screen_x = pt.x;
            ctx.drag_last_screen_x = pt.x;
            SetCapture(hwnd);
            0
        }
        WM_LBUTTONUP => {
            if ctx.dragging {
                ReleaseCapture();
                let moved = ctx.drag_moved;
                ctx.dragging = false;
                ctx.drag_moved = false;
                if moved {
                    let geom = probe_taskbar_geometry();
                    let mut wr: RECT = std::mem::zeroed();
                    if GetWindowRect(hwnd, &mut wr) != 0 {
                        let offset = bar_x_to_offset(&geom, wr.left, ctx.phys_w);
                        let c = ctx.app.state::<crate::AppController>();
                        if let Ok(mut s) = c.settings.lock() {
                            s.bar_offset_x = Some(offset);
                        }
                        c.persist_settings();
                    }
                } else {
                    crate::toggle_flyout_window(&ctx.app, false);
                }
            }
            0
        }
        WM_LBUTTONDBLCLK => {
            ctx.dragging = false;
            ctx.drag_moved = false;
            let c = ctx.app.state::<crate::AppController>();
            if let Ok(mut s) = c.settings.lock() {
                s.bar_offset_x = None;
            }
            c.persist_settings();
            PostMessageW(hwnd, WM_APP_REPOS, 0, 0);
            0
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam >> 16) as u16) as i16;
            let step = if delta > 0 { 0.04 } else { -0.04 };
            let cur = ctx.bar.state.lock().map(|s| s.master_volume).unwrap_or(1.0);
            let next = (cur + step).clamp(0.0, 1.0);
            crate::audio::set_master_volume(next);
            if let Ok(mut s) = ctx.bar.state.lock() {
                s.master_volume = next;
            }
            ctx.vol_toast_until = Some(Instant::now() + Duration::from_millis(1100));
            render_layered(hwnd, ctx);
            0
        }
        WM_CLOSE => {
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            drop(Box::from_raw(ptr));
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn add_round_rect(path: *mut GpPath, x: f32, y: f32, w: f32, h: f32, r: f32) {
    let d = (r * 2.0).min(w).min(h);
    GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
    GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
    GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
    GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
    GdipClosePathFigure(path);
}

unsafe fn render_layered(hwnd: HWND, ctx: &WindowCtx) {
    let w = ctx.phys_w.max(1);
    let h = ctx.phys_h.max(1);
    let s = ctx.dpi_scale as f32;
    let state = ctx.bar.state.lock().map(|g| g.clone()).unwrap_or_default();

    let screen_dc = GetDC(std::ptr::null_mut());
    let mem_dc = CreateCompatibleDC(screen_dc);
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        },
        bmiColors: [RGBQUAD {
            rgbBlue: 0,
            rgbGreen: 0,
            rgbRed: 0,
            rgbReserved: 0,
        }],
    };
    let mut bits: *mut c_void = std::ptr::null_mut();
    let hbmp = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
    if hbmp.is_null() {
        DeleteDC(mem_dc);
        ReleaseDC(std::ptr::null_mut(), screen_dc);
        return;
    }
    let old_bmp = SelectObject(mem_dc, hbmp);

    let mut gfx: *mut GpGraphics = std::ptr::null_mut();
    if GdipCreateFromHDC(windows::Win32::Graphics::Gdi::HDC(mem_dc as _), &mut gfx).0 == 0 && !gfx.is_null() {
        GdipSetSmoothingMode(gfx, SmoothingModeAntiAlias);
        GdipSetPixelOffsetMode(gfx, PixelOffsetModeHighQuality);
        GdipSetTextRenderingHint(gfx, TextRenderingHintAntiAliasGridFit);

        // Capsule background (nearly transparent at rest so hit-testing works; Clear Glass on hover)
        let mut bg_path: *mut GpPath = std::ptr::null_mut();
        GdipCreatePath(windows::Win32::Graphics::GdiPlus::FillModeAlternate, &mut bg_path);
        add_round_rect(bg_path, 0.5 * s, 0.5 * s, w as f32 - 1.0 * s, h as f32 - 1.0 * s, (h as f32 - 1.0 * s) / 2.0);
        let bg_argb = if ctx.hovered { 0xD20B0E15 } else { 0x02000000 };
        let mut bg_brush: *mut GpSolidFill = std::ptr::null_mut();
        GdipCreateSolidFill(bg_argb, &mut bg_brush);
        GdipFillPath(gfx, bg_brush as *mut GpBrush, bg_path);
        GdipDeleteBrush(bg_brush as *mut GpBrush);

        if ctx.hovered {
            let mut pen = std::ptr::null_mut();
            windows::Win32::Graphics::GdiPlus::GdipCreatePen1(0x28FFFFFF, 1.0 * s, UnitPixel, &mut pen);
            if !pen.is_null() {
                GdipDrawPath(gfx, pen, bg_path);
                windows::Win32::Graphics::GdiPlus::GdipDeletePen(pen);
            }
        }
        GdipDeletePath(bg_path);

        // Geometric Sada mini-mark on left
        let mut mark_brush: *mut GpSolidFill = std::ptr::null_mut();
        GdipCreateSolidFill(0xFFE6B95E, &mut mark_brush);
        let mx = 11.0 * s;
        let my = h as f32 / 2.0;
        for (i, bh) in [6.0f32, 11.0, 14.0, 11.0, 6.0].iter().enumerate() {
            let bx = mx + (i as f32) * 3.0 * s;
            let bhh = bh * s;
            GdipFillRectangle(gfx, mark_brush as *mut GpBrush, bx, my - bhh / 2.0, 1.8 * s, bhh);
        }
        GdipDeleteBrush(mark_brush as *mut GpBrush);

        // 4-bar live WASAPI peak meter
        let peak = if state.master_muted { 0.0 } else { state.peak };
        let mut peak_brush: *mut GpSolidFill = std::ptr::null_mut();
        GdipCreateSolidFill(state.accent_argb, &mut peak_brush);
        let px0 = 29.0 * s;
        for (i, mult) in [1.15f32, 1.55, 0.95, 1.35].iter().enumerate() {
            let ratio = if state.is_playing || peak > 0.02 {
                (peak * mult).clamp(0.22, 1.0)
            } else {
                0.25
            };
            let bh = 12.0 * s * ratio;
            GdipFillRectangle(
                gfx,
                peak_brush as *mut GpBrush,
                px0 + (i as f32) * 3.2 * s,
                (h as f32 + 12.0 * s) / 2.0 - bh,
                2.0 * s,
                bh,
            );
        }
        GdipDeleteBrush(peak_brush as *mut GpBrush);

        // Title or transient volume %
        let show_vol = ctx.vol_toast_until.map(|t| Instant::now() < t).unwrap_or(false);
        let label = if show_vol {
            format!("{}%", (state.master_volume * 100.0).round() as i32)
        } else {
            state.title.clone()
        };
        let mut family: *mut GpFontFamily = std::ptr::null_mut();
        let font_name = to_wide_null("Segoe UI");
        GdipCreateFontFamilyFromName(windows::core::PCWSTR(font_name.as_ptr()), std::ptr::null_mut(), &mut family);
        if !family.is_null() {
            let mut font: *mut GpFont = std::ptr::null_mut();
            GdipCreateFont(family, 11.5 * s, FontStyleRegular.0, UnitPixel, &mut font);
            let mut fmt: *mut GpStringFormat = std::ptr::null_mut();
            GdipCreateStringFormat(0, 0, &mut fmt);
            GdipSetStringFormatFlags(fmt, StringFormatFlagsNoWrap.0);
            GdipSetStringFormatTrimming(fmt, StringTrimmingEllipsisCharacter);
            GdipSetStringFormatLineAlign(fmt, StringAlignmentCenter);
            GdipSetStringFormatAlign(fmt, if show_vol { StringAlignmentCenter } else { StringAlignmentNear });
            let mut txt_brush: *mut GpSolidFill = std::ptr::null_mut();
            GdipCreateSolidFill(0xE8F4F6FB, &mut txt_brush);
            let text_w = to_wide_null(&label);
            let rect = windows::Win32::Graphics::GdiPlus::RectF {
                X: 46.0 * s,
                Y: 0.0,
                Width: (w as f32) - (122.0 * s),
                Height: h as f32,
            };
            GdipDrawString(
                gfx,
                windows::core::PCWSTR(text_w.as_ptr()),
                (text_w.len() - 1) as i32,
                font,
                &rect,
                fmt,
                txt_brush as *mut GpBrush,
            );
            GdipDeleteBrush(txt_brush as *mut GpBrush);
            GdipDeleteStringFormat(fmt);
            GdipDeleteFont(font);
            GdipDeleteFontFamily(family);
        }

        // Transport buttons: Prev (1), Play/Pause (2), Next (3)
        let btn_w = 22.0 * s;
        let pad_r = 8.0 * s;
        let centers = [
            (1, (w as f32) - pad_r - btn_w * 2.5),
            (2, (w as f32) - pad_r - btn_w * 1.5),
            (3, (w as f32) - pad_r - btn_w * 0.5),
        ];
        for (id, cx) in centers {
            let cy = h as f32 / 2.0;
            if id == 2 || ctx.hover_btn == id {
                let mut cbrush: *mut GpSolidFill = std::ptr::null_mut();
                let argb = if ctx.hover_btn == id { 0x30FFFFFF } else { 0x1AFFFFFF };
                GdipCreateSolidFill(argb, &mut cbrush);
                let r = 9.5 * s;
                GdipFillEllipse(gfx, cbrush as *mut GpBrush, cx - r, cy - r, r * 2.0, r * 2.0);
                GdipDeleteBrush(cbrush as *mut GpBrush);
            }
            let mut ib: *mut GpSolidFill = std::ptr::null_mut();
            GdipCreateSolidFill(if ctx.hovered { 0xFFFFFFFF } else { 0xCCFFFFFF }, &mut ib);
            match id {
                1 => {
                    GdipFillRectangle(gfx, ib as *mut GpBrush, cx - 4.0 * s, cy - 4.0 * s, 1.5 * s, 8.0 * s);
                    let pts = [
                        windows::Win32::Graphics::GdiPlus::PointF { X: cx - 2.0 * s, Y: cy },
                        windows::Win32::Graphics::GdiPlus::PointF { X: cx + 4.0 * s, Y: cy - 4.0 * s },
                        windows::Win32::Graphics::GdiPlus::PointF { X: cx + 4.0 * s, Y: cy + 4.0 * s },
                    ];
                    GdipFillPolygon(gfx, ib as *mut GpBrush, pts.as_ptr(), 3, windows::Win32::Graphics::GdiPlus::FillModeAlternate);
                }
                2 => {
                    if state.is_playing {
                        GdipFillRectangle(gfx, ib as *mut GpBrush, cx - 3.2 * s, cy - 4.0 * s, 2.2 * s, 8.0 * s);
                        GdipFillRectangle(gfx, ib as *mut GpBrush, cx + 1.0 * s, cy - 4.0 * s, 2.2 * s, 8.0 * s);
                    } else {
                        let pts = [
                            windows::Win32::Graphics::GdiPlus::PointF { X: cx - 2.8 * s, Y: cy - 4.2 * s },
                            windows::Win32::Graphics::GdiPlus::PointF { X: cx + 4.2 * s, Y: cy },
                            windows::Win32::Graphics::GdiPlus::PointF { X: cx - 2.8 * s, Y: cy + 4.2 * s },
                        ];
                        GdipFillPolygon(gfx, ib as *mut GpBrush, pts.as_ptr(), 3, windows::Win32::Graphics::GdiPlus::FillModeAlternate);
                    }
                }
                3 => {
                    GdipFillRectangle(gfx, ib as *mut GpBrush, cx + 2.5 * s, cy - 4.0 * s, 1.5 * s, 8.0 * s);
                    let pts = [
                        windows::Win32::Graphics::GdiPlus::PointF { X: cx + 2.0 * s, Y: cy },
                        windows::Win32::Graphics::GdiPlus::PointF { X: cx - 4.0 * s, Y: cy - 4.0 * s },
                        windows::Win32::Graphics::GdiPlus::PointF { X: cx - 4.0 * s, Y: cy + 4.0 * s },
                    ];
                    GdipFillPolygon(gfx, ib as *mut GpBrush, pts.as_ptr(), 3, windows::Win32::Graphics::GdiPlus::FillModeAlternate);
                }
                _ => {}
            }
            GdipDeleteBrush(ib as *mut GpBrush);
        }

        GdipDeleteGraphics(gfx);
    }

    let pt_src = POINT { x: 0, y: 0 };
    let sz = SIZE { cx: w, cy: h };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    UpdateLayeredWindow(
        hwnd,
        screen_dc,
        std::ptr::null(),
        &sz,
        mem_dc,
        &pt_src,
        COLORREF::default(),
        &blend,
        ULW_ALPHA,
    );

    SelectObject(mem_dc, old_bmp);
    DeleteObject(hbmp);
    DeleteDC(mem_dc);
    ReleaseDC(std::ptr::null_mut(), screen_dc);
}
