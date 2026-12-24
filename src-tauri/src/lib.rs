mod audio;
mod smtc;
mod state;
mod taskbar_bar;
mod window_fx;

use std::str::FromStr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, WebviewWindow, WindowEvent};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

use audio::{AudioSnapshot, poll_audio_snapshot};
use smtc::{MediaCache, MediaSessionInfo, poll_smtc_sessions};
use state::{AppSettings, Language, ThemeId, load_settings, save_settings, sync_startup_registry};
use taskbar_bar::{BarRenderState, NativeBarHandle, parse_hex_argb, spawn_native_bar};
use window_fx::{
    RectPx, apply_flyout_styles, bar_fits, bar_size, compute_flyout_position,
    compute_taskbar_bar_position, flyout_size, is_foreground, probe_taskbar_geometry,
};

const BAR_WIDTH_LOGICAL: f64 = 248.0;
const BAR_HEIGHT_LOGICAL: f64 = 34.0;
const FLYOUT_WIDTH_LOGICAL: f64 = 384.0;
const FLYOUT_HEIGHT_LOGICAL: f64 = 584.0;

/// Shortcuts that could not be registered, mostly because another app owns them.
#[derive(Debug, Clone, Copy, Default, Serialize, PartialEq)]
struct HotkeyErrors {
    play_pause: bool,
    mute: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
struct UiSnapshot {
    settings: AppSettings,
    sessions: Vec<MediaSessionInfo>,
    active_app_id: Option<String>,
    audio: AudioSnapshot,
    hotkey_errors: HotkeyErrors,
}

struct AppController {
    settings: Mutex<AppSettings>,
    media_cache: Mutex<MediaCache>,
    last_snapshot: Mutex<Option<UiSnapshot>>,
    last_flyout_blur: Mutex<Option<Instant>>,
    hotkey_errors: Mutex<HotkeyErrors>,
    running: AtomicBool,
    native_bar: Arc<NativeBarHandle>,
}

impl AppController {
    fn new(settings: AppSettings) -> Self {
        let initial_bar = BarRenderState {
            visible: settings.show_taskbar_bar,
            hide_in_fullscreen: settings.hide_in_fullscreen,
            bar_offset_x: settings.bar_offset_x,
            title: ready_label(&settings.language).to_string(),
            ..Default::default()
        };
        Self {
            settings: Mutex::new(settings),
            media_cache: Mutex::default(),
            last_snapshot: Mutex::new(None),
            last_flyout_blur: Mutex::new(None),
            hotkey_errors: Mutex::default(),
            running: AtomicBool::new(true),
            native_bar: NativeBarHandle::new(initial_bar),
        }
    }

    fn build_snapshot(&self, full: bool) -> UiSnapshot {
        let settings = self
            .settings
            .lock()
            .map(|s| s.clone())
            .unwrap_or_default();
        let (sessions, active_app_id) =
            poll_smtc_sessions(settings.preferred_app.as_deref(), &self.media_cache, full);
        UiSnapshot {
            settings,
            sessions,
            active_app_id,
            audio: poll_audio_snapshot(full),
            hotkey_errors: self.hotkey_errors.lock().map(|e| *e).unwrap_or_default(),
        }
    }

    /// Reads players and audio, and tells the widget and the flyout when something changed.
    /// Returns how long the poller may wait. Never call it on a UI thread.
    fn refresh(&self, app: &AppHandle) -> Duration {
        let flyout_open = flyout_is_open(app);
        // Held to the end, so an older reading cannot be shown after a newer one.
        let Ok(mut last) = self.last_snapshot.lock() else {
            return IDLE_POLL;
        };
        if !flyout_open {
            if let Ok(mut cache) = self.media_cache.lock() {
                cache.drop_artwork();
            }
        }
        let snap = self.build_snapshot(flyout_open);
        let playing = snap.sessions.iter().any(|s| s.is_playing);
        if last.as_ref() != Some(&snap) {
            self.native_bar.update_state(bar_state(&snap));
            if flyout_open {
                let _ = app.emit("sada://state", &snap);
            }
            *last = Some(snap);
        }
        if flyout_open || (playing && self.native_bar.on_screen()) {
            LIVE_POLL
        } else {
            IDLE_POLL
        }
    }

    /// The app that the widget and the flyout show, so shortcuts act on the same one.
    fn active_app(&self) -> Option<String> {
        self.last_snapshot.lock().ok()?.as_ref()?.active_app_id.clone()
    }

