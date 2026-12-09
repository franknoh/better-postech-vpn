import type { Metadata, Viewport } from "next";
import "@bpvpn/ui/fonts";
import "./globals.css";
import { SiteHeader } from "@/components/site-header";
import { SiteFooter } from "@/components/site-footer";

export const metadata: Metadata = {
  title: {
    default: "Better POSTECH VPN",
    template: "%s · Better POSTECH VPN",
  },
  description:
    "POSTECH의 기존 VPN 서버에 직접 연결하는 비공식 오픈소스 클라이언트. 캠퍼스 트래픽만 VPN으로 보내는 선택적 라우팅을 기본으로 사용합니다.",
  applicationName: "Better POSTECH VPN",
  robots: { index: true, follow: true },
  formatDetection: { telephone: false, email: false, address: false },
};

export const viewport: Viewport = {
  themeColor: "#FAFAFA",
  colorScheme: "light",
};

export default function RootLayout({ children }: { children: React.ReactNode }) {
  return (
    <html lang="ko">
      <body className="min-h-dvh bg-background text-foreground">
        <SiteHeader />
        <main id="main">{children}</main>
        <SiteFooter />
      </body>
    </html>
  );
}
