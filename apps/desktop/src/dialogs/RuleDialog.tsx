import * as React from "react";
import { AlertTriangle } from "lucide-react";
import { Button } from "@bpvpn/ui/components/button";
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from "@bpvpn/ui/components/dialog";
import { Input } from "@bpvpn/ui/components/input";
import { Label } from "@bpvpn/ui/components/label";
import { Segmented } from "@bpvpn/ui/components/segmented";
import { api } from "../lib/api";
import { errorKey, type MessageKey } from "../lib/i18n";
import { useApp } from "../lib/store";
import type { AppError, RuleAction, RuleCheck, RuleView } from "../lib/types";

export interface RuleDialogProps {
  open: boolean;
  /** The rule being edited; undefined to add a new one. */
  rule?: RuleView;
  onClose: () => void;
}

export function RuleDialog({ open, rule, onClose }: RuleDialogProps) {
  const { t } = useApp();
  return (
    <Dialog open={open} onOpenChange={(o) => !o && onClose()}>
      <DialogContent closeLabel={t("diag.close")} data-testid="rule-dialog">
        {open && <RuleForm key={rule?.id ?? "new"} rule={rule} onClose={onClose} />}
      </DialogContent>
    </Dialog>
  );
}

function RuleForm({ rule, onClose }: { rule?: RuleView; onClose: () => void }) {
  const { t, run } = useApp();
  const [value, setValue] = React.useState(rule?.value ?? "");
  const [action, setAction] = React.useState<RuleAction>(rule?.action ?? "vpn");
  const [check, setCheck] = React.useState<RuleCheck | null>(null);
  const [saving, setSaving] = React.useState(false);
  const [error, setError] = React.useState<AppError | null>(null);

  // Validate as the user types (debounced), including conflicts.
  React.useEffect(() => {
    if (!value.trim()) {
      setCheck(null);
      return;
    }
    let alive = true;
    const id = window.setTimeout(async () => {
      const r = await run(() => api.checkRule(value, action, rule?.id));
      if (alive && r.ok) setCheck(r.value);
    }, 150);
    return () => {
      alive = false;
      window.clearTimeout(id);
    };
  }, [value, action, rule?.id, run]);

  const invalid = !!check?.error;
  const canSave = value.trim() !== "" && !!check && !check.error && !check.duplicate && !saving;
  const kindLabel = check?.value
    ? check.kind === "cidr"
      ? t("rule.kindCidr")
      : check.value.startsWith("*.")
        ? t("rule.kindWildcard")
        : t("rule.kindDomain")
    : null;

  const save = async () => {
    if (!canSave) return;
    setSaving(true);
    const r = await run(() => (rule ? api.updateRule(rule.id, value, action) : api.addRule(value, action).then(() => undefined)));
    setSaving(false);
    if (r.ok) onClose();
    else setError(r.error);
  };

  return (
    <form
      className="grid gap-4"
      onSubmit={(e) => {
        e.preventDefault();
        save();
      }}
    >
      <DialogHeader>
        <DialogTitle>{rule ? t("rule.editTitle") : t("rule.addTitle")}</DialogTitle>
      </DialogHeader>
      <div className="grid gap-1.5">
        <Label htmlFor="rule-value">{t("rule.value")}</Label>
        <Input
          id="rule-value"
          value={value}
          onChange={(e) => {
            setValue(e.target.value);
            setError(null);
          }}
          placeholder={t("rule.placeholder")}
          autoFocus
          spellCheck={false}
          autoCapitalize="off"
          autoComplete="off"
          aria-invalid={invalid || undefined}
          aria-describedby="rule-hint"
        />
        <div id="rule-hint" className="min-h-4 text-xs" data-testid="rule-hint">
          {invalid ? (
            <span className="text-danger">{t("rule.invalid")}</span>
          ) : check?.duplicate ? (
            <span className="text-danger">{t("rule.duplicate")}</span>
          ) : kindLabel ? (
            <span className="text-muted-foreground">
              {kindLabel}
              {check?.value && check.value !== value.trim() ? ` · ${check.value}` : ""}
            </span>
          ) : null}
        </div>
      </div>
      <Segmented
        aria-label={t("rule.action")}
        value={action}
        onValueChange={setAction}
        className="w-full"
        options={[
          { value: "vpn", label: t("rule.vpn") },
          { value: "direct", label: t("rule.direct") },
        ]}
      />
      {check?.conflicts.length ? (
        <ul className="-mt-1 grid gap-1" data-testid="rule-conflicts">
          {check.conflicts.map((c, i) => (
            <li key={i} className="flex gap-1.5 text-xs text-warning">
              <AlertTriangle className="mt-px size-3.5 shrink-0" strokeWidth={2} aria-hidden />
              <span>{t(`rule.conflict.${c.kind}` as MessageKey, { other: c.other_value })}</span>
            </li>
          ))}
        </ul>
      ) : null}
      {error && <p className="text-xs text-danger">{t(errorKey(error.code))}</p>}
      <DialogFooter>
        <Button type="button" variant="ghost" onClick={onClose}>
          {t("rule.cancel")}
        </Button>
        <Button type="submit" disabled={!canSave}>
          {t("rule.save")}
        </Button>
      </DialogFooter>
    </form>
  );
}
