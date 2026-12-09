import { cn } from "@bpvpn/ui/lib/utils";

export function PageHeader({ title, description }: { title: string; description?: React.ReactNode }) {
  return (
    <header className="pt-14 sm:pt-16">
      <h1 className="text-[28px] leading-9 font-semibold sm:text-[34px] sm:leading-[42px]">{title}</h1>
      {description && <p className="mt-3 max-w-[600px] text-[15px] leading-6 text-muted-foreground">{description}</p>}
    </header>
  );
}

export function H2({ children, id }: { children: React.ReactNode; id?: string }) {
  return (
    <h2 id={id} className="mt-12 text-lg leading-7 font-semibold">
      {children}
    </h2>
  );
}

export function P({ children, className }: { children: React.ReactNode; className?: string }) {
  return <p className={cn("mt-3 text-sm leading-6 text-muted-foreground", className)}>{children}</p>;
}

export function InlineCode({ children }: { children: React.ReactNode }) {
  return <code className="rounded-[4px] bg-surface-2 px-1 py-px font-mono text-[12.5px] text-foreground">{children}</code>;
}
