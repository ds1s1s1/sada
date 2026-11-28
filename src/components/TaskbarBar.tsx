import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { getCopy } from "../i18n";
import type { UiSnapshot } from "../types";
import { SadaLogo } from "./SadaLogo";

export function TaskbarBar({ snapshot }: { snapshot: UiSnapshot }) {
  const copy = getCopy(snapshot.settings.language);
  const isRtl = snapshot.settings.language === "ar";
  const activeSession =
    snapshot.sessions.find((s) => s.app_id === snapshot.active_app_id) ??
    snapshot.sessions[0] ??
    null;

  const [volToast, setVolToast] = useState<number | null>(null);
  const volTimerRef = useRef<number | null>(null);
  const dragRef = useRef<{ active: boolean; lastX: number; moved: boolean }>({
    active: false,
    lastX: 0,
    moved: false,
  });

  useEffect(() => {
    const onMove = (e: MouseEvent) => {
      if (!dragRef.current.active) return;
      const dx = Math.round(e.screenX - dragRef.current.lastX);
      if (Math.abs(dx) >= 2) {
        dragRef.current.moved = true;
        dragRef.current.lastX = e.screenX;
        void invoke("move_bar_by", { deltaX: dx });
      }
    };
    const onUp = () => {
      if (!dragRef.current.active) return;
      const wasMoved = dragRef.current.moved;
      dragRef.current.active = false;
      dragRef.current.moved = false;
      if (wasMoved) {
        void invoke("commit_bar_offset");
      } else {
        void invoke("open_flyout");
      }
    };
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
    return () => {
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
    };
  }, []);

  const handleMouseDown = (e: React.MouseEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    if (e.detail >= 2) {
      dragRef.current.active = false;
      dragRef.current.moved = false;
      void invoke("reset_bar_position");
      return;
    }
    dragRef.current = { active: true, lastX: e.screenX, moved: false };
  };

  const handleWheel = (e: React.WheelEvent<HTMLDivElement>) => {
    e.preventDefault();
    const step = e.deltaY < 0 ? 0.04 : -0.04;
    const next = Math.min(1, Math.max(0, snapshot.audio.master_volume + step));
    setVolToast(Math.round(next * 100));
    if (volTimerRef.current) window.clearTimeout(volTimerRef.current);
    volTimerRef.current = window.setTimeout(() => setVolToast(null), 1100);
    void invoke("set_master_volume_cmd", { volume: next });
  };

  const stopBtn = (e: React.MouseEvent) => e.stopPropagation();

  const peak = snapshot.audio.master_muted ? 0 : snapshot.audio.master_peak;
  const bars = [
    Math.max(0.22, Math.min(1, peak * 1.15)),
    Math.max(0.22, Math.min(1, peak * 1.55)),
    Math.max(0.22, Math.min(1, peak * 0.95)),
    Math.max(0.22, Math.min(1, peak * 1.35)),
  ];

  const displayTitle = activeSession
    ? activeSession.title || activeSession.app_name
    : copy.ready;
  const isLong = displayTitle.length > 20;
  const accent = activeSession?.accent_hex ?? "var(--sada-accent)";

  return (
    <div
      dir={isRtl ? "rtl" : "ltr"}
      data-theme={snapshot.settings.theme}
      onMouseDown={handleMouseDown}
      onWheel={handleWheel}
      title={`${copy.appName} — ${displayTitle}`}
      className="group flex h-[34px] w-[248px] cursor-pointer items-center justify-between gap-2 rounded-full border border-transparent bg-transparent px-2.5 transition-colors duration-150 hover:border-white/12 hover:bg-[#0B0E15]/82"
    >
      {/* Left: Geometric mark + live 4-bar audio meter */}
      <div className="flex items-center gap-1.5 shrink-0">
        <SadaLogo size={18} />
        <div className="flex h-3.5 items-end gap-[2px]" aria-hidden="true">
          {bars.map((scale, idx) => (
            <span
              key={idx}
              style={{
                transform: `scaleY(${activeSession?.is_playing || peak > 0.02 ? scale : 0.25})`,
                backgroundColor: accent,
              }}
              className="h-3.5 w-[2.5px] origin-bottom rounded-full transition-transform duration-100 will-change-transform"
            />
          ))}
        </div>
      </div>

      {/* Center: Title or transient volume pill */}
      <div className="min-w-0 flex-1 overflow-hidden">
        {volToast !== null ? (
          <div className="flex items-center justify-center">
            <span className="tabular-nums rounded-full bg-white/10 px-2 py-0.5 text-[11px] font-semibold text-white">
              {volToast}%
            </span>
          </div>
        ) : (
          <div className="overflow-hidden whitespace-nowrap text-[11.5px] font-medium text-white/90">
            <span className={isLong ? "sada-marquee-active" : "truncate block"}>
              {displayTitle}
            </span>
          </div>
        )}
      </div>

      {/* Right: Compact transport controls */}
      <div
        onMouseDown={stopBtn}
        className="flex shrink-0 items-center gap-0.5 opacity-80 transition-opacity duration-150 group-hover:opacity-100"
      >
        <button
          type="button"
          aria-label={copy.previous}
          onClick={(e) => {
            e.stopPropagation();
            void invoke("media_action", { action: "previous", appId: activeSession?.app_id ?? null });
          }}
          className="flex h-6 w-6 items-center justify-center rounded-full text-white/75 transition-colors hover:bg-white/12 hover:text-white"
        >
          <svg width="11" height="11" viewBox="0 0 16 16" fill="currentColor">
            <path d="M3 3h1.8v10H3V3zm3.2 5l6.8-4.5v9L6.2 8z" />
          </svg>
        </button>

        <button
          type="button"
          aria-label={activeSession?.is_playing ? copy.pause : copy.play}
          onClick={(e) => {
            e.stopPropagation();
            void invoke("media_action", { action: "play_pause", appId: activeSession?.app_id ?? null });
          }}
          className="flex h-6 w-6 items-center justify-center rounded-full bg-white/10 text-white transition-colors hover:bg-white/20"
        >
          {activeSession?.is_playing ? (
            <svg width="11" height="11" viewBox="0 0 16 16" fill="currentColor">
              <path d="M4 3h3v10H4V3zm5 0h3v10H9V3z" />
            </svg>
          ) : (
            <svg width="11" height="11" viewBox="0 0 16 16" fill="currentColor">
              <path d="M4.5 3.2l8.5 4.8-8.5 4.8V3.2z" />
            </svg>
          )}
        </button>

        <button
          type="button"
          aria-label={copy.next}
          onClick={(e) => {
            e.stopPropagation();
            void invoke("media_action", { action: "next", appId: activeSession?.app_id ?? null });
          }}
          className="flex h-6 w-6 items-center justify-center rounded-full text-white/75 transition-colors hover:bg-white/12 hover:text-white"
        >
          <svg width="11" height="11" viewBox="0 0 16 16" fill="currentColor">
            <path d="M11.2 3H13v10h-1.8V3zM3 3.5L9.8 8 3 12.5v-9z" />
          </svg>
        </button>
      </div>
    </div>
  );
}
