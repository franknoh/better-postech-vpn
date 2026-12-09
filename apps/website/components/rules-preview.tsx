import { Ellipsis, Plus } from "lucide-react";
import { Switch } from "@bpvpn/ui/components/switch";

type Row = { value: string; note?: string; custom?: boolean };

const builtin: Row[] = [{ value: "141.223.0.0/16" }, { value: "*.postech.ac.kr" }];
const custom: Row[] = [
  { value: "*.example.com", note: "VPN 포함", custom: true },
  { value: "example.postech.ac.kr", note: "VPN 제외", custom: true },
];

function RuleRow({ row }: { row: Row }) {
  return (
    <div className="flex min-h-11 items-center gap-3 py-2">
      <div className="min-w-0 flex-1">
        <div className="truncate text-[13px] tabular-nums">{row.value}</div>
        {row.note && <div className="text-xs text-muted-foreground">{row.note}</div>}
      </div>
      <Switch checked aria-hidden tabIndex={-1} />
      {/* Built-in rules have no menu; keep switches aligned in one column. */}
      <span className="inline-flex size-6 items-center justify-center rounded-sm text-muted-foreground">
        {row.custom && <Ellipsis className="size-4" strokeWidth={1.75} />}
      </span>
    </div>
  );
}

/** Illustration of the routing section of the desktop settings view. */
export function RulesPreview() {
  return (
    <figure className="w-full max-w-[400px]">
      <div aria-hidden inert className="rounded-lg border border-border bg-surface px-4 py-3 shadow-sm select-none">
        <div className="pt-1 pb-1 text-xs font-medium text-muted-foreground">기본 규칙</div>
        {builtin.map((r) => (
          <RuleRow key={r.value} row={r} />
        ))}
        <div className="my-2 h-px bg-border" />
        <div className="flex items-center justify-between pt-1 pb-1">
          <span className="text-xs font-medium text-muted-foreground">사용자 규칙</span>
          <span className="inline-flex size-6 items-center justify-center rounded-sm text-muted-foreground">
            <Plus className="size-4" strokeWidth={1.75} />
          </span>
        </div>
        {custom.map((r) => (
          <RuleRow key={r.value} row={r} />
        ))}
      </div>
      <figcaption className="sr-only">
        라우팅 규칙 설정 예시: 기본 규칙 141.223.0.0/16과 *.postech.ac.kr, 사용자 규칙 *.example.com(VPN 포함)과 example.postech.ac.kr(VPN 제외)
      </figcaption>
    </figure>
  );
}
