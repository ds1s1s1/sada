use std::ffi::c_void;
use std::mem::size_of;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Arc, Mutex};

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
    StringAlignmentCenter, StringAlignmentNear, StringFormatFlagsDirectionRightToLeft,
    StringFormatFlagsNoWrap,
    StringTrimmingEllipsisCharacter, TextRenderingHintAntiAliasGridFit, UnitPixel,
};
use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, HDC, RGBQUAD,
    SelectObject,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
const WM_MOUSELEAVE: u32 = 0x02A3;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, CS_DBLCLKS, CreateWindowExW, DefWindowProcW, DestroyWindow,
    DispatchMessageW, FindWindowW, GetMessageW, GetWindowRect, KillTimer, LoadCursorW, MSG,
    PostMessageW, PostQuitMessage, RegisterClassExW, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetTimer, SetWindowPos, ShowWindow, TranslateMessage, ULW_ALPHA,
    UpdateLayeredWindow, WM_APP, WM_CAPTURECHANGED, WM_CLOSE, WM_DESTROY, WM_LBUTTONDBLCLK,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_TIMER, WNDCLASSEXW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, HWND_TOPMOST,
    IDC_HAND,
};

use crate::state::taskbar_is_light;
use crate::window_fx::{
    bar_fits, bar_size, bar_x_to_offset, compute_taskbar_bar_position, find_taskbar, is_above,
    is_fullscreen_foreground, probe_taskbar_geometry, RectPx,
};

const WINDOW_CLASS: &str = "SadaTaskbarBarWnd";
const WM_APP_SYNC: u32 = WM_APP + 1;
const WM_APP_OPEN_FLYOUT: u32 = WM_APP + 2;
/// Explorer does not announce taskbar moves, new tray icons or auto-hide, so the widget looks.
const TIMER_FOLLOW: usize = 1;
const FOLLOW_MS: u32 = 250;
const TIMER_VOLUME: usize = 2;
const VOLUME_MS: u32 = 1100;

#[derive(Debug, Clone, PartialEq)]
pub struct BarRenderState {
    pub visible: bool,
    pub title: String,
    pub is_playing: bool,
    pub accent_argb: u32,
    pub peak: f32,
    pub master_volume: f32,
    pub master_muted: bool,
    pub hide_in_fullscreen: bool,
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
            hide_in_fullscreen: true,
            bar_offset_x: None,
            active_app_id: None,
        }
    }
}

pub struct NativeBarHandle {
    hwnd: AtomicIsize,
    on_screen: AtomicBool,
    state: Mutex<BarRenderState>,
}

impl NativeBarHandle {
    pub fn new(initial: BarRenderState) -> Arc<Self> {
        Arc::new(Self {
            hwnd: AtomicIsize::new(0),
            on_screen: AtomicBool::new(false),
            state: Mutex::new(initial),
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
            self.post(WM_APP_SYNC);
        }
    }

    fn post(&self, msg: u32) {
        let raw = self.hwnd.load(Ordering::Relaxed);
        if raw != 0 {
            unsafe {
                let _ = PostMessageW(raw as HWND, msg, 0, 0);
            }
        }
    }

    /// False while the widget is turned off, or hidden by a fullscreen app or the taskbar.
    pub fn on_screen(&self) -> bool {
        self.on_screen.load(Ordering::Relaxed)
    }

    fn set_offset(&self, offset: Option<i32>) {
        if let Ok(mut s) = self.state.lock() {
            s.bar_offset_x = offset;
        }
    }

    pub fn close(&self) {
        self.post(WM_CLOSE);
    }
}

/// Asks the Sada that is already running to open its flyout.
pub fn wake_running_instance() {
    let class = to_wide_null(WINDOW_CLASS);
    unsafe {
        let hwnd = FindWindowW(class.as_ptr(), std::ptr::null());
        if !hwnd.is_null() {
            AllowSetForegroundWindow(u32::MAX);
            PostMessageW(hwnd, WM_APP_OPEN_FLYOUT, 0, 0);
        }
    }
}

/// What the pointer and Windows add to the picture, besides the shared state.
#[derive(Clone, Copy, Default, PartialEq)]
struct Look {
    hovered: bool,
    hover_btn: i32, // 0=none, 1=prev, 2=play, 3=next
    show_volume: bool,
    light_taskbar: bool,
}

struct WindowCtx {
    app: AppHandle,
    bar: Arc<NativeBarHandle>,
    look: Look,
    tracking_leave: bool,
    following: bool,
    dragging: bool,
    drag_moved: bool,
    drag_start_screen_x: i32,
    drag_last_screen_x: i32,
    dpi_scale: f64,
    pos: (i32, i32),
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
            let cls_name = to_wide_null(WINDOW_CLASS);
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

