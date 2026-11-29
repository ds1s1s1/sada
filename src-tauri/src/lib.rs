mod audio;
mod smtc;
mod state;
mod window_fx;

use std::str::FromStr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, WebviewWindow, WindowEvent};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

use audio::{AudioSnapshot, poll_audio_snapshot, poll_audio_snapshot_lite};
use smtc::{MediaSessionInfo, ThumbnailCache, poll_smtc_sessions};
use state::{AppSettings, Language, ThemeId, load_settings, save_settings, sync_startup_registry};
use window_fx::{
    apply_flyout_styles, apply_inline_taskbar_styles, bar_x_to_offset, compute_flyout_position,
    compute_taskbar_bar_position, is_fullscreen_foreground, keep_bar_topmost,
    probe_taskbar_geometry,
};

const BAR_WIDTH_LOGICAL: f64 = 248.0;
const BAR_HEIGHT_LOGICAL: f64 = 34.0;
const FLYOUT_WIDTH_LOGICAL: f64 = 384.0;
const FLYOUT_HEIGHT_LOGICAL: f64 = 584.0;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct UiSnapshot {
    pub settings: AppSettings,
    pub sessions: Vec<MediaSessionInfo>,
    pub active_app_id: Option<String>,
    pub audio: AudioSnapshot,
    pub is_rtl_taskbar: bool,
}

pub struct AppController {
    pub settings: Mutex<AppSettings>,
    pub thumb_cache: Arc<Mutex<ThumbnailCache>>,
    pub last_snapshot: Mutex<Option<UiSnapshot>>,
    pub last_flyout_blur: Mutex<Option<Instant>>,
    pub running: Arc<AtomicBool>,
}

impl AppController {
    fn new(settings: AppSettings) -> Self {
        Self {
            settings: Mutex::new(settings),
            thumb_cache: Arc::new(Mutex::new(ThumbnailCache::default())),
            last_snapshot: Mutex::new(None),
            last_flyout_blur: Mutex::new(None),
            running: Arc::new(AtomicBool::new(true)),
        }
    }

    fn build_snapshot(&self, full_audio: bool) -> UiSnapshot {
        let settings = self
            .settings
            .lock()
            .map(|s| s.clone())
            .unwrap_or_default();
        let (sessions, active_app_id) =
            poll_smtc_sessions(settings.preferred_app.as_deref(), &self.thumb_cache);
        let audio = if full_audio {
            poll_audio_snapshot()
        } else {
            poll_audio_snapshot_lite()
        };
        let geom = probe_taskbar_geometry();
        UiSnapshot {
            settings,
            sessions,
            active_app_id,
            audio,
            is_rtl_taskbar: geom.is_rtl,
        }
    }

    fn emit_snapshot(&self, app: &AppHandle) -> UiSnapshot {
        let flyout_open = app
            .get_webview_window("flyout")
            .and_then(|w| w.is_visible().ok())
            .unwrap_or(false);
        let snap = self.build_snapshot(flyout_open);
        if let Ok(mut last) = self.last_snapshot.lock() {
            *last = Some(snap.clone());
        }
        let _ = app.emit("sada://state", &snap);
        snap
    }

    fn persist_settings(&self) {
        if let Ok(s) = self.settings.lock() {
            save_settings(&s);
        }
    }
}

fn physical_window_size(
    win: &WebviewWindow,
    logical_w: f64,
    logical_h: f64,
    scale: f64,
) -> (i32, i32) {
    if let Ok(sz) = win.outer_size() {
        if sz.width > 0 && sz.height > 0 {
            return (sz.width as i32, sz.height as i32);
        }
    }
    (
        (logical_w * scale).round() as i32,
        (logical_h * scale).round() as i32,
    )
}

