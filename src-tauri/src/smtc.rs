use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use serde::Serialize;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession,
    GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};
use windows::Storage::Streams::{DataReader, InputStreamOptions};

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct MediaSessionInfo {
    pub app_id: String,
    pub app_name: String,
    pub accent_hex: String,
    pub title: String,
    pub subtitle: String,
    pub album: String,
    pub is_playing: bool,
    pub status: String,
    pub can_play_pause: bool,
    pub can_next: bool,
    pub can_previous: bool,
    pub can_seek: bool,
    pub position_ms: i64,
    pub duration_ms: i64,
    pub thumbnail: Option<String>,
}

#[derive(Default)]
pub struct ThumbnailCache {
    entries: HashMap<String, Option<String>>,
}

impl ThumbnailCache {
    fn get_or_load(
        &mut self,
        key: &str,
        session: &GlobalSystemMediaTransportControlsSession,
    ) -> Option<String> {
        if let Some(cached) = self.entries.get(key) {
            return cached.clone();
        }
        let loaded = load_session_thumbnail(session);
        if self.entries.len() > 32 {
            self.entries.clear();
        }
        self.entries.insert(key.to_string(), loaded.clone());
        loaded
    }
}

fn load_session_thumbnail(session: &GlobalSystemMediaTransportControlsSession) -> Option<String> {
    let props = session.TryGetMediaPropertiesAsync().ok()?.get().ok()?;
    let thumb_ref = props.Thumbnail().ok()?;
    let stream = thumb_ref.OpenReadAsync().ok()?.get().ok()?;
    let size = stream.Size().ok()?;
    if size == 0 || size > 2 * 1024 * 1024 {
        return None;
    }
    let content_type = stream
        .ContentType()
        .map(|s| s.to_string())
        .unwrap_or_else(|_| "image/jpeg".to_string());
    let mime = if content_type.starts_with("image/") {
        content_type
    } else {
        "image/jpeg".to_string()
    };

    let input = stream.GetInputStreamAt(0).ok()?;
    let reader = DataReader::CreateDataReader(&input).ok()?;
    reader.SetInputStreamOptions(InputStreamOptions::ReadAhead).ok()?;
    let loaded = reader.LoadAsync(size as u32).ok()?.get().ok()?;
    if loaded == 0 {
        return None;
    }
    let mut buf = vec![0u8; loaded as usize];
    reader.ReadBytes(&mut buf).ok()?;
    Some(format!("data:{mime};base64,{}", B64.encode(&buf)))
}

pub fn resolve_app_display_name(raw_id: &str) -> String {
    let lower = raw_id.to_lowercase();
    let known: &[(&str, &str)] = &[
        ("spotify", "Spotify"),
        ("chrome", "Google Chrome"),
        ("msedge", "Microsoft Edge"),
        ("firefox", "Firefox"),
        ("zen", "Zen Browser"),
        ("brave", "Brave"),
        ("opera", "Opera"),
        ("vivaldi", "Vivaldi"),
        ("vlc", "VLC"),
        ("applemusic", "Apple Music"),
        ("musicbee", "MusicBee"),
        ("foobar2000", "foobar2000"),
        ("aimp", "AIMP"),
        ("deezer", "Deezer"),
        ("tidal", "TIDAL"),
        ("potplayer", "PotPlayer"),
        ("mpv", "mpv"),
        ("discord", "Discord"),
        ("zune", "Media Player"),
    ];
    for (needle, label) in known {
        if lower.contains(needle) {
            return (*label).to_string();
        }
    }
    let trimmed = raw_id
        .split('!')
        .next()
        .unwrap_or(raw_id)
        .rsplit('\\')
        .next()
        .unwrap_or(raw_id);
    let no_ext = trimmed
        .strip_suffix(".exe")
        .or_else(|| trimmed.strip_suffix(".EXE"))
        .unwrap_or(trimmed);
    let clean = no_ext.split('_').next().unwrap_or(no_ext).trim();
    if clean.is_empty() {
        "Media".to_string()
    } else {
        clean.to_string()
    }
}

