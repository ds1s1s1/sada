use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegGetValueW, RegOpenKeyExW, RegSetValueExW, HKEY_CURRENT_USER,
    KEY_SET_VALUE, REG_SZ, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    Ar,
    En,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ThemeId {
    Obsidian,
    Slate,
    Emerald,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct AppSettings {
    pub language: Language,
    pub theme: ThemeId,
    pub show_taskbar_bar: bool,
    pub bar_offset_x: Option<i32>,
    pub hide_in_fullscreen: bool,
    pub preferred_app: Option<String>,
    pub hotkey_play_pause: String,
    pub hotkey_mute: String,
    pub launch_on_startup: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        let lang_id = unsafe { GetUserDefaultUILanguage() };
        let is_ar = (lang_id & 0x03FF) == 0x01;
        Self {
            language: if is_ar { Language::Ar } else { Language::En },
            theme: ThemeId::Obsidian,
            show_taskbar_bar: true,
            bar_offset_x: None,
            hide_in_fullscreen: true,
            preferred_app: None,
            hotkey_play_pause: "Ctrl+Alt+Space".to_string(),
            hotkey_mute: "Ctrl+Alt+M".to_string(),
            launch_on_startup: false,
        }
    }
}

pub fn settings_file_path() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("Sada").join("settings.json")
}

pub fn load_settings() -> AppSettings {
    let mut settings = fs::read_to_string(settings_file_path())
        .map(|raw| parse_settings(&raw))
        .unwrap_or_default();
    // The installer and Task Manager write the Run entry too, so the registry is the truth.
    settings.launch_on_startup = startup_registry_enabled(RUN_KEY);
    settings
}

/// Keeps every field that is still valid, so one bad or unknown value does not reset the rest.
fn parse_settings(raw: &str) -> AppSettings {
    let mut settings = AppSettings::default();
    let Ok(serde_json::Value::Object(fields)) =
        serde_json::from_str(raw.trim_start_matches('\u{feff}'))
    else {
        return settings;
    };
    for (key, value) in fields {
        let Ok(mut trial) = serde_json::to_value(&settings) else {
            continue;
        };
        trial[key] = value;
        if let Ok(next) = serde_json::from_value(trial) {
            settings = next;
        }
    }
    settings
}

pub fn save_settings(settings: &AppSettings) {
    save_settings_to(&settings_file_path(), settings);
}

/// Writes beside the file and swaps it in, so a crash cannot leave half a file.
fn save_settings_to(path: &Path, settings: &AppSettings) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let Ok(json) = serde_json::to_string_pretty(settings) else {
        return;
    };
    let tmp = path.with_extension("json.tmp");
    if fs::write(&tmp, json).is_ok() {
        let _ = fs::rename(&tmp, path);
    }
}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE: &str = "Sada";

fn startup_registry_enabled(subkey: &str) -> bool {
    let subkey = to_wide_null(subkey);
    let value_name = to_wide_null(RUN_VALUE);
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            value_name.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        ) == 0
    }
}

/// Syncs HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Sada with `launch_on_startup`.
pub fn sync_startup_registry(enabled: bool) {
    write_startup_value(RUN_KEY, enabled);
}

fn write_startup_value(subkey: &str, enabled: bool) {
    let subkey = to_wide_null(subkey);
    let value_name = to_wide_null(RUN_VALUE);
    unsafe {
        let mut hkey = std::ptr::null_mut();
        let status = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            KEY_SET_VALUE,
            &mut hkey,
        );
        if status != 0 || hkey.is_null() {
            return;
        }
        if enabled {
            if let Ok(exe) = std::env::current_exe() {
                let quoted = format!("\"{}\"", exe.display());
                let wide = to_wide_null(&quoted);
                let byte_len = (wide.len() * 2) as u32;
                let _ = RegSetValueExW(
                    hkey,
                    value_name.as_ptr(),
                    0,
                    REG_SZ,
                    wide.as_ptr() as *const u8,
                    byte_len,
                );
            }
        } else {
            let _ = RegDeleteValueW(hkey, value_name.as_ptr());
        }
        let _ = RegCloseKey(hkey);
    }
}

