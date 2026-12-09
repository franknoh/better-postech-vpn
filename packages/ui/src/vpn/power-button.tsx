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
 * The primary connection control: a 90px circular button.
 * The connected state is the only gradient surface in the design system.
 */
export function PowerButton({ state, cancellable = false, className, ...props }: PowerButtonProps) {
  const busy = state === "busy" || state === "stopping";
  return (
    <button
      type="button"
      data-state={state}
      className={cn(
        "group relative isolate inline-flex size-[90px] shrink-0 items-center justify-center rounded-full border outline-none select-none",
        "transition-[background-color,border-color,box-shadow,transform,color] duration-[160ms] ease-out-soft active:scale-[0.97]",
        "focus-visible:ring-[3px] focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-background",
        state === "off" &&
          "border-border-strong bg-surface text-muted-foreground shadow-sm hover:border-accent/45 hover:bg-accent-subtle/60 hover:text-accent-text dark:border-border-strong dark:bg-surface-2",
        state === "busy" && "border-accent/25 bg-[color-mix(in_srgb,var(--accent)_12%,var(--surface))] text-accent-text",
        state === "stopping" && "border-border-strong bg-surface-2 text-muted-foreground",
        state === "on" &&
          "border-transparent text-white shadow-[0_6px_18px_rgba(166,25,85,0.20),inset_0_1px_0_rgba(255,255,255,0.16)] hover:shadow-[0_7px_20px_rgba(166,25,85,0.26),inset_0_1px_0_rgba(255,255,255,0.16)] dark:shadow-[0_6px_20px_rgba(166,25,85,0.32),inset_0_1px_0_rgba(255,255,255,0.14)]",
        className,
      )}
      {...props}
    >
      {/* Gradient layer fades in so the state change is not abrupt. */}
      <span
        aria-hidden
        className={cn(
          "absolute inset-0 -z-10 rounded-full bg-[linear-gradient(145deg,#C33770_0%,#A61955_52%,#831341_100%)] transition-opacity duration-[160ms]",
          state === "on" ? "opacity-100" : "opacity-0",
        )}
      />
      {busy && (
        <svg aria-hidden viewBox="0 0 92 92" className="pointer-events-none absolute -inset-px size-[calc(100%+2px)] animate-power-spin">
          <circle
            cx="46"
            cy="46"
            r="45"
            fill="none"
            stroke="currentColor"
            strokeWidth="2"
            strokeLinecap="round"
            strokeDasharray="56 227"
            className={state === "busy" ? "text-accent" : "text-faint-foreground"}
          />
        </svg>
      )}
      <Power
        className={cn("size-[30px] transition-[opacity,transform] duration-[160ms]", busy && cancellable && "group-hover:scale-90 group-hover:opacity-0")}
        strokeWidth={2.1}
        aria-hidden
      />
      {busy && cancellable && (
        <X aria-hidden className="absolute size-[26px] scale-90 opacity-0 transition-[opacity,transform] duration-[160ms] group-hover:scale-100 group-hover:opacity-100" strokeWidth={2.1} />
      )}
    </button>
  );
}
