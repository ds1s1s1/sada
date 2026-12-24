use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use serde::Serialize;
use windows::Foundation::Collections::IVectorView;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as SessionManager,
    GlobalSystemMediaTransportControlsSessionMediaProperties as MediaProperties,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus,
};
use windows::Storage::Streams::{DataReader, InputStreamOptions};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{IShellItem, SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY};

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
    /// Picture to ask `MediaCache::artwork` for. Only set while the flyout is open.
    pub artwork_id: Option<u32>,
}

struct Artwork {
    id: u32,
    data: Option<String>,
    first_seen: Instant,
    checked: Instant,
}

/// Album art and app names that were already looked up.
#[derive(Default)]
pub struct MediaCache {
    artwork: HashMap<String, Artwork>,
    last_artwork_id: u32,
    names: HashMap<String, String>,
}

impl MediaCache {
    /// Players publish a new title first and the picture a moment later, so a track is looked at
    /// again until it has settled. Otherwise it would keep no picture, or the previous one.
    fn artwork_id(
        &mut self,
        track: &str,
        now: Instant,
        load: impl FnOnce() -> Option<String>,
    ) -> Option<u32> {
        const RECHECK: Duration = Duration::from_secs(1);
        const SETTLED: Duration = Duration::from_secs(3);
        if let Some(art) = self.artwork.get(track) {
            if art.checked - art.first_seen >= SETTLED || now - art.checked < RECHECK {
                return art.data.is_some().then_some(art.id);
            }
        } else if self.artwork.len() >= 16 {
            self.artwork.clear();
        }
        let data = load();
        let art = self.artwork.entry(track.to_string()).or_insert(Artwork {
            id: 0,
            data: None,
            first_seen: now,
            checked: now,
        });
        art.checked = now;
        if art.data != data {
            self.last_artwork_id += 1;
            art.id = self.last_artwork_id;
            art.data = data;
        }
        art.data.is_some().then_some(art.id)
    }

    pub fn artwork(&self, id: u32) -> Option<String> {
        let found = self.artwork.values().find(|a| a.id == id)?;
        found.data.clone()
    }

    /// Pictures can take megabytes and only the flyout shows them.
    pub fn drop_artwork(&mut self) {
        self.artwork = HashMap::new();
    }

    fn app_name(&mut self, app_id: &str) -> String {
        if let Some(name) = self.names.get(app_id) {
            return name.clone();
        }
        let name = match known_app(app_id) {
            Some(app) => app.1.to_string(),
            None => installed_app_name(app_id).unwrap_or_else(|| resolve_app_display_name(app_id)),
        };
        if self.names.len() >= 64 {
            self.names.clear();
        }
        self.names.insert(app_id.to_string(), name.clone());
        name
    }
}

/// Name of the Start menu entry with this app id. Firefox, for one, uses a hash as its id.
fn installed_app_name(app_id: &str) -> Option<String> {
    if app_id.contains(['\\', '/']) || app_id.to_lowercase().ends_with(".exe") {
        return None;
    }
    crate::audio::ensure_com();
    let path = windows::core::HSTRING::from(format!("shell:AppsFolder\\{app_id}"));
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(&path, None).ok()?;
        let raw = item.GetDisplayName(SIGDN_NORMALDISPLAY).ok()?;
        let name = raw.to_string().ok();
        CoTaskMemFree(Some(raw.0 as *const _));
        name.filter(|n| !n.is_empty())
    }
}

