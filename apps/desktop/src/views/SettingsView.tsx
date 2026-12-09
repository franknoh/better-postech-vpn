import * as React from "react";
import { AlertTriangle, ArrowLeft, MoreHorizontal, Plus } from "lucide-react";
import { Button } from "@bpvpn/ui/components/button";
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from "@bpvpn/ui/components/dropdown-menu";
import { Segmented } from "@bpvpn/ui/components/segmented";
import { Separator } from "@bpvpn/ui/components/separator";
import { Switch } from "@bpvpn/ui/components/switch";
import { cn } from "@bpvpn/ui/lib/utils";
import { api } from "../lib/api";
import type { MessageKey } from "../lib/i18n";
import { useApp } from "../lib/store";
import type { Language, RuleConflict, RuleView, Theme } from "../lib/types";

export interface SettingsViewProps {
  onBack: () => void;
  focusRouting: boolean;
  onAddRule: () => void;
  onEditRule: (rule: RuleView) => void;
  onResetRules: () => void;
  onSignOut: () => void;
  onDiagnostics: () => void;
  onLicenses: () => void;
  onError: (e: { code: string; detail: string }) => void;
}

export function SettingsView(props: SettingsViewProps) {
  const { t } = useApp();
  const routingRef = React.useRef<HTMLElement>(null);
  React.useEffect(() => {
    if (props.focusRouting) routingRef.current?.scrollIntoView({ block: "start" });
  }, [props.focusRouting]);

  return (
    <div className="flex h-full flex-col">
      <header className="flex h-12 shrink-0 items-center gap-1 border-b border-transparent px-2" data-tauri-drag-region>
        <Button variant="subtle" size="icon-sm" onClick={props.onBack} aria-label={t("settings.back")} title={t("settings.back")}>
          <ArrowLeft strokeWidth={1.75} />
        </Button>
        <h1 className="text-sm font-semibold" data-tauri-drag-region>
          {t("settings.title")}
        </h1>
      </header>
      <div className="flex-1 overflow-y-auto overscroll-contain px-4 pb-6" data-testid="settings-scroll">
        <ConnectionSection onError={props.onError} />
        <Separator className="my-4" />
        <RoutingSection ref={routingRef} {...props} />
        <Separator className="my-4" />
        <AppearanceSection onError={props.onError} />
        <Separator className="my-4" />
        <AccountSection onSignOut={props.onSignOut} onError={props.onError} />
        <Separator className="my-4" />
        <AboutSection onDiagnostics={props.onDiagnostics} onLicenses={props.onLicenses} />
      </div>
    </div>
  );
}

function SectionTitle({ children, action }: { children: React.ReactNode; action?: React.ReactNode }) {
  return (
    <div className="mb-1 flex h-7 items-center justify-between">
      <h2 className="text-[13px] font-medium text-foreground">{children}</h2>
      {action}
    </div>
  );
}

function Row({ label, hint, children, htmlFor }: { label: React.ReactNode; hint?: React.ReactNode; children: React.ReactNode; htmlFor?: string }) {
  return (
    <div className="flex min-h-9 items-center justify-between gap-3 py-1">
      <div className="min-w-0">
        <label htmlFor={htmlFor} className="block text-sm">
          {label}
        </label>
        {hint && <p className="text-xs text-muted-foreground">{hint}</p>}
      </div>
      <div className="shrink-0">{children}</div>
    </div>
  );
}

function ConnectionSection({ onError }: { onError: SettingsViewProps["onError"] }) {
  const { snap, t, run } = useApp();
  const c = snap.connection;
  const set = async (f: () => Promise<void>) => {
    const r = await run(f);
    if (!r.ok) onError(r.error);
  };
  return (
    <section className="pt-2" aria-labelledby="s-connection">
      <SectionTitle>
        <span id="s-connection">{t("settings.connection")}</span>
      </SectionTitle>
      <Row label={t("settings.mode")}>
        <Segmented
          aria-label={t("settings.mode")}
          value={snap.mode}
          onValueChange={(m) => set(() => api.setMode(m))}
          options={[
            { value: "split", label: t("settings.split") },
            { value: "full", label: t("settings.full") },
          ]}
        />
      </Row>
      <Row label={t("settings.autoReconnect")} htmlFor="auto-reconnect">
        <Switch id="auto-reconnect" checked={c.auto_reconnect} onCheckedChange={(v) => set(() => api.updateSettings({ auto_reconnect: v }))} />
      </Row>
      <Row label={t("settings.connectOnStartup")} htmlFor="connect-startup">
        <Switch id="connect-startup" checked={c.connect_on_startup} onCheckedChange={(v) => set(() => api.updateSettings({ connect_on_startup: v }))} />
      </Row>
      <Row label={t("settings.minimizeToTray")} hint={snap.tray_available ? undefined : t("settings.trayUnavailable")} htmlFor="minimize-tray">
        <Switch
          id="minimize-tray"
          checked={c.minimize_to_tray && snap.tray_available}
          disabled={!snap.tray_available}
          onCheckedChange={(v) => set(() => api.updateSettings({ minimize_to_tray: v }))}
        />
      </Row>
    </section>
  );
}

