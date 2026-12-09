import * as React from "react";
import { Power, X } from "lucide-react";
import { cn } from "../lib/utils";

export type PowerState = "off" | "busy" | "on" | "stopping";

export interface PowerButtonProps extends Omit<React.ComponentProps<"button">, "children"> {
  state: PowerState;
  /** Show a cancel affordance on hover while busy. */
  cancellable?: boolean;
}

/**
 * The primary connection control: a 90px circular button. Flat in every
 * state; when connected the ring and icon take the accent colour and a soft
 * glow marks the active tunnel.
 */
export function PowerButton({ state, cancellable = false, className, ...props }: PowerButtonProps) {
  const busy = state === "busy" || state === "stopping";
  return (
    <button
      type="button"
      data-state={state}
      className={cn(
        "group relative isolate inline-flex size-[90px] shrink-0 items-center justify-center rounded-full border outline-none select-none",
        "transition-[background-color,border-color,box-shadow,transform,color] duration-[220ms] ease-out-soft active:scale-[0.97]",
        "focus-visible:ring-[3px] focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-background",
        state === "off" &&
          "border-border-strong bg-surface text-muted-foreground shadow-sm hover:border-accent/40 hover:text-accent-text dark:bg-surface-2",
        state === "busy" && "border-accent/25 bg-surface text-accent-text/80 dark:bg-surface-2",
        state === "stopping" && "border-border-strong bg-surface text-faint-foreground dark:bg-surface-2",
        state === "on" && [
          "border-accent/70 bg-[color-mix(in_srgb,var(--accent)_4%,var(--surface))] text-accent-text",
          "shadow-[0_0_0_4px_rgb(166_25_85/0.07),0_4px_22px_rgb(166_25_85/0.22)]",
          "hover:shadow-[0_0_0_4px_rgb(166_25_85/0.10),0_4px_26px_rgb(166_25_85/0.28)]",
          "dark:border-accent-text/60 dark:bg-[color-mix(in_srgb,var(--accent)_10%,var(--surface))]",
          "dark:shadow-[0_0_0_4px_rgb(228_123_168/0.08),0_0_26px_rgb(228_123_168/0.20)]",
          "dark:hover:shadow-[0_0_0_4px_rgb(228_123_168/0.11),0_0_30px_rgb(228_123_168/0.26)]",
        ],
        className,
      )}
      {...props}
    >
      {busy && (
        <svg aria-hidden viewBox="0 0 92 92" className="pointer-events-none absolute -inset-px size-[calc(100%+2px)] animate-power-spin">
          <circle
            cx="46"
            cy="46"
            r="45.25"
            fill="none"
            stroke="currentColor"
            strokeWidth="1.5"
            strokeLinecap="round"
            strokeDasharray="48 236"
            className={state === "busy" ? "text-accent-text" : "text-faint-foreground"}
          />
        </svg>
      )}
      <Power
        className={cn("size-[28px] transition-[opacity,transform] duration-[160ms]", busy && cancellable && "group-hover:scale-90 group-hover:opacity-0")}
        strokeWidth={2}
        aria-hidden
      />
      {busy && cancellable && (
        <X aria-hidden className="absolute size-[24px] scale-90 opacity-0 transition-[opacity,transform] duration-[160ms] group-hover:scale-100 group-hover:opacity-100" strokeWidth={2} />
      )}
    </button>
  );
}
