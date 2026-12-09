import { ChevronRight, Route, Settings } from "lucide-react";
import { AppIcon } from "@bpvpn/ui/brand/logo";
import { PowerButton } from "@bpvpn/ui/vpn/power-button";
import { InfoRow } from "@bpvpn/ui/vpn/info-row";
import { cn } from "@bpvpn/ui/lib/utils";

/**
 * Illustration of the desktop main view in the connected state, rendered with
 * the same components the app uses. Values are static example values.
 */
export function AppPreview({ className }: { className?: string }) {
  return (
    <figure className={cn("w-full max-w-[360px]", className)}>
      <div
        aria-hidden
        inert
        className="flex h-[460px] w-full flex-col overflow-hidden rounded-lg border border-border bg-background shadow-lg select-none"
      >
        <div className="flex h-12 shrink-0 items-center justify-between px-4">
          <div className="flex items-center gap-2 text-[13px] font-semibold">
            <AppIcon size={18} />
            Better VPN
          </div>
          <span className="inline-flex size-7 items-center justify-center rounded-sm text-muted-foreground">
            <Settings className="size-[15px]" strokeWidth={1.75} />
          </span>
        </div>
        <div className="flex flex-1 flex-col items-center justify-center pb-2">
          <PowerButton state="on" tabIndex={-1} />
          <p className="mt-5 text-[22px] leading-7 font-semibold">연결됨</p>
          <p className="mt-1 text-[13px] text-muted-foreground tabular-nums">01:24:08</p>
        </div>
        <div className="px-4 pb-2">
          <InfoRow label="서버" value="POSTECH" />
          <InfoRow label="지연 시간" value="12 ms" />
          <InfoRow label="트래픽" value="24.8 MB" />
        </div>
        <div className="mx-4 h-px bg-border" />
        <div className="flex h-12 shrink-0 items-center gap-2.5 px-4 text-[13px]">
          <Route className="size-4 text-muted-foreground" strokeWidth={1.75} />
          <span className="flex-1">선택적 라우팅</span>
          <ChevronRight className="size-4 text-faint-foreground" strokeWidth={1.75} />
        </div>
      </div>
      <figcaption className="sr-only">연결된 상태의 Better VPN 메인 화면 예시</figcaption>
    </figure>
  );
}
