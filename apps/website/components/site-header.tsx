import Link from "next/link";
import { AppIcon } from "@bpvpn/ui/brand/logo";
import { RELEASES_URL } from "@/lib/config";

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
            href={RELEASES_URL}
            className="inline-flex h-8 items-center rounded-sm border border-border bg-surface px-3 text-sm font-medium text-foreground shadow-sm transition-colors duration-150 hover:bg-surface-2"
          >
            다운로드
          </a>
        </nav>
      </div>
    </header>
  );
}
