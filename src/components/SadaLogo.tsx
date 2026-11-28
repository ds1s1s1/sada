export function SadaLogo({ size = 20 }: { size?: number }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 256 256"
      fill="none"
      aria-hidden="true"
      className="shrink-0"
    >
      <rect
        x="12"
        y="12"
        width="232"
        height="232"
        rx="56"
        fill="#0D1017"
        stroke="var(--sada-accent)"
        strokeOpacity="0.32"
        strokeWidth="6"
      />
      <circle
        cx="128"
        cy="128"
        r="76"
        stroke="var(--sada-accent)"
        strokeOpacity="0.28"
        strokeWidth="6"
      />
      <rect x="74" y="106" width="14" height="44" rx="7" fill="var(--sada-accent)" fillOpacity="0.72" />
      <rect x="98" y="84" width="14" height="88" rx="7" fill="var(--sada-accent)" fillOpacity="0.9" />
      <rect x="121" y="64" width="14" height="128" rx="7" fill="var(--sada-accent)" />
      <rect x="144" y="84" width="14" height="88" rx="7" fill="var(--sada-accent)" fillOpacity="0.9" />
      <rect x="168" y="106" width="14" height="44" rx="7" fill="var(--sada-accent)" fillOpacity="0.72" />
    </svg>
  );
}