fn load_artwork(props: &MediaProperties) -> Option<String> {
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

const DEFAULT_ACCENT: &str = "#E6B95E";

/// (name inside the app id, label, accent)
const KNOWN_APPS: &[(&str, &str, &str)] = &[
    ("spotify", "Spotify", "#1DB954"),
    ("chrome", "Google Chrome", "#4285F4"),
    ("msedge", "Microsoft Edge", "#0EA5E9"),
    ("firefox", "Firefox", "#FF6611"),
    ("zen", "Zen Browser", "#FF6611"),
    ("brave", "Brave", "#FB542B"),
    ("opera", "Opera", DEFAULT_ACCENT),
    ("operasoftware", "Opera", DEFAULT_ACCENT),
    ("vivaldi", "Vivaldi", DEFAULT_ACCENT),
    ("vlc", "VLC", "#FF8800"),
    ("applemusic", "Apple Music", "#FC3C44"),
    ("musicbee", "MusicBee", "#F5A623"),
    ("foobar2000", "foobar2000", DEFAULT_ACCENT),
    ("aimp", "AIMP", DEFAULT_ACCENT),
    ("deezer", "Deezer", "#A238FF"),
    ("tidal", "TIDAL", DEFAULT_ACCENT),
    ("potplayer", "PotPlayer", DEFAULT_ACCENT),
    ("mpv", "mpv", DEFAULT_ACCENT),
    ("discord", "Discord", "#5865F2"),
    ("zunemusic", "Media Player", DEFAULT_ACCENT),
    ("zunevideo", "Media Player", DEFAULT_ACCENT),
];

/// Compares whole words of the id: "zen" must not match StarCitizen. Long names may have a
/// suffix, like DiscordCanary or PotPlayerMini64.
fn known_app(raw_id: &str) -> Option<&'static (&'static str, &'static str, &'static str)> {
    let lower = raw_id.to_lowercase();
    KNOWN_APPS.iter().find(|(name, _, _)| {
        lower
            .split(|c: char| !c.is_alphanumeric())
            .any(|word| word == *name || (name.len() >= 6 && word.starts_with(name)))
    })
}

pub fn resolve_app_display_name(raw_id: &str) -> String {
    if let Some(app) = known_app(raw_id) {
        return app.1.to_string();
    }
    // Store apps look like Package_publisherhash!App
    let package = raw_id.split_once('!').map(|(family, _)| family.split('_').next().unwrap_or(family));
    let file = package.unwrap_or(raw_id).rsplit('\\').next().unwrap_or(raw_id);
    let stem = file.len().saturating_sub(4);
    let clean = match file.get(stem..) {
        Some(ext) if ext.eq_ignore_ascii_case(".exe") => &file[..stem],
        _ => file,
    }
    .trim();
    if clean.is_empty() {
        "Media".to_string()
    } else {
        clean.to_string()
    }
}

pub fn resolve_app_accent(raw_id: &str) -> &'static str {
    known_app(raw_id).map_or(DEFAULT_ACCENT, |app| app.2)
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

/// `(position, duration)` in ms from the start of the track. Players report a position now and
/// then, so the time played since that report is added.
fn timeline_ms(start: i64, end: i64, position: i64, played_since: i64) -> (i64, i64) {
    let duration = (end - start).max(0);
    let position = position.saturating_add(played_since) - start;
    (position.clamp(0, duration), duration)
}

fn played_since_update(updated_unix_ms: i64, now_unix_ms: i64, rate: f64) -> i64 {
    // Players that never set the time report the year 1601.
    if updated_unix_ms <= 0 {
        return 0;
    }
    ((now_unix_ms - updated_unix_ms).max(0) as f64 * rate) as i64
}

/// The manager is kept between polls and asked for again if its service was restarted.
fn session_manager() -> Option<(SessionManager, IVectorView<Session>)> {
    static MANAGER: Mutex<Option<SessionManager>> = Mutex::new(None);
    let mut cached = MANAGER.lock().ok()?;
    if let Some(manager) = cached.as_ref() {
        if let Ok(sessions) = manager.GetSessions() {
            return Some((manager.clone(), sessions));
        }
    }
    *cached = SessionManager::RequestAsync().ok()?.get().ok();
    let manager = cached.clone()?;
    let sessions = manager.GetSessions().ok()?;
    Some((manager, sessions))
}