const RoutingSection = React.forwardRef<HTMLElement, SettingsViewProps>(function RoutingSection({ onAddRule, onEditRule, onResetRules, onError }, ref) {
  const { snap, t, run } = useApp();
  const full = snap.mode === "full";
  const builtin = snap.rules.filter((r) => r.origin === "builtin");
  const custom = snap.rules.filter((r) => r.origin === "custom");
  const toggle = async (id: string, enabled: boolean) => {
    const r = await run(() => api.setRuleEnabled(id, enabled));
    if (!r.ok) onError(r.error);
  };
  const remove = async (id: string) => {
    const r = await run(() => api.removeRule(id));
    if (!r.ok) onError(r.error);
  };
  const conflictFor = (id: string) => snap.rule_conflicts.find((c) => c.rule_id === id);

  return (
    <section ref={ref} aria-labelledby="s-routing" className="scroll-mt-2" data-testid="routing-section">
      <SectionTitle>
        <span id="s-routing">{t("settings.routing")}</span>
      </SectionTitle>
      {full && (
        <p className="mb-2 rounded-sm bg-surface-2 px-2.5 py-1.5 text-xs text-muted-foreground" data-testid="full-note">
          {t("settings.fullActive")}
        </p>
      )}
      <div className={cn("transition-opacity duration-150", full && "opacity-60")}>
        <h3 className="mt-1 mb-0.5 text-xs text-muted-foreground">{t("settings.builtinRules")}</h3>
        <ul>
          {builtin.map((r) => (
            <li key={r.id} className="flex min-h-9 items-center justify-between gap-3" data-testid={`rule-${r.id}`}>
              <RuleText rule={r} conflict={conflictFor(r.id)} />
              <Switch checked={r.enabled} onCheckedChange={(v) => toggle(r.id, v)} aria-label={r.value} />
            </li>
          ))}
        </ul>
        <div className="mt-3 flex h-7 items-center justify-between">
          <h3 className="text-xs text-muted-foreground">{t("settings.customRules")}</h3>
          <Button variant="subtle" size="icon-sm" onClick={onAddRule} aria-label={t("settings.addRule")} title={t("settings.addRule")} data-testid="add-rule">
            <Plus strokeWidth={1.75} />
          </Button>
        </div>
        {custom.length === 0 && snap.invalid_rules.length === 0 ? (
          <p className="py-2 text-xs text-faint-foreground">{t("settings.noRules")}</p>
        ) : (
          <ul>
            {custom.map((r) => (
              <li key={r.id} className="flex min-h-11 items-center justify-between gap-2 py-0.5" data-testid={`rule-${r.id}`}>
                <RuleText rule={r} conflict={conflictFor(r.id)} secondary={r.action === "vpn" ? t("rule.vpn") : t("rule.direct")} />
                <div className="flex shrink-0 items-center gap-1">
                  <Switch checked={r.enabled} onCheckedChange={(v) => toggle(r.id, v)} aria-label={r.value} />
                  <DropdownMenu>
                    <DropdownMenuTrigger asChild>
                      <Button variant="subtle" size="icon-sm" aria-label={t("settings.ruleMenu")}>
                        <MoreHorizontal strokeWidth={1.75} />
                      </Button>
                    </DropdownMenuTrigger>
                    <DropdownMenuContent>
                      <DropdownMenuItem onSelect={() => onEditRule(r)}>{t("settings.edit")}</DropdownMenuItem>
                      <DropdownMenuItem variant="destructive" onSelect={() => remove(r.id)}>
                        {t("settings.delete")}
                      </DropdownMenuItem>
                    </DropdownMenuContent>
                  </DropdownMenu>
                </div>
              </li>
            ))}
            {snap.invalid_rules.map((id) => (
              <li key={id} className="flex min-h-9 items-center justify-between gap-2 text-sm">
                <span className="truncate text-danger">
                  {t("settings.invalidRule")} · {id}
                </span>
                <Button variant="subtle" size="sm" onClick={() => remove(id)}>
                  {t("settings.delete")}
                </Button>
              </li>
            ))}
          </ul>
        )}
      </div>
      <Button variant="link" size="sm" className="mt-2 h-7 px-0 text-xs text-muted-foreground hover:text-foreground" onClick={onResetRules}>
        {t("settings.resetRules")}
      </Button>
    </section>
  );
});

