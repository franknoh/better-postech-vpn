import { ACCENT, INNER_ARCH, INNER_OPACITY, INNER_STROKE, OUTER_ARCH, OUTER_STROKE } from "./geometry.js";
import { cn } from "../lib/utils";

/** The application mark on its accent tile. Decorative by default. */
export function AppIcon({ size = 20, className, title }: { size?: number; className?: string; title?: string }) {
  return (
    <svg
      viewBox="100 100 824 824"
      width={size}
      height={size}
      className={cn("shrink-0", className)}
      role={title ? "img" : undefined}
      aria-hidden={title ? undefined : true}
    >
      {title ? <title>{title}</title> : null}
      <rect x="100" y="100" width="824" height="824" rx="196" fill={ACCENT} />
      <g fill="none" stroke="#fff" strokeLinecap="round">
        <path d={OUTER_ARCH} strokeWidth={OUTER_STROKE} />
        <path d={INNER_ARCH} strokeWidth={INNER_STROKE} strokeOpacity={INNER_OPACITY} />
      </g>
    </svg>
  );
}

/** The bare glyph in the current text color. */
export function AppGlyph({ size = 16, className }: { size?: number; className?: string }) {
  return (
    <svg viewBox="260 248 504 528" width={size} height={size} className={cn("shrink-0", className)} aria-hidden>
      <g fill="none" stroke="currentColor" strokeLinecap="round">
        <path d={OUTER_ARCH} strokeWidth={OUTER_STROKE} />
        <path d={INNER_ARCH} strokeWidth={INNER_STROKE} strokeOpacity={INNER_OPACITY} />
      </g>
    </svg>
  );
}
