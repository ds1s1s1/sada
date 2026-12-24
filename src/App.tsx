import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { Flyout } from "./components/Flyout";
import type { UiSnapshot } from "./types";

export function App() {
  const [snapshot, setSnapshot] = useState<UiSnapshot | null>(null);

  useEffect(() => {
    let active = true;
    const show = (snap: UiSnapshot) => {
      if (active) setSnapshot(snap);
    };
    void invoke<UiSnapshot>("get_state").then(show);
    const unlistenPromise = listen<UiSnapshot>("sada://state", (event) => show(event.payload));
    return () => {
      active = false;
      void unlistenPromise.then((u) => u());
    };
  }, []);

  // Language and theme are not known yet, so show the bare shell rather than the wrong language.
  if (!snapshot) {
    return <div className="sada-flyout-shell h-full w-full rounded-2xl" />;
  }
  return <Flyout snapshot={snapshot} />;
}
