import * as React from "react";
import { cn } from "../lib/utils";

export function Input({ className, type, ...props }: React.ComponentProps<"input">) {
  return (
    <input
      type={type}
      data-slot="input"
      className={cn(
        "h-8 w-full min-w-0 rounded-sm border border-border bg-surface px-2.5 text-sm text-foreground shadow-sm outline-none transition-[border-color,box-shadow] duration-150",
        "placeholder:text-faint-foreground",
        "focus-visible:border-accent focus-visible:ring-[3px] focus-visible:ring-ring/60 focus-visible:outline-none",
        "aria-invalid:border-danger aria-invalid:ring-danger/20",
        "disabled:cursor-not-allowed disabled:opacity-50",
        className,
      )}
      {...props}
    />
  );
}
