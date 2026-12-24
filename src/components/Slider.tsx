import { useRef, useState } from "react";

interface SliderProps {
  label: string;
  value: number;
  max: number;
  step?: number;
  disabled?: boolean;
  valueText?: string;
  className?: string;
  /** Send only when the thumb is let go, for actions that are heavy to repeat, like seeking. */
  sendOnRelease?: boolean;
  onDraft?: (value: number | null) => void;
  onSend: (value: number) => Promise<unknown>;
}

/**
 * Range input that follows the pointer at once. Snapshots from the backend arrive late, so the
 * dragged value wins until shortly after release, and only the newest value is sent.
 */
export function Slider({
  label,
  value,
  max,
  step = 1,
  disabled,
  valueText,
  className = "",
  sendOnRelease = false,
  onDraft,
  onSend,
}: SliderProps) {
  const [draft, setDraft] = useState<number | null>(null);
  const latest = useRef<number | null>(null);
  const sending = useRef(false);
  const dirty = useRef(false);
  const settle = useRef<number | undefined>(undefined);

  const show = (v: number | null) => {
    setDraft(v);
    onDraft?.(v);
  };

  const send = async (v: number) => {
    latest.current = v;
    if (sending.current) return;
    sending.current = true;
    while (latest.current !== null) {
      const next = latest.current;
      latest.current = null;
      await onSend(next).catch(() => undefined);
    }
    sending.current = false;
  };

  const release = () => {
    if (!dirty.current || draft === null) return;
    dirty.current = false;
    if (sendOnRelease) void send(draft);
    window.clearTimeout(settle.current);
    settle.current = window.setTimeout(() => show(null), 500);
  };

  return (
    <input
      type="range"
      aria-label={label}
      aria-valuetext={valueText}
      min={0}
      max={max}
      step={step}
      value={draft ?? value}
      disabled={disabled}
      onChange={(e) => {
        const v = Number(e.target.value);
        dirty.current = true;
        window.clearTimeout(settle.current);
        show(v);
        if (!sendOnRelease) void send(v);
      }}
      onPointerUp={release}
      onKeyUp={release}
      onBlur={release}
      className={`sada-slider ${className}`}
    />
  );
}