pub fn resolve_app_accent(raw_id: &str) -> &'static str {
    let lower = raw_id.to_lowercase();
    if lower.contains("spotify") {
        "#1DB954"
    } else if lower.contains("chrome") {
        "#4285F4"
    } else if lower.contains("msedge") {
        "#0EA5E9"
    } else if lower.contains("firefox") || lower.contains("zen") {
        "#FF6611"
    } else if lower.contains("vlc") {
        "#FF8800"
    } else if lower.contains("applemusic") {
        "#FC3C44"
    } else if lower.contains("musicbee") {
        "#F5A623"
    } else if lower.contains("deezer") {
        "#A238FF"
    } else if lower.contains("discord") {
        "#5865F2"
    } else if lower.contains("brave") {
        "#FB542B"
    } else {
        "#E6B95E"
    }
}

fn winrt_ticks_to_unix_ms(universal_time: i64) -> i64 {
    // WinRT DateTime UniversalTime is 100ns ticks since 1601-01-01.
    const EPOCH_DIFF_TICKS: i64 = 116_444_736_000_000_000;
    (universal_time - EPOCH_DIFF_TICKS) / 10_000
}

fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn poll_smtc_sessions(
    preferred_app: Option<&str>,
    thumb_cache: &Arc<Mutex<ThumbnailCache>>,
) -> (Vec<MediaSessionInfo>, Option<String>) {
    let Ok(op) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync() else {
        return (Vec::new(), None);
    };
    let Ok(manager) = op.get() else {
        return (Vec::new(), None);
    };
    let Ok(sessions) = manager.GetSessions() else {
        return (Vec::new(), None);
    };

    let current_app_id = manager
        .GetCurrentSession()
        .ok()
        .and_then(|s| s.SourceAppUserModelId().ok())
        .map(|s| s.to_string());

    let mut out = Vec::new();
    let count = sessions.Size().unwrap_or(0);
    for i in 0..count {
        let Ok(session) = sessions.GetAt(i) else {
            continue;
        };
        let app_id = session
            .SourceAppUserModelId()
            .map(|s| s.to_string())
            .unwrap_or_default();
        if app_id.is_empty() {
            continue;
        }

        let props = session
            .TryGetMediaPropertiesAsync()
            .ok()
            .and_then(|op| op.get().ok());
        let title = props
            .as_ref()
            .and_then(|p| p.Title().ok())
            .map(|s| s.to_string())
            .unwrap_or_default();
        let subtitle = props
            .as_ref()
            .and_then(|p| p.Artist().ok())
            .map(|s| s.to_string())
            .unwrap_or_default();
        let album = props
            .as_ref()
            .and_then(|p| p.AlbumTitle().ok())
            .map(|s| s.to_string())
            .unwrap_or_default();

        let playback = session.GetPlaybackInfo().ok();
        let pb_status = playback
            .as_ref()
            .and_then(|p| p.PlaybackStatus().ok())
            .unwrap_or(GlobalSystemMediaTransportControlsSessionPlaybackStatus::Closed);

        let (is_playing, status_str) = match pb_status {
            GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing => (true, "playing"),
            GlobalSystemMediaTransportControlsSessionPlaybackStatus::Paused => (false, "paused"),
            GlobalSystemMediaTransportControlsSessionPlaybackStatus::Stopped => (false, "stopped"),
            GlobalSystemMediaTransportControlsSessionPlaybackStatus::Opened => (false, "opened"),
            GlobalSystemMediaTransportControlsSessionPlaybackStatus::Changing => (false, "changing"),
            _ => (false, "closed"),
        };

        if title.is_empty() && subtitle.is_empty() && !is_playing {
            continue;
        }

        let controls = playback.as_ref().and_then(|p| p.Controls().ok());
        let can_play_pause = controls
            .as_ref()
            .and_then(|c| c.IsPauseEnabled().ok().zip(c.IsPlayEnabled().ok()))
            .map(|(p, r)| p || r)
            .unwrap_or(true);
        let can_next = controls
            .as_ref()
            .and_then(|c| c.IsNextEnabled().ok())
            .unwrap_or(false);
        let can_previous = controls
            .as_ref()
            .and_then(|c| c.IsPreviousEnabled().ok())
            .unwrap_or(false);
        let can_seek = controls
            .as_ref()
            .and_then(|c| c.IsPlaybackPositionEnabled().ok())
            .unwrap_or(false);

        let (position_ms, duration_ms) = if let Ok(tl) = session.GetTimelineProperties() {
            let start = tl.StartTime().map(|t| t.Duration / 10_000).unwrap_or(0);
            let end = tl.EndTime().map(|t| t.Duration / 10_000).unwrap_or(0);
            let mut pos = tl.Position().map(|t| t.Duration / 10_000).unwrap_or(0);
            let dur = (end - start).max(0);
            if is_playing && dur > 0 {
                if let Ok(last_upd) = tl.LastUpdatedTime() {
                    let upd_ms = winrt_ticks_to_unix_ms(last_upd.UniversalTime);
                    let elapsed = (now_unix_ms() - upd_ms).clamp(0, 300_000);
                    pos = (pos + elapsed).min(dur);
                }
            }
            ((pos - start).clamp(0, dur.max(0)), dur)
        } else {
            (0, 0)
        };

        let cache_key = format!("{app_id}|{title}|{subtitle}");
        let thumbnail = thumb_cache
            .lock()
            .ok()
            .and_then(|mut c| c.get_or_load(&cache_key, &session));

        out.push(MediaSessionInfo {
            app_name: resolve_app_display_name(&app_id),
            accent_hex: resolve_app_accent(&app_id).to_string(),
            app_id,
            title,
            subtitle,
            album,
            is_playing,
            status: status_str.to_string(),
            can_play_pause,
            can_next,
            can_previous,
            can_seek,
            position_ms,
            duration_ms,
            thumbnail,
        });
    }

    // Pick active session: preferred_app match > playing session > Windows current > first
    let active_app_id = preferred_app
        .and_then(|pref| {
            let p_lower = pref.to_lowercase();
            out.iter()
                .find(|s| s.app_id.to_lowercase() == p_lower || s.app_id.to_lowercase().contains(&p_lower))
                .map(|s| s.app_id.clone())
        })
        .or_else(|| out.iter().find(|s| s.is_playing).map(|s| s.app_id.clone()))
        .or_else(|| {
            current_app_id.filter(|cid| out.iter().any(|s| &s.app_id == cid))
        })
        .or_else(|| out.first().map(|s| s.app_id.clone()));

    (out, active_app_id)
}

