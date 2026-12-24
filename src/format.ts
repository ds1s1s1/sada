/** 83000 -> "1:23", and "2:05:03" once a video or lecture passes an hour. */
export function formatMs(ms: number): string {
  const total = Math.max(0, Math.floor(ms / 1000));
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = String(total % 60).padStart(2, "0");
  return h > 0 ? `${h}:${String(m).padStart(2, "0")}:${s}` : `${m}:${s}`;
}

function keyName(code: string): string | null {
  if (/^Key[A-Z]$/.test(code)) return code.slice(3);
  if (/^Digit\d$/.test(code)) return code.slice(5);
  if (code === "Space" || /^F\d{1,2}$/.test(code)) return code;
  if (/^Arrow(Up|Down|Left|Right)$/.test(code)) return code.slice(5);
  return null;
}

type Keys = Pick<KeyboardEvent, "code" | "ctrlKey" | "altKey" | "shiftKey">;

/** Shortcut text for a key press, or null when it would not make a safe global shortcut. */
export function shortcutFromKeys(e: Keys): string | null {
  const key = keyName(e.code);
  if (!key) return null;
  // Shift alone with a letter would swallow normal typing in every app.
  if (!e.ctrlKey && !e.altKey && !(e.shiftKey && /^F\d/.test(key))) return null;
  return [e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && "Shift", key]
    .filter(Boolean)
    .join("+");
}
