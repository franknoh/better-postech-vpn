import Link from "next/link";
import { AppIcon } from "@bpvpn/ui/brand/logo";
import { REPO_URL } from "@/lib/config";

const nav = [
  { href: "/#routing", label: "작동 방식" },
  { href: "/#features", label: "기능" },
  { href: "/#cli", label: "CLI" },
  { href: "/#faq", label: "FAQ" },
];

export function SiteHeader() {
  return (
    <header className="sticky top-0 z-40 border-b border-border bg-background">
      <a
        href="#main"
        className="sr-only focus:not-sr-only focus:absolute focus:top-3 focus:left-3 focus:rounded-sm focus:bg-surface focus:px-3 focus:py-1.5 focus:text-sm focus:shadow-md"
      >
        본문으로 건너뛰기
      </a>
      <div className="container-page flex h-14 items-center justify-between gap-6">
        <Link href="/" className="flex items-center gap-2 rounded-sm text-sm font-semibold text-foreground">
          <AppIcon size={22} />
          <span>Better POSTECH VPN</span>
        </Link>
        <nav aria-label="주요 메뉴" className="flex items-center gap-1">
          <ul className="hidden items-center gap-1 md:flex">
            {nav.map((item) => (
              <li key={item.href}>
                <Link
                  href={item.href}
                  className="inline-flex h-8 items-center rounded-sm px-2.5 text-sm text-muted-foreground transition-colors duration-150 hover:bg-surface-2 hover:text-foreground"
                >
                  {item.label}
                </Link>
              </li>
            ))}
          </ul>
          <a
            href={REPO_URL}
            className="inline-flex h-8 items-center gap-1.5 rounded-sm border border-border bg-surface px-3 text-sm font-medium text-foreground shadow-sm transition-colors duration-150 hover:bg-surface-2"
          >
            <GitHubMark className="size-4" />
            GitHub
          </a>
        </nav>
      </div>
    </header>
  );
}

function GitHubMark({ className }: { className?: string }) {
  return (
    <svg viewBox="0 0 16 16" fill="currentColor" aria-hidden className={className}>
      <path d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27.68 0 1.36.09 2 .27 1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.013 8.013 0 0016 8c0-4.42-3.58-8-8-8z" />
    </svg>
  );
}