fn find_session(app_id: Option<&str>) -> Option<GlobalSystemMediaTransportControlsSession> {
    let manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
        .ok()?
        .get()
        .ok()?;
    if let Some(target) = app_id {
        if let Ok(sessions) = manager.GetSessions() {
            let count = sessions.Size().unwrap_or(0);
            for i in 0..count {
                if let Ok(s) = sessions.GetAt(i) {
                    if let Ok(id) = s.SourceAppUserModelId() {
                        if id.to_string() == target {
                            return Some(s);
                        }
                    }
                }
            }
        }
    }
    manager.GetCurrentSession().ok()
}

pub fn media_play_pause(app_id: Option<&str>) -> bool {
    let Some(session) = find_session(app_id) else {
        return false;
    };
    session
        .TryTogglePlayPauseAsync()
        .ok()
        .and_then(|op| op.get().ok())
        .unwrap_or(false)
}

pub fn media_next(app_id: Option<&str>) -> bool {
    let Some(session) = find_session(app_id) else {
        return false;
    };
    session
        .TrySkipNextAsync()
        .ok()
        .and_then(|op| op.get().ok())
        .unwrap_or(false)
}

pub fn media_previous(app_id: Option<&str>) -> bool {
    let Some(session) = find_session(app_id) else {
        return false;
    };
    session
        .TrySkipPreviousAsync()
        .ok()
        .and_then(|op| op.get().ok())
        .unwrap_or(false)
}

pub fn media_seek(app_id: Option<&str>, position_ms: i64) -> bool {
    let Some(session) = find_session(app_id) else {
        return false;
    };
    let ticks = position_ms.max(0) * 10_000;
    session
        .TryChangePlaybackPositionAsync(ticks)
        .ok()
        .and_then(|op| op.get().ok())
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn friendly_app_names_work() {
        assert_eq!(resolve_app_display_name("Spotify.exe"), "Spotify");
        assert_eq!(resolve_app_display_name("firefox.exe"), "Firefox");
        assert_eq!(resolve_app_display_name("Microsoft.ZuneMusic_8wekyb3d8bbwe!App"), "Media Player");
    }
}
