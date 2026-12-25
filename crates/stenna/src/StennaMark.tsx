/**
 * Stenna's bare mark for in-app chrome: neutral book pages in the theme's ink
 * colour and waveform bars in the active theme's accent colour.
 */
export function StennaMark({ className, label }: { className?: string; label?: string }) {
  return (
    <svg
      className={className}
      viewBox="0 0 64 64"
      role={label ? "img" : undefined}
      aria-label={label}
      aria-hidden={label ? undefined : true}
    >
      <path
        fill="var(--text-normal, currentColor)"
        d="M10.5 33.4C10.5 31.95 11.98 31.02 13.28 31.64L28.88 39.04C29.56 39.36 30 40.05 30 40.8V50.6C30 52.05 28.52 52.98 27.22 52.36L11.62 44.96C10.94 44.64 10.5 43.95 10.5 43.2V33.4Z"
      />
      <path
        fill="var(--text-normal, currentColor)"
        d="M53.5 33.4C53.5 31.95 52.02 31.02 50.72 31.64L35.12 39.04C34.44 39.36 34 40.05 34 40.8V50.6C34 52.05 35.48 52.98 36.78 52.36L52.38 44.96C53.06 44.64 53.5 43.95 53.5 43.2V33.4Z"
      />
      <path
        fill="var(--text-accent, currentColor)"
        d="M19.75 17.5A3.25 3.25 0 0 1 23 20.75V27.25A3.25 3.25 0 0 1 19.75 30.5A3.25 3.25 0 0 1 16.5 27.25V20.75A3.25 3.25 0 0 1 19.75 17.5Z"
      />
      <path
        fill="var(--text-accent, currentColor)"
        d="M32 11A3.5 3.5 0 0 1 35.5 14.5V31.5A3.5 3.5 0 0 1 32 35A3.5 3.5 0 0 1 28.5 31.5V14.5A3.5 3.5 0 0 1 32 11Z"
      />
      <path
        fill="var(--text-accent, currentColor)"
        d="M44.25 17.5A3.25 3.25 0 0 1 47.5 20.75V27.25A3.25 3.25 0 0 1 44.25 30.5A3.25 3.25 0 0 1 41 27.25V20.75A3.25 3.25 0 0 1 44.25 17.5Z"
      />
    </svg>
  );
}
