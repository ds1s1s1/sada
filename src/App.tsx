import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { Flyout } from "./components/Flyout";
import { TaskbarBar } from "./components/TaskbarBar";
import type { UiSnapshot } from "./types";

const FALLBACK_SNAPSHOT: UiSnapshot = {
  settings: {
    language: "en",
    theme: "obsidian",
    show_taskbar_bar: true,
    bar_offset_x: null,
    hide_in_fullscreen: true,
    preferred_app: null,
    hotkey_play_pause: "Ctrl+Alt+Space",
    hotkey_mute: "Ctrl+Alt+M",
    launch_on_startup: false,
  },
  sessions: [],
  active_app_id: null,
  audio: {
    master_volume: 1,
    master_muted: false,
    master_peak: 0,
    devices: [],
    app_sessions: [],
  },
  is_rtl_taskbar: false,
};

export function App() {
  const [snapshot, setSnapshot] = useState<UiSnapshot>(FALLBACK_SNAPSHOT);
  const view = new URLSearchParams(window.location.search).get("view") ?? "flyout";

  useEffect(() => {
    let active = true;
    void invoke<UiSnapshot>("get_state").then((snap) => {
      if (active) setSnapshot(snap);
    });
    const unlistenPromise = listen<UiSnapshot>("sada://state", (event) => {
      if (active) setSnapshot(event.payload);
    });
    return () => {
      active = false;
      void unlistenPromise.then((u) => u());
    };
  }, []);

  if (view === "bar") {
    return <TaskbarBar snapshot={snapshot} />;
  }
  return <Flyout snapshot={snapshot} />;
}