    fn persist_settings(&self) {
        if let Ok(s) = self.settings.lock() {
            save_settings(&s);
        }
    }
}

const LIVE_POLL: Duration = Duration::from_millis(240);
const IDLE_POLL: Duration = Duration::from_millis(1500);

fn ready_label(language: &Language) -> &'static str {
    match language {
        Language::Ar => "صدى · جاهز",
        Language::En => "Sada · Ready",
    }
}

fn bar_state(snap: &UiSnapshot) -> BarRenderState {
    let active = snap
        .active_app_id
        .as_ref()
        .and_then(|id| snap.sessions.iter().find(|s| &s.app_id == id));
    let title = match active {
        Some(s) if s.title.is_empty() => s.app_name.clone(),
        Some(s) => s.title.clone(),
        None => ready_label(&snap.settings.language).to_string(),
    };
    BarRenderState {
        visible: snap.settings.show_taskbar_bar,
        title,
        is_playing: active.is_some_and(|s| s.is_playing),
        accent_argb: active.map_or(0xFFE6_B95E, |s| parse_hex_argb(&s.accent_hex)),
        peak: snap.audio.master_peak,
        master_volume: snap.audio.master_volume,
        master_muted: snap.audio.master_muted,
        hide_in_fullscreen: snap.settings.hide_in_fullscreen,
        bar_offset_x: snap.settings.bar_offset_x,
        active_app_id: snap.active_app_id.clone(),
    }
}

fn flyout_is_open(app: &AppHandle) -> bool {
    app.get_webview_window("flyout")
        .and_then(|w| w.is_visible().ok())
        .unwrap_or(false)
}

/// Players and the audio service answer in their own time, so UI threads never wait for them.
fn run_in_background(app: &AppHandle, action: impl FnOnce(&AppController) + Send + 'static) {
    let app = app.clone();
    std::thread::spawn(move || {
        let ctrl = app.state::<AppController>();
        action(&ctrl);
        // Players need a moment to report their new state.
        std::thread::sleep(Duration::from_millis(80));
        ctrl.refresh(&app);
    });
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

    let (width, height) = flyout_size(&probe_taskbar_geometry());
    let Ok(flyout) = tauri::WebviewWindowBuilder::new(
        app,
        "flyout",
        tauri::WebviewUrl::App("index.html".into()),
    )
    .title("Sada")
    .inner_size(width, height)
    .resizable(false)
    .decorations(false)
    .transparent(true)
    .always_on_top(true)
    .skip_taskbar(true)
    .visible(false)
    .shadow(false)
    // Setting this drops the defaults of wry, so its --disable-features is repeated here.
    .additional_browser_args(
        "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection \
         --disable-background-networking --disk-cache-size=1",
    )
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
            // Focus jumps between the window and its page while it loads, so look again in a moment.
            let win = flyout_win.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(80));
                if !win.hwnd().is_ok_and(|h| is_foreground(h.0 as _)) {
                    let _ = win.close();
                }
            });
        }
    });

    position_flyout_window(&flyout);
    let _ = flyout.show();
    position_flyout_window(&flyout);
    let _ = flyout.set_focus();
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

/// Each shortcut stands alone: one that is taken by another app must not disable the other.
fn register_global_hotkeys(app: &AppHandle, play_pause: &str, mute: &str) -> HotkeyErrors {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    let register = |combo: &str, action: fn(&AppController)| {
        if combo.trim().is_empty() {
            return true;
        }
        parse_shortcut(combo).is_ok_and(|shortcut| {
            gs.on_shortcut(shortcut, move |app, _shortcut, event| {
                if event.state == ShortcutState::Pressed {
                    run_in_background(app, action);
                }
            })
            .is_ok()
        })
    };
    HotkeyErrors {
        play_pause: !register(play_pause, |ctrl| {
            smtc::media_play_pause(ctrl.active_app().as_deref());
        }),
        mute: !register(mute, |_| {
            audio::toggle_master_mute();
        }),
    }
}

// Commands are async so that a slow player cannot freeze the tray icon and the flyout.

#[tauri::command(async)]
fn get_state(ctrl: tauri::State<'_, AppController>) -> UiSnapshot {
    ctrl.build_snapshot(true)
}