fn reposition_taskbar_bar(app: &AppHandle, ctrl: &AppController) {
    let Some(bar) = app.get_webview_window("bar") else {
        return;
    };
    let (show, saved_offset_x, hide_fs) = ctrl
        .settings
        .lock()
        .map(|s| (s.show_taskbar_bar, s.bar_offset_x, s.hide_in_fullscreen))
        .unwrap_or((true, None, true));

    let geom = probe_taskbar_geometry();
    let (phys_w, phys_h) =
        physical_window_size(&bar, BAR_WIDTH_LOGICAL, BAR_HEIGHT_LOGICAL, geom.dpi_scale);
    let (x, y) = compute_taskbar_bar_position(&geom, phys_w, phys_h, saved_offset_x);
    let _ = bar.set_position(PhysicalPosition::new(x, y));

    let should_show = show && !(hide_fs && is_fullscreen_foreground());
    if should_show {
        let _ = bar.show();
        if let Ok(raw) = bar.hwnd() {
            apply_inline_taskbar_styles(raw.0 as windows_sys::Win32::Foundation::HWND);
        }
    } else {
        let _ = bar.hide();
    }
}

fn position_flyout_window(flyout: &WebviewWindow) {
    let geom = probe_taskbar_geometry();
    let (phys_w, phys_h) = physical_window_size(
        flyout,
        FLYOUT_WIDTH_LOGICAL,
        FLYOUT_HEIGHT_LOGICAL,
        geom.dpi_scale,
    );
    let (x, y) = compute_flyout_position(&geom, phys_w, phys_h);
    let _ = flyout.set_position(PhysicalPosition::new(x, y));
}

fn toggle_flyout_window(app: &AppHandle, force_open: bool) {
    let ctrl = app.state::<AppController>();
    if let Some(flyout) = app.get_webview_window("flyout") {
        let is_visible = flyout.is_visible().unwrap_or(false);
        if is_visible && !force_open {
            let _ = flyout.close();
            return;
        }
        position_flyout_window(&flyout);
        let _ = flyout.show();
        position_flyout_window(&flyout);
        let _ = flyout.set_focus();
        ctrl.emit_snapshot(app);
        return;
    }

    if !force_open {
        let recently_blurred = ctrl
            .last_flyout_blur
            .lock()
            .ok()
            .and_then(|g| *g)
            .map(|t| t.elapsed() < Duration::from_millis(220))
            .unwrap_or(false);
        if recently_blurred {
            return;
        }
    }

    let Ok(flyout) = tauri::WebviewWindowBuilder::new(
        app,
        "flyout",
        tauri::WebviewUrl::App("index.html?view=flyout".into()),
    )
    .title("Sada")
    .inner_size(FLYOUT_WIDTH_LOGICAL, FLYOUT_HEIGHT_LOGICAL)
    .resizable(false)
    .decorations(false)
    .transparent(true)
    .always_on_top(true)
    .skip_taskbar(true)
    .visible(false)
    .shadow(false)
    .additional_browser_args("--disable-background-networking --disk-cache-size=1")
    .build()
    else {
        return;
    };

    if let Ok(raw) = flyout.hwnd() {
        apply_flyout_styles(raw.0 as windows_sys::Win32::Foundation::HWND);
    }
    let flyout_handle = app.clone();
    let flyout_win = flyout.clone();
    flyout.on_window_event(move |event| {
        if let WindowEvent::Focused(false) = event {
            let c = flyout_handle.state::<AppController>();
            if let Ok(mut g) = c.last_flyout_blur.lock() {
                *g = Some(Instant::now());
            }
            let _ = flyout_win.close();
        }
    });

    position_flyout_window(&flyout);
    let _ = flyout.show();
    position_flyout_window(&flyout);
    let _ = flyout.set_focus();
    ctrl.emit_snapshot(app);
}

fn parse_shortcut(combo: &str) -> Result<Shortcut, String> {
    let normalized = combo
        .split('+')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|part| match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => "Control",
            "alt" | "option" => "Alt",
            "shift" => "Shift",
            "win" | "super" | "meta" => "Super",
            "space" => "Space",
            _ => part,
        })
        .collect::<Vec<_>>()
        .join("+");
    Shortcut::from_str(&normalized).map_err(|e| format!("Invalid shortcut '{combo}': {e}"))
}

