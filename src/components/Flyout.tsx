import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { version } from "../../package.json";
import { formatMs, shortcutFromKeys } from "../format";
import { getCopy } from "../i18n";
import type { AppSettings, Language, ThemeId, UiSnapshot } from "../types";
import { SadaLogo } from "./SadaLogo";
import { Slider } from "./Slider";

type TabId = "media" | "mixer" | "settings";

function updateSettings(patch: Partial<AppSettings>) {
  void invoke("update_settings_cmd", { patch });
}

export function Flyout({ snapshot }: { snapshot: UiSnapshot }) {
  const { settings, sessions, audio } = snapshot;
  const copy = getCopy(settings.language);
  const isRtl = settings.language === "ar";
  const [tab, setTab] = useState<TabId>("media");
  const [deviceMenuOpen, setDeviceMenuOpen] = useState(false);
  const [recordingKey, setRecordingKey] = useState<"play_pause" | "mute" | null>(null);
  const [seekDraft, setSeekDraft] = useState<number | null>(null);

  useEffect(() => {
    document.documentElement.lang = settings.language;
  }, [settings.language]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (recordingKey) {
        e.preventDefault();
        e.stopPropagation();
        if (e.code === "Escape") {
          setRecordingKey(null);
          return;
        }
        const combo = shortcutFromKeys(e);
        if (!combo) return;
        if (recordingKey === "play_pause") {
          updateSettings({ hotkey_play_pause: combo });
        } else {
          updateSettings({ hotkey_mute: combo });
        }
        setRecordingKey(null);
        return;
      }

      if (e.code === "Escape") {
        void invoke("close_flyout");
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [recordingKey]);

  const activeSession =
    sessions.find((s) => s.app_id === snapshot.active_app_id) ?? sessions[0] ?? null;
  const defaultDevice = audio.devices.find((d) => d.is_default) ?? audio.devices[0] ?? null;
  const masterPct = Math.round(audio.master_volume * 100);

  const toggleLanguage = () => {
    const next: Language = settings.language === "ar" ? "en" : "ar";
    updateSettings({ language: next });
  };

  return (
    <div
      dir={isRtl ? "rtl" : "ltr"}
      data-theme={settings.theme}
      className="sada-flyout-shell flex h-full w-full flex-col overflow-hidden rounded-2xl border border-white/10 text-[#F4F6FB]"
    >
      {/* Header */}
      <header className="flex items-center justify-between border-b border-white/8 px-4 py-3">
        <div className="flex items-center gap-2.5">
          <SadaLogo size={26} />
          <div>
            <div className="flex items-center gap-1.5">
              <h1 className="text-[14px] font-bold tracking-tight text-white">{copy.appName}</h1>
              <span className="rounded-full bg-[var(--sada-accent-soft)] px-1.5 py-0.5 text-[9.5px] font-semibold text-[var(--sada-accent)]">
                {version}
              </span>
            </div>
            <p className="text-[10.5px] text-white/50">{copy.tagline}</p>
          </div>
        </div>

        <div className="flex items-center gap-1.5">
          <button
            type="button"
            onClick={toggleLanguage}
            className="rounded-lg border border-white/10 bg-white/5 px-2 py-1 text-[11px] font-semibold text-white/80 transition-colors hover:bg-white/10 hover:text-white"
          >
            {settings.language === "ar" ? "EN" : "عربي"}
          </button>
          <button
            type="button"
            aria-label={copy.closeLabel}
            onClick={() => void invoke("close_flyout")}
            className="flex h-7 w-7 items-center justify-center rounded-lg border border-white/10 bg-white/5 text-white/70 transition-colors hover:bg-white/12 hover:text-white"
          >
            <svg width="12" height="12" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.8">
              <path d="M4 4l8 8M12 4l-8 8" strokeLinecap="round" />
            </svg>
          </button>
        </div>
      </header>

      {/* Segmented Navigation */}
      <nav
        role="tablist"
        aria-label={copy.appName}
        className="mx-4 mt-3 grid grid-cols-3 gap-1 rounded-xl border border-white/8 bg-[#0E1118] p-1"
      >
        {(
          [
            ["media", copy.tabMedia],
            ["mixer", copy.tabMixer],
            ["settings", copy.tabSettings],
          ] as [TabId, string][]
        ).map(([id, label]) => {
          const active = tab === id;
          return (
            <button
              key={id}
              type="button"
              role="tab"
              aria-selected={active}
              onClick={() => setTab(id)}
              className={`rounded-lg py-1.5 text-[12px] font-semibold transition-colors ${
                active
                  ? "bg-[var(--sada-accent-soft)] text-[var(--sada-accent)]"
                  : "text-white/60 hover:text-white"
              }`}
            >
              {label}
            </button>
          );
        })}
      </nav>

      {/* Main Content */}
      <main className="sada-scroll flex-1 overflow-y-auto px-4 py-3">
        {tab === "media" && (
          <div className="flex flex-col gap-3">
            {/* Source Switcher Pills */}
            {sessions.length > 0 && (
              <div className="flex flex-wrap items-center gap-1.5">
                <button
                  type="button"
                  onClick={() => void invoke("select_media_session", { appId: null })}
                  className={`rounded-full border px-2.5 py-1 text-[11px] font-medium transition-colors ${
                    settings.preferred_app === null
                      ? "border-[var(--sada-accent)]/50 bg-[var(--sada-accent-soft)] text-[var(--sada-accent)]"
                      : "border-white/10 bg-white/4 text-white/65 hover:text-white"
                  }`}
                >
                  {copy.autoSource}
                </button>
                {sessions.map((s, i) => {
                  const selected = activeSession?.app_id === s.app_id;
                  return (
                    <button
                      key={`${s.app_id}-${i}`}
                      type="button"
                      onClick={() => void invoke("select_media_session", { appId: s.app_id })}
                      className={`flex items-center gap-1.5 rounded-full border px-2.5 py-1 text-[11px] font-medium transition-colors ${
                        selected
                          ? "border-white/25 bg-white/12 text-white"
                          : "border-white/8 bg-white/4 text-white/60 hover:text-white"
                      }`}
                    >
                      <span
                        className="h-2 w-2 rounded-full"
                        style={{ backgroundColor: s.accent_hex }}
                      />
                      <span className="max-w-[96px] truncate">{s.app_name}</span>
                    </button>
                  );
                })}
              </div>
            )}

            {/* Active Media Card */}
            {activeSession ? (
              <section className="rounded-2xl border border-white/10 bg-[#0E1118] p-3.5">
                <div className="flex items-center gap-3.5">
                  <div className="relative h-16 w-16 shrink-0 overflow-hidden rounded-xl border border-white/10 bg-[#151924]">
                    <Artwork id={activeSession.artwork_id} />
                  </div>

                  <div className="min-w-0 flex-1">
                    <span
                      className="inline-flex items-center gap-1 rounded-full px-2 py-0.5 text-[10px] font-semibold"
                      style={{
                        backgroundColor: `${activeSession.accent_hex}22`,
                        color: `color-mix(in srgb, ${activeSession.accent_hex} 55%, white)`,
                      }}
                    >
                      {activeSession.app_name}
                    </span>
                    <h2
                      dir="auto"
                      className={`mt-1 truncate text-[14px] font-bold text-white ${isRtl ? "text-right" : "text-left"}`}
                    >
                      {activeSession.title || activeSession.app_name}
                    </h2>
                    <p
                      dir="auto"
                      className={`truncate text-[11.5px] text-white/55 ${isRtl ? "text-right" : "text-left"}`}
                    >
                      {activeSession.subtitle || activeSession.album || copy.tagline}
                    </p>
                  </div>
                </div>

                {/* Scrubbable Timeline */}
                {activeSession.duration_ms > 0 && (
                  <div dir="ltr" className="mt-3.5">
                    <Slider
                      label={copy.seek}
                      value={Math.min(activeSession.position_ms, activeSession.duration_ms)}
                      max={activeSession.duration_ms}
                      step={1000}
                      disabled={!activeSession.can_seek}
                      valueText={formatMs(seekDraft ?? activeSession.position_ms)}
                      className="w-full"
                      sendOnRelease
                      onDraft={setSeekDraft}
                      onSend={(positionMs) =>
                        invoke("media_action", {
                          action: "seek",
                          appId: activeSession.app_id,
                          positionMs,
                        })
                      }
                    />
                    <div className="tabular-nums mt-1 flex justify-between text-[10.5px] text-white/60">
                      <span>{formatMs(seekDraft ?? activeSession.position_ms)}</span>
                      <span>{formatMs(activeSession.duration_ms)}</span>
                    </div>
                  </div>
                )}

                {/* Transport Controls */}
                <div dir="ltr" className="mt-3 flex items-center justify-center gap-4">
                  <button
                    type="button"
                    aria-label={copy.previous}
                    disabled={!activeSession.can_previous}
                    onClick={() =>
                      void invoke("media_action", {
                        action: "previous",
                        appId: activeSession.app_id,
                      })
                    }
                    className="flex h-9 w-9 items-center justify-center rounded-full border border-white/10 bg-white/5 text-white/80 transition-colors hover:bg-white/12 hover:text-white disabled:pointer-events-none disabled:opacity-35"
                  >
                    <svg width="15" height="15" viewBox="0 0 16 16" fill="currentColor">
                      <path d="M3 3h1.8v10H3V3zm3.2 5l6.8-4.5v9L6.2 8z" />
                    </svg>
                  </button>

                  <button
                    type="button"
                    aria-label={activeSession.is_playing ? copy.pause : copy.play}
                    disabled={!activeSession.can_play_pause}
                    onClick={() =>
                      void invoke("media_action", {
                        action: "play_pause",
                        appId: activeSession.app_id,
                      })
                    }
                    className="flex h-11 w-11 items-center justify-center rounded-full bg-[var(--sada-accent)] text-[#07080C] shadow-sm transition-transform duration-150 hover:scale-105 active:scale-95 disabled:pointer-events-none disabled:opacity-35"
                  >
                    {activeSession.is_playing ? (
                      <svg width="16" height="16" viewBox="0 0 16 16" fill="currentColor">
                        <path d="M4 3h3v10H4V3zm5 0h3v10H9V3z" />
                      </svg>
                    ) : (
                      <svg width="16" height="16" viewBox="0 0 16 16" fill="currentColor">
                        <path d="M4.5 3.2l8.5 4.8-8.5 4.8V3.2z" />
                      </svg>
                    )}
                  </button>

                  <button
                    type="button"
                    aria-label={copy.next}
                    disabled={!activeSession.can_next}
                    onClick={() =>
                      void invoke("media_action", {
                        action: "next",
                        appId: activeSession.app_id,
                      })
                    }
                    className="flex h-9 w-9 items-center justify-center rounded-full border border-white/10 bg-white/5 text-white/80 transition-colors hover:bg-white/12 hover:text-white disabled:pointer-events-none disabled:opacity-35"
                  >
                    <svg width="15" height="15" viewBox="0 0 16 16" fill="currentColor">
                      <path d="M11.2 3H13v10h-1.8V3zM3 3.5L9.8 8 3 12.5v-9z" />
                    </svg>
                  </button>
                </div>
              </section>
            ) : (
              <section className="flex flex-col items-center justify-center rounded-2xl border border-white/8 bg-[#0E1118] px-5 py-8 text-center">
                <SadaLogo size={40} />
                <p className="mt-3 text-[13px] font-semibold text-white/85">{copy.noActiveMedia}</p>
                <p className="mt-1 text-[11.5px] leading-relaxed text-white/60">
                  {copy.noActiveMediaHint}
                </p>
              </section>
            )}

            {/* Quick Master Volume & Output Switcher Strip */}
            <section className="rounded-2xl border border-white/8 bg-[#0E1118] p-3.5">
              <div className="flex items-center justify-between">
                <span className="text-[11.5px] font-semibold text-white/75">{copy.masterOutput}</span>
                <span className="tabular-nums text-[12px] font-bold text-[var(--sada-accent)]">
                  {audio.master_muted ? copy.muted : `${masterPct}%`}
                </span>
              </div>
              <div className="mt-2.5 flex items-center gap-2.5">
                <button
                  type="button"
                  aria-label={audio.master_muted ? copy.unmute : copy.mute}
                  onClick={() => void invoke("set_master_mute_cmd", { muted: !audio.master_muted })}
                  className={`flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border transition-colors ${
                    audio.master_muted
                      ? "border-rose-500/40 bg-rose-500/15 text-rose-300"
                      : "border-white/10 bg-white/5 text-white/80 hover:bg-white/10"
                  }`}
                >
                  <svg width="14" height="14" viewBox="0 0 16 16" fill="currentColor">
                    {audio.master_muted ? (
                      <path d="M8 2.5L4.5 5.5H2v5h2.5L8 13.5v-11zm3.2 3.1L12.6 7 14 5.6l1.1 1.1L13.7 8l1.4 1.3-1.1 1.1-1.4-1.4-1.4 1.4-1.1-1.1L11.5 8l-1.4-1.3 1.1-1.1z" />
                    ) : (
                      <path d="M8 2.5L4.5 5.5H2v5h2.5L8 13.5v-11zm2.8 2.2a4.8 4.8 0 010 6.6l-1.1-1.1a3.3 3.3 0 000-4.4l1.1-1.1z" />
                    )}
                  </svg>
                </button>
                <Slider
                  label={copy.masterOutput}
                  value={masterPct}
                  max={100}
                  disabled={!defaultDevice}
                  valueText={`${masterPct}%`}
                  className="min-w-0 flex-1"
                  onSend={(v) => invoke("set_master_volume_cmd", { volume: v / 100 })}
                />
              </div>

              {/* 1-Click Output Device Switcher (Zero raw <select>) */}
              {audio.devices.length > 0 && (
                <div className="relative mt-3">
                  <button
                    type="button"
                    aria-label={`${copy.outputDevice}: ${defaultDevice?.name ?? ""}`}
                    aria-expanded={deviceMenuOpen}
                    onClick={() => setDeviceMenuOpen((v) => !v)}
                    className="flex w-full items-center justify-between rounded-xl border border-white/10 bg-[#151924] px-3 py-2 text-[11.5px] text-white/85 transition-colors hover:border-white/20"
                  >
                    <span className="truncate">{defaultDevice?.name}</span>
                    <svg
                      width="12"
                      height="12"
                      viewBox="0 0 16 16"
                      fill="none"
                      stroke="currentColor"
                      strokeWidth="1.8"
                      className={`shrink-0 transition-transform ${deviceMenuOpen ? "rotate-180" : ""}`}
                    >
                      <path d="M4 6l4 4 4-4" strokeLinecap="round" strokeLinejoin="round" />
                    </svg>
                  </button>
                  {deviceMenuOpen && (
                    <div className="mt-1.5 flex flex-col gap-1 rounded-xl border border-white/10 bg-[#111520] p-1">
                      {audio.devices.map((dev) => (
                        <button
                          key={dev.id}
                          type="button"
                          aria-pressed={dev.is_default}
                          onClick={() => {
                            setDeviceMenuOpen(false);
                            void invoke("set_output_device_cmd", { deviceId: dev.id });
                          }}
                          className={`flex items-center justify-between rounded-lg px-2.5 py-1.5 text-start text-[11.5px] transition-colors ${
                            dev.is_default
                              ? "bg-[var(--sada-accent-soft)] font-semibold text-[var(--sada-accent)]"
                              : "text-white/75 hover:bg-white/8 hover:text-white"
                          }`}
                        >
                          <span className="truncate">{dev.name}</span>
                          {dev.is_default && <span className="text-[10px]">●</span>}
                        </button>
                      ))}
                    </div>
                  )}
                </div>
              )}
            </section>
          </div>
        )}

        {tab === "mixer" && (
          <div className="flex flex-col gap-2.5">
            <div className="flex items-center justify-between px-1">
              <h2 className="text-[12px] font-semibold text-white/75">{copy.appMixer}</h2>
              <span className="tabular-nums text-[11px] text-white/60">
                {audio.app_sessions.length}
              </span>
            </div>

            {audio.app_sessions.length === 0 ? (
              <div className="rounded-2xl border border-white/8 bg-[#0E1118] px-4 py-8 text-center text-[12px] text-white/50">
                {copy.noAudioApps}
              </div>
            ) : (
              audio.app_sessions.map((app) => {
                const pct = Math.round(app.volume * 100);
                return (
                  <div
                    key={app.pid}
                    className="rounded-xl border border-white/8 bg-[#0E1118] px-3 py-2.5"
                  >
                    <div className="flex items-center justify-between gap-2">
                      <div className="flex min-w-0 items-center gap-2">
                        <span className="flex h-6 w-6 shrink-0 items-center justify-center rounded-md bg-white/8 text-[11px] font-bold text-[var(--sada-accent)]">
                          {app.name.slice(0, 1).toUpperCase()}
                        </span>
                        <span className="truncate text-[12.5px] font-medium text-white/90">
                          {app.name}
                        </span>
                      </div>
                      <span className="tabular-nums text-[11.5px] font-semibold text-white/65">
                        {app.muted ? copy.muted : `${pct}%`}
                      </span>
                    </div>

                    <div className="mt-2 flex items-center gap-2.5">
                      <button
                        type="button"
                        aria-label={`${app.muted ? copy.unmute : copy.mute} ${app.name}`}
                        onClick={() =>
                          void invoke("set_app_mute_cmd", { pid: app.pid, muted: !app.muted })
                        }
                        className={`flex h-7 w-7 shrink-0 items-center justify-center rounded-lg border text-[11px] transition-colors ${
                          app.muted
                            ? "border-rose-500/40 bg-rose-500/15 text-rose-300"
                            : "border-white/10 bg-white/5 text-white/75 hover:bg-white/10"
                        }`}
                      >
                        <svg width="12" height="12" viewBox="0 0 16 16" fill="currentColor">
                          {app.muted ? (
                            <path d="M8 2.5L4.5 5.5H2v5h2.5L8 13.5v-11zm3.2 3.1L12.6 7 14 5.6l1.1 1.1L13.7 8l1.4 1.3-1.1 1.1-1.4-1.4-1.4 1.4-1.1-1.1L11.5 8l-1.4-1.3 1.1-1.1z" />
                          ) : (
                            <path d="M8 2.5L4.5 5.5H2v5h2.5L8 13.5v-11zm2.8 2.2a4.8 4.8 0 010 6.6l-1.1-1.1a3.3 3.3 0 000-4.4l1.1-1.1z" />
                          )}
                        </svg>
                      </button>
                      <Slider
                        label={app.name}
                        value={pct}
                        max={100}
                        valueText={`${pct}%`}
                        className="min-w-0 flex-1"
                        onSend={(v) => invoke("set_app_volume_cmd", { pid: app.pid, volume: v / 100 })}
                      />
                    </div>
                  </div>
                );
              })
            )}
          </div>
        )}

        {tab === "settings" && (
          <div className="flex flex-col gap-3">
            {/* Theme Selector */}
            <section className="rounded-xl border border-white/8 bg-[#0E1118] p-3">
              <div className="text-[11.5px] font-semibold text-white/75">{copy.themeLabel}</div>
              <div className="mt-2 grid grid-cols-3 gap-1.5">
                {(["obsidian", "slate", "emerald"] as ThemeId[]).map((t) => (
                  <button
                    key={t}
                    type="button"
                    aria-pressed={settings.theme === t}
                    onClick={() => updateSettings({ theme: t })}
                    className={`rounded-lg border px-2 py-1.5 text-[11px] font-medium transition-colors ${
                      settings.theme === t
                        ? "border-[var(--sada-accent)] bg-[var(--sada-accent-soft)] text-[var(--sada-accent)]"
                        : "border-white/10 bg-white/4 text-white/70 hover:text-white"
                    }`}
                  >
                    {copy.themes[t]}
                  </button>
                ))}
              </div>
            </section>

            {/* Toggles */}
            <section className="flex flex-col divide-y divide-white/8 rounded-xl border border-white/8 bg-[#0E1118]">
              <ToggleRow
                label={copy.taskbarWidgetLabel}
                checked={settings.show_taskbar_bar}
                onChange={(v) => updateSettings({ show_taskbar_bar: v })}
              />
              <ToggleRow
                label={copy.hideFullscreenLabel}
                checked={settings.hide_in_fullscreen}
                onChange={(v) => updateSettings({ hide_in_fullscreen: v })}
              />
              <ToggleRow
                label={copy.launchStartupLabel}
                checked={settings.launch_on_startup}
                onChange={(v) => updateSettings({ launch_on_startup: v })}
              />
            </section>

            {/* Hotkeys */}
            <section className="flex flex-col gap-2 rounded-xl border border-white/8 bg-[#0E1118] p-3">
              <HotkeyRow
                label={copy.hotkeyPlayPause}
                value={recordingKey === "play_pause" ? copy.pressShortcut : settings.hotkey_play_pause || "—"}
                error={snapshot.hotkey_errors.play_pause ? copy.hotkeyTaken : null}
                onRecord={() => setRecordingKey("play_pause")}
              />
              <HotkeyRow
                label={copy.hotkeyMute}
                value={recordingKey === "mute" ? copy.pressShortcut : settings.hotkey_mute || "—"}
                error={snapshot.hotkey_errors.mute ? copy.hotkeyTaken : null}
                onRecord={() => setRecordingKey("mute")}
              />
            </section>

            <button
              type="button"
              onClick={() => void invoke("reset_bar_position")}
              className="rounded-xl border border-white/10 bg-white/5 py-2 text-[12px] font-semibold text-white/80 transition-colors hover:bg-white/10 hover:text-white"
            >
              {copy.resetWidgetPos}
            </button>
          </div>
        )}
      </main>
    </div>
  );
}

/** Artwork can be megabytes, so it is fetched once per picture instead of with every snapshot. */
function Artwork({ id }: { id: number | null }) {
  const [art, setArt] = useState<{ id: number; src: string | null } | null>(null);

  useEffect(() => {
    if (id === null) return;
    let live = true;
    invoke<string | null>("get_artwork", { id }).then(
      (src) => live && setArt({ id, src }),
      () => undefined,
    );
    return () => {
      live = false;
    };
  }, [id]);

  const src = art && art.id === id ? art.src : null;
  if (src) {
    return (
      <img
        src={src}
        alt=""
        onError={() => setArt({ id: art!.id, src: null })}
        className="h-full w-full object-cover"
      />
    );
  }
  return (
    <div className="flex h-full w-full items-center justify-center">
      <SadaLogo size={34} />
    </div>
  );
}

function HotkeyRow({
  label,
  value,
  error,
  onRecord,
}: {
  label: string;
  value: string;
  error: string | null;
  onRecord: () => void;
}) {
  return (
    <div>
      <div className="flex items-center justify-between gap-2">
        <span className="text-[11.5px] text-white/75">{label}</span>
        <button
          type="button"
          aria-label={`${label}: ${value}`}
          onClick={onRecord}
          className="tabular-nums rounded-lg border border-white/12 bg-[#151924] px-2.5 py-1 text-[11px] font-semibold text-[var(--sada-accent)]"
        >
          <bdi>{value}</bdi>
        </button>
      </div>
      {error && (
        <p role="alert" className="mt-1 text-[10.5px] text-rose-300">
          {error}
        </p>
      )}
    </div>
  );
}

function ToggleRow({
  label,
  checked,
  onChange,
}: {
  label: string;
  checked: boolean;
  onChange: (next: boolean) => void;
}) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      onClick={() => onChange(!checked)}
      className="flex w-full items-center justify-between px-3 py-2.5 text-start transition-colors hover:bg-white/4"
    >
      <span className="text-[12px] font-medium text-white/85">{label}</span>
      <span
        className={`relative h-5 w-9 rounded-full transition-colors ${
          checked ? "bg-[var(--sada-accent)]" : "bg-white/15"
        }`}
      >
        <span
          className={`absolute top-0.5 h-4 w-4 rounded-full bg-[#07080C] transition-transform ${
            checked ? "ltr:translate-x-4 rtl:-translate-x-4 ltr:left-0.5 rtl:right-0.5" : "ltr:left-0.5 rtl:right-0.5"
          }`}
        />
      </span>
    </button>
  );
}