#[tauri::command(async)]
fn get_artwork(ctrl: tauri::State<'_, AppController>, id: u32) -> Option<String> {
    ctrl.media_cache.lock().ok()?.artwork(id)
}

#[tauri::command]
fn close_flyout(app: AppHandle) {
    if let Some(flyout) = app.get_webview_window("flyout") {
        let _ = flyout.close();
    }
}

#[tauri::command(async)]
fn media_action(
    app: AppHandle,
    ctrl: tauri::State<'_, AppController>,
    action: String,
    app_id: Option<String>,
    position_ms: Option<i64>,
) {
    let target = app_id.or_else(|| ctrl.active_app());
    let target = target.as_deref();
    match (action.as_str(), position_ms) {
        ("play_pause", _) => smtc::media_play_pause(target),
        ("next", _) => smtc::media_next(target),
        ("previous", _) => smtc::media_previous(target),
        ("seek", Some(ms)) => smtc::media_seek(target, ms),
        _ => false,
    };
    ctrl.refresh(&app);
}

#[tauri::command(async)]
fn select_media_session(
    app: AppHandle,
    ctrl: tauri::State<'_, AppController>,
    app_id: Option<String>,
) {
    if let Ok(mut s) = ctrl.settings.lock() {
        s.preferred_app = app_id;
    }
    ctrl.persist_settings();
    ctrl.refresh(&app);
}

#[tauri::command(async)]
fn set_master_volume_cmd(app: AppHandle, ctrl: tauri::State<'_, AppController>, volume: f32) {
    audio::set_master_volume(volume);
    ctrl.refresh(&app);
}

#[tauri::command(async)]
fn set_master_mute_cmd(app: AppHandle, ctrl: tauri::State<'_, AppController>, muted: bool) {
    audio::set_master_mute(muted);
    ctrl.refresh(&app);
}

#[tauri::command(async)]
fn set_app_volume_cmd(
    app: AppHandle,
    ctrl: tauri::State<'_, AppController>,
    pid: u32,
    volume: f32,
) {
    audio::set_app_volume(pid, volume);
    ctrl.refresh(&app);
}

#[tauri::command(async)]
fn set_app_mute_cmd(
    app: AppHandle,
    ctrl: tauri::State<'_, AppController>,
    pid: u32,
    muted: bool,
) {
    audio::set_app_mute(pid, muted);
    ctrl.refresh(&app);
}