fn register_global_hotkeys(app: &AppHandle, play_pause_combo: &str, mute_combo: &str) -> Result<(), String> {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();

    if !play_pause_combo.trim().is_empty() {
        let s1 = parse_shortcut(play_pause_combo)?;
        gs.on_shortcut(s1, |app_handle, _shortcut, event| {
            if event.state == ShortcutState::Pressed {
                let ctrl = app_handle.state::<AppController>();
                let pref = ctrl
                    .settings
                    .lock()
                    .ok()
                    .and_then(|s| s.preferred_app.clone());
                smtc::media_play_pause(pref.as_deref());
                ctrl.emit_snapshot(app_handle);
            }
        })
        .map_err(|e| format!("Failed to register play/pause shortcut: {e}"))?;
    }

    if !mute_combo.trim().is_empty() && mute_combo.trim() != play_pause_combo.trim() {
        let s2 = parse_shortcut(mute_combo)?;
        gs.on_shortcut(s2, |app_handle, _shortcut, event| {
            if event.state == ShortcutState::Pressed {
                let snap = poll_audio_snapshot();
                audio::set_master_mute(!snap.master_muted);
                let ctrl = app_handle.state::<AppController>();
                ctrl.emit_snapshot(app_handle);
            }
        })
        .map_err(|e| format!("Failed to register mute shortcut: {e}"))?;
    }

    Ok(())
}

#[tauri::command]
fn get_state(app: AppHandle, ctrl: tauri::State<'_, AppController>) -> UiSnapshot {
    let flyout_open = app
        .get_webview_window("flyout")
        .and_then(|w| w.is_visible().ok())
        .unwrap_or(false);
    ctrl.build_snapshot(flyout_open)
}

#[tauri::command]
fn open_flyout(app: AppHandle) {
    toggle_flyout_window(&app, true);
}

#[tauri::command]
fn close_flyout(app: AppHandle) {
    if let Some(flyout) = app.get_webview_window("flyout") {
        let _ = flyout.close();
    }
}

#[tauri::command]
fn media_action(
    app: AppHandle,
    ctrl: tauri::State<'_, AppController>,
    action: String,
    app_id: Option<String>,
    position_ms: Option<i64>,
) -> UiSnapshot {
    let target = app_id.or_else(|| {
        ctrl.settings
            .lock()
            .ok()
            .and_then(|s| s.preferred_app.clone())
    });
    match action.as_str() {
        "play_pause" => {
            smtc::media_play_pause(target.as_deref());
        }
        "next" => {
            smtc::media_next(target.as_deref());
        }
        "previous" => {
            smtc::media_previous(target.as_deref());
        }
        "seek" => {
            if let Some(ms) = position_ms {
                smtc::media_seek(target.as_deref(), ms);
            }
        }
        _ => {}
    }
    ctrl.emit_snapshot(&app)
}

#[tauri::command]
fn select_media_session(
    app: AppHandle,
    ctrl: tauri::State<'_, AppController>,
    app_id: Option<String>,
) -> UiSnapshot {
    if let Ok(mut s) = ctrl.settings.lock() {
        s.preferred_app = app_id;
    }
    ctrl.persist_settings();
    ctrl.emit_snapshot(&app)
}

#[tauri::command]
fn set_master_volume_cmd(
    app: AppHandle,
    ctrl: tauri::State<'_, AppController>,
    volume: f32,
) -> UiSnapshot {
    audio::set_master_volume(volume);
    ctrl.emit_snapshot(&app)
}

#[tauri::command]
fn set_master_mute_cmd(
    app: AppHandle,
    ctrl: tauri::State<'_, AppController>,
    muted: bool,
) -> UiSnapshot {
    audio::set_master_mute(muted);
    ctrl.emit_snapshot(&app)
}

#[tauri::command]
fn set_app_volume_cmd(
    app: AppHandle,
    ctrl: tauri::State<'_, AppController>,
    pid: u32,
    volume: f32,
) -> UiSnapshot {
    audio::set_app_volume(pid, volume);
    ctrl.emit_snapshot(&app)
}

