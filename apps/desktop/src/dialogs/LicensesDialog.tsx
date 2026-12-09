import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@bpvpn/ui/components/dialog";
import { useApp } from "../lib/store";
import notices from "../generated/third-party.json";

interface Notice {
  name: string;
  license: string;
  external?: boolean;
}

export function LicensesDialog({ open, onClose }: { open: boolean; onClose: () => void }) {
  const { t } = useApp();
  const list = notices as Notice[];
  return (
    <Dialog open={open} onOpenChange={(o) => !o && onClose()}>
      <DialogContent closeLabel={t("diag.close")} className="max-w-[344px] gap-3" data-testid="licenses-dialog">
        <DialogHeader>
          <DialogTitle>{t("licenses.title")}</DialogTitle>
          <DialogDescription>{t("licenses.intro")}</DialogDescription>
        </DialogHeader>
        <ul className="max-h-[260px] overflow-auto rounded-sm border border-border text-xs">
          {list.map((n) => (
            <li key={n.name} className="flex items-baseline justify-between gap-3 border-b border-border px-2.5 py-1.5 last:border-b-0">
              <span className="truncate">
                {n.name}
                {n.external && <span className="text-muted-foreground"> · {t("licenses.external")}</span>}
              </span>
              <span className="shrink-0 text-muted-foreground">{n.license}</span>
            </li>
          ))}
        </ul>
      </DialogContent>
    </Dialog>
  );
}
