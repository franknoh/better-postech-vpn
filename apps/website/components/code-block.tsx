import { cn } from "@bpvpn/ui/lib/utils";

/**
 * A plain command listing. Lines starting with `#` render as comments and
 * lines starting with two spaces continue the previous command.
 * Commands only — this never shows invented program output.
 */
export function CodeBlock({ lines, label, className }: { lines: string[]; label: string; className?: string }) {
  return (
    <figure className={cn("min-w-0", className)}>
      <figcaption className="sr-only">{label}</figcaption>
      <pre className="overflow-x-auto rounded-lg border border-border bg-surface px-4 py-3.5 font-mono text-[12px] leading-[22px] shadow-sm sm:text-[12.5px]">
        <code>
          {lines.map((line, i) =>
            line.startsWith("#") ? (
              <span key={i} className="block font-sans text-[12.5px] text-muted-foreground select-none">
                {line}
              </span>
            ) : line.startsWith("  ") ? (
              <span key={i} className="block whitespace-pre text-foreground">
                {line}
              </span>
            ) : line === "" ? (
              <span key={i} className="block h-[11px]" />
            ) : (
              <span key={i} className="block text-foreground">
                <span className="text-faint-foreground select-none">$ </span>
                {line}
              </span>
            ),
          )}
        </code>
      </pre>
    </figure>
  );
}