#[tauri::command]
fn set_app_mute_cmd(
    app: AppHandle,
    ctrl: tauri::State<'_, AppController>,
    pid: u32,
    muted: bool,
) -> UiSnapshot {
    audio::set_app_mute(pid, muted);
    ctrl.emit_snapshot(&app)
}

#[tauri::command]
fn set_output_device_cmd(
    app: AppHandle,
    ctrl: tauri::State<'_, AppController>,
    device_id: String,
) -> UiSnapshot {
    audio::set_default_output_device(&device_id);
    ctrl.emit_snapshot(&app)
}

#[tauri::command]
fn update_settings_cmd(
    app: AppHandle,
    ctrl: tauri::State<'_, AppController>,
    language: Option<Language>,
    theme: Option<ThemeId>,
    show_taskbar_bar: Option<bool>,
    hide_in_fullscreen: Option<bool>,
    launch_on_startup: Option<bool>,
    hotkey_play_pause: Option<String>,
    hotkey_mute: Option<String>,
) -> Result<UiSnapshot, String> {
    let (pp, mt, startup_changed) = {
        let mut s = ctrl
            .settings
            .lock()
            .map_err(|_| "Settings lock poisoned".to_string())?;
        if let Some(l) = language {
            s.language = l;
        }
        if let Some(t) = theme {
            s.theme = t;
        }
        if let Some(show) = show_taskbar_bar {
            s.show_taskbar_bar = show;
        }
        if let Some(fs) = hide_in_fullscreen {
            s.hide_in_fullscreen = fs;
        }
        let mut startup_changed = None;
        if let Some(st) = launch_on_startup {
            if s.launch_on_startup != st {
                s.launch_on_startup = st;
                startup_changed = Some(st);
            }
        }
        if let Some(h) = hotkey_play_pause {
            s.hotkey_play_pause = h;
        }
        if let Some(h) = hotkey_mute {
            s.hotkey_mute = h;
        }
        (
            s.hotkey_play_pause.clone(),
            s.hotkey_mute.clone(),
            startup_changed,
        )
    };

    if let Some(st) = startup_changed {
        sync_startup_registry(st);
    }
    let _ = register_global_hotkeys(&app, &pp, &mt);
    ctrl.persist_settings();
    reposition_taskbar_bar(&app, &ctrl);
    Ok(ctrl.emit_snapshot(&app))
}

#[tauri::command]
fn move_bar_by(app: AppHandle, delta_x: i32) {
    let Some(bar) = app.get_webview_window("bar") else {
        return;
    };
    let geom = probe_taskbar_geometry();
    let (phys_w, phys_h) =
        physical_window_size(&bar, BAR_WIDTH_LOGICAL, BAR_HEIGHT_LOGICAL, geom.dpi_scale);
    let Ok(pos) = bar.outer_position() else {
        return;
    };
    let pad_x = (4.0 * geom.dpi_scale).round() as i32;
    let max_x = (geom.taskbar.right - phys_w - pad_x).max(geom.taskbar.left + pad_x);
    let next_x = (pos.x + delta_x).clamp(geom.taskbar.left + pad_x, max_x);
    let centered_y = geom.taskbar.top + (geom.taskbar.height() - phys_h) / 2;
    let max_y = (geom.taskbar.bottom - phys_h).max(geom.taskbar.top);
    let next_y = centered_y.clamp(geom.taskbar.top, max_y);
    let _ = bar.set_position(PhysicalPosition::new(next_x, next_y));
}

#[tauri::command]
fn commit_bar_offset(app: AppHandle, ctrl: tauri::State<'_, AppController>) -> UiSnapshot {
    if let Some(bar) = app.get_webview_window("bar") {
        let geom = probe_taskbar_geometry();
        let (phys_w, _) =
            physical_window_size(&bar, BAR_WIDTH_LOGICAL, BAR_HEIGHT_LOGICAL, geom.dpi_scale);
        if let Ok(pos) = bar.outer_position() {
            let offset = bar_x_to_offset(&geom, pos.x, phys_w);
            if let Ok(mut s) = ctrl.settings.lock() {
                s.bar_offset_x = Some(offset);
            }
            ctrl.persist_settings();
        }
    }
    ctrl.emit_snapshot(&app)
}

