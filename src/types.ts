export type Language = "ar" | "en";
export type ThemeId = "obsidian" | "slate" | "emerald";

export interface AppSettings {
  language: Language;
  theme: ThemeId;
  show_taskbar_bar: boolean;
  bar_offset_x: number | null;
  hide_in_fullscreen: boolean;
  preferred_app: string | null;
  hotkey_play_pause: string;
  hotkey_mute: string;
  launch_on_startup: boolean;
}

export interface MediaSessionInfo {
  app_id: string;
  app_name: string;
  accent_hex: string;
  title: string;
  subtitle: string;
  album: string;
  is_playing: boolean;
  status: string;
  can_play_pause: boolean;
  can_next: boolean;
  can_previous: boolean;
  can_seek: boolean;
  position_ms: number;
  duration_ms: number;
  artwork_id: number | null;
}

export interface AudioDeviceInfo {
  id: string;
  name: string;
  is_default: boolean;
}

export interface AppAudioSession {
  pid: number;
  name: string;
  volume: number;
  muted: boolean;
  peak: number;
}

export interface AudioSnapshot {
  master_volume: number;
  master_muted: boolean;
  master_peak: number;
  devices: AudioDeviceInfo[];
  app_sessions: AppAudioSession[];
}

export interface UiSnapshot {
  settings: AppSettings;
  sessions: MediaSessionInfo[];
  active_app_id: string | null;
  audio: AudioSnapshot;
  hotkey_errors: { play_pause: boolean; mute: boolean };
}
