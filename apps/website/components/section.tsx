import { cn } from "@bpvpn/ui/lib/utils";

export function Section({ id, className, children }: { id?: string; className?: string; children: React.ReactNode }) {
  return (
    <section id={id} aria-labelledby={id ? `${id}-title` : undefined} className={cn("container-page pt-24", className)}>
      {children}
    </section>
  );
}

export function SectionTitle({ id, children, className }: { id?: string; children: React.ReactNode; className?: string }) {
  return (
    <h2 id={id ? `${id}-title` : undefined} className={cn("text-[26px] leading-[34px] font-semibold text-foreground sm:text-[28px] sm:leading-9", className)}>
      {children}
    </h2>
  );
}

export function Lead({ children, className }: { children: React.ReactNode; className?: string }) {
  return <p className={cn("mt-3 max-w-[560px] text-[15px] leading-6 text-muted-foreground", className)}>{children}</p>;
}