/// True when Windows is set to the light taskbar. Missing value means dark (Windows 10 before 1903).
pub fn taskbar_is_light() -> bool {
    let subkey = to_wide_null("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
    let name = to_wide_null("SystemUsesLightTheme");
    let mut value = 0u32;
    let mut size = 4u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            &mut value as *mut u32 as *mut _,
            &mut size,
        )
    };
    status == 0 && value != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_roundtrip_json() {
        let s = AppSettings {
            language: Language::Ar,
            theme: ThemeId::Emerald,
            show_taskbar_bar: true,
            bar_offset_x: Some(240),
            hide_in_fullscreen: false,
            preferred_app: Some("Spotify.exe".to_string()),
            hotkey_play_pause: "Ctrl+Alt+P".to_string(),
            hotkey_mute: "Ctrl+Alt+M".to_string(),
            launch_on_startup: true,
        };
        let json = serde_json::to_string(&s).unwrap();
        let parsed: AppSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.language, Language::Ar);
        assert_eq!(parsed.theme, ThemeId::Emerald);
        assert_eq!(parsed.bar_offset_x, Some(240));
        assert_eq!(parsed.preferred_app.as_deref(), Some("Spotify.exe"));
    }

    #[test]
    fn older_file_without_new_fields_loads() {
        let s = parse_settings(r#"{"language":"ar","bar_offset_x":240}"#);
        assert_eq!(s.language, Language::Ar);
        assert_eq!(s.bar_offset_x, Some(240));
        assert!(s.show_taskbar_bar);
        assert_eq!(s.hotkey_mute, "Ctrl+Alt+M");
    }

    #[test]
    fn one_bad_field_keeps_the_others() {
        let s = parse_settings(
            r#"{"theme":"from-a-newer-version","language":"ar","bar_offset_x":"oops","hotkey_mute":"Ctrl+F9","unknown":1}"#,
        );
        assert_eq!(s.theme, ThemeId::Obsidian);
        assert_eq!(s.bar_offset_x, None);
        assert_eq!(s.language, Language::Ar);
        assert_eq!(s.hotkey_mute, "Ctrl+F9");
    }

    #[test]
    fn notepad_byte_order_mark_is_accepted() {
        let s = parse_settings("\u{feff}{\"theme\":\"slate\"}");
        assert_eq!(s.theme, ThemeId::Slate);
    }

    #[test]
    fn broken_files_fall_back_to_defaults() {
        for raw in ["", "{", "null", "[1,2]", "\0\0\0\0", "{\"language\":\"ar\""] {
            assert_eq!(parse_settings(raw), AppSettings::default(), "{raw:?}");
        }
    }

    #[test]
    fn save_replaces_the_file_and_leaves_no_temp_file() {
        let dir = std::env::temp_dir().join(format!("sada صدى test {}", std::process::id()));
        let path = dir.join("Sada").join("settings.json");
        let mut s = AppSettings::default();
        save_settings_to(&path, &s);
        s.theme = ThemeId::Emerald;
        save_settings_to(&path, &s);
        let loaded = parse_settings(&fs::read_to_string(&path).unwrap());
        let files = fs::read_dir(path.parent().unwrap()).unwrap().count();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(loaded, s);
        assert_eq!(files, 1);
    }

    #[test]
    fn startup_entry_is_written_read_and_removed() {
        use windows_sys::Win32::System::Registry::{RegCreateKeyW, RegDeleteKeyW};
        let sub = format!("Software\\AuditTest_sada_{}", std::process::id());
        let wide = to_wide_null(&sub);
        unsafe {
            let mut key = std::ptr::null_mut();
            assert_eq!(RegCreateKeyW(HKEY_CURRENT_USER, wide.as_ptr(), &mut key), 0);
            RegCloseKey(key);
        }
        let before = startup_registry_enabled(&sub);
        write_startup_value(&sub, true);
        let on = startup_registry_enabled(&sub);
        write_startup_value(&sub, false);
        let off = startup_registry_enabled(&sub);
        unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, wide.as_ptr()) };
        assert_eq!((before, on, off), (false, true, false));
    }
}
