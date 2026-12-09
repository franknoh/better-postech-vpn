import * as React from "react";
import { api, onSnapshot, toAppError } from "./api";
import { resolveLocale, translator, type Locale, type Translate } from "./i18n";
import type { AppError, ConnState, Snapshot } from "./types";

interface AppContextValue {
  snap: Snapshot;
  locale: Locale;
  t: Translate;
  /** Connection state including the app's own sign-in phase. */
  state: ConnState;
  /** Runs a command; failures are returned instead of thrown. */
  run: <T>(f: () => Promise<T>) => Promise<{ ok: true; value: T } | { ok: false; error: AppError }>;
}

const AppContext = React.createContext<AppContextValue | null>(null);

export function useApp(): AppContextValue {
  const v = React.useContext(AppContext);
  if (!v) throw new Error("useApp outside AppProvider");
  return v;
}

export function effectiveState(snap: Snapshot): ConnState {
  if (snap.authenticating) return "authenticating";
  return snap.status?.state ?? "disconnected";
}

export function AppProvider({ children, fallback }: { children: React.ReactNode; fallback?: React.ReactNode }) {
  const [snap, setSnap] = React.useState<Snapshot | null>(null);

  React.useEffect(() => {
    let alive = true;
    const un = onSnapshot((s) => alive && setSnap(s));
    api.snapshot().then((s) => alive && setSnap((cur) => cur ?? s));
    return () => {
      alive = false;
      un.then((f) => f()).catch(() => {});
    };
  }, []);

  const value = React.useMemo<AppContextValue | null>(() => {
    if (!snap) return null;
    const locale = resolveLocale(snap.appearance.language);
    return {
      snap,
      locale,
      t: translator(locale),
      state: effectiveState(snap),
      run: async (f) => {
        try {
          return { ok: true as const, value: await f() };
        } catch (e) {
          return { ok: false as const, error: toAppError(e) };
        }
      },
    };
  }, [snap]);

  if (!value) return <>{fallback ?? null}</>;
  return <AppContext.Provider value={value}>{children}</AppContext.Provider>;
}

/** Applies the theme to <html> and follows the system setting when asked to. */
export function useTheme(theme: Snapshot["appearance"]["theme"]) {
  React.useEffect(() => {
    const mq = window.matchMedia("(prefers-color-scheme: dark)");
    const apply = () => {
      const dark = theme === "dark" || (theme === "system" && mq.matches);
      document.documentElement.classList.toggle("dark", dark);
    };
    apply();
    mq.addEventListener("change", apply);
    return () => mq.removeEventListener("change", apply);
  }, [theme]);
}

/** Seconds since `since` (unix seconds), ticking every second. */
export function useElapsed(since: number | null | undefined): number | null {
  const [now, setNow] = React.useState(() => Date.now());
  React.useEffect(() => {
    if (!since) return;
    const id = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(id);
  }, [since]);
  return since ? Math.max(0, Math.floor(now / 1000 - since)) : null;
}