pub fn poll_smtc_sessions(
    preferred_app: Option<&str>,
    cache: &Mutex<MediaCache>,
    with_artwork: bool,
) -> (Vec<MediaSessionInfo>, Option<String>) {
    let Some((manager, sessions)) = session_manager() else {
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
            .unwrap_or(PlaybackStatus::Closed);

        let (is_playing, status_str) = match pb_status {
            PlaybackStatus::Playing => (true, "playing"),
            PlaybackStatus::Paused => (false, "paused"),
            PlaybackStatus::Stopped => (false, "stopped"),
            PlaybackStatus::Opened => (false, "opened"),
            PlaybackStatus::Changing => (false, "changing"),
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
            let pos = tl.Position().map(|t| t.Duration / 10_000).unwrap_or(0);
            let updated = tl
                .LastUpdatedTime()
                .map(|t| winrt_ticks_to_unix_ms(t.UniversalTime))
                .unwrap_or(0);
            let rate = playback
                .as_ref()
                .and_then(|p| p.PlaybackRate().ok())
                .and_then(|r| r.Value().ok())
                .filter(|r| *r > 0.0)
                .unwrap_or(1.0);
            let played = if is_playing {
                played_since_update(updated, now_unix_ms(), rate)
            } else {
                0
            };
            timeline_ms(start, end, pos, played)
        } else {
            (0, 0)
        };

        let (app_name, artwork_id) = cache
            .lock()
            .map(|mut c| {
                let id = with_artwork.then(|| {
                    let track = format!("{app_id}|{title}|{subtitle}");
                    c.artwork_id(&track, Instant::now(), || load_artwork(props.as_ref()?))
                });
                (c.app_name(&app_id), id.flatten())
            })
            .unwrap_or_else(|_| (resolve_app_display_name(&app_id), None));

        out.push(MediaSessionInfo {
            app_name,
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
            artwork_id,
        });
    }

    let active_app_id = pick_active(&out, preferred_app, current_app_id.as_deref());
    (out, active_app_id)
}

/// The chosen app, then whatever is playing, then the session Windows calls current.
fn pick_active(
    sessions: &[MediaSessionInfo],
    preferred: Option<&str>,
    current: Option<&str>,
) -> Option<String> {
    let by_id = |id: &str| sessions.iter().find(|s| s.app_id.eq_ignore_ascii_case(id));
    preferred
        .and_then(by_id)
        .or_else(|| sessions.iter().find(|s| s.is_playing))
        .or_else(|| current.and_then(by_id))
        .or_else(|| sessions.first())
        .map(|s| s.app_id.clone())
}