#[tauri::command]
fn reset_bar_position(app: AppHandle, ctrl: tauri::State<'_, AppController>) -> UiSnapshot {
    if let Ok(mut s) = ctrl.settings.lock() {
        s.bar_offset_x = None;
    }
    ctrl.persist_settings();
    reposition_taskbar_bar(&app, &ctrl);
    ctrl.emit_snapshot(&app)
}

fn run_smoke_test() {
    let geom = probe_taskbar_geometry();
    let bar_w = (BAR_WIDTH_LOGICAL * geom.dpi_scale).round() as i32;
    let bar_h = (BAR_HEIGHT_LOGICAL * geom.dpi_scale).round() as i32;
    let (bx, by) = compute_taskbar_bar_position(&geom, bar_w, bar_h, None);

    let fly_w = (FLYOUT_WIDTH_LOGICAL * geom.dpi_scale).round() as i32;
    let fly_h = (FLYOUT_HEIGHT_LOGICAL * geom.dpi_scale).round() as i32;
    let (fx, fy) = compute_flyout_position(&geom, fly_w, fly_h);

    let bar_inside_taskbar = bx >= geom.taskbar.left
        && bx + bar_w <= geom.taskbar.right
        && by >= geom.taskbar.top
        && by + bar_h <= geom.taskbar.bottom;
    let flyout_inside_work = fx >= geom.work.left
        && fx + fly_w <= geom.work.right
        && fy >= geom.work.top
        && fy + fly_h <= geom.work.bottom;

    let thumb_cache = Arc::new(Mutex::new(ThumbnailCache::default()));
    let (sessions, active) = poll_smtc_sessions(None, &thumb_cache);
    let audio = poll_audio_snapshot();

    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "smoke_test": "ok",
            "dpi_scale": geom.dpi_scale,
            "is_rtl": geom.is_rtl,
            "shell_tray_wnd": { "left": geom.taskbar.left, "top": geom.taskbar.top, "right": geom.taskbar.right, "bottom": geom.taskbar.bottom },
            "tray_notify_wnd": { "left": geom.tray_notify.left, "top": geom.tray_notify.top, "right": geom.tray_notify.right, "bottom": geom.tray_notify.bottom },
            "rc_work": { "left": geom.work.left, "top": geom.work.top, "right": geom.work.right, "bottom": geom.work.bottom },
            "widget_bounds": { "x": bx, "y": by, "w": bar_w, "h": bar_h, "inside_taskbar": bar_inside_taskbar },
            "flyout_bounds": { "x": fx, "y": fy, "w": fly_w, "h": fly_h, "inside_rc_work": flyout_inside_work },
            "smtc_session_count": sessions.len(),
            "active_smtc_app": active,
            "output_device_count": audio.devices.len(),
            "wasapi_app_session_count": audio.app_sessions.len(),
            "master_volume": audio.master_volume,
        }))
        .unwrap_or_default()
    );

    assert!(bar_inside_taskbar, "Taskbar widget clipped outside Shell_TrayWnd!");
    assert!(flyout_inside_work, "Flyout clipped outside rcWork!");
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    if std::env::args().any(|a| a == "--smoke-test") {
        run_smoke_test();
        return;
    }

    let settings = load_settings();
    let controller = AppController::new(settings.clone());

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .manage(controller)
        .invoke_handler(tauri::generate_handler![
            get_state,
            open_flyout,
            close_flyout,
            media_action,
            select_media_session,
            set_master_volume_cmd,
            set_master_mute_cmd,
            set_app_volume_cmd,
            set_app_mute_cmd,
            set_output_device_cmd,
            update_settings_cmd,
            move_bar_by,
            commit_bar_offset,
            reset_bar_position,
        ])
        .setup(|app| {
            let handle = app.handle().clone();
            let ctrl = app.state::<AppController>();

            if let Some(bar) = app.get_webview_window("bar") {
                if let Ok(raw) = bar.hwnd() {
                    apply_inline_taskbar_styles(raw.0 as windows_sys::Win32::Foundation::HWND);
                }
                reposition_taskbar_bar(&handle, &ctrl);
            }

            let (pp, mt) = ctrl
                .settings
                .lock()
                .map(|s| (s.hotkey_play_pause.clone(), s.hotkey_mute.clone()))
                .unwrap_or_default();
            let _ = register_global_hotkeys(&handle, &pp, &mt);

            // System tray icon & menu
            let open_item = MenuItem::with_id(app, "open", "Open Sada · فتح صدى", true, None::<&str>)?;
            let toggle_bar_item =
                MenuItem::with_id(app, "toggle_bar", "Toggle Taskbar Widget", true, None::<&str>)?;
            let quit_item = MenuItem::with_id(app, "quit", "Quit · إنهاء", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open_item, &toggle_bar_item, &quit_item])?;

            let mut tray_builder = TrayIconBuilder::with_id("sada-tray")
                .menu(&menu)
                .tooltip("Sada · صدى")
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "open" => toggle_flyout_window(app, true),
                    "toggle_bar" => {
                        let c = app.state::<AppController>();
                        if let Ok(mut s) = c.settings.lock() {
                            s.show_taskbar_bar = !s.show_taskbar_bar;
                        }
                        c.persist_settings();
                        reposition_taskbar_bar(app, &c);
                        c.emit_snapshot(app);
                    }
                    "quit" => {
                        let c = app.state::<AppController>();
                        c.running.store(false, Ordering::SeqCst);
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        toggle_flyout_window(tray.app_handle(), false);
                    }
                });

            if let Some(icon) = app.default_window_icon() {
                tray_builder = tray_builder.icon(icon.clone());
            }
            tray_builder.build(app)?;

            // Adaptive background poller
            let poll_handle = handle.clone();
            let running = ctrl.running.clone();
            std::thread::spawn(move || {
                let mut tick: u64 = 0;
                while running.load(Ordering::Relaxed) {
                    let c = poll_handle.state::<AppController>();
                    let flyout_open = poll_handle
                        .get_webview_window("flyout")
                        .and_then(|w| w.is_visible().ok())
                        .unwrap_or(false);
                    let snap = c.build_snapshot(flyout_open);
                    let is_playing = snap.sessions.iter().any(|s| s.is_playing);

                    let changed = c
                        .last_snapshot
                        .lock()
                        .map(|last| last.as_ref() != Some(&snap))
                        .unwrap_or(true);
                    if changed {
                        if let Ok(mut last) = c.last_snapshot.lock() {
                            *last = Some(snap.clone());
                        }
                        let _ = poll_handle.emit("sada://state", &snap);
                    }

                    // Periodically enforce taskbar visibility (fullscreen hide + topmost z-order)
                    if tick % 4 == 0 {
                        let (show, hide_fs) = c
                            .settings
                            .lock()
                            .map(|s| (s.show_taskbar_bar, s.hide_in_fullscreen))
                            .unwrap_or((true, true));
                        if let Some(bar) = poll_handle.get_webview_window("bar") {
                            let fs = hide_fs && is_fullscreen_foreground();
                            if show && !fs {
                                if !bar.is_visible().unwrap_or(false) {
                                    reposition_taskbar_bar(&poll_handle, &c);
                                } else if let Ok(raw) = bar.hwnd() {
                                    keep_bar_topmost(raw.0 as windows_sys::Win32::Foundation::HWND);
                                }
                            } else if bar.is_visible().unwrap_or(false) {
                                let _ = bar.hide();
                            }
                        }
                    }

                    tick = tick.wrapping_add(1);
                    let sleep_ms = if flyout_open || is_playing { 240 } else { 1500 };
                    std::thread::sleep(Duration::from_millis(sleep_ms));
                }
            });

            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("Failed to build Sada application");

    app.run(|app_handle, event| {
        if let tauri::RunEvent::ExitRequested { .. } = event {
            let ctrl = app_handle.state::<AppController>();
            ctrl.running.store(false, Ordering::SeqCst);
        }
    });
}
