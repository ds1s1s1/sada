mod audio;
mod smtc;
mod state;
mod taskbar_bar;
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
use taskbar_bar::{BarRenderState, NativeBarHandle, parse_hex_argb, spawn_native_bar};
use window_fx::{
    apply_flyout_styles, compute_flyout_position, compute_taskbar_bar_position,
    is_fullscreen_foreground, probe_taskbar_geometry,
};

pub const BAR_WIDTH_LOGICAL: f64 = 248.0;
pub const BAR_HEIGHT_LOGICAL: f64 = 34.0;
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
    pub native_bar: Arc<NativeBarHandle>,
}

impl AppController {
    fn new(settings: AppSettings) -> Self {
        let initial_bar = BarRenderState {
            visible: settings.show_taskbar_bar,
            is_rtl_lang: settings.language == Language::Ar,
            bar_offset_x: settings.bar_offset_x,
            ..Default::default()
        };
        Self {
            settings: Mutex::new(settings),
            thumb_cache: Arc::new(Mutex::new(ThumbnailCache::default())),
            last_snapshot: Mutex::new(None),
            last_flyout_blur: Mutex::new(None),
            running: Arc::new(AtomicBool::new(true)),
            native_bar: NativeBarHandle::new(initial_bar),
        }
    }

    fn sync_native_bar(&self, snap: &UiSnapshot) {
        let fs_hide = snap.settings.hide_in_fullscreen && is_fullscreen_foreground();
        let active = snap
            .active_app_id
            .as_ref()
            .and_then(|id| snap.sessions.iter().find(|s| &s.app_id == id))
            .or_else(|| snap.sessions.first());
        let ready = if snap.settings.language == Language::Ar {
            "صدى · جاهز"
        } else {
            "Sada · Ready"
        };
        let title = active
            .map(|s| {
                if s.title.is_empty() {
                    s.app_name.clone()
                } else {
                    s.title.clone()
                }
            })
            .unwrap_or_else(|| ready.to_string());
        let accent_argb = active
            .map(|s| parse_hex_argb(&s.accent_hex))
            .unwrap_or(0xFFE6_B95E);

        self.native_bar.update_state(BarRenderState {
            visible: snap.settings.show_taskbar_bar && !fs_hide,
            title,
            is_playing: active.map(|s| s.is_playing).unwrap_or(false),
            accent_argb,
            peak: snap.audio.master_peak,
            master_volume: snap.audio.master_volume,
            master_muted: snap.audio.master_muted,
            is_rtl_lang: snap.settings.language == Language::Ar,
            bar_offset_x: snap.settings.bar_offset_x,
            active_app_id: snap.active_app_id.clone(),
        });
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
        self.sync_native_bar(&snap);
        if let Ok(mut last) = self.last_snapshot.lock() {
            *last = Some(snap.clone());
        }
        if flyout_open {
            let _ = app.emit("sada://state", &snap);
        }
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

fn reposition_taskbar_bar(_app: &AppHandle, ctrl: &AppController) {
    ctrl.native_bar.reposition();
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
fn reset_bar_position(app: AppHandle, ctrl: tauri::State<'_, AppController>) -> UiSnapshot {
    if let Ok(mut s) = ctrl.settings.lock() {
        s.bar_offset_x = None;
    }
    ctrl.persist_settings();
    let snap = ctrl.emit_snapshot(&app);
    ctrl.native_bar.reposition();
    snap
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
            reset_bar_position,
        ])
        .setup(|app| {
            let handle = app.handle().clone();
            let ctrl = app.state::<AppController>();

            spawn_native_bar(handle.clone(), ctrl.native_bar.clone());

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
                        c.sync_native_bar(&snap);
                        if let Ok(mut last) = c.last_snapshot.lock() {
                            *last = Some(snap.clone());
                        }
                        if flyout_open {
                            let _ = poll_handle.emit("sada://state", &snap);
                        }
                    }

                    if tick % 4 == 0 {
                        c.native_bar.keep_topmost();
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
        if let tauri::RunEvent::ExitRequested { code, api, .. } = event {
            // The flyout is the only Tauri window. Closing it must not quit the tray app.
            if code.is_none() {
                api.prevent_exit();
                return;
            }
            let ctrl = app_handle.state::<AppController>();
            ctrl.running.store(false, Ordering::SeqCst);
            ctrl.native_bar.close();
        }
    });
}
