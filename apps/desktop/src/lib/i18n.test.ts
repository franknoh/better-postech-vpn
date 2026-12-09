import { describe, expect, it } from "vitest";
import { messages, resolveLocale, translator } from "./i18n";

describe("i18n", () => {
  it("has the same keys in Korean and English", () => {
    expect(Object.keys(messages.en).sort()).toEqual(Object.keys(messages.ko).sort());
  });
  it("uses the specified status labels", () => {
    const ko = translator("ko");
    const en = translator("en");
    const table: [string, string, string][] = [
      ["disconnected", "Disconnected", "연결 안 됨"],
      ["connecting", "Connecting…", "연결 중…"],
      ["authenticating", "Authenticating…", "인증 중…"],
      ["connected", "Connected", "연결됨"],
      ["reconnecting", "Reconnecting…", "재연결 중…"],
      ["disconnecting", "Disconnecting…", "연결 해제 중…"],
      ["failed", "Connection failed", "연결 실패"],
    ];
    for (const [state, e, k] of table) {
      expect(en(`state.${state}` as never)).toBe(e);
      expect(ko(`state.${state}` as never)).toBe(k);
    }
  });
  it("resolves the system language", () => {
    expect(resolveLocale("system", "ko-KR")).toBe("ko");
    expect(resolveLocale("system", "en-US")).toBe("en");
    expect(resolveLocale("system", "de-DE")).toBe("en");
    expect(resolveLocale("ko", "en-US")).toBe("ko");
  });
  it("interpolates variables", () => {
    expect(translator("en")("diag.via", { iface: "pvpn0" })).toBe("via pvpn0");
  });
});
