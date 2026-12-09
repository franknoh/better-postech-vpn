import Link from "next/link";
import { AppIcon } from "@bpvpn/ui/brand/logo";
import { REPO_URL } from "@/lib/config";
import { DownloadButton } from "@/components/download-button";

export function SiteFooter() {
  return (
    <footer className="mt-24 border-t border-border">
      <div className="container-page flex flex-col gap-6 py-10 sm:flex-row sm:items-start sm:justify-between">
        <div className="flex max-w-[520px] flex-col gap-2">
          <div className="flex items-center gap-2 text-sm font-semibold">
            <AppIcon size={18} />
            Better POSTECH VPN
          </div>
          <p className="text-xs leading-5 text-muted-foreground">
            POSTECH의 공식 서비스가 아니며, 학교와 제휴하거나 보증을 받지 않은 독립 오픈소스 프로젝트입니다. 학교가 운영하는 기존 VPN 서버에 직접 연결하는 클라이언트입니다.
          </p>
        </div>
        <nav aria-label="바닥글 메뉴">
          <ul className="flex flex-wrap gap-x-5 gap-y-2 text-xs text-muted-foreground">
            <li>
              <DownloadButton className="hover:text-foreground">다운로드</DownloadButton>
            </li>
            <li>
              <a href={REPO_URL} className="hover:text-foreground">
                GitHub
              </a>
            </li>
            <li>
              <Link href="/docs/build/" className="hover:text-foreground">
                빌드 가이드
              </Link>
            </li>
            <li>
              <Link href="/licenses/" className="hover:text-foreground">
                라이선스
              </Link>
            </li>
            <li>Apache-2.0</li>
          </ul>
        </nav>
      </div>
    </footer>
  );
}
