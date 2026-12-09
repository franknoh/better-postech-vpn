import * as React from "react";
import { cn } from "../lib/utils";

/** A label/value row for network information. */
export function InfoRow({ label, value, className, ...props }: { label: React.ReactNode; value: React.ReactNode } & React.ComponentProps<"div">) {
  return (
    <div className={cn("flex h-8 items-center justify-between gap-4 text-sm", className)} {...props}>
      <span className="text-muted-foreground">{label}</span>
      <span className="truncate text-right tabular-nums text-foreground">{value}</span>
    </div>
  );
}