            let ctx = Box::new(WindowCtx {
                app,
                bar: bar.clone(),
                look: Look::default(),
                tracking_leave: false,
                following: false,
                dragging: false,
                drag_moved: false,
                drag_start_screen_x: 0,
                drag_last_screen_x: 0,
                dpi_scale: 1.0,
                pos: (0, 0),
                phys_w: 1,
                phys_h: 1,
            });
            let ctx_ptr = Box::into_raw(ctx);

            let title = to_wide_null("Sada Bar");
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
                cls_name.as_ptr(),
                title.as_ptr(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                hinst,
                ctx_ptr as *const c_void,
            );

            if !hwnd.is_null() {
                bar.hwnd.store(hwnd as isize, Ordering::SeqCst);
                refresh(hwnd, &mut *ctx_ptr, true);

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

/// Puts the widget where the taskbar is now, at its size, colors and window order.
unsafe fn refresh(hwnd: HWND, ctx: &mut WindowCtx, mut redraw: bool) {
    let (wanted, hide_in_fullscreen, offset) = ctx
        .bar
        .state
        .lock()
        .map(|s| (s.visible, s.hide_in_fullscreen, s.bar_offset_x))
        .unwrap_or((true, true, None));
    if wanted != ctx.following {
        ctx.following = wanted;
        if wanted {
            SetTimer(hwnd, TIMER_FOLLOW, FOLLOW_MS, None);
        } else {
            KillTimer(hwnd, TIMER_FOLLOW);
        }
    }

    let mut on_screen = wanted;
    if wanted && !ctx.dragging {
        let geom = probe_taskbar_geometry();
        let (w, h) = bar_size(&geom);
        let (x, y) = compute_taskbar_bar_position(&geom, w, h, offset);
        let rect = RectPx { left: x, top: y, right: x + w, bottom: y + h };
        on_screen = bar_fits(&geom, &rect)
            && !(hide_in_fullscreen && is_fullscreen_foreground(&geom.monitor));

        let light = taskbar_is_light();
        let resized = (w, h, geom.dpi_scale) != (ctx.phys_w, ctx.phys_h, ctx.dpi_scale);
        redraw |= resized || light != ctx.look.light_taskbar;
        if resized || (x, y) != ctx.pos {
            SetWindowPos(hwnd, std::ptr::null_mut(), x, y, w, h, SWP_NOACTIVATE | SWP_NOZORDER);
        }
        ctx.look.light_taskbar = light;
        ctx.dpi_scale = geom.dpi_scale;
        ctx.pos = (x, y);
        (ctx.phys_w, ctx.phys_h) = (w, h);
    }

    let was_on_screen = ctx.bar.on_screen.swap(on_screen, Ordering::Relaxed);
    if !on_screen {
        if was_on_screen {
            ShowWindow(hwnd, SW_HIDE);
        }
        return;
    }
    if redraw || !was_on_screen {
        render_layered(hwnd, ctx);
    }
    if !was_on_screen {
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
    // A click on the taskbar brings it in front of the widget.
    if is_above(find_taskbar(), hwnd) {
        SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
}

fn save_offset(ctx: &WindowCtx, offset: Option<i32>) {
    ctx.bar.set_offset(offset);
    let c = ctx.app.state::<crate::AppController>();
    if let Ok(mut s) = c.settings.lock() {
        s.bar_offset_x = offset;
    }
    c.persist_settings();
}

fn hit_test_button(phys_w: i32, dpi_scale: f64, x: i32) -> i32 {
    let s = dpi_scale as f32;
    let right = phys_w as f32;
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
        CREATESTRUCTW, GWLP_USERDATA, GetWindowLongPtrW, SetWindowLongPtrW, WM_CREATE,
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
            refresh(hwnd, ctx, true);
            0
        }
        WM_APP_OPEN_FLYOUT => {
            open_flyout(ctx, true);
            0
        }
        WM_TIMER => {
            if wparam == TIMER_VOLUME {
                KillTimer(hwnd, TIMER_VOLUME);
                ctx.look.show_volume = false;
            }
            refresh(hwnd, ctx, wparam == TIMER_VOLUME);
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
                        ctx.pos = (next_x, next_y);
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
            let btn = hit_test_button(ctx.phys_w, ctx.dpi_scale, x);
            if !ctx.look.hovered || ctx.look.hover_btn != btn {
                ctx.look.hovered = true;
                ctx.look.hover_btn = btn;
                render_layered(hwnd, ctx);
            }
            0
        }
        WM_MOUSELEAVE => {
            ctx.tracking_leave = false;
            ctx.look.hovered = false;
            ctx.look.hover_btn = 0;
            render_layered(hwnd, ctx);
            0
        }
        // Fast clicks on a button arrive as double-clicks.
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let btn = hit_test_button(ctx.phys_w, ctx.dpi_scale, x);
            if btn != 0 {
                let app_id = ctx.bar.state.lock().ok().and_then(|s| s.active_app_id.clone());
                crate::run_in_background(&ctx.app, move |_| {
                    match btn {
                        1 => crate::smtc::media_previous(app_id.as_deref()),
                        2 => crate::smtc::media_play_pause(app_id.as_deref()),
                        _ => crate::smtc::media_next(app_id.as_deref()),
                    };
                });
                return 0;
            }
            if msg == WM_LBUTTONDBLCLK {
                save_offset(ctx, None);
                refresh(hwnd, ctx, false);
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
                // Cleared first: ReleaseCapture sends WM_CAPTURECHANGED before it returns.
                ctx.dragging = false;
                ReleaseCapture();
                if ctx.drag_moved {
                    let geom = probe_taskbar_geometry();
                    let mut wr: RECT = std::mem::zeroed();
                    if GetWindowRect(hwnd, &mut wr) != 0 {
                        save_offset(ctx, Some(bar_x_to_offset(&geom, wr.left, ctx.phys_w)));
                    }
                } else {
                    open_flyout(ctx, false);
                }
            }
            0
        }
        // Another window took the mouse mid-drag, so no button-up will come.
        WM_CAPTURECHANGED => {
            ctx.dragging = false;
            0
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam >> 16) as u16) as i16;
            if let Some(volume) = crate::audio::step_master_volume(delta) {
                if let Ok(mut s) = ctx.bar.state.lock() {
                    s.master_volume = volume;
                }
                ctx.look.show_volume = true;
                SetTimer(hwnd, TIMER_VOLUME, VOLUME_MS, None);
                render_layered(hwnd, ctx);
            }
            0
        }
        WM_CLOSE => {
            // The setup and the uninstaller close this window to ask Sada to quit.
            if ctx.app.state::<crate::AppController>().running.load(Ordering::SeqCst) {
                ctx.app.exit(0);
            }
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

/// Creating the flyout takes a moment, so the widget does not wait for it.
fn open_flyout(ctx: &WindowCtx, force_open: bool) {
    let app = ctx.app.clone();
    std::thread::spawn(move || crate::toggle_flyout_window(&app, force_open));
}

/// One short line: some pages put line breaks or whole paragraphs in the title.
/// Emoji are left out because GDI+ draws them as empty boxes.
fn bar_label(title: &str) -> String {
    let line: String = title
        .chars()
        .filter(|c| !matches!(c, '\u{1F000}'..='\u{1FAFF}' | '\u{FE0F}'))
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(120)
        .collect();
    line.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// True when the first letter belongs to a right-to-left script.
fn starts_rtl(text: &str) -> bool {
    text.chars()
        .find(|c| c.is_alphabetic())
        .is_some_and(|c| matches!(c as u32, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF))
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
    let (w, h) = (ctx.phys_w, ctx.phys_h);
    let state = ctx.bar.state.lock().map(|g| g.clone()).unwrap_or_default();
    with_canvas(w, h, |hdc, _pixels| {
        draw_bar(hdc, w, h, ctx.dpi_scale as f32, &state, ctx.look);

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
            std::ptr::null_mut(),
            std::ptr::null(),
            &sz,
            hdc,
            &pt_src,
            COLORREF::default(),
            &blend,
            ULW_ALPHA,
        );
    });
}

/// Runs `paint` with a cleared 32-bit canvas and frees it afterwards.
unsafe fn with_canvas(w: i32, h: i32, paint: impl FnOnce(HDC, *const u32)) {
    let mem_dc = CreateCompatibleDC(std::ptr::null_mut());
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
    if !hbmp.is_null() {
        let old_bmp = SelectObject(mem_dc, hbmp);
        paint(mem_dc, bits as *const u32);
        SelectObject(mem_dc, old_bmp);
        DeleteObject(hbmp);
    }
    DeleteDC(mem_dc);
}

unsafe fn draw_bar(hdc: HDC, w: i32, h: i32, s: f32, state: &BarRenderState, look: Look) {
    let mut gfx: *mut GpGraphics = std::ptr::null_mut();
    if GdipCreateFromHDC(windows::Win32::Graphics::Gdi::HDC(hdc as _), &mut gfx).0 == 0 && !gfx.is_null() {
        // The hovered capsule is dark on every taskbar; at rest the taskbar itself is the background.
        let ink = if look.light_taskbar && !look.hovered { 0x001A_1C22 } else { 0x00FF_FFFF };
        GdipSetSmoothingMode(gfx, SmoothingModeAntiAlias);
        GdipSetPixelOffsetMode(gfx, PixelOffsetModeHighQuality);
        GdipSetTextRenderingHint(gfx, TextRenderingHintAntiAliasGridFit);

        // Capsule background (nearly transparent at rest so hit-testing works; Clear Glass on hover)
        let mut bg_path: *mut GpPath = std::ptr::null_mut();
        GdipCreatePath(windows::Win32::Graphics::GdiPlus::FillModeAlternate, &mut bg_path);
        add_round_rect(bg_path, 0.5 * s, 0.5 * s, w as f32 - 1.0 * s, h as f32 - 1.0 * s, (h as f32 - 1.0 * s) / 2.0);
        let bg_argb = if look.hovered { 0xD20B0E15 } else { 0x02000000 };
        let mut bg_brush: *mut GpSolidFill = std::ptr::null_mut();
        GdipCreateSolidFill(bg_argb, &mut bg_brush);
        GdipFillPath(gfx, bg_brush as *mut GpBrush, bg_path);
        GdipDeleteBrush(bg_brush as *mut GpBrush);

        if look.hovered {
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
        let label = if look.show_volume {
            format!("{}%", (state.master_volume * 100.0).round() as i32)
        } else {
            bar_label(&state.title)
        };
        let mut family: *mut GpFontFamily = std::ptr::null_mut();
        let font_name = to_wide_null("Segoe UI");
        GdipCreateFontFamilyFromName(windows::core::PCWSTR(font_name.as_ptr()), std::ptr::null_mut(), &mut family);
        if !family.is_null() {
            let mut font: *mut GpFont = std::ptr::null_mut();
            GdipCreateFont(family, 11.5 * s, FontStyleRegular.0, UnitPixel, &mut font);
            let mut fmt: *mut GpStringFormat = std::ptr::null_mut();
            GdipCreateStringFormat(0, 0, &mut fmt);
            let direction = if starts_rtl(&label) { StringFormatFlagsDirectionRightToLeft.0 } else { 0 };
            GdipSetStringFormatFlags(fmt, StringFormatFlagsNoWrap.0 | direction);
            GdipSetStringFormatTrimming(fmt, StringTrimmingEllipsisCharacter);
            GdipSetStringFormatLineAlign(fmt, StringAlignmentCenter);
            GdipSetStringFormatAlign(fmt, if look.show_volume { StringAlignmentCenter } else { StringAlignmentNear });
            let mut txt_brush: *mut GpSolidFill = std::ptr::null_mut();
            GdipCreateSolidFill(0xE800_0000 | ink, &mut txt_brush);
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
            if id == 2 || look.hover_btn == id {
                let mut cbrush: *mut GpSolidFill = std::ptr::null_mut();
                let argb = if look.hover_btn == id { 0x3000_0000 | ink } else { 0x1A00_0000 | ink };
                GdipCreateSolidFill(argb, &mut cbrush);
                let r = 9.5 * s;
                GdipFillEllipse(gfx, cbrush as *mut GpBrush, cx - r, cy - r, r * 2.0, r * 2.0);
                GdipDeleteBrush(cbrush as *mut GpBrush);
            }
            let mut ib: *mut GpSolidFill = std::ptr::null_mut();
            GdipCreateSolidFill(if look.hovered { 0xFF00_0000 | ink } else { 0xCC00_0000 | ink }, &mut ib);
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Threading::{GR_GDIOBJECTS, GetCurrentProcess, GetGuiResources};

    struct Picture {
        w: i32,
        h: i32,
        px: Vec<u32>,
    }

    impl Picture {
        /// Alpha of the pixel; the taskbar shows through the rest.
        fn alpha(&self, x: i32, y: i32) -> u32 {
            self.px[(y * self.w + x) as usize] >> 24
        }

        /// Color of the strongest pixel in a column range, on a taskbar of this gray.
        fn ink_on(&self, columns: std::ops::Range<i32>, gray: f64) -> [f64; 3] {
            let blended = |x: i32, y: i32| {
                let p = self.px[(y * self.w + x) as usize];
                let rest = gray * (1.0 - f64::from(p >> 24) / 255.0);
                [16, 8, 0].map(|shift| f64::from((p >> shift) & 0xFF) + rest)
            };
            columns
                .flat_map(|x| (0..self.h).map(move |y| (x, y)))
                .map(|(x, y)| blended(x, y))
                .max_by(|a, b| (a[1] - gray).abs().total_cmp(&(b[1] - gray).abs()))
                .unwrap()
        }

        /// First and last column of the title area with visible ink.
        fn title_span(&self, s: f32) -> (i32, i32) {
            let area = (44.0 * s) as i32..(self.w - (74.0 * s) as i32);
            let inked: Vec<i32> = area
                .filter(|x| (0..self.h).any(|y| self.alpha(*x, y) > 90))
                .collect();
            (*inked.first().unwrap_or(&-1), *inked.last().unwrap_or(&-1))
        }
    }

    fn luminance(rgb: [f64; 3]) -> f64 {
        let [r, g, b] = rgb.map(|c| {
            let c = c / 255.0;
            if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    fn contrast(a: [f64; 3], gray: f64) -> f64 {
        let (a, b) = (luminance(a), luminance([gray; 3]));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    fn start_gdiplus() {
        static START: std::sync::Once = std::sync::Once::new();
        START.call_once(|| unsafe {
            let input = GdiplusStartupInput {
                GdiplusVersion: 1,
                ..Default::default()
            };
            let mut token = 0;
            assert_eq!(GdiplusStartup(&mut token, &input, std::ptr::null_mut()).0, 0);
        });
    }

    fn draw(title: &str, look: Look, s: f32) -> Picture {
        let state = BarRenderState {
            title: title.to_string(),
            ..Default::default()
        };
        draw_state(&state, look, s)
    }

    fn draw_state(state: &BarRenderState, look: Look, s: f32) -> Picture {
        start_gdiplus();
        let (w, h) = ((248.0 * s).round() as i32, (34.0 * s).round() as i32);
        let mut px = Vec::new();
        unsafe {
            with_canvas(w, h, |hdc, pixels| {
                draw_bar(hdc, w, h, s, state, look);
                px = std::slice::from_raw_parts(pixels, (w * h) as usize).to_vec();
            });
        }
        Picture { w, h, px }
    }

    #[test]
    fn title_and_buttons_are_readable_on_dark_and_light_taskbars() {
        for (light_taskbar, gray) in [(false, 32.0), (true, 238.0)] {
            let look = Look { light_taskbar, ..Default::default() };
            let pic = draw("Some long enough title", look, 1.0);
            let title = contrast(pic.ink_on(46..170, gray), gray);
            let buttons = contrast(pic.ink_on(175..240, gray), gray);
            assert!(title > 4.5, "title {title:.1} on {gray}");
            assert!(buttons > 4.5, "buttons {buttons:.1} on {gray}");
        }
    }

    #[test]
    fn hovering_draws_a_solid_dark_capsule() {
        let rest = draw("", Look::default(), 1.0);
        let hovered = draw("", Look { hovered: true, light_taskbar: true, ..Default::default() }, 1.0);
        assert!(rest.alpha(120, 17) < 8);
        assert!(hovered.alpha(120, 17) > 200);
        // Transparent pixels would let clicks fall through to the taskbar.
        assert!(rest.alpha(120, 17) > 0);
    }

    #[test]
    fn right_to_left_titles_start_on_the_right() {
        for s in [1.0, 1.5, 3.0] {
            let en = draw("Song", Look::default(), s).title_span(s);
            let ar = draw("أغنية", Look::default(), s).title_span(s);
            let middle = (110.0 * s) as i32;
            assert!(en.0 >= 0 && en.1 < middle, "{en:?} at {s}");
            assert!(ar.0 > middle, "{ar:?} at {s}");
        }
    }

    #[test]
    fn long_titles_stay_clear_of_the_buttons() {
        for title in ["W".repeat(5000), "م".repeat(5000), "🎵".repeat(300), "a\nb\r\nc".repeat(50)] {
            let (_, last) = draw(&bar_label(&title), Look::default(), 1.0).title_span(1.0);
            assert!(last <= 172, "{last}");
        }
    }

    #[test]
    fn play_and_pause_look_different() {
        let playing = BarRenderState { is_playing: true, ..Default::default() };
        let paused = BarRenderState::default();
        let look = Look::default();
        assert_ne!(draw_state(&playing, look, 1.0).px, draw_state(&paused, look, 1.0).px);
    }

    #[test]
    fn volume_replaces_the_title_for_a_moment() {
        let state = BarRenderState { master_volume: 0.37, ..Default::default() };
        let other = BarRenderState { title: "x".into(), ..state.clone() };
        let toast = Look { show_volume: true, ..Default::default() };
        assert_eq!(draw_state(&state, toast, 1.0).px, draw_state(&other, toast, 1.0).px);
        assert_ne!(draw_state(&state, Look::default(), 1.0).px, draw_state(&state, toast, 1.0).px);
    }

    #[test]
    fn painting_leaks_no_gdi_objects() {
        let count = || unsafe { GetGuiResources(GetCurrentProcess(), GR_GDIOBJECTS) };
        let look = Look { hovered: true, hover_btn: 2, ..Default::default() };
        draw("warm up", look, 1.0);
        let before = count();
        for _ in 0..500 {
            draw("أغنية Song", look, 1.0);
        }
        // Other tests paint at the same time, each with two objects.
        assert!(count() <= before + 40, "{before} -> {}", count());
    }

    #[test]
    fn buttons_are_clickable_where_they_are_drawn() {
        for scale in [1.0, 1.25, 1.5, 2.0, 3.0] {
            let w = (248.0 * scale) as i32;
            let hit = |from_right: f64| hit_test_button(w, scale, w - (from_right * scale) as i32);
            assert_eq!([hit(63.0), hit(41.0), hit(19.0)], [1, 2, 3], "at {scale}");
            assert_eq!([hit(100.0), hit(240.0), hit(2.0)], [0, 0, 0], "at {scale}");
        }
    }

    #[test]
    fn titles_become_one_short_line() {
        assert_eq!(bar_label("a\nb\tc"), "a b c");
        assert_eq!(bar_label("Été 🎵 灯り 🔥"), "Été 灯り");
        assert_eq!(bar_label(&"ص".repeat(9000)).chars().count(), 120);
    }

    #[test]
    fn text_direction_follows_the_first_letter() {
        assert!(starts_rtl("أغنية - Song"));
        assert!(starts_rtl("(2024) שיר"));
        assert!(!starts_rtl("Song - أغنية"));
        assert!(!starts_rtl("123 %"));
        assert!(!starts_rtl(""));
    }

    #[test]
    fn accent_colors_parse_or_fall_back_to_gold() {
        assert_eq!(parse_hex_argb("#1DB954"), 0xFF1D_B954);
        for bad in ["", "#12", "zzzzzz", "#1DB95", "ذهبي"] {
            assert_eq!(parse_hex_argb(bad), 0xFFE6_B95E, "{bad}");
        }
    }

    #[test]
    fn widget_is_told_only_about_real_changes() {
        let bar = NativeBarHandle::new(BarRenderState::default());
        let next = BarRenderState { title: "New".into(), ..Default::default() };
        bar.update_state(next.clone());
        assert_eq!(*bar.state.lock().unwrap(), next);
        bar.set_offset(Some(12));
        assert_eq!(bar.state.lock().unwrap().bar_offset_x, Some(12));
        assert!(!bar.on_screen());
    }
}