fn find_session(app_id: Option<&str>) -> Option<Session> {
    let (manager, sessions) = session_manager()?;
    let Some(target) = app_id else {
        return manager.GetCurrentSession().ok();
    };
    // A named app that is gone must not hand its command to a different player.
    (0..sessions.Size().unwrap_or(0))
        .filter_map(|i| sessions.GetAt(i).ok())
        .find(|s| s.SourceAppUserModelId().is_ok_and(|id| id == target))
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
    let start = session
        .GetTimelineProperties()
        .and_then(|t| t.StartTime())
        .map(|t| t.Duration)
        .unwrap_or(0);
    let ticks = position_ms.max(0).saturating_mul(10_000).saturating_add(start);
    session
        .TryChangePlaybackPositionAsync(ticks)
        .ok()
        .and_then(|op| op.get().ok())
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(app_id: &str, is_playing: bool) -> MediaSessionInfo {
        MediaSessionInfo {
            app_id: app_id.to_string(),
            app_name: app_id.to_string(),
            accent_hex: DEFAULT_ACCENT.to_string(),
            title: "Track".to_string(),
            subtitle: String::new(),
            album: String::new(),
            is_playing,
            status: "paused".to_string(),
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
    fn friendly_app_names_work() {
        for (id, name) in [
            ("Spotify.exe", "Spotify"),
            ("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", "Spotify"),
            ("firefox.exe", "Firefox"),
            ("zen.exe", "Zen Browser"),
            ("MSEdge", "Microsoft Edge"),
            ("Chrome._crx_abcdef", "Google Chrome"),
            ("com.squirrel.DiscordCanary.DiscordCanary", "Discord"),
            ("PotPlayerMini64.exe", "PotPlayer"),
            ("AppleInc.AppleMusicWin_nzyj5cx40ttqa!App", "Apple Music"),
            ("Microsoft.ZuneMusic_8wekyb3d8bbwe!App", "Media Player"),
        ] {
            assert_eq!(resolve_app_display_name(id), name, "{id}");
        }
    }

    #[test]
    fn games_are_not_mistaken_for_browsers() {
        for id in ["StarCitizen.exe", "ZenlessZoneZero.exe", "Frozen", "operator.exe", "Cooperative"] {
            assert!(known_app(id).is_none(), "{id}");
            assert_eq!(resolve_app_accent(id), DEFAULT_ACCENT);
        }
    }

    #[test]
    fn unknown_apps_get_a_readable_name() {
        for (id, name) in [
            ("C:\\Games\\My_Player.EXE", "My_Player"),
            ("Contoso.Radio_abc123!App", "Contoso.Radio"),
            ("مشغل الصوت.exe", "مشغل الصوت"),
            (".exe", "Media"),
            ("", "Media"),
            ("é", "é"),
        ] {
            assert_eq!(resolve_app_display_name(id), name, "{id}");
        }
    }

    #[test]
    fn installed_app_names_come_from_the_start_menu() {
        assert_eq!(installed_app_name("NoSuchApp.Sada.Test"), None);
        assert_eq!(installed_app_name("C:\\x\\player.exe"), None);
    }

    #[test]
    fn chosen_app_wins_then_playing_then_current() {
        let list = [session("a", false), session("b", true), session("c", false)];
        assert_eq!(pick_active(&list, Some("C"), Some("a")).as_deref(), Some("c"));
        assert_eq!(pick_active(&list, Some("gone"), Some("a")).as_deref(), Some("b"));
        assert_eq!(pick_active(&list, None, Some("a")).as_deref(), Some("b"));
        let paused = [session("a", false), session("c", false)];
        assert_eq!(pick_active(&paused, None, Some("c")).as_deref(), Some("c"));
        assert_eq!(pick_active(&paused, None, None).as_deref(), Some("a"));
        assert_eq!(pick_active(&[], Some("a"), None), None);
    }

    #[test]
    fn position_moves_on_between_player_updates() {
        assert_eq!(timeline_ms(0, 200_000, 10_000, 5_000), (15_000, 200_000));
        assert_eq!(timeline_ms(0, 200_000, 199_000, 5_000), (200_000, 200_000));
        // Radio with a rewind buffer does not start at zero.
        assert_eq!(timeline_ms(50_000, 80_000, 60_000, 0), (10_000, 30_000));
        assert_eq!(timeline_ms(0, 0, 5_000, 5_000), (0, 0));
        assert_eq!(timeline_ms(10, 0, 0, i64::MAX), (0, 0));
    }

    #[test]
    fn long_videos_and_fast_playback_keep_counting() {
        let start = 1_700_000_000_000;
        assert_eq!(played_since_update(start, start + 3_600_000, 1.0), 3_600_000);
        assert_eq!(played_since_update(start, start + 60_000, 2.0), 120_000);
        assert_eq!(played_since_update(start, start - 5_000, 1.0), 0);
        assert_eq!(played_since_update(winrt_ticks_to_unix_ms(0), start, 1.0), 0);
    }

    #[test]
    fn late_artwork_is_picked_up() {
        let mut cache = MediaCache::default();
        let t = Instant::now();
        assert_eq!(cache.artwork_id("song", t, || None), None);
        let id = cache.artwork_id("song", t + Duration::from_millis(1200), || Some("new".into()));
        assert_eq!(cache.artwork(id.unwrap()).as_deref(), Some("new"));
    }

    #[test]
    fn previous_tracks_picture_is_replaced() {
        let mut cache = MediaCache::default();
        let t = Instant::now();
        let stale = cache.artwork_id("song", t, || Some("old cover".into())).unwrap();
        let fresh = cache
            .artwork_id("song", t + Duration::from_secs(1), || Some("cover".into()))
            .unwrap();
        assert_ne!(stale, fresh);
        assert_eq!(cache.artwork(stale), None);
        assert_eq!(cache.artwork(fresh).as_deref(), Some("cover"));
    }

    #[test]
    fn settled_artwork_is_not_loaded_again() {
        let mut cache = MediaCache::default();
        let t = Instant::now();
        let mut loads = 0;
        for ms in (0..60_000).step_by(240) {
            cache.artwork_id("song", t + Duration::from_millis(ms), || {
                loads += 1;
                Some("cover".into())
            });
        }
        assert!((2..=5).contains(&loads), "{loads}");
    }

    #[test]
    fn artwork_cache_stays_small_and_empties() {
        let mut cache = MediaCache::default();
        for i in 0..500 {
            cache.artwork_id(&format!("song {i}"), Instant::now(), || Some(format!("{i}")));
        }
        assert!(cache.artwork.len() <= 16);
        cache.drop_artwork();
        assert_eq!(cache.artwork.len(), 0);
    }
}