function RuleText({ rule, secondary, conflict }: { rule: RuleView; secondary?: string; conflict?: RuleConflict }) {
  const { snap, t } = useApp();
  const other = conflict ? (snap.rules.find((r) => r.id === conflict.other_rule_id)?.value ?? conflict.other_rule_id) : "";
  const conflictText = conflict ? t(`rule.conflict.${conflict.kind}` as MessageKey, { other }) : null;
  return (
    <div className="min-w-0">
      <p className={cn("flex items-center gap-1.5 text-sm tabular-nums", !rule.enabled && "text-muted-foreground")}>
        <span className="truncate" title={rule.value}>
          {rule.value}
        </span>
        {conflictText && (
          <span className="inline-flex shrink-0 text-warning" title={conflictText} aria-label={conflictText} role="img" data-testid="rule-conflict-icon">
            <AlertTriangle className="size-3.5" strokeWidth={2} aria-hidden />
          </span>
        )}
      </p>
      {secondary && <p className="truncate text-xs text-muted-foreground">{secondary}</p>}
    </div>
  );
}

function AppearanceSection({ onError }: { onError: SettingsViewProps["onError"] }) {
  const { snap, t, run } = useApp();
  const set = async (f: () => Promise<void>) => {
    const r = await run(f);
    if (!r.ok) onError(r.error);
  };
  return (
    <section aria-labelledby="s-appearance">
      <SectionTitle>
        <span id="s-appearance">{t("settings.appearance")}</span>
      </SectionTitle>
      <Row label={t("settings.theme")}>
        <Segmented<Theme>
          aria-label={t("settings.theme")}
          value={snap.appearance.theme}
          onValueChange={(v) => set(() => api.updateSettings({ theme: v }))}
          options={[
            { value: "system", label: t("settings.themeSystem") },
            { value: "light", label: t("settings.themeLight") },
            { value: "dark", label: t("settings.themeDark") },
          ]}
        />
      </Row>
      <Row label={t("settings.language")}>
        <Segmented<Language>
          aria-label={t("settings.language")}
          value={snap.appearance.language}
          onValueChange={(v) => set(() => api.updateSettings({ language: v }))}
          options={[
            { value: "system", label: t("settings.languageSystem") },
            { value: "ko", label: "한국어" },
            { value: "en", label: "English" },
          ]}
        />
      </Row>
    </section>
  );
}

function AccountSection({ onSignOut, onError }: { onSignOut: () => void; onError: SettingsViewProps["onError"] }) {
  const { snap, t, run } = useApp();
  const a = snap.account;
  const saved = a.has_saved_password === null ? t("settings.keyringUnavailable") : a.has_saved_password ? t("settings.saved") : t("settings.notSaved");
  return (
    <section aria-labelledby="s-account">
      <SectionTitle>
        <span id="s-account">{t("settings.account")}</span>
      </SectionTitle>
      <Row label={t("settings.username")}>
        <span className={cn("text-sm", !a.username && "text-muted-foreground")} data-testid="account-username">
          {a.username ?? t("settings.notSignedIn")}
        </span>
      </Row>
      <Row label={t("settings.savedPassword")}>
        <span className="text-sm text-muted-foreground">{saved}</span>
      </Row>
      {(a.has_saved_password || a.username) && (
        <div className="mt-1 flex gap-2">
          {a.has_saved_password && (
            <Button
              variant="outline"
              size="sm"
              onClick={async () => {
                const r = await run(() => api.forgetPassword());
                if (!r.ok) onError(r.error);
              }}
            >
              {t("settings.forgetPassword")}
            </Button>
          )}
          {a.username && (
            <Button variant="destructive-ghost" size="sm" onClick={onSignOut}>
              {t("settings.signOut")}
            </Button>
          )}
        </div>
      )}
    </section>
  );
}

function AboutSection({ onDiagnostics, onLicenses }: { onDiagnostics: () => void; onLicenses: () => void }) {
  const { snap, t } = useApp();
  const link = "flex h-9 w-full items-center justify-between rounded-sm text-sm hover:text-accent-text focus-visible:outline-2 focus-visible:outline-ring";
  return (
    <section aria-labelledby="s-about">
      <SectionTitle>
        <span id="s-about">{t("settings.about")}</span>
      </SectionTitle>
      <Row label={t("settings.version")}>
        <span className="text-sm text-muted-foreground tabular-nums">{snap.version}</span>
      </Row>
      <Row label={t("settings.serverAddress")}>
        <span className="text-sm text-muted-foreground">{snap.server_host}</span>
      </Row>
      <button type="button" className={link} onClick={onDiagnostics}>
        {t("settings.diagnostics")}
      </button>
      <button type="button" className={link} onClick={onLicenses}>
        {t("settings.licenses")}
      </button>
      <p className="mt-3 text-2xs text-faint-foreground">{t("settings.disclaimer")}</p>
    </section>
  );
}
