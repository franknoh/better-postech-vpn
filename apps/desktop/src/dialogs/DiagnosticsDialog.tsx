import * as React from "react";
import { Check, Copy } from "lucide-react";
import { Button } from "@bpvpn/ui/components/button";
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from "@bpvpn/ui/components/dialog";
import { Input } from "@bpvpn/ui/components/input";
import { api } from "../lib/api";
import { errorKey, type MessageKey, type Translate } from "../lib/i18n";
import { useApp } from "../lib/store";
import type { AppError, Decision, Explanation } from "../lib/types";

export function DiagnosticsDialog({ open, onClose }: { open: boolean; onClose: () => void }) {
  const { t } = useApp();
  return (
    <Dialog open={open} onOpenChange={(o) => !o && onClose()}>
      <DialogContent closeLabel={t("diag.close")} className="max-w-[344px] gap-3" data-testid="diagnostics-dialog">
        {open && <Diagnostics />}
      </DialogContent>
    </Dialog>
  );
}

function Diagnostics() {
  const { t, run, snap } = useApp();
  const [text, setText] = React.useState<string | null>(null);
  const [copied, setCopied] = React.useState(false);
  const [target, setTarget] = React.useState("");
  const [result, setResult] = React.useState<Explanation | AppError | null>(null);

  React.useEffect(() => {
    run(() => api.diagnostics()).then((r) => setText(r.ok ? r.value : r.error.detail));
  }, [run, snap.status?.state]);

  const lookup = async () => {
    if (!target.trim()) return;
    const r = await run(() => api.explain(target.trim()));
    setResult(r.ok ? r.value : r.error);
  };

  return (
    <>
      <DialogHeader>
        <DialogTitle>{t("diag.title")}</DialogTitle>
      </DialogHeader>
      <form
        className="grid gap-1.5"
        onSubmit={(e) => {
          e.preventDefault();
          lookup();
        }}
      >
        <label htmlFor="diag-target" className="text-xs font-medium">
          {t("diag.lookup")}
        </label>
        <div className="flex gap-2">
          <Input id="diag-target" value={target} onChange={(e) => setTarget(e.target.value)} placeholder={t("diag.lookupPlaceholder")} spellCheck={false} autoCapitalize="off" />
          <Button type="submit" variant="outline" disabled={!target.trim() || snap.service !== "available"}>
            {t("diag.check")}
          </Button>
        </div>
        {result && <LookupResult result={result} />}
      </form>
      <pre className="max-h-[180px] min-h-[96px] overflow-auto rounded-sm border border-border bg-surface-2 p-2 font-mono text-2xs leading-4 whitespace-pre-wrap text-muted-foreground select-text" data-testid="diagnostics-text">
        {text ?? "…"}
      </pre>
      <DialogFooter>
        <Button
          variant="outline"
          size="sm"
          disabled={!text}
          onClick={async () => {
            await navigator.clipboard.writeText(text ?? "");
            setCopied(true);
            window.setTimeout(() => setCopied(false), 1500);
          }}
        >
          {copied ? <Check strokeWidth={2} /> : <Copy strokeWidth={1.75} />}
          {copied ? t("diag.copied") : t("diag.copy")}
        </Button>
      </DialogFooter>
    </>
  );
}

function reasonText(d: Decision, t: Translate): string {
  switch (d.reason.kind) {
    case "rule":
      return t("diag.byRule", { rule: d.reason.value });
    case "default":
      return t("diag.default");
    case "transport":
      return t("diag.transport");
    case "full_tunnel":
      return t("diag.fullTunnel");
    case "server_excluded":
      return t("diag.serverExcluded");
  }
}

const NOTE_KEYS: Record<string, MessageKey> = {
  not_connected: "diag.notConnected",
  name_not_resolved: "diag.nameNotResolved",
  doh_bypass: "diag.doh",
  shared_address: "diag.shared",
};

function LookupResult({ result }: { result: Explanation | AppError }) {
  const { t } = useApp();
  if ("code" in result) return <p className="text-xs text-danger">{t(errorKey(result.code))}</p>;
  const act = (a: string) => (a === "vpn" ? "VPN" : t("rule.direct"));
  return (
    <div className="grid gap-1 rounded-sm bg-surface-2 px-2.5 py-2 text-xs" data-testid="lookup-result">
      {result.name && result.name_decision && (
        <p>
          <span className="font-medium">{result.name}</span> · {act(result.name_decision.action)} · <span className="text-muted-foreground">{reasonText(result.name_decision, t)}</span>
        </p>
      )}
      {result.addresses.map((a) => (
        <p key={a.address} className="tabular-nums">
          {a.address} · {act(a.mismatch ? a.effective : a.intended.action)}
          {a.interface ? ` · ${t("diag.via", { iface: a.interface })}` : ""}
          <span className="text-muted-foreground"> · {reasonText(a.intended, t)}</span>
          {a.note && NOTE_KEYS[a.note] && <span className="block text-warning">{t(NOTE_KEYS[a.note])}</span>}
        </p>
      ))}
      {result.notes
        .filter((n) => NOTE_KEYS[n])
        .map((n) => (
          <p key={n} className="text-muted-foreground">
            {t(NOTE_KEYS[n])}
          </p>
        ))}
    </div>
  );
}
