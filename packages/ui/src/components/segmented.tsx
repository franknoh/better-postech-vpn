import * as React from "react";
import { ToggleGroup } from "radix-ui";
import { cn } from "../lib/utils";

export interface SegmentedOption<T extends string> {
  value: T;
  label: React.ReactNode;
  disabled?: boolean;
}

export interface SegmentedProps<T extends string> {
  value: T;
  onValueChange: (value: T) => void;
  options: SegmentedOption<T>[];
  className?: string;
  size?: "sm" | "default";
  "aria-label"?: string;
}

/** Compact segmented control (single selection). */
export function Segmented<T extends string>({ value, onValueChange, options, className, size = "default", ...rest }: SegmentedProps<T>) {
  return (
    <ToggleGroup.Root
      type="single"
      value={value}
      onValueChange={(v) => v && onValueChange(v as T)}
      className={cn("inline-flex items-center gap-0.5 rounded-sm bg-surface-2 p-0.5", className)}
      aria-label={rest["aria-label"]}
    >
      {options.map((o) => (
        <ToggleGroup.Item
          key={o.value}
          value={o.value}
          disabled={o.disabled}
          className={cn(
            "inline-flex flex-1 items-center justify-center gap-1 rounded-[5px] font-medium whitespace-nowrap text-muted-foreground transition-[background-color,color,box-shadow] duration-150",
            "hover:text-foreground data-[state=on]:bg-surface data-[state=on]:text-foreground data-[state=on]:shadow-sm dark:data-[state=on]:bg-surface-3",
            "focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-ring disabled:opacity-50",
            size === "sm" ? "h-6 px-2 text-xs" : "h-7 px-3 text-xs",
          )}
        >
          {o.label}
        </ToggleGroup.Item>
      ))}
    </ToggleGroup.Root>
  );
}