#[tauri::command(async)]
fn set_output_device_cmd(app: AppHandle, ctrl: tauri::State<'_, AppController>, device_id: String) {
    audio::set_default_output_device(&device_id);
    ctrl.refresh(&app);
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct SettingsPatch {
    language: Option<Language>,
    theme: Option<ThemeId>,
    show_taskbar_bar: Option<bool>,
    hide_in_fullscreen: Option<bool>,
    launch_on_startup: Option<bool>,
    hotkey_play_pause: Option<String>,
    hotkey_mute: Option<String>,
}

impl SettingsPatch {
    fn apply(self, s: &mut AppSettings) {
        fn set<T>(target: &mut T, value: Option<T>) {
            if let Some(v) = value {
                *target = v;
            }
        }
        set(&mut s.language, self.language);
        set(&mut s.theme, self.theme);
        set(&mut s.show_taskbar_bar, self.show_taskbar_bar);
        set(&mut s.hide_in_fullscreen, self.hide_in_fullscreen);
        set(&mut s.launch_on_startup, self.launch_on_startup);
        set(&mut s.hotkey_play_pause, self.hotkey_play_pause);
        set(&mut s.hotkey_mute, self.hotkey_mute);
    }
}

#[tauri::command(async)]
fn update_settings_cmd(
    app: AppHandle,
    ctrl: tauri::State<'_, AppController>,
    patch: SettingsPatch,
) -> Result<(), String> {
    let startup = patch.launch_on_startup;
    let hotkeys_changed = patch.hotkey_play_pause.is_some() || patch.hotkey_mute.is_some();
    let (play_pause, mute) = {
        let mut s = ctrl
            .settings
            .lock()
            .map_err(|_| "Settings lock poisoned".to_string())?;
        patch.apply(&mut s);
        (s.hotkey_play_pause.clone(), s.hotkey_mute.clone())
    };
    if let Some(enabled) = startup {
        sync_startup_registry(enabled);
    }
    if hotkeys_changed {
        let errors = register_global_hotkeys(&app, &play_pause, &mute);
        if let Ok(mut e) = ctrl.hotkey_errors.lock() {
            *e = errors;
        }
    }
    ctrl.persist_settings();
    ctrl.refresh(&app);
    Ok(())
}

#[tauri::command(async)]
fn reset_bar_position(app: AppHandle, ctrl: tauri::State<'_, AppController>) {
    if let Ok(mut s) = ctrl.settings.lock() {
        s.bar_offset_x = None;
    }
    ctrl.persist_settings();
    ctrl.refresh(&app);
}

/// True when this user already runs Sada: two would mean two widgets, two tray icons and
/// shortcuts that fire twice.
fn another_instance_runs() -> bool {
    use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    let name: Vec<u16> = "Local\\SadaTaskbarHub\0".encode_utf16().collect();
    // Windows closes the handle when the process ends. A null handle means an elevated Sada has it.
    let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    handle.is_null() || unsafe { GetLastError() } == ERROR_ALREADY_EXISTS
}

fn run_smoke_test() {
    let geom = probe_taskbar_geometry();
    let (bar_w, bar_h) = bar_size(&geom);
    let (bx, by) = compute_taskbar_bar_position(&geom, bar_w, bar_h, None);
    let bar = RectPx { left: bx, top: by, right: bx + bar_w, bottom: by + bar_h };

    let (w, h) = flyout_size(&geom);
    let fly_w = (w * geom.dpi_scale).round() as i32;
    let fly_h = (h * geom.dpi_scale).round() as i32;
    let (fx, fy) = compute_flyout_position(&geom, fly_w, fly_h);
    let flyout = RectPx { left: fx, top: fy, right: fx + fly_w, bottom: fy + fly_h };

    let bar_on_taskbar = bar_fits(&geom, &bar);
    let flyout_inside_work = geom.work.contains(&flyout);

    let (sessions, _) = poll_smtc_sessions(None, &Mutex::default(), true);
    let audio = poll_audio_snapshot(true);

    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "smoke_test": "ok",
            "dpi_scale": geom.dpi_scale,
            "is_rtl": geom.is_rtl,
            "shell_tray_wnd": { "left": geom.taskbar.left, "top": geom.taskbar.top, "right": geom.taskbar.right, "bottom": geom.taskbar.bottom },
            "tray_notify_wnd": { "left": geom.tray_notify.left, "top": geom.tray_notify.top, "right": geom.tray_notify.right, "bottom": geom.tray_notify.bottom },
            "rc_work": { "left": geom.work.left, "top": geom.work.top, "right": geom.work.right, "bottom": geom.work.bottom },
            "widget_bounds": { "x": bx, "y": by, "w": bar_w, "h": bar_h, "shown_on_taskbar": bar_on_taskbar },
            "flyout_bounds": { "x": fx, "y": fy, "w": fly_w, "h": fly_h, "inside_rc_work": flyout_inside_work },
            "smtc_session_count": sessions.len(),
            "output_device_count": audio.devices.len(),
            "wasapi_app_session_count": audio.app_sessions.len(),
            "master_volume": audio.master_volume,
        }))
        .unwrap_or_default()
    );

    assert!(flyout_inside_work, "Flyout clipped outside rcWork!");
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    if std::env::args().any(|a| a == "--smoke-test") {
        run_smoke_test();
        return;
    }

    if another_instance_runs() {
        taskbar_bar::wake_running_instance();
        return;
    }

    let settings = load_settings();
    let controller = AppController::new(settings);

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .manage(controller)
        .invoke_handler(tauri::generate_handler![
            get_state,
            get_artwork,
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
            let errors = register_global_hotkeys(&handle, &pp, &mt);
            if let Ok(mut e) = ctrl.hotkey_errors.lock() {
                *e = errors;
            }

            // System tray icon & menu
            let open_item = MenuItem::with_id(app, "open", "Open Sada · فتح صدى", true, None::<&str>)?;
            let toggle_bar_item =
                MenuItem::with_id(app, "toggle_bar", "Show/Hide Widget · إظهار/إخفاء الأداة", true, None::<&str>)?;
            let quit_item = MenuItem::with_id(app, "quit", "Quit · إنهاء", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open_item, &toggle_bar_item, &quit_item])?;

            let mut tray_builder = TrayIconBuilder::with_id("sada-tray")
                .menu(&menu)
                .tooltip("Sada · صدى")
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "open" => toggle_flyout_window(app, true),
                    "toggle_bar" => run_in_background(app, |c| {
                        if let Ok(mut s) = c.settings.lock() {
                            s.show_taskbar_bar = !s.show_taskbar_bar;
                        }
                        c.persist_settings();
                    }),
                    "quit" => app.exit(0),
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
            std::thread::spawn(move || {
                let ctrl = handle.state::<AppController>();
                while ctrl.running.load(Ordering::Relaxed) {
                    std::thread::sleep(ctrl.refresh(&handle));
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

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(sessions: Vec<MediaSessionInfo>, active: Option<&str>) -> UiSnapshot {
        UiSnapshot {
            settings: AppSettings {
                language: Language::Ar,
                ..Default::default()
            },
            sessions,
            active_app_id: active.map(str::to_string),
            audio: AudioSnapshot {
                master_volume: 0.4,
                master_muted: false,
                master_peak: 0.0,
                devices: Vec::new(),
                app_sessions: Vec::new(),
            },
            hotkey_errors: HotkeyErrors::default(),
        }
    }

    fn session(app_id: &str, title: &str) -> MediaSessionInfo {
        MediaSessionInfo {
            app_id: app_id.to_string(),
            app_name: "Player".to_string(),
            accent_hex: "#112233".to_string(),
            title: title.to_string(),
            subtitle: String::new(),
            album: String::new(),
            is_playing: true,
            status: "playing".to_string(),
            can_play_pause: true,
            can_next: true,
            can_previous: true,
            can_seek: true,
            position_ms: 0,
            duration_ms: 0,
            artwork_id: None,
        }
    }

    #[test]
    fn widget_shows_the_active_session() {
        let snap = snapshot(vec![session("a", "First"), session("b", "Second")], Some("b"));
        let bar = bar_state(&snap);
        assert_eq!(bar.title, "Second");
        assert_eq!(bar.active_app_id.as_deref(), Some("b"));
        assert_eq!(bar.accent_argb, 0xFF11_2233);
        assert!(bar.is_playing);
    }

    #[test]
    fn widget_without_media_is_ready_in_the_chosen_language() {
        let mut snap = snapshot(Vec::new(), None);
        assert_eq!(bar_state(&snap).title, "صدى · جاهز");
        assert!(!bar_state(&snap).is_playing);
        snap.settings.language = Language::En;
        assert_eq!(bar_state(&snap).title, "Sada · Ready");
    }

    #[test]
    fn untitled_media_shows_the_player_name() {
        let snap = snapshot(vec![session("a", "")], Some("a"));
        assert_eq!(bar_state(&snap).title, "Player");
    }

    #[test]
    fn every_shortcut_the_flyout_can_record_is_understood() {
        let keys = ["A", "Z", "0", "9", "Space", "F1", "F12", "F24", "Up", "Down", "Left", "Right"];
        for key in keys {
            for mods in ["Ctrl", "Alt", "Ctrl+Alt", "Ctrl+Alt+Shift"] {
                let combo = format!("{mods}+{key}");
                assert!(parse_shortcut(&combo).is_ok(), "{combo}");
            }
        }
        for combo in ["", "Ctrl+", "Ctrl+Nope", "+++"] {
            assert!(parse_shortcut(combo).is_err(), "{combo}");
        }
    }

    #[test]
    fn shortcut_text_ignores_case_and_spaces() {
        let expected = parse_shortcut("Ctrl+Alt+Space").unwrap();
        assert_eq!(parse_shortcut(" control + ALT + space ").unwrap(), expected);
        assert_ne!(parse_shortcut("Ctrl+Alt+M").unwrap(), expected);
    }

    #[test]
    fn settings_patch_changes_only_what_was_sent() {
        let mut s = AppSettings {
            preferred_app: Some("keep".to_string()),
            ..Default::default()
        };
        let before = s.clone();
        let patch: SettingsPatch = serde_json::from_str(r#"{"theme":"slate"}"#).unwrap();
        patch.apply(&mut s);
        assert_eq!(s.theme, ThemeId::Slate);
        s.theme = before.theme.clone();
        assert_eq!(s, before);
        assert!(serde_json::from_str::<SettingsPatch>(r#"{"theme":"pink"}"#).is_err());
    }

    #[test]
    fn a_second_instance_is_noticed() {
        // The first call may already find a Sada that runs on this PC.
        let _ = another_instance_runs();
        assert!(another_instance_runs());
    }
}
