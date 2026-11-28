use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY_CURRENT_USER, KEY_SET_VALUE,
    REG_SZ,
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
    let path = settings_file_path();
    let Ok(raw) = fs::read_to_string(&path) else {
        return AppSettings::default();
    };
    serde_json::from_str::<AppSettings>(&raw).unwrap_or_default()
}

pub fn save_settings(settings: &AppSettings) {
    let path = settings_file_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(settings) {
        let _ = fs::write(&path, json);
    }
}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Syncs HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Sada with `launch_on_startup`.
pub fn sync_startup_registry(enabled: bool) {
    let subkey = to_wide_null("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    let value_name = to_wide_null("Sada");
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
}
